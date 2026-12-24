//! `groom check`: hold every shard's verdicts to the rules, and plan what publish sends.
//!
//! Every rule is code. The agent's verdicts are read and refused where a record is malformed,
//! a shard's ticket has no verdict or two, a closing verdict is `low`, or its `deciding_commit`
//! is not an ancestor of the default-branch commit prepare fetched. Duplicate links are unioned into
//! clusters, members closing as `fixed` or `obsolete` leave them, and each cluster's survivor is
//! chosen by a fixed order, whichever ticket the agent named. A Queued, In Progress or In Review
//! ticket is never closed or folded, a Todo ticket never folded and closed only when definitely
//! outdated: such a ticket with a closing or duplicate verdict is planned as left for a person.
//!
//! **Kinds.** A duplicate joins two tickets of one kind, and of a `same` kind only two whose
//! listed fields are equal as `same` compares them. A ticket names its cause, and the relation,
//! in `caused_by`; the edge is planned, written by publish, and closes or folds neither ticket.
//!
//! **A fix check decides** what it answers, read from `fix-checks.jsonl` alone: an open ticket
//! answered `fixed` is planned closed with no agent asked, a reopen candidate answered
//! `not_fixed` planned reopened, and an agent's verdict never says otherwise. A closed ticket
//! the selection hook named is reopened only when its `groom` record shows grooming closed it
//! and no person acted on it since.
//!
//! **Expiry is code's**: each ticket prepare expired is planned `expired` from the batch alone,
//! asked of no agent — or, at the accepted role's status or claimed, kept and left for a person.
//!
//! **A plan is input**: the `plan.json` a batch holds when check runs is what publish sends, so
//! check holds it, as well as the plan it computes, to the protection rules, and refuses one
//! that breaks them without writing over it. A passing check writes its computed plan.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{BATCH_RECORD, Groom, PLAN_MARKDOWN, PLAN_RECORD, batch_id, fix_check, git, reopen};
use crate::api::{GroomCheckArgs, GroomChecked, GroomProblem};
use crate::boards::source_of;
use crate::config::{Cardinality, Config, DecidedBy, RelationStore, Settings};
use crate::error::Error;
use crate::formats::groom::{
    BATCH_SCHEMA_VERSION, CausedBy, Confidence, FixCheckRecord, FixOutcome, GroomBatch, GroomPlan,
    GroomRule, GroomVerdict, PlanEdge, PlanEntry, PlanRecord, Protection, SelectedTicket,
    SnapshotTicket, Survivor, SurvivorRule, VerdictRecord, evidence_digest, is_commit,
    parse_schema, render,
};
use crate::formats::receipts::EdgeStore;
use crate::verify::relations::folded;
use crate::verify::template::{self, Located};
use crate::work;

/// A verdict that broke no rule, with the repository its closing commit was verified in.
struct Judged<'a> {
    verdict: VerdictRecord,
    ticket: &'a SelectedTicket,
    /// For a closing verdict, the repository whose fetched default branch holds its commit.
    verified: Option<(String, String)>,
}

/// What check reads a batch with.
struct Batch<'a> {
    git: git::Git<'a>,
    record: &'a GroomBatch,
    /// Every open ticket prepare listed, selected or not: a cluster's members are ranked by it.
    open: BTreeMap<&'a str, &'a SnapshotTicket>,
    /// The board group of each listed board, by its source.
    groups: BTreeMap<&'a str, &'a str>,
    /// The configuration: its kinds and relations.
    config: &'a Config,
    /// Each fix check's answer as prepare recorded it, by ticket.
    answers: &'a BTreeMap<String, FixCheckRecord>,
    problems: Vec<GroomProblem>,
}

impl Batch<'_> {
    fn problem(&mut self, ticket: Option<&str>, rule: GroomRule, detail: String) {
        self.problems.push(GroomProblem {
            ticket: ticket.map(str::to_owned),
            rule,
            detail,
        });
    }

    fn protection(&self, ticket: &str) -> Option<Protection> {
        self.record.open.get(ticket).copied()
    }

    /// Why a duplicate link from `ticket` to `other` crosses boards, when it does: the store
    /// closes a duplicate only into a survivor on its own board, and a board group's boards
    /// share no fold either.
    fn across_boards(&self, ticket: &str, other: &str) -> Option<String> {
        let (one, two) = (source_of(ticket), source_of(other));
        (one != two).then(|| {
            let group = |board: &str| self.groups.get(board).copied().unwrap_or("none");
            format!(
                "`{ticket}` (board `{one}`, board group `{}`) and `{other}` (board `{two}`, board group `{}`) are on different boards, and the store closes a duplicate only into a ticket of its own board",
                group(one),
                group(two)
            )
        })
    }

    fn selected(&self, ticket: &str) -> Option<&SelectedTicket> {
        self.record.selected.iter().find(|one| one.ticket == ticket)
    }

    /// The kind of `ticket`, as its snapshot or the batch's selection holds it.
    fn kind(&self, ticket: &str) -> &str {
        self.open
            .get(ticket)
            .map(|one| one.kind.as_str())
            .or_else(|| self.selected(ticket).map(|one| one.kind.as_str()))
            .filter(|kind| !kind.is_empty())
            .unwrap_or(self.config.default_kind.as_str())
    }

    /// The board group of `ticket`'s board.
    fn group(&self, ticket: &str) -> &str {
        self.groups
            .get(source_of(ticket))
            .copied()
            .unwrap_or("none")
    }

    /// Why a duplicate link from `ticket` to `other` breaks a kind's rule, when it does: two
    /// kinds, or a `same` kind whose listed fields differ as `same` compares them.
    fn kind_rule(&self, ticket: &str, other: &str) -> Option<(GroomRule, String)> {
        let (one, two) = (self.kind(ticket), self.kind(other));
        if one != two {
            return Some((
                GroomRule::DuplicateCrossKind,
                format!(
                    "`{ticket}` is a `{one}` and `{other}` a `{two}`: a duplicate joins two tickets of one kind; name a cause in `caused_by` where a relation joins them"
                ),
            ));
        }
        let fields = self
            .config
            .kinds
            .iter()
            .find(|kind| kind.name == one)
            .and_then(|kind| kind.duplicates.same())?;
        let value = |id: &str, field: &str| {
            self.open
                .get(id)
                .and_then(|listed| listed.fields.get(field))
                .map(|value| folded(value))
                .filter(|value| !value.is_empty())
        };
        let differing: Vec<&str> = fields
            .iter()
            .filter(|field| {
                let (left, right) = (value(ticket, field), value(other, field));
                left.is_none() || left != right
            })
            .map(String::as_str)
            .collect();
        (!differing.is_empty()).then(|| {
            (
                GroomRule::DuplicateFieldsDiffer,
                format!(
                    "`{one}` tickets are duplicates when their fields {} are each set and equal, and `{ticket}` and `{other}` differ in, or leave empty, {}",
                    fields.join(", "),
                    differing.join(", ")
                ),
            )
        })
    }

    /// Why `ticket`'s cause, as `caused_by` names it, breaks a rule, when it does, counting the
    /// edges prepare read it holds already.
    fn cause_rule(&self, ticket: &str, caused: &CausedBy) -> Option<(GroomRule, String)> {
        let cause = caused.ticket.as_str();
        let listed = self.groups.contains_key(source_of(cause));
        if listed && self.group(cause) != self.group(ticket) {
            return Some((
                GroomRule::CauseAcrossGroups,
                format!(
                    "`caused_by` names `{cause}` of the board group `{}`, and `{ticket}` is of `{}`: no edge joins two board groups",
                    self.group(cause),
                    self.group(ticket)
                ),
            ));
        }
        if !self.open.contains_key(cause) {
            return Some((
                GroomRule::CauseRelation,
                format!(
                    "`caused_by` names `{cause}`, which is not an open ticket of the shard's snapshot"
                ),
            ));
        }
        let (from, to) = (self.kind(ticket), self.kind(cause));
        let Some(relation) = self.config.relations.iter().find(|relation| {
            relation.name == caused.relation && relation.from == from && relation.to == to
        }) else {
            let fitting: Vec<String> = self
                .config
                .relations
                .iter()
                .filter(|relation| relation.from == from && relation.to == to)
                .map(|relation| format!("`{}`", relation.name))
                .collect();
            return Some((
                GroomRule::CauseRelation,
                format!(
                    "`caused_by` names the relation `{}`, and no configured relation of that name joins a `{from}` ticket to a `{to}` cause; {}",
                    caused.relation,
                    if fitting.is_empty() {
                        "none does".to_owned()
                    } else {
                        format!("those that do: {}", fitting.join(", "))
                    }
                ),
            ));
        };
        if matches!(relation.decided_by, DecidedBy::Match(_)) {
            return Some((
                GroomRule::CauseDerived,
                format!(
                    "`{}` is decided by matching fields: the verify loop derives its edges, and nothing asserts one",
                    relation.name
                ),
            ));
        }
        if relation.store == RelationStore::Parent && source_of(ticket) != source_of(cause) {
            return Some((
                GroomRule::CauseAcrossSources,
                format!(
                    "`{}` is held as the store's parent, and `{ticket}` and `{cause}` are on the boards `{}` and `{}`: a parent joins two tickets of one board",
                    relation.name,
                    source_of(ticket),
                    source_of(cause)
                ),
            ));
        }
        if relation.cardinality == Cardinality::ManyToOne
            && let Some(held) = self.selected(ticket).and_then(|one| {
                one.edges
                    .iter()
                    .find(|edge| edge.relation == relation.name && edge.to != cause)
            })
        {
            return Some((
                GroomRule::CauseAlreadySet,
                format!(
                    "`{}` is many-to-one, and `{ticket}` already holds an edge of it to `{}`",
                    relation.name, held.to
                ),
            ));
        }
        None
    }

    /// How the store holds the relation `name`'s edges.
    fn edge_store(&self, name: &str) -> EdgeStore {
        match self
            .config
            .relations
            .iter()
            .find(|relation| relation.name == name)
            .map(|relation| relation.store)
        {
            Some(RelationStore::Parent) => EdgeStore::Parent,
            _ => EdgeStore::Link,
        }
    }

    /// The repository of `ticket`'s whose fetched default branch holds `commit`, with that default branch.
    fn verify(
        &self,
        ticket: &SelectedTicket,
        commit: &str,
    ) -> Result<Option<(String, String)>, Error> {
        // Only a full commit id reaches git, so a plan's value is never read as an option.
        if !is_commit(commit) {
            return Ok(None);
        }
        for named in &ticket.repositories {
            if let Some(fetched) = self
                .record
                .repositories
                .iter()
                .find(|one| &one.repository == named)
                && git::is_ancestor(self.git, Path::new(&fetched.clone), commit, &fetched.commit)?
            {
                return Ok(Some((fetched.repository.clone(), fetched.commit.clone())));
            }
        }
        Ok(None)
    }

    fn default_branch_of(&self, ticket: &SelectedTicket) -> (Option<String>, Option<String>) {
        ticket
            .repositories
            .iter()
            .find_map(|named| {
                self.record
                    .repositories
                    .iter()
                    .find(|one| &one.repository == named)
            })
            .map_or((ticket.repositories.first().cloned(), None), |fetched| {
                (
                    Some(fetched.repository.clone()),
                    Some(fetched.commit.clone()),
                )
            })
    }
}

/// Why `verdict` on `selected` answers what its ticket's fix check or reopen rules decide, when
/// it does.
fn decided_elsewhere(
    batch: &Batch<'_>,
    selected: &SelectedTicket,
    verdict: &VerdictRecord,
) -> Option<(GroomRule, String)> {
    let word = verdict.verdict.as_str();
    if let Some(candidate) = &selected.reopen {
        let extra = verdict.duplicate_of.is_some()
            || verdict.caused_by.is_some()
            || verdict.new_evidence.is_some();
        if !matches!(
            verdict.verdict,
            GroomVerdict::Regressed | GroomVerdict::Keep
        ) || extra
        {
            return Some((
                GroomRule::ReopenNotCandidate,
                format!(
                    "`{}` is a closed ticket the selection hook named, a reopen candidate: it is answered `regressed` or `keep`, naming no duplicate, cause or new evidence, and `{word}` is neither",
                    selected.ticket
                ),
            ));
        }
        if verdict.verdict == GroomVerdict::Regressed
            && !reopen::may_reopen(batch.config, candidate)
        {
            return Some((
                GroomRule::ReopenNotGroomed,
                format!(
                    "`{}` was not closed by grooming: its groom record is {}, and grooming reopens only a ticket its own `fixed` or `obsolete` record shows it closed",
                    selected.ticket,
                    candidate.record.as_ref().map_or_else(
                        || "absent".to_owned(),
                        |record| format!("a `{}` of {}", record.verdict.as_str(), record.batch)
                    )
                ),
            ));
        }
        return None;
    }
    let Some(answer) = batch.answers.get(&selected.ticket) else {
        return (verdict.verdict == GroomVerdict::Regressed).then(|| {
            (
                GroomRule::ReopenNotCandidate,
                format!(
                    "`{}` is open, not a closed ticket the selection hook named: `regressed` reopens only such a candidate",
                    selected.ticket
                ),
            )
        });
    };
    match (verdict.verdict, answer.outcome) {
        (GroomVerdict::Fixed | GroomVerdict::Regressed, _) => Some((
            GroomRule::FixCheckDecides,
            format!(
                "`{}`'s kind has a fix check, which alone decides whether it is fixed, and it answered `{}` at {}",
                selected.ticket,
                answer.outcome.as_str(),
                answer.commit
            ),
        )),
        (GroomVerdict::Obsolete, FixOutcome::NotFixed) => Some((
            GroomRule::FixCheckNotFixed,
            format!(
                "`{}`'s fix check answered `not_fixed` at {}: the ticket still applies, so it is not obsolete",
                selected.ticket, answer.commit
            ),
        )),
        _ => None,
    }
}

/// Read every shard's verdicts, keeping each that breaks no rule.
fn verdicts<'a>(batch: &mut Batch<'a>) -> Result<Vec<Judged<'a>>, Error> {
    let record = batch.record;
    let mut judged: Vec<Judged<'a>> = Vec::new();
    for shard in &record.shards {
        let path = PathBuf::from(&shard.verdicts);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => {
                return Err(Error::Failed(format!(
                    "{}: could not be read: {error}",
                    path.display()
                )));
            }
        };
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        let mut kept: BTreeMap<String, VerdictRecord> = BTreeMap::new();
        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let at = format!("{} line {}", shard.shard, index + 1);
            match VerdictRecord::parse_line(line) {
                Ok(verdict) => {
                    let ticket = verdict.ticket.clone();
                    if !shard.tickets.contains(&ticket) {
                        batch.problem(
                            Some(&ticket),
                            GroomRule::UnknownTicket,
                            format!("{at}: `{ticket}` is not a ticket of shard {}", shard.shard),
                        );
                        continue;
                    }
                    *seen.entry(ticket.clone()).or_default() += 1;
                    kept.insert(ticket, verdict);
                }
                Err((ticket, broken)) => {
                    if let Some(ticket) = &ticket {
                        *seen.entry(ticket.clone()).or_default() += 1;
                    }
                    for (rule, detail) in broken {
                        batch.problem(ticket.as_deref(), rule, format!("{at}: {detail}"));
                    }
                }
            }
        }
        for ticket in &shard.tickets {
            match seen.get(ticket).copied().unwrap_or_default() {
                0 => batch.problem(
                    Some(ticket),
                    GroomRule::MissingVerdict,
                    format!(
                        "shard {} lists `{ticket}`, and {} holds no verdict for it",
                        shard.shard, shard.verdicts
                    ),
                ),
                1 => {}
                count => {
                    batch.problem(
                        Some(ticket),
                        GroomRule::DuplicateVerdict,
                        format!(
                            "{} holds {count} verdict records for `{ticket}`; keep exactly one",
                            shard.verdicts
                        ),
                    );
                    kept.remove(ticket);
                }
            }
        }
        for (ticket, verdict) in kept {
            if seen.get(&ticket).copied() != Some(1) {
                continue;
            }
            let Some(selected) = record.selected.iter().find(|one| one.ticket == ticket) else {
                continue;
            };
            if let Some(other) = &verdict.duplicate_of
                && !batch.open.contains_key(other.as_str())
            {
                batch.problem(
                    Some(&ticket),
                    GroomRule::DuplicateOfUnknown,
                    format!(
                        "`duplicate_of` names `{other}`, which is not an open ticket of the batch's snapshot"
                    ),
                );
                continue;
            }
            if let Some(other) = &verdict.duplicate_of
                && let Some(why) = batch.across_boards(&ticket, other)
            {
                batch.problem(
                    Some(&ticket),
                    GroomRule::DuplicateAcrossBoards,
                    format!("`duplicate_of` names `{other}`: {why}"),
                );
                continue;
            }
            if let Some(other) = &verdict.duplicate_of
                && let Some((rule, why)) = batch.kind_rule(&ticket, other)
            {
                batch.problem(
                    Some(&ticket),
                    rule,
                    format!("`duplicate_of` names `{other}`: {why}"),
                );
                continue;
            }
            if let Some(caused) = &verdict.caused_by
                && let Some((rule, why)) = batch.cause_rule(&ticket, caused)
            {
                batch.problem(Some(&ticket), rule, why);
                continue;
            }
            if let Some((rule, why)) = decided_elsewhere(batch, selected, &verdict) {
                batch.problem(Some(&ticket), rule, why);
                continue;
            }
            let mut verified = None;
            if verdict.verdict.names_commit()
                && let Some(commit) = verdict.deciding_commit.as_deref()
            {
                verified = batch.verify(selected, commit)?;
                if verified.is_none() {
                    let heads: Vec<String> = selected
                        .repositories
                        .iter()
                        .filter_map(|named| {
                            record
                                .repositories
                                .iter()
                                .find(|one| &one.repository == named)
                                .map(|one| format!("`{}` at {}", one.repository, one.commit))
                        })
                        .collect();
                    batch.problem(
                        Some(&ticket),
                        GroomRule::CommitNotOnMain,
                        format!(
                            "the `{}` verdict's `deciding_commit` {commit} is not an ancestor of the fetched default branch of {}",
                            verdict.verdict.as_str(),
                            if heads.is_empty() {
                                "any repository: the ticket names none".to_owned()
                            } else {
                                heads.join(" or ")
                            }
                        ),
                    );
                    continue;
                }
            }
            judged.push(Judged {
                verdict,
                ticket: selected,
                verified,
            });
        }
    }
    Ok(judged)
}

fn entry(batch: &Batch<'_>, judged: &Judged<'_>, left_for_person: Option<String>) -> PlanEntry {
    let (repository, commit) = judged.verified.clone().map_or_else(
        || batch.default_branch_of(judged.ticket),
        |(repository, commit)| (Some(repository), Some(commit)),
    );
    PlanEntry {
        ticket: judged.verdict.ticket.clone(),
        status: judged.ticket.status.category.clone(),
        verdict: judged.verdict.verdict,
        confidence: judged.verdict.confidence,
        evidence: judged.verdict.evidence.clone(),
        deciding_commit: judged.verdict.deciding_commit.clone(),
        evidence_paths: judged.verdict.evidence_paths.clone(),
        repository,
        commit,
        duplicate_of: None,
        root_cause: judged.verdict.root_cause.clone(),
        left_for_person,
        fix_check: false,
        candidate: judged.ticket.reopen.is_some(),
        new_evidence: judged.verdict.new_evidence.clone().filter(|text| {
            !judged
                .ticket
                .evidence_posted
                .contains(&evidence_digest(text))
        }),
    }
}

/// The plan entry of `ticket`, whose fix check decided it as `answer` says: a close as `fixed`,
/// or a reopen as `regressed`, at the default-branch commit the check ran at.
fn decided_entry(
    ticket: &SelectedTicket,
    answer: &FixCheckRecord,
    verdict: GroomVerdict,
) -> PlanEntry {
    PlanEntry {
        ticket: ticket.ticket.clone(),
        status: ticket.status.category.clone(),
        verdict,
        confidence: Confidence::High,
        evidence: answer.evidence.clone(),
        deciding_commit: Some(answer.commit.clone()).filter(|commit| is_commit(commit)),
        evidence_paths: Vec::new(),
        repository: Some(answer.repository.clone()).filter(|one| !one.is_empty()),
        commit: Some(answer.commit.clone()).filter(|commit| is_commit(commit)),
        duplicate_of: None,
        root_cause: None,
        left_for_person: None,
        fix_check: true,
        candidate: ticket.reopen.is_some(),
        new_evidence: None,
    }
}

/// Plan every ticket a fix check decides, asked of no agent: an open ticket answered `fixed`
/// closes unless its protection leaves it for a person; a reopen candidate answered `not_fixed`
/// reopens when grooming closed it and no person acted since, or, under
/// `groom.reopen_ungroomed`, when grooming did not close it; any other stays as it is.
fn decided(batch: &mut Batch<'_>, plan: &mut GroomPlan) {
    let sharded: BTreeSet<&str> = batch
        .record
        .shards
        .iter()
        .flat_map(|shard| shard.tickets.iter().map(String::as_str))
        .collect();
    let tickets: Vec<SelectedTicket> = batch
        .record
        .selected
        .iter()
        .filter(|one| one.fix_check && !sharded.contains(one.ticket.as_str()))
        .cloned()
        .collect();
    for ticket in &tickets {
        let Some(answer) = batch.answers.get(&ticket.ticket).cloned() else {
            batch.problem(
                Some(&ticket.ticket),
                GroomRule::PlanRecord,
                format!(
                    "`{}`'s kind has a fix check, and `{}` records no answer for it; next: prepare the batch again",
                    ticket.ticket,
                    fix_check::FIX_CHECKS
                ),
            );
            continue;
        };
        if let Some(candidate) = &ticket.reopen {
            let mut entry = decided_entry(ticket, &answer, GroomVerdict::Regressed);
            match (
                answer.outcome,
                reopen::may_reopen(batch.config, candidate),
                &candidate.person_acted,
            ) {
                (FixOutcome::NotFixed, true, None) => plan.reopened.push(entry),
                (FixOutcome::NotFixed, true, Some(acted)) => {
                    entry.left_for_person = Some(acted.clone());
                    plan.kept.push(entry);
                }
                (FixOutcome::NotFixed, false, _) => {
                    entry.left_for_person = Some(
                        "reopen-not-groomed: its fix check answered `not_fixed`, and its groom record does not show grooming closed it, so grooming does not reopen it unless `groom.reopen_ungroomed` is set".to_owned(),
                    );
                    plan.kept.push(entry);
                }
                _ => {
                    entry.verdict = GroomVerdict::Keep;
                    plan.kept.push(entry);
                }
            }
            continue;
        }
        let mut entry = decided_entry(ticket, &answer, GroomVerdict::Fixed);
        match batch.protection(&ticket.ticket) {
            Some(Protection::Claimed) => {
                entry.left_for_person = Some(
                    "it is claimed (Queued, In Progress or In Review, or a status no role maps on a shared board), which grooming never closes, whatever its fix check answered".to_owned(),
                );
                plan.kept.push(entry);
            }
            Some(Protection::Todo) => {
                entry.left_for_person = Some(
                    "it is Todo, which grooming never closes on its fix check's answer alone: a person decides it".to_owned(),
                );
                plan.kept.push(entry);
            }
            _ => plan.fixed.push(entry),
        }
    }
}

/// Union-find's root of `id`.
fn root(parents: &mut BTreeMap<String, String>, id: &str) -> String {
    let mut at = id.to_owned();
    while let Some(parent) = parents.get(&at).filter(|parent| **parent != at) {
        at = parent.clone();
    }
    parents.insert(id.to_owned(), at.clone());
    at
}

/// The survivor of `members` by the fixed order, and the rule that decided it.
fn survivor(
    batch: &Batch<'_>,
    members: &[String],
    judged: &BTreeMap<&str, &Judged<'_>>,
) -> (String, SurvivorRule) {
    let mut seams: BTreeMap<&str, usize> = BTreeMap::new();
    for member in members {
        if let Some(seam) = judged
            .get(member.as_str())
            .and_then(|one| one.verdict.seam_repository.as_deref())
        {
            *seams.entry(seam).or_default() += 1;
        }
    }
    let seam = seams
        .iter()
        .max_by(|one, other| one.1.cmp(other.1).then(other.0.cmp(one.0)))
        .map(|(seam, _)| *seam);
    // A member prepare left unselected is ranked as fully as a selected one: its
    // repositories and creation time come from the snapshot of every open ticket.
    let listed = |member: &str| batch.open.get(member).copied();
    let created = |member: &str| listed(member).and_then(|one| one.created_at.clone());
    // Each member's rank: smaller wins, rule by rule.
    let rank = |member: &String| {
        let protection = batch.protection(member);
        let verdict = judged.get(member.as_str()).map(|one| &one.verdict);
        let in_seam = seam.is_some_and(|seam| {
            listed(member).is_some_and(|one| one.repositories.iter().any(|named| named == seam))
        });
        (
            protection != Some(Protection::Claimed),
            protection != Some(Protection::Todo),
            !in_seam,
            std::cmp::Reverse(verdict.map_or(0, |one| one.evidence_paths.len())),
            std::cmp::Reverse(verdict.map_or(0, |one| one.evidence.trim().len())),
            created(member).is_none(),
            created(member),
            member.clone(),
        )
    };
    let mut ranked: Vec<&String> = members.iter().collect();
    ranked.sort_by_key(|member| rank(member));
    let first = ranked[0];
    // A cluster has at least two members, so there is always a runner-up.
    let second = rank(ranked[1]);
    let one = rank(first);
    let chosen_by = if one.0 != second.0 {
        SurvivorRule::Claimed
    } else if one.1 != second.1 {
        SurvivorRule::Todo
    } else if one.2 != second.2 {
        SurvivorRule::SeamRepository
    } else if one.3 != second.3 || one.4 != second.4 {
        SurvivorRule::MostEvidence
    } else {
        SurvivorRule::Oldest
    };
    (first.clone(), chosen_by)
}

/// Plan the judged verdicts.
fn plan(batch: &Batch<'_>, judged: &[Judged<'_>]) -> GroomPlan {
    let mut plan = GroomPlan::default();
    let by_ticket: BTreeMap<&str, &Judged<'_>> = judged
        .iter()
        .map(|one| (one.verdict.ticket.as_str(), one))
        .collect();
    let mut closed: BTreeSet<&str> = BTreeSet::new();
    let mut left: BTreeMap<&str, String> = BTreeMap::new();
    for one in judged {
        let ticket = one.verdict.ticket.as_str();
        if !one.verdict.verdict.closes() {
            continue;
        }
        match batch.protection(ticket) {
            Some(Protection::Claimed) => {
                left.insert(
                    ticket,
                    "it is claimed (Queued, In Progress or In Review), which grooming never closes"
                        .to_owned(),
                );
            }
            Some(Protection::Todo)
                if one.verdict.confidence != Confidence::High || one.verified.is_none() =>
            {
                left.insert(ticket, "it is Todo, which grooming closes only on a high-confidence verdict whose deciding commit is verified on the default branch".to_owned());
            }
            _ => {
                closed.insert(ticket);
                let entry = entry(batch, one, None);
                if one.verdict.verdict == GroomVerdict::Fixed {
                    plan.fixed.push(entry);
                } else {
                    plan.obsolete.push(entry);
                }
            }
        }
    }

    let mut parents: BTreeMap<String, String> = BTreeMap::new();
    for one in judged {
        if let Some(other) = &one.verdict.duplicate_of {
            let from = root(&mut parents, &one.verdict.ticket);
            let to = root(&mut parents, other);
            if from != to {
                let (low, high) = if from < to { (from, to) } else { (to, from) };
                parents.insert(high, low);
            }
        }
    }
    let ids: Vec<String> = parents.keys().cloned().collect();
    let mut clusters: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for id in ids {
        let at = root(&mut parents, &id);
        clusters.entry(at).or_default().push(id);
    }
    let mut folded: BTreeMap<&str, (String, Option<String>)> = BTreeMap::new();
    for members in clusters.values() {
        let members: Vec<String> = members
            .iter()
            .filter(|member| !closed.contains(member.as_str()))
            .cloned()
            .collect();
        if members.len() < 2 {
            continue;
        }
        let (survivor, chosen_by) = survivor(batch, &members, &by_ticket);
        let shared = members
            .iter()
            .find_map(|member| by_ticket.get(member.as_str())?.verdict.root_cause.clone());
        for member in &members {
            if *member == survivor || !by_ticket.contains_key(member.as_str()) {
                continue;
            }
            let ticket = by_ticket[member.as_str()].verdict.ticket.as_str();
            match batch.protection(member) {
                Some(Protection::Claimed) => {
                    left.entry(ticket).or_insert_with(|| format!("it is claimed (Queued, In Progress or In Review), which grooming never folds; its cluster's survivor is {survivor}"));
                }
                Some(Protection::Todo) => {
                    left.entry(ticket).or_insert_with(|| format!("it is Todo, which grooming never folds as a duplicate; its cluster's survivor is {survivor}"));
                }
                _ => {
                    let root_cause = by_ticket[member.as_str()]
                        .verdict
                        .root_cause
                        .clone()
                        .or_else(|| shared.clone());
                    folded.insert(ticket, (survivor.clone(), root_cause));
                }
            }
        }
        plan.survivors.push(Survivor {
            ticket: survivor,
            members,
            chosen_by,
        });
    }

    for one in judged {
        if let Some(caused) = &one.verdict.caused_by {
            plan.edges.push(PlanEdge {
                ticket: one.verdict.ticket.clone(),
                cause: caused.ticket.clone(),
                relation: caused.relation.clone(),
                store: batch.edge_store(&caused.relation),
            });
        }
    }
    for one in judged {
        let ticket = one.verdict.ticket.as_str();
        if closed.contains(ticket) {
            continue;
        }
        if one.verdict.verdict == GroomVerdict::Regressed {
            let acted = one
                .ticket
                .reopen
                .as_ref()
                .and_then(|candidate| candidate.person_acted.clone());
            let entry = entry(batch, one, acted.clone());
            if acted.is_some() {
                plan.kept.push(entry);
            } else {
                plan.reopened.push(entry);
            }
            continue;
        }
        if let Some((survivor, root_cause)) = folded.get(ticket) {
            let mut entry = entry(batch, one, None);
            entry.duplicate_of = Some(survivor.clone());
            entry.root_cause.clone_from(root_cause);
            plan.duplicates.push(entry);
            continue;
        }
        let entry = entry(batch, one, left.get(ticket).cloned());
        if one.verdict.verdict == GroomVerdict::Unresolved {
            plan.unresolved.push(entry.clone());
        }
        plan.kept.push(entry);
    }
    plan
}

/// Plan every ticket prepare expired: closed as `expired`, unless its protection leaves it for a
/// person.
fn expiries(batch: &Batch<'_>, plan: &mut GroomPlan) {
    let days = batch
        .config
        .groom
        .expire_after_days
        .map_or_else(|| "the configured".to_owned(), |days| days.to_string());
    for one in &batch.record.expiring {
        let mut entry = PlanEntry {
            ticket: one.ticket.clone(),
            status: one.status.category.clone(),
            verdict: GroomVerdict::Expired,
            confidence: Confidence::High,
            evidence: format!(
                "its latest evidence, of {}, is older than {days} days (read from {})",
                one.latest_evidence_at, one.decided_from
            ),
            deciding_commit: None,
            evidence_paths: Vec::new(),
            repository: None,
            commit: None,
            duplicate_of: None,
            root_cause: None,
            left_for_person: None,
            fix_check: false,
            candidate: false,
            new_evidence: None,
        };
        match batch.protection(&one.ticket) {
            Some(Protection::Unprotected) => plan.expired.push(entry),
            Some(Protection::Todo) => {
                entry.left_for_person = Some(format!(
                    "expiry-left-for-person: it has had no evidence since {}, and it is at the accepted role's status ({}), which grooming never expires: a person decides it",
                    one.latest_evidence_at, one.status.name
                ));
                plan.kept.push(entry);
            }
            Some(Protection::Claimed) | None => {
                entry.left_for_person = Some(format!(
                    "expiry-left-for-person: it has had no evidence since {}, and it is claimed ({}), which grooming never expires: a person decides it",
                    one.latest_evidence_at, one.status.name
                ));
                plan.kept.push(entry);
            }
        }
    }
}

/// Hold `plan`, named `what`, to the protection rules.
fn protect(batch: &mut Batch<'_>, plan: &GroomPlan, what: &str) -> Result<(), Error> {
    for entry in &plan.expired {
        let ticket = entry.ticket.as_str();
        if !batch.record.expiring.iter().any(|one| one.ticket == ticket) {
            batch.problem(
                Some(ticket),
                GroomRule::PlanRecord,
                format!("{what} expires `{ticket}`, which the batch did not find expiring"),
            );
            continue;
        }
        match batch.protection(ticket) {
            Some(Protection::Unprotected) => {}
            Some(Protection::Todo) => batch.problem(
                Some(ticket),
                GroomRule::TodoCloseBelowBar,
                format!("{what} expires the Todo ticket `{ticket}`, which grooming never does"),
            ),
            Some(Protection::Claimed) => batch.problem(
                Some(ticket),
                GroomRule::ClaimedClosed,
                format!("{what} expires `{ticket}`, which is claimed: grooming never closes claimed work"),
            ),
            None => batch.problem(
                Some(ticket),
                GroomRule::PlanRecord,
                format!("{what} expires `{ticket}`, which the batch did not list as open"),
            ),
        }
    }
    for entry in plan.fixed.iter().chain(&plan.obsolete) {
        let ticket = entry.ticket.as_str();
        if entry.fix_check {
            let recorded = batch.answers.get(ticket).map(|answer| answer.outcome);
            if recorded != Some(FixOutcome::Fixed) || entry.verdict != GroomVerdict::Fixed {
                batch.problem(
                    Some(ticket),
                    GroomRule::FixCheckDecides,
                    format!(
                        "{what} closes `{ticket}` on its fix check, whose recorded answer is {}",
                        recorded.map_or("none", FixOutcome::as_str)
                    ),
                );
            } else if batch.protection(ticket) == Some(Protection::Todo) {
                batch.problem(
                    Some(ticket),
                    GroomRule::TodoCloseBelowBar,
                    format!("{what} closes the Todo ticket `{ticket}` on its fix check's answer alone, which grooming never does"),
                );
            }
        }
        match batch.protection(ticket) {
            None => batch.problem(
                Some(ticket),
                GroomRule::PlanRecord,
                format!("{what} closes `{ticket}`, which the batch did not list as open"),
            ),
            Some(Protection::Claimed) => batch.problem(
                Some(ticket),
                GroomRule::ClaimedClosed,
                format!("{what} closes `{ticket}`, which is Queued, In Progress or In Review: grooming never closes claimed work"),
            ),
            Some(protection) => {
                let verified = match (batch.selected(ticket), entry.deciding_commit.as_deref()) {
                    (Some(selected), Some(commit)) => {
                        let selected = selected.clone();
                        batch.verify(&selected, commit)?.is_some()
                    }
                    _ => false,
                };
                if entry.confidence == Confidence::Low {
                    batch.problem(
                        Some(ticket),
                        GroomRule::LowConfidenceClose,
                        format!("{what} closes `{ticket}` on a `low`-confidence verdict"),
                    );
                } else if protection == Protection::Todo
                    && (entry.confidence != Confidence::High || !verified)
                {
                    batch.problem(
                        Some(ticket),
                        GroomRule::TodoCloseBelowBar,
                        format!(
                            "{what} closes the Todo ticket `{ticket}` on a `{}`-confidence verdict whose deciding commit is {}: a Todo ticket closes only on a `high`-confidence verdict whose `deciding_commit` is verified on the fetched default branch",
                            match entry.confidence {
                                Confidence::High => "high",
                                Confidence::Medium => "medium",
                                Confidence::Low => "low",
                            },
                            if verified { "on the default branch" } else { "not verified on the default branch" }
                        ),
                    );
                } else if !verified {
                    batch.problem(
                        Some(ticket),
                        GroomRule::CommitNotOnMain,
                        format!("{what} closes `{ticket}` on a deciding commit not verified on the fetched default branch"),
                    );
                }
            }
        }
    }
    for entry in &plan.reopened {
        let ticket = entry.ticket.as_str();
        let Some(selected) = batch.selected(ticket).cloned() else {
            batch.problem(
                Some(ticket),
                GroomRule::PlanRecord,
                format!("{what} reopens `{ticket}`, which the batch did not select"),
            );
            continue;
        };
        let Some(candidate) = &selected.reopen else {
            batch.problem(
                Some(ticket),
                GroomRule::ReopenNotCandidate,
                format!("{what} reopens `{ticket}`, which is not a closed ticket the selection hook named"),
            );
            continue;
        };
        if !reopen::may_reopen(batch.config, candidate) {
            batch.problem(
                Some(ticket),
                GroomRule::ReopenNotGroomed,
                format!(
                    "{what} reopens `{ticket}`, whose groom record does not show grooming closed it"
                ),
            );
        } else if let Some(acted) = &candidate.person_acted {
            batch.problem(
                Some(ticket),
                GroomRule::ReopenNotCandidate,
                format!("{what} reopens `{ticket}`, which a person has acted on: {acted}"),
            );
        }
        if entry.fix_check {
            let recorded = batch.answers.get(ticket).map(|answer| answer.outcome);
            if recorded != Some(FixOutcome::NotFixed) {
                batch.problem(
                    Some(ticket),
                    GroomRule::FixCheckDecides,
                    format!(
                        "{what} reopens `{ticket}` on its fix check, whose recorded answer is {}",
                        recorded.map_or("none", FixOutcome::as_str)
                    ),
                );
            }
            continue;
        }
        if entry.confidence != Confidence::High {
            batch.problem(
                Some(ticket),
                GroomRule::ReopenBelowBar,
                format!("{what} reopens `{ticket}` short of `high` confidence"),
            );
        }
        let verified = match entry.deciding_commit.as_deref() {
            Some(commit) => batch.verify(&selected, commit)?.is_some(),
            None => false,
        };
        if !verified {
            batch.problem(
                Some(ticket),
                GroomRule::CommitNotOnMain,
                format!("{what} reopens `{ticket}` on a deciding commit not verified on the fetched default branch"),
            );
        }
    }
    for edge in &plan.edges {
        let caused = CausedBy {
            ticket: edge.cause.clone(),
            relation: edge.relation.clone(),
        };
        if let Some((rule, why)) = batch.cause_rule(&edge.ticket, &caused) {
            batch.problem(
                Some(&edge.ticket),
                rule,
                format!("{what} links `{}` to its cause: {why}", edge.ticket),
            );
        }
    }
    for entry in &plan.duplicates {
        let ticket = entry.ticket.as_str();
        if let Some((rule, why)) = entry
            .duplicate_of
            .as_deref()
            .and_then(|other| batch.kind_rule(ticket, other))
        {
            batch.problem(
                Some(ticket),
                rule,
                format!("{what} folds `{ticket}`: {why}"),
            );
        }
        if let Some(why) = entry
            .duplicate_of
            .as_deref()
            .and_then(|other| batch.across_boards(ticket, other))
        {
            batch.problem(
                Some(ticket),
                GroomRule::DuplicateAcrossBoards,
                format!("{what} folds `{ticket}` across boards: {why}"),
            );
        }
        match batch.protection(ticket) {
            None => batch.problem(
                Some(ticket),
                GroomRule::PlanRecord,
                format!("{what} folds `{ticket}`, which the batch did not list as open"),
            ),
            Some(Protection::Claimed) => batch.problem(
                Some(ticket),
                GroomRule::ClaimedFolded,
                format!("{what} folds `{ticket}` as a duplicate, and it is Queued, In Progress or In Review: grooming never folds claimed work"),
            ),
            Some(Protection::Todo) => batch.problem(
                Some(ticket),
                GroomRule::TodoFolded,
                format!("{what} folds the Todo ticket `{ticket}` as a duplicate, which grooming never does"),
            ),
            Some(Protection::Unprotected) => {}
        }
    }
    Ok(())
}

/// Run `groom check`.
///
/// # Errors
///
/// A batch id that is not one, a batch prepare did not write, a file that cannot be read or
/// written, or — at exit 2, printing the answer — any problem standing.
pub fn run(settings: &Settings, args: GroomCheckArgs) -> Result<GroomChecked, Error> {
    let groom = Groom::new(settings)?;
    let id = batch_id(&args.batch)?;
    let directory = groom.batch(id);
    let record_path = directory.join(BATCH_RECORD);
    let text = std::fs::read_to_string(&record_path).map_err(|_| {
        Error::Refused(format!(
            "{}: no grooming batch {id} was prepared; next: run `onefollowup groom prepare`",
            record_path.display()
        ))
    })?;
    let record: GroomBatch = parse_schema(&text, "grooming batch", BATCH_SCHEMA_VERSION)?;
    let snapshots = super::snapshots(&record)?;
    let answers = fix_check::recorded(&directory)?;
    let mut batch = Batch {
        git: groom.git(),
        record: &record,
        open: snapshots
            .iter()
            .flat_map(|snapshot| &snapshot.tickets)
            .map(|ticket| (ticket.ticket.as_str(), ticket))
            .collect(),
        groups: super::groups_of(&record),
        config: groom.config,
        answers: &answers,
        problems: Vec::new(),
    };
    let judged = verdicts(&mut batch)?;
    let mut planned = plan(&batch, &judged);
    decided(&mut batch, &mut planned);
    expiries(&batch, &mut planned);
    protect(&mut batch, &planned, "the computed plan")?;
    let plan_path = directory.join(PLAN_RECORD);
    match std::fs::read_to_string(&plan_path) {
        Ok(text) => {
            match parse_schema::<PlanRecord>(&text, "grooming plan", BATCH_SCHEMA_VERSION) {
                Ok(held) if held.batch == id => protect(&mut batch, &held.plan, "plan.json")?,
                Ok(held) => batch.problem(
                    None,
                    GroomRule::PlanRecord,
                    format!(
                        "{} is batch {}'s plan, not {id}'s",
                        plan_path.display(),
                        held.batch
                    ),
                ),
                Err(error) => batch.problem(
                    None,
                    GroomRule::PlanRecord,
                    format!(
                        "{}: {error}; next: remove it, and check writes the plan",
                        plan_path.display()
                    ),
                ),
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(Error::Failed(format!(
                "{}: could not be read: {error}",
                plan_path.display()
            )));
        }
    }
    let checked = GroomChecked {
        batch: id.to_owned(),
        problems: std::mem::take(&mut batch.problems),
        plan: planned,
    };
    let markdown_path = directory.join(PLAN_MARKDOWN);
    if !checked.problems.is_empty() {
        // A failing check leaves no `plan.md`: one a person reads describes a passing plan.
        work::remove(&markdown_path)?;
        return Err(Error::Unpassed {
            message: format!(
                "the grooming batch {id} breaks {} rule(s): {}; next: correct each verdict record named, then run `groom check --batch {id}` again",
                checked.problems.len(),
                checked
                    .problems
                    .iter()
                    .map(|problem| format!(
                        "{} ({})",
                        problem.rule.as_str(),
                        problem.ticket.as_deref().unwrap_or("the batch")
                    ))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            answer: Box::new(checked),
        });
    }
    let markdown = readable(&groom, &batch, &checked.plan).inspect_err(|_| {
        // Best effort: the render's own refusal is what the caller reads.
        let _ignored = work::remove(&markdown_path);
    })?;
    work::write_text(
        &plan_path,
        &render(&PlanRecord {
            schema_version: BATCH_SCHEMA_VERSION,
            batch: id.to_owned(),
            plan: checked.plan.clone(),
        }),
    )?;
    work::write_text(&markdown_path, &markdown)?;
    Ok(checked)
}

/// One ticket as `plan.md` names it: by title and link, with its board.
fn named(batch: &Batch<'_>, ticket: &str) -> Value {
    let listed = batch.open.get(ticket);
    let selected = batch.selected(ticket);
    let expiring = batch
        .record
        .expiring
        .iter()
        .find(|one| one.ticket == ticket);
    json!({
        "ticket": ticket,
        "title": listed
            .map(|one| one.title.as_str())
            .or_else(|| selected.map(|one| one.title.as_str()))
            .or_else(|| expiring.map(|one| one.title.as_str()))
            .unwrap_or(ticket),
        "url": listed
            .and_then(|one| one.url.clone())
            .or_else(|| selected.and_then(|one| one.url.clone()))
            .or_else(|| expiring.and_then(|one| one.url.clone())),
        "board": source_of(ticket),
    })
}

/// A plan entry as `plan.md` lists it: its ticket named, its verdict and why it was selected.
fn described(batch: &Batch<'_>, entry: &PlanEntry) -> Value {
    let mut value = named(batch, &entry.ticket);
    let reasons = batch
        .selected(&entry.ticket)
        .map(|one| one.reasons.clone())
        .unwrap_or_default();
    if let Value::Object(map) = &mut value {
        for (key, member) in [
            ("verdict", json!(entry.verdict.as_str())),
            ("confidence", json!(entry.confidence.as_str())),
            ("evidence", json!(entry.evidence)),
            ("evidence_paths", json!(entry.evidence_paths)),
            ("deciding_commit", json!(entry.deciding_commit)),
            ("repository", json!(entry.repository)),
            ("commit", json!(entry.commit)),
            ("root_cause", json!(entry.root_cause)),
            ("reason", json!(entry.left_for_person)),
            (
                "survivor",
                entry
                    .duplicate_of
                    .as_deref()
                    .map_or(Value::Null, |survivor| named(batch, survivor)),
            ),
            ("reasons", json!(reasons)),
            ("kind", json!(batch.kind(&entry.ticket))),
            ("new_evidence", json!(entry.new_evidence)),
            ("decided_by_fix_check", json!(entry.fix_check)),
            // A fix check's answer reaches only its own ticket's entry.
            (
                "fix_check",
                batch
                    .answers
                    .get(&entry.ticket)
                    .map_or(Value::Null, |answer| {
                        json!({
                            "outcome": answer.outcome.as_str(),
                            "evidence": answer.evidence,
                            "repository": answer.repository,
                            "commit": answer.commit,
                        })
                    }),
            ),
        ] {
            map.insert(key.to_owned(), member);
        }
    }
    value
}

/// `plan.md`: `groom.plan_template` rendered with the plan check computed, for a person.
fn readable(groom: &Groom<'_>, batch: &Batch<'_>, plan: &GroomPlan) -> Result<String, Error> {
    let list = |entries: &mut dyn Iterator<Item = &PlanEntry>| -> Vec<Value> {
        entries.map(|entry| described(batch, entry)).collect()
    };
    let closes = list(&mut plan.fixed.iter().chain(&plan.obsolete));
    let folds = list(&mut plan.duplicates.iter());
    let left: Vec<Value> = plan
        .kept
        .iter()
        .filter(|entry| entry.left_for_person.is_some())
        .map(|entry| {
            let mut value = described(batch, entry);
            // A duplicate left for a person names the survivor check chose for its cluster.
            if let Some(survivor) = plan
                .survivors
                .iter()
                .find(|one| one.members.contains(&entry.ticket) && one.ticket != entry.ticket)
                && let Value::Object(map) = &mut value
            {
                map.insert("survivor".to_owned(), named(batch, &survivor.ticket));
            }
            value
        })
        .collect();
    let unresolved = list(&mut plan.unresolved.iter());
    let reopens = list(&mut plan.reopened.iter());
    let expires = list(&mut plan.expired.iter());
    let new_evidence = list(
        &mut plan
            .kept
            .iter()
            .filter(|entry| entry.new_evidence.is_some()),
    );
    let links: Vec<Value> = plan
        .edges
        .iter()
        .map(|edge| {
            json!({
                "ticket": named(batch, &edge.ticket),
                "cause": named(batch, &edge.cause),
                "relation": edge.relation,
                "store": edge.store,
            })
        })
        .collect();
    let kept = plan
        .kept
        .iter()
        .filter(|entry| entry.left_for_person.is_none())
        .count();
    let selected: Vec<Value> = batch
        .record
        .selected
        .iter()
        .map(|one| {
            let mut value = named(batch, &one.ticket);
            if let Value::Object(map) = &mut value {
                map.insert("reasons".to_owned(), json!(one.reasons));
            }
            value
        })
        .collect();
    let located = Located::of(&groom.config.groom.plan_template, |path| {
        groom.settings.path("groom", path)
    });
    Ok(template::render(
        &located,
        &json!({
            "plan": {
                "batch": batch.record.batch,
                "destination": batch.record.destination,
                "counts": {
                    "close": closes.len(),
                    "fold": folds.len(),
                    "left_for_person": left.len(),
                    "unresolved": unresolved.len(),
                    "kept": kept,
                    "selected": selected.len(),
                    "reopen": reopens.len(),
                    "link": links.len(),
                    "new_evidence": new_evidence.len(),
                    "expire": expires.len(),
                },
                "expires": expires,
                "closes": closes,
                "folds": folds,
                "left_for_person": left,
                "unresolved": unresolved,
                "selected": selected,
                "reopens": reopens,
                "links": links,
                "new_evidence": new_evidence,
            },
        }),
    )?)
}

#[cfg(test)]
mod tests {
    //! The age rule of the survivor order, which no journey can reach: local-md, the one
    //! source the journeys run on, reports no creation time for a task, so this is the cheapest
    //! honest proof that an unselected member's age, read from the snapshot, decides.

    use std::collections::BTreeMap;
    use std::path::Path;

    use super::{Batch, Judged, survivor};
    use crate::formats::groom::{
        Confidence, GroomBatch, GroomVerdict, HeldStatus, Protection, SelectedTicket,
        SnapshotTicket, SurvivorRule, VerdictRecord,
    };
    use crate::groom::git::Git;

    fn listed(ticket: &str, created_at: &str) -> SnapshotTicket {
        SnapshotTicket {
            ticket: ticket.to_owned(),
            title: format!("widgets: {ticket}"),
            status: HeldStatus {
                category: "backlog".to_owned(),
                name: "Backlog".to_owned(),
            },
            url: None,
            repositories: vec!["github.com/example/widgets".to_owned()],
            created_at: Some(created_at.to_owned()),
            content: String::new(),
            kind: String::new(),
            fields: BTreeMap::new(),
        }
    }

    #[test]
    fn an_unselected_member_older_than_the_selected_one_survives_by_age() {
        let fresh = SelectedTicket {
            ticket: "followups:fresh".to_owned(),
            title: "widgets: fresh".to_owned(),
            status: HeldStatus {
                category: "backlog".to_owned(),
                name: "Backlog".to_owned(),
            },
            protection: Protection::Unprotected,
            repositories: vec!["github.com/example/widgets".to_owned()],
            created_at: Some("2026-11-20T00:00:00Z".to_owned()),
            content_digest: "sha256:0".to_owned(),
            overlap_comments: Vec::new(),
            reasons: vec!["it holds no groom record".to_owned()],
            kind: String::new(),
            url: None,
            fix_check: false,
            reopen: None,
            edges: Vec::new(),
            evidence_posted: Vec::new(),
            evidence_at: None,
        };
        let config = crate::config::defaults("a-host");
        // `settled` sorts after `fresh` by id, so only its age can make it the survivor.
        let snapshot = [
            listed("followups:fresh", "2026-11-20T00:00:00Z"),
            listed("followups:settled", "2026-01-01T00:00:00Z"),
        ];
        let record = GroomBatch {
            schema_version: crate::formats::groom::BATCH_SCHEMA_VERSION,
            batch: "groom-20261121T000000000Z".to_owned(),
            destination: "followups".to_owned(),
            boards: Vec::new(),
            namespace: "orchestrator".to_owned(),
            verified_at: "2026-11-21T00:00:00Z".to_owned(),
            repositories: Vec::new(),
            open: BTreeMap::from([
                ("followups:fresh".to_owned(), Protection::Unprotected),
                ("followups:settled".to_owned(), Protection::Unprotected),
            ]),
            selected: vec![fresh.clone()],
            shards: Vec::new(),
            expiring: Vec::new(),
            open_expired: Vec::new(),
        };
        let batch = Batch {
            git: Git {
                working_directory: Path::new("."),
                environment: &[],
            },
            record: &record,
            open: snapshot
                .iter()
                .map(|one| (one.ticket.as_str(), one))
                .collect(),
            groups: BTreeMap::new(),
            config: &config,
            answers: &BTreeMap::new(),
            problems: Vec::new(),
        };
        let judged = Judged {
            verdict: VerdictRecord {
                schema_version: 1,
                ticket: "followups:fresh".to_owned(),
                verdict: GroomVerdict::Keep,
                confidence: Confidence::High,
                // No evidence to outrank the unselected member, which has no verdict here.
                evidence: String::new(),
                deciding_commit: None,
                evidence_paths: Vec::new(),
                duplicate_of: Some("followups:settled".to_owned()),
                root_cause: Some("the save reads the size twice".to_owned()),
                seam_repository: None,
                caused_by: None,
                new_evidence: None,
            },
            ticket: &fresh,
            verified: None,
        };
        let by_ticket = BTreeMap::from([("followups:fresh", &judged)]);
        let members = ["followups:fresh".to_owned(), "followups:settled".to_owned()];
        assert_eq!(
            survivor(&batch, &members, &by_ticket),
            ("followups:settled".to_owned(), SurvivorRule::Oldest)
        );
    }
}
