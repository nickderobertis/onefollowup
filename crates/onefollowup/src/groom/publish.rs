//! `groom publish`: send what the batch's passing check planned, receipt every outcome, read
//! back every ticket it changed, and report.
//!
//! **A status read, the writes per board, then one read-back.** One batched status read across
//! boards of the tickets to close or fold, made once [`Store::admit_batch`] admitted the batch,
//! so no governor wait falls between that read and the closes; one `update-many` per board
//! written — the store takes one source per batch write — carrying every close the read still
//! admits, every duplicate close and every verified ticket's `groom` record, every board's before
//! any comment, a board whose writes are refused stopping no other's; one `comment add-many` per
//! board written built from those writes' receipts — each closed ticket's evidence comment, then
//! each survivor's consolidation comment naming only the duplicates shown closed. Then one
//! batched read across boards of every ticket changed.
//!
//! **Protection is decided by the status read**, by onefollowup's status roles: a ticket still
//! at a non-claimable open status (the proposal or deferred role's, or one no role maps) is
//! closed or folded; one still Todo is closed only on a definitely-outdated verdict and never
//! folded; any other — Todo short of that, Queued, In Progress, In Review or no longer open — is
//! left for a person, written nothing, so its older record selects it again next pass. Each
//! close is held to the version that read found, so on a source that holds a write to its
//! version a change made after the read leaves the ticket for a person too.
//!
//! **A re-run reads only `plan.json` and `receipts.json`**, which hold every record and comment
//! it writes from: it sends only what no receipt confirms, re-reading the status of every close
//! no receipt confirms (in the same order) and the comments of every ticket owed one — a
//! survivor whose duplicates' closes that read may yet confirm included — so a comment that
//! landed with its answer lost is not posted twice. A close whose answer was lost is
//! confirmed by that read finding the ticket at its planned close holding this batch's record.
//! Every close is sent before any comment about it, so no ticket is ever open with a comment
//! saying it was closed.
//!
//! **Expiry** rides the same calls. Each ticket the plan expires is in the status read, which
//! decides its protection as a close's, and is closed at the `cancelled` role's status in its
//! board's `update-many` with a fresh expiry record (`by` the batch, `reopened_at` null) and no
//! comment, held to the version prepare listed: a change since — a comment among them — leaves
//! it open, receipted. Every `groom` record write carries the evidence record prepare computed
//! for its ticket, and each listed open ticket whose expiry record names no reopen is marked
//! reopened, held to its listed version, in a board's `update-many` sent anyway, never alone.
//!
//! **The read-back** confirms each closed ticket's status category, duplicate link, comment and
//! record, each recorded ticket's record, and each survivor's comment. A ticket's issue closing,
//! beyond its card, rests on the store: onetaskgraph's terminal status write closes the issue
//! and its duplicate close reads `cancelled`. A read reports one status per ticket, so the
//! read-back cannot see an issue left open under a terminal card.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{
    BATCH_RECORD, Groom, OPEN_CATEGORIES, PLAN_MARKDOWN, PLAN_RECORD, batch_id, fix_check, git,
    reopen,
};
use crate::api::{GroomPublishArgs, GroomPublished};
use crate::boards::source_of;
use crate::config::{Settings, StatusRole};
use crate::error::Error;
use crate::formats::expiry::{EvidenceRecord, ExpiryRecord, evidence_key, expiry_key};
use crate::formats::groom::{
    BATCH_SCHEMA_VERSION, Confidence, EdgeReceipt, GroomBatch, GroomReceipts, GroomRecord,
    GroomReport, GroomVerdict, HeldStatus, LeftForPerson, Mismatch, PlanEntry, PlanRecord,
    PostedComment, Protection, PublishAction, PublishOutcome, ReopenedReceipt, ReportedTicket,
    SCHEMA_VERSION, SnapshotTicket, SurvivorReceipt, TicketReceipt, evidence_digest, is_commit,
    parse, parse_schema, record_key, render,
};
use crate::formats::markers::{CommentMarker, GroomMark};
use crate::formats::receipts::{EdgeAction, EdgeStore, RelateOutcome};
use crate::store::{CommentPost, EdgeWrite, HeldUpdate, ReadItem, Store, StoreComment, StoreItem};
use crate::verify::publish::edge_receipt;
use crate::verify::template::{self, Located};
use crate::work;

/// A batch's receipts.
pub const RECEIPTS_RECORD: &str = "receipts.json";
/// A batch's report, for a person.
pub const REPORT: &str = "report.md";
/// A batch's report, as a record.
pub const REPORT_RECORD: &str = "report.json";

/// The files a published batch keeps: what a re-run reads, its reports, and the fix checks'
/// answers its plan rests on.
const KEPT: [&str; 6] = [
    PLAN_RECORD,
    PLAN_MARKDOWN,
    RECEIPTS_RECORD,
    REPORT,
    REPORT_RECORD,
    fix_check::FIX_CHECKS,
];

fn held(item: &StoreItem) -> HeldStatus {
    HeldStatus {
        category: item.status.category.clone(),
        name: item.status.name.clone(),
    }
}

/// The receipts a first publish starts from: every ticket of the plan, with the record its
/// write carries and whether its verdict is definitely outdated, read from the batch prepare
/// wrote while it is still there.
fn first_receipts(
    groom: &Groom<'_>,
    directory: &Path,
    plan: &PlanRecord,
) -> Result<GroomReceipts, Error> {
    let read = |name: &str| {
        let path = directory.join(name);
        std::fs::read_to_string(&path).map_err(|error| {
            Error::Failed(format!(
                "{}: could not be read: {error}; next: prepare and check the batch again",
                path.display()
            ))
        })
    };
    let batch: GroomBatch =
        parse_schema(&read(BATCH_RECORD)?, "grooming batch", BATCH_SCHEMA_VERSION)?;
    let snapshots = super::snapshots(&batch)?;
    let listed: BTreeMap<&str, &SnapshotTicket> = snapshots
        .iter()
        .flat_map(|snapshot| &snapshot.tickets)
        .map(|ticket| (ticket.ticket.as_str(), ticket))
        .collect();
    // Check plans only tickets of the snapshot, or tickets it selected that no agent was asked
    // about; one it holds neither way is refused here.
    let describe = |ticket: &str| -> Result<(String, Option<String>, HeldStatus), Error> {
        if let Some(one) = listed.get(ticket) {
            return Ok((one.title.clone(), one.url.clone(), one.status.clone()));
        }
        if let Some(one) = batch.expiring.iter().find(|one| one.ticket == ticket) {
            return Ok((one.title.clone(), one.url.clone(), one.status.clone()));
        }
        let one = batch
            .selected
            .iter()
            .find(|one| one.ticket == ticket)
            .ok_or_else(|| {
                Error::Failed(format!(
                    "{ticket} is planned and in none of the batch's snapshots; next: prepare and check the batch again"
                ))
            })?;
        Ok((one.title.clone(), one.url.clone(), one.status.clone()))
    };
    let answers = fix_check::recorded(directory)?;
    let git = groom.git();
    let outdated = |entry: &PlanEntry| -> Result<bool, Error> {
        let fetched = batch.repositories.iter().find(|one| {
            Some(&one.repository) == entry.repository.as_ref()
                && Some(&one.commit) == entry.commit.as_ref()
        });
        match (fetched, &entry.deciding_commit) {
            // Only a full commit id reaches git, so a plan's value is never read as an option. A
            // fix check's close is never definitely outdated: it closes no Todo ticket.
            (Some(fetched), Some(commit))
                if entry.verdict.closes()
                    && !entry.fix_check
                    && entry.confidence == Confidence::High
                    && is_commit(commit) =>
            {
                git::is_ancestor(git, Path::new(&fetched.clone), commit, &fetched.commit)
            }
            _ => Ok(false),
        }
    };
    let record = |entry: &PlanEntry| -> Option<GroomRecord> {
        let selected = batch
            .selected
            .iter()
            .find(|one| one.ticket == entry.ticket)?;
        Some(GroomRecord {
            schema_version: SCHEMA_VERSION,
            batch: batch.batch.clone(),
            verified_at: batch.verified_at.clone(),
            verdict: entry.verdict,
            repository: entry.repository.clone()?,
            commit: entry.commit.clone()?,
            evidence_paths: entry.evidence_paths.clone(),
            content_digest: selected.content_digest.clone(),
            overlap_comments: selected.overlap_comments.clone(),
        })
    };
    let now = chrono::Utc::now();
    let mut tickets = Vec::new();
    let planned = plan
        .plan
        .fixed
        .iter()
        .chain(&plan.plan.obsolete)
        .map(|entry| (PublishAction::Close, entry))
        .chain(
            plan.plan
                .duplicates
                .iter()
                .map(|entry| (PublishAction::Fold, entry)),
        )
        .chain(
            plan.plan
                .reopened
                .iter()
                .map(|entry| (PublishAction::Reopen, entry)),
        )
        .chain(
            plan.plan
                .expired
                .iter()
                .map(|entry| (PublishAction::Expire, entry)),
        )
        .chain(plan.plan.kept.iter().map(|entry| {
            // A closed ticket grooming leaves closed is written nothing.
            let action = if entry.left_for_person.is_some() || entry.candidate {
                PublishAction::Keep
            } else {
                PublishAction::Record
            };
            (action, entry)
        }));
    for (action, entry) in planned {
        let (title, url, listed) = describe(&entry.ticket)?;
        let record = match action {
            PublishAction::Keep | PublishAction::Expire => None,
            _ => record(entry),
        };
        let expiring = batch
            .expiring
            .iter()
            .find(|one| one.ticket == entry.ticket)
            .filter(|_| action == PublishAction::Expire);
        let expiry = match expiring {
            Some(one) => Some(ExpiryRecord {
                schema_version: crate::formats::expiry::SCHEMA_VERSION,
                expired_at: crate::formats::expiry::stamp(&now),
                latest_evidence_at: one.latest_evidence_at.clone(),
                by: batch.batch.clone(),
                reopened_at: None,
            }),
            None if action == PublishAction::Expire => {
                return Err(Error::Failed(format!(
                    "{} is planned expired, and the batch lists no expiry of it; next: prepare and check the batch again",
                    entry.ticket
                )));
            }
            None => None,
        };
        // The evidence record rides each write of a `groom` record.
        let evidence = record
            .as_ref()
            .and_then(|_| {
                batch
                    .selected
                    .iter()
                    .find(|one| one.ticket == entry.ticket)?
                    .evidence_at
                    .clone()
            })
            .map(|latest_evidence_at| EvidenceRecord {
                schema_version: crate::formats::expiry::SCHEMA_VERSION,
                latest_evidence_at,
            });
        // A kept ticket whose record names no repository has nothing to write.
        let action = if action == PublishAction::Record && record.is_none() {
            PublishAction::Keep
        } else {
            action
        };
        let (outcome, reason) = match (action, &entry.left_for_person) {
            (PublishAction::Keep, Some(why)) => (PublishOutcome::LeftForPerson, Some(why.clone())),
            (PublishAction::Keep, None) if entry.candidate => (
                PublishOutcome::Kept,
                Some(
                    "it is a closed ticket the selection hook named, which grooming leaves closed"
                        .to_owned(),
                ),
            ),
            (PublishAction::Keep, None) => (
                PublishOutcome::Kept,
                Some("its plan entry names no repository and commit to record".to_owned()),
            ),
            _ => (PublishOutcome::Pending, None),
        };
        let fix_check = if entry.fix_check && action != PublishAction::Keep {
            Some(answers.get(&entry.ticket).cloned().ok_or_else(|| {
                Error::Failed(format!(
                    "{} is planned on its fix check, and {} records no answer for it; next: prepare and check the batch again",
                    entry.ticket,
                    fix_check::FIX_CHECKS
                ))
            })?)
        } else {
            None
        };
        let closed = batch
            .selected
            .iter()
            .find(|one| one.ticket == entry.ticket)
            .and_then(|one| one.reopen.as_ref())
            .and_then(|candidate| candidate.record.clone())
            .filter(|_| action == PublishAction::Reopen);
        tickets.push(TicketReceipt {
            ticket: entry.ticket.clone(),
            title,
            url,
            listed,
            action,
            definitely_outdated: outdated(entry)?,
            entry: entry.clone(),
            record,
            outcome,
            found: None,
            reason,
            comment: None,
            fix_check,
            closed,
            kind: batch
                .selected
                .iter()
                .find(|one| one.ticket == entry.ticket)
                .map(|one| one.kind.clone())
                .unwrap_or_default(),
            expiry,
            listed_version: expiring.and_then(|one| one.version.clone()),
            evidence,
        });
    }
    let survivors = plan
        .plan
        .survivors
        .iter()
        .map(|survivor| {
            let (title, url, listed) = describe(&survivor.ticket)?;
            Ok(SurvivorReceipt {
                ticket: survivor.ticket.clone(),
                title,
                url,
                listed,
                members: survivor.members.clone(),
                chosen_by: survivor.chosen_by,
                named: Vec::new(),
                comment: None,
            })
        })
        .collect::<Result<_, Error>>()?;
    Ok(GroomReceipts {
        schema_version: SCHEMA_VERSION,
        batch: plan.batch.clone(),
        destination: batch.destination,
        namespace: batch.namespace,
        tickets,
        survivors,
        edges: plan
            .plan
            .edges
            .iter()
            .map(|edge| EdgeReceipt {
                edge: edge.clone(),
                outcome: None,
            })
            .collect(),
        reopened: batch
            .open_expired
            .iter()
            .map(|open| ReopenedReceipt {
                open: open.clone(),
                outcome: PublishOutcome::Pending,
            })
            .collect(),
    })
}

/// What one publish run works from.
struct Publishing<'a> {
    groom: &'a Groom<'a>,
    store: &'a Store,
    receipts: GroomReceipts,
    path: PathBuf,
}

/// The boards of `items`, in the order each is first named, each with the positions of its
/// items: a batch write takes one board.
fn by_board<'a>(items: impl Iterator<Item = &'a str>) -> Vec<(String, Vec<usize>)> {
    let mut boards: Vec<(String, Vec<usize>)> = Vec::new();
    for (at, item) in items.enumerate() {
        let board = source_of(item);
        match boards.iter_mut().find(|(one, _)| one == board) {
            Some((_, positions)) => positions.push(at),
            None => boards.push((board.to_owned(), vec![at])),
        }
    }
    boards
}

/// Whether `ticket` is a close, fold, reopen or expiry no receipt confirms.
fn unconfirmed(ticket: &TicketReceipt) -> bool {
    matches!(
        ticket.action,
        PublishAction::Close | PublishAction::Fold | PublishAction::Reopen | PublishAction::Expire
    ) && matches!(
        ticket.outcome,
        PublishOutcome::Pending | PublishOutcome::Failed
    )
}

/// Whether `ticket` is owed its comment: its evidence once closed, its reopen comment once
/// reopened, or its new evidence once recorded. An expiry is owed none.
fn owed_evidence(ticket: &TicketReceipt) -> bool {
    ticket.comment.is_none()
        && ticket.action != PublishAction::Expire
        && match ticket.outcome {
            PublishOutcome::Closed | PublishOutcome::Reopened => true,
            PublishOutcome::Recorded => ticket.entry.new_evidence.is_some(),
            _ => false,
        }
}

/// Whether `edge` is owed its write: never answered, or refused.
fn owed_edge(edge: &EdgeReceipt) -> bool {
    edge.outcome
        .as_ref()
        .is_none_or(|outcome| outcome.action == EdgeAction::Failed)
}

/// The grooming mark and batch of `body`'s marker line, when it is a grooming comment's.
fn grooming_mark(body: &str, namespace: &str) -> Option<(String, GroomMark)> {
    let last = body
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let marker = CommentMarker::parse(last, namespace).ok()?;
    Some((marker.batch, marker.groom?))
}

impl Publishing<'_> {
    fn save(&self) -> Result<(), Error> {
        work::write_text(&self.path, &render(&self.receipts))?;
        Ok(())
    }

    /// The category a ticket's close writes: the `done` role's for `fixed`, the `cancelled`
    /// role's for `obsolete`, and `cancelled` for a duplicate, the one a duplicate close takes.
    fn target(&self, ticket: &TicketReceipt) -> String {
        let statuses = &self.groom.config.statuses;
        match (ticket.action, ticket.entry.verdict) {
            (PublishAction::Fold, _) => "cancelled".to_owned(),
            (PublishAction::Reopen, _) => statuses.proposal.category.clone(),
            (PublishAction::Expire, _) => statuses.cancelled.category.clone(),
            (_, GroomVerdict::Fixed) => statuses.done.category.clone(),
            _ => statuses.cancelled.category.clone(),
        }
    }

    /// Whether the status read `found`, with its `comments`, still admits `ticket`'s reopen:
    /// it stands where grooming closed it, holding the record grooming closed it with, and no
    /// person acted on it since; why not when it does not.
    fn admits_reopen(&self, ticket: &TicketReceipt, read: &ReadItem) -> Result<(), String> {
        let Some(found) = read.item.as_ref() else {
            return Err("publish's status read found no such ticket".to_owned());
        };
        let key = record_key(&self.receipts.namespace);
        let held = found.metadata.get(&key);
        if ticket
            .record
            .as_ref()
            .is_some_and(|record| held == Some(&record.to_value()))
            && found.status.category == self.target(ticket)
        {
            return Ok(());
        }
        let Some(closed) = ticket
            .closed
            .as_ref()
            .filter(|record| reopen::groomed(Some(record)))
        else {
            return self.admits_ungroomed(ticket, found, read.comments.as_deref());
        };
        if held != Some(&closed.to_value()) {
            return Err(format!(
                "{}: its groom record changed since grooming closed it in {}",
                reopen::PERSON_ACTED,
                closed.batch
            ));
        }
        if found.status.category != ticket.listed.category
            || found.status.name != ticket.listed.name
        {
            return Err(format!(
                "{}: publish's status read found it `{}` ({}), not the `{}` grooming closed it to",
                reopen::PERSON_ACTED,
                found.status.name,
                found.status.category,
                ticket.listed.name
            ));
        }
        let comments = read.comments.as_deref().unwrap_or_default();
        match reopen::person_acted(self.groom, found, closed, comments) {
            Some(acted) => Err(acted),
            None => Ok(()),
        }
    }

    /// Whether the status read `found` still admits the reopen of `ticket`, which grooming did
    /// not close: `groom.reopen_ungroomed` allows it, and nothing changed since prepare read it.
    fn admits_ungroomed(
        &self,
        ticket: &TicketReceipt,
        found: &StoreItem,
        comments: Option<&[StoreComment]>,
    ) -> Result<(), String> {
        if !self.groom.config.groom.reopen_ungroomed {
            return Err("reopen-not-groomed: its groom record does not show grooming closed it, and `groom.reopen_ungroomed` is not set".to_owned());
        }
        let Some(record) = ticket.record.as_ref() else {
            return Err("its plan entry names no repository and commit to record".to_owned());
        };
        // An unreadable record was read as none, so only one this reads is compared.
        let held = found
            .metadata
            .get(&record_key(&self.receipts.namespace))
            .and_then(|value| GroomRecord::from_value(value).ok());
        if held != ticket.closed {
            return Err(format!(
                "{}: its groom record changed since prepare read it",
                reopen::PERSON_ACTED
            ));
        }
        if found.status.category != ticket.listed.category
            || found.status.name != ticket.listed.name
        {
            return Err(format!(
                "{}: publish's status read found it `{}` ({}), not the `{}` prepare read",
                reopen::PERSON_ACTED,
                found.status.name,
                found.status.category,
                ticket.listed.name
            ));
        }
        match reopen::person_commented(
            self.groom,
            &record.verified_at,
            comments.unwrap_or_default(),
        ) {
            Some((id, at)) => Err(format!(
                "{}: comment {id} was made or edited at {at}, after prepare read it",
                reopen::PERSON_ACTED
            )),
            None => Ok(()),
        }
    }

    /// Whether the status read `found` still admits `ticket`'s close, and why not when it
    /// does not.
    fn admits(&self, ticket: &TicketReceipt, found: &StoreItem) -> Result<(), String> {
        let key = record_key(&self.receipts.namespace);
        let category = found.status.category.as_str();
        // A close whose answer was lost: the ticket stands at its planned close holding this
        // batch's record, which only this batch's write puts there.
        let ours = ticket
            .record
            .as_ref()
            .is_some_and(|record| found.metadata.get(&key) == Some(&record.to_value()));
        if ours && category == self.target(ticket) {
            return Ok(());
        }
        if ticket.action == PublishAction::Expire && self.expired_here(ticket, found) {
            return Ok(());
        }
        if !OPEN_CATEGORIES.contains(&category) {
            return Err(format!(
                "it is no longer open: publish's status read found it {}",
                found.status.name
            ));
        }
        match (
            self.groom
                .protection_on(source_of(&ticket.ticket), category),
            ticket.action,
        ) {
            (Protection::Unprotected, _) => Ok(()),
            (Protection::Todo, PublishAction::Expire) => Err(format!(
                "expiry-left-for-person: publish's status read found it {}, Todo, which grooming never expires",
                found.status.name
            )),
            (Protection::Todo, PublishAction::Close) if ticket.definitely_outdated => Ok(()),
            (Protection::Todo, PublishAction::Close) => Err(format!(
                "publish's status read found it {}, Todo, which grooming closes only on a high-confidence verdict whose deciding commit is verified on the default branch",
                found.status.name
            )),
            (Protection::Todo, _) => Err(format!(
                "publish's status read found it {}, Todo, which grooming never folds as a duplicate",
                found.status.name
            )),
            (Protection::Claimed, _) => Err(format!(
                "publish's status read found it {}, claimed (Queued, In Progress or In Review), which grooming never closes or folds",
                found.status.name
            )),
        }
    }

    /// Whether `found` stands where `ticket`'s expiry closes it, holding an expiry record of
    /// this batch: its close landed, its answer lost.
    fn expired_here(&self, ticket: &TicketReceipt, found: &StoreItem) -> bool {
        found.status.category == self.target(ticket)
            && found
                .metadata
                .get(&expiry_key(&self.receipts.namespace))
                .and_then(|value| ExpiryRecord::from_value(value).ok())
                .is_some_and(|record| record.by == self.receipts.batch)
    }

    /// The survivors whose consolidation comment is owed: none yet posted, every duplicate
    /// folded into it settled — closed or left for a person — and at least one closed.
    fn owed_survivors(&self) -> Vec<usize> {
        self.receipts
            .survivors
            .iter()
            .enumerate()
            .filter(|(_, survivor)| survivor.comment.is_none())
            .filter(|(_, survivor)| {
                let folded: Vec<&TicketReceipt> = self.folded_into(&survivor.ticket);
                !folded.is_empty()
                    && folded.iter().all(|one| !unconfirmed(one))
                    && folded
                        .iter()
                        .any(|one| one.outcome == PublishOutcome::Closed)
            })
            .map(|(at, _)| at)
            .collect()
    }

    /// The survivors this send may come to owe a consolidation comment: none yet posted, and a
    /// duplicate folded into it closed or still to be confirmed — a superset of
    /// [`Self::owed_survivors`] taken before the status read settles what it does not confirm,
    /// so a re-run reads every survivor whose comment may have landed with its answer lost.
    fn survivors_to_read(&self) -> Vec<usize> {
        self.receipts
            .survivors
            .iter()
            .enumerate()
            .filter(|(_, survivor)| survivor.comment.is_none())
            .filter(|(_, survivor)| {
                self.folded_into(&survivor.ticket)
                    .iter()
                    .any(|one| one.outcome == PublishOutcome::Closed || unconfirmed(one))
            })
            .map(|(at, _)| at)
            .collect()
    }

    fn folded_into(&self, survivor: &str) -> Vec<&TicketReceipt> {
        self.receipts
            .tickets
            .iter()
            .filter(|one| {
                one.action == PublishAction::Fold
                    && one.entry.duplicate_of.as_deref() == Some(survivor)
            })
            .collect()
    }

    /// Read the status of every close no receipt confirms and, on a re-run, the comments of
    /// every ticket owed one, then send every write still owed, then every comment owed.
    #[allow(
        clippy::too_many_lines,
        reason = "one send: admit, read, write each board, then comment on each board"
    )]
    fn send(&mut self, rerun: bool) -> Result<(), Error> {
        let to_read: Vec<String> = self
            .receipts
            .tickets
            .iter()
            .filter(|one| unconfirmed(one) || (rerun && owed_evidence(one)))
            .map(|one| one.ticket.clone())
            .chain(
                self.survivors_to_read()
                    .into_iter()
                    .filter(|_| rerun)
                    .map(|at| self.receipts.survivors[at].ticket.clone()),
            )
            .collect();
        let records: usize = self
            .receipts
            .tickets
            .iter()
            .filter(|one| {
                one.action == PublishAction::Record && one.outcome != PublishOutcome::Recorded
            })
            .count();
        let closes = self
            .receipts
            .tickets
            .iter()
            .filter(|one| unconfirmed(one))
            .count();
        let expiries = self
            .receipts
            .tickets
            .iter()
            .filter(|one| unconfirmed(one) && one.action == PublishAction::Expire)
            .count();
        let owed = self
            .receipts
            .tickets
            .iter()
            .filter(|one| owed_evidence(one))
            .count();
        let survivors = self
            .receipts
            .survivors
            .iter()
            .filter(|one| one.comment.is_none())
            .count();
        let edges = self
            .receipts
            .edges
            .iter()
            .filter(|one| owed_edge(one))
            .count();
        // A batch whose every write and comment is receipted sends nothing.
        if closes == 0
            && records == 0
            && owed == 0
            && edges == 0
            && self.owed_survivors().is_empty()
        {
            return Ok(());
        }
        // Each board written is admitted before the one status read, with its own share.
        let mut boards: Vec<(String, usize, usize, usize)> = Vec::new();
        let mut count = |ticket: &str, read: usize, write: usize, comment: usize| {
            let board = source_of(ticket);
            if let Some(held) = boards.iter_mut().find(|(one, ..)| one == board) {
                held.1 += read;
                held.2 += write;
                held.3 += comment;
            } else {
                boards.push((board.to_owned(), read, write, comment));
            }
        };
        for ticket in &to_read {
            count(ticket, 1, 0, 0);
        }
        let mut new_evidence = 0;
        for one in &self.receipts.tickets {
            let record =
                one.action == PublishAction::Record && one.outcome != PublishOutcome::Recorded;
            let close = unconfirmed(one);
            // A record carrying new evidence is owed its comment once it lands.
            let noted = record && one.entry.new_evidence.is_some();
            new_evidence += usize::from(noted);
            if record || close || owed_evidence(one) {
                let commented = close && one.action != PublishAction::Expire;
                count(
                    &one.ticket,
                    0,
                    usize::from(record || close),
                    usize::from(commented || owed_evidence(one) || noted),
                );
            }
        }
        for one in self
            .receipts
            .survivors
            .iter()
            .filter(|one| one.comment.is_none())
        {
            count(&one.ticket, 0, 0, 1);
        }
        for one in self.receipts.edges.iter().filter(|one| owed_edge(one)) {
            count(&one.edge.ticket, 0, 1, 0);
        }
        debug_assert_eq!(
            boards.iter().map(|one| one.3).sum::<usize>(),
            closes - expiries + owed + new_evidence + survivors
        );
        for (board, reads, updates, comments) in &boards {
            self.store.admit_batch(board, *reads, *updates, *comments)?;
        }
        // A pass that plans a reopen reads its tickets' comments in the same status read, so a
        // person's comment since grooming closed one leaves it to them.
        let reopens = self
            .receipts
            .tickets
            .iter()
            .any(|one| one.action == PublishAction::Reopen && unconfirmed(one));
        let read: BTreeMap<String, ReadItem> = if to_read.is_empty() {
            BTreeMap::new()
        } else {
            to_read
                .iter()
                .cloned()
                .zip(self.store.read(&to_read, rerun || reopens)?)
                .collect()
        };

        // A grooming comment of this batch already on a ticket owed one landed with its answer
        // lost: it is receipted, never posted again.
        let namespace = self.receipts.namespace.clone();
        let batch = self.receipts.batch.clone();
        let posted = |id: &str| -> Option<(GroomMark, PostedComment)> {
            read.get(id)?.comments.as_ref()?.iter().find_map(|comment| {
                match grooming_mark(&comment.body, &namespace) {
                    Some((of, mark)) if of == batch => Some((
                        mark,
                        PostedComment {
                            id: comment.id.clone(),
                            body: comment.body.clone(),
                        },
                    )),
                    _ => None,
                }
            })
        };
        for survivor in &mut self.receipts.survivors {
            if survivor.comment.is_none()
                && let Some((GroomMark::Survivor, comment)) = posted(&survivor.ticket)
            {
                survivor.comment = Some(comment);
            }
        }

        let key = record_key(&namespace);
        let mut updates: Vec<HeldUpdate> = Vec::new();
        let mut sent: Vec<usize> = Vec::new();
        for at in 0..self.receipts.tickets.len() {
            let ticket = &self.receipts.tickets[at];
            let mut metadata: BTreeMap<String, Value> = ticket
                .record
                .as_ref()
                .map(|record| BTreeMap::from([(key.clone(), record.to_value())]))
                .unwrap_or_default();
            if let Some(evidence) = &ticket.evidence {
                metadata.insert(evidence_key(&namespace), evidence.to_value());
            }
            if let Some(expiry) = &ticket.expiry {
                metadata.insert(expiry_key(&namespace), expiry.to_value());
            }
            if ticket.action == PublishAction::Record && ticket.outcome != PublishOutcome::Recorded
            {
                updates.push(HeldUpdate {
                    item: ticket.ticket.clone(),
                    metadata,
                    ..HeldUpdate::default()
                });
                sent.push(at);
                continue;
            }
            if !unconfirmed(ticket) {
                continue;
            }
            let found = read.get(&ticket.ticket).and_then(|one| one.item.as_ref());
            let decided = match (found, read.get(&ticket.ticket)) {
                (Some(_), Some(one)) if ticket.action == PublishAction::Reopen => {
                    self.admits_reopen(ticket, one)
                }
                (Some(item), _) => self.admits(ticket, item),
                (None, _) => Err(format!(
                    "publish's status read found no such ticket{}",
                    read.get(&ticket.ticket)
                        .and_then(|one| one.error.as_deref())
                        .map(|why| format!(": {why}"))
                        .unwrap_or_default()
                )),
            };
            let target = self.target(ticket);
            let landed = ticket.action == PublishAction::Expire
                && found.is_some_and(|item| self.expired_here(ticket, item));
            let ticket = &mut self.receipts.tickets[at];
            ticket.found = found.map(held);
            match decided {
                Err(why) => {
                    ticket.outcome = PublishOutcome::LeftForPerson;
                    ticket.reason = Some(why);
                }
                // An expiry whose close landed, its answer lost, is confirmed by the read.
                Ok(()) if landed => {
                    ticket.outcome = PublishOutcome::Closed;
                    ticket.reason = None;
                }
                Ok(()) => {
                    let fold = ticket.action == PublishAction::Fold;
                    // An expiry is held to the version prepare listed, so evidence since — a
                    // comment among it — leaves the ticket open.
                    let version = if ticket.action == PublishAction::Expire {
                        ticket.listed_version.clone()
                    } else {
                        found.and_then(|item| item.version.clone())
                    };
                    updates.push(HeldUpdate {
                        item: ticket.ticket.clone(),
                        if_version: version,
                        // A duplicate close names no status: it writes `cancelled` itself.
                        status: (!fold).then_some(target),
                        duplicate_of: fold.then(|| ticket.entry.duplicate_of.clone()).flatten(),
                        metadata,
                        ..HeldUpdate::default()
                    });
                    sent.push(at);
                }
            }
        }
        // Each open ticket whose expiry record names no reopen is marked reopened in a write to
        // it this send makes anyway, or as an entry of its board's `update-many`: never alone.
        let ticket_updates = updates.len();
        let mut marked: Vec<(usize, usize)> = Vec::new();
        let expiry = expiry_key(&namespace);
        for (at, one) in self.receipts.reopened.iter().enumerate() {
            if matches!(one.outcome, PublishOutcome::Recorded | PublishOutcome::Kept) {
                continue;
            }
            let board = source_of(&one.open.ticket);
            if let Some(position) = updates
                .iter()
                .position(|update| update.item == one.open.ticket)
            {
                updates[position]
                    .metadata
                    .entry(expiry.clone())
                    .or_insert_with(|| one.open.record.to_value());
                marked.push((position, at));
            } else if updates[..ticket_updates]
                .iter()
                .any(|update| source_of(&update.item) == board)
            {
                marked.push((updates.len(), at));
                updates.push(HeldUpdate {
                    item: one.open.ticket.clone(),
                    if_version: one.open.version.clone(),
                    metadata: BTreeMap::from([(expiry.clone(), one.open.record.to_value())]),
                    ..HeldUpdate::default()
                });
            }
        }
        // Every board's writes before any board's comments; one board's refusal stops no other
        // board's, and leaves its own writes unconfirmed for the next run.
        let mut refused: Option<Error> = None;
        for (board, positions) in by_board(updates.iter().map(|update| update.item.as_str())) {
            let part: Vec<HeldUpdate> = positions.iter().map(|at| updates[*at].clone()).collect();
            let answered = self.store.update_many(&board, &part);
            for (index, at) in positions.iter().enumerate() {
                let Some((_, mark)) = marked.iter().find(|(position, _)| position == at) else {
                    continue;
                };
                let outcome = match &answered {
                    Ok(answers) => match answers.get(index).map(|one| one.outcome.as_str()) {
                        Some("written" | "held") => PublishOutcome::Recorded,
                        // Changed since it was listed: the next batch lists it again.
                        Some("version-moved") => PublishOutcome::Kept,
                        _ => PublishOutcome::Failed,
                    },
                    Err(_) => PublishOutcome::Failed,
                };
                self.receipts.reopened[*mark].outcome = outcome;
            }
            let answers = match answered {
                Ok(answers) => answers,
                Err(error) => {
                    for at in positions.iter().filter(|at| **at < ticket_updates) {
                        let ticket = &mut self.receipts.tickets[sent[*at]];
                        ticket.outcome = PublishOutcome::Failed;
                        ticket.reason = Some(error.to_string());
                    }
                    refused.get_or_insert(error.into());
                    continue;
                }
            };
            let written: Vec<(usize, crate::store::BatchAnswer)> = positions
                .iter()
                .zip(answers)
                .filter(|(at, _)| **at < ticket_updates)
                .map(|(at, answer)| (sent[*at], answer))
                .collect();
            for (at, answer) in written {
                let ticket = &mut self.receipts.tickets[at];
                let closes = ticket.action != PublishAction::Record;
                match answer.outcome.as_str() {
                    "written" | "held" => {
                        ticket.outcome = match ticket.action {
                            PublishAction::Record => PublishOutcome::Recorded,
                            PublishAction::Reopen => PublishOutcome::Reopened,
                            _ => PublishOutcome::Closed,
                        };
                        ticket.reason = None;
                    }
                    "version-moved" if closes => {
                        ticket.outcome = PublishOutcome::LeftForPerson;
                        ticket.reason = Some(if ticket.action == PublishAction::Expire {
                            "expiry-version-moved: it changed after prepare listed it — evidence may have landed since — so its expiry was not written".to_owned()
                        } else if ticket.action == PublishAction::Reopen {
                            format!(
                                "{}: it changed after publish's status read, so its reopen was not written",
                                reopen::PERSON_ACTED
                            )
                        } else {
                            "it changed after publish's status read, so its close was not written"
                                .to_owned()
                        });
                    }
                    _ => {
                        ticket.outcome = PublishOutcome::Failed;
                        ticket.reason = Some(answer.reason.unwrap_or(answer.outcome));
                    }
                }
            }
        }
        for at in 0..self.receipts.tickets.len() {
            let ticket = &self.receipts.tickets[at];
            if owed_evidence(ticket)
                && let Some((_, comment)) = posted(&ticket.ticket)
            {
                self.receipts.tickets[at].comment = Some(comment);
            }
        }
        self.save()?;
        self.send_edges();
        self.save()?;

        let mut posts: Vec<CommentPost> = Vec::new();
        let mut owners: Vec<(bool, usize)> = Vec::new();
        for at in 0..self.receipts.tickets.len() {
            if owed_evidence(&self.receipts.tickets[at]) {
                posts.push(CommentPost {
                    item: self.receipts.tickets[at].ticket.clone(),
                    body: self.evidence(&self.receipts.tickets[at])?,
                });
                owners.push((false, at));
            }
        }
        for at in self.owed_survivors() {
            let named: Vec<String> = self
                .folded_into(&self.receipts.survivors[at].ticket)
                .iter()
                .filter(|one| one.outcome == PublishOutcome::Closed)
                .map(|one| one.ticket.clone())
                .collect();
            posts.push(CommentPost {
                item: self.receipts.survivors[at].ticket.clone(),
                body: self.consolidation(&self.receipts.survivors[at], &named)?,
            });
            self.receipts.survivors[at].named = named;
            owners.push((true, at));
        }
        if posts.is_empty() {
            return refused.map_or(Ok(()), Err);
        }
        for (board, positions) in by_board(posts.iter().map(|post| post.item.as_str())) {
            let part: Vec<CommentPost> = positions.iter().map(|at| posts[*at].clone()).collect();
            let answers = match self.store.add_comments(&board, &part) {
                Ok(answers) => answers,
                Err(error) => {
                    refused.get_or_insert(error.into());
                    continue;
                }
            };
            for (at, (answer, post)) in positions.iter().zip(answers.into_iter().zip(part)) {
                let (survivor, owner) = owners[*at];
                let Some(comment) = answer.comment.filter(|_| answer.outcome == "written") else {
                    continue;
                };
                let posted = Some(PostedComment {
                    id: comment.id,
                    body: post.body,
                });
                if survivor {
                    self.receipts.survivors[owner].comment = posted;
                } else {
                    self.receipts.tickets[owner].comment = posted;
                }
            }
        }
        self.save()?;
        refused.map_or(Ok(()), Err)
    }

    /// Write every edge owed, after the `update-many`: one `task parent set-many` of the
    /// `store: parent` edges and one `task link add-many` of the `link` edges, each made only
    /// when such an edge is owed — the verify loop's own store calls — each receipted as the
    /// verify loop receipts an edge. It closes and folds neither ticket.
    fn send_edges(&mut self) {
        let owed: Vec<usize> = (0..self.receipts.edges.len())
            .filter(|at| owed_edge(&self.receipts.edges[*at]))
            .collect();
        let write = |at: &usize| {
            let edge = &self.receipts.edges[*at].edge;
            EdgeWrite {
                from: edge.ticket.clone(),
                to: edge.cause.clone(),
                link_type: edge.relation.clone(),
            }
        };
        let of = |store: EdgeStore| -> Vec<usize> {
            owed.iter()
                .copied()
                .filter(|at| self.receipts.edges[*at].edge.store == store)
                .collect()
        };
        let (parents, links) = (of(EdgeStore::Parent), of(EdgeStore::Link));
        let parent_writes: Vec<EdgeWrite> = parents.iter().map(write).collect();
        let link_writes: Vec<EdgeWrite> = links.iter().map(write).collect();
        let parents_answered =
            (!parent_writes.is_empty()).then(|| self.store.set_parents(&parent_writes));
        let links_answered = (!link_writes.is_empty()).then(|| self.store.add_links(&link_writes));
        for (positions, answered) in [(parents, parents_answered), (links, links_answered)] {
            for (index, at) in positions.into_iter().enumerate() {
                let (action, error) = edge_receipt(answered.as_ref(), index);
                let receipt = &mut self.receipts.edges[at];
                receipt.outcome = Some(RelateOutcome {
                    relation: receipt.edge.relation.clone(),
                    store: receipt.edge.store,
                    from: receipt.edge.ticket.clone(),
                    to: receipt.edge.cause.clone(),
                    to_card: Some(receipt.edge.cause.clone()),
                    derived: false,
                    action,
                    error,
                });
            }
        }
    }

    /// Render every comment this run could post, before any store operation: a template that
    /// cannot render, or writes a marker itself, is refused before a ticket is closed.
    fn preflight(&self) -> Result<(), Error> {
        for ticket in &self.receipts.tickets {
            let new_evidence = ticket.action == PublishAction::Record
                && ticket.entry.new_evidence.is_some()
                && ticket.comment.is_none();
            if (unconfirmed(ticket) && ticket.action != PublishAction::Expire)
                || owed_evidence(ticket)
                || new_evidence
            {
                self.evidence(ticket)?;
            }
        }
        for survivor in &self.receipts.survivors {
            if survivor.comment.is_none() {
                let folded: Vec<String> = self
                    .folded_into(&survivor.ticket)
                    .iter()
                    .map(|one| one.ticket.clone())
                    .collect();
                self.consolidation(survivor, &folded)?;
            }
        }
        Ok(())
    }

    fn located(&self) -> Located {
        Located::of(&self.groom.config.groom.comment_template, |path| {
            self.groom.settings.path("groom", path)
        })
    }

    /// A comment's whole body: the template rendered with `comment`, a blank line, and the
    /// marker as its last line.
    fn body(
        &self,
        comment: &Value,
        mark: GroomMark,
        evidence: Option<String>,
    ) -> Result<String, Error> {
        let namespace = &self.receipts.namespace;
        let rendered = template::render(&self.located(), &json!({ "comment": comment }))?;
        let visible = rendered.trim_start_matches(['\n', '\r']).trim_end();
        let reserved = format!("<!-- {namespace}:follow-up-comment");
        if visible
            .lines()
            .any(|line| line.trim_start().starts_with(&reserved))
        {
            return Err(Error::Refused(format!(
                "`groom.comment_template` ({}) writes a comment marker itself; onefollowup appends the marker line",
                self.groom.config.groom.comment_template
            )));
        }
        let marker = CommentMarker {
            batch: self.receipts.batch.clone(),
            root_cause: String::new(),
            reply: None,
            groom: Some(mark),
            evidence,
        };
        Ok(format!("{visible}\n\n{}\n", marker.render(namespace)))
    }

    fn evidence(&self, ticket: &TicketReceipt) -> Result<String, Error> {
        let entry = &ticket.entry;
        let (mark, verdict) = match (ticket.action, entry.verdict) {
            (PublishAction::Fold, _) => (GroomMark::Duplicate, "duplicate"),
            (PublishAction::Reopen, _) => (GroomMark::Regressed, "regressed"),
            (PublishAction::Record, _) => (GroomMark::Keep, "keep"),
            (_, GroomVerdict::Fixed) => (GroomMark::Fixed, "fixed"),
            _ => (GroomMark::Obsolete, "obsolete"),
        };
        let digest = entry
            .new_evidence
            .as_deref()
            .filter(|_| mark == GroomMark::Keep)
            .map(evidence_digest);
        // A fix check's answer reaches only its own ticket's comment.
        let fix_check = ticket.fix_check.as_ref().map(|answer| {
            json!({
                "outcome": answer.outcome.as_str(),
                "evidence": answer.evidence,
                "repository": answer.repository,
                "commit": answer.commit,
            })
        });
        let closed = ticket
            .closed
            .as_ref()
            .filter(|record| reopen::groomed(Some(record)))
            .map(|record| {
                json!({
                    "batch": record.batch,
                    "verdict": record.verdict.as_str(),
                    "repository": record.repository,
                    "commit": record.commit,
                })
            });
        let survivor = entry.duplicate_of.as_ref().map(|survivor| {
            let held = self
                .receipts
                .survivors
                .iter()
                .find(|one| &one.ticket == survivor);
            json!({
                "ticket": survivor,
                "title": held.map_or(survivor.as_str(), |one| one.title.as_str()),
                "url": held.and_then(|one| one.url.clone()),
            })
        });
        self.body(
            &json!({
                "batch": self.receipts.batch,
                "verdict": verdict,
                "ticket": ticket.ticket,
                "title": ticket.title,
                "url": ticket.url,
                "confidence": entry.confidence.as_str(),
                "evidence": entry.evidence,
                "deciding_commit": entry.deciding_commit,
                "repository": entry.repository,
                "commit": entry.commit,
                "evidence_paths": entry.evidence_paths,
                "root_cause": entry.root_cause,
                "survivor": survivor,
                "fix_check": fix_check,
                "closed": closed,
                "new_evidence": entry.new_evidence,
                "kind": ticket.kind,
            }),
            mark,
            digest,
        )
    }

    fn consolidation(&self, survivor: &SurvivorReceipt, named: &[String]) -> Result<String, Error> {
        let closed: Vec<&TicketReceipt> = named
            .iter()
            .filter_map(|id| self.receipts.tickets.iter().find(|one| &one.ticket == id))
            .collect();
        let mut evidence: Vec<&str> = Vec::new();
        for one in &closed {
            let text = one.entry.evidence.trim();
            if !evidence.contains(&text) {
                evidence.push(text);
            }
        }
        let role = self
            .groom
            .config
            .statuses
            .iter()
            .into_iter()
            .find(|(_, mapping)| mapping.category == survivor.listed.category)
            .map(|(role, _)| role);
        let claimed_as = match role {
            Some(StatusRole::Accepted) => Some("todo"),
            Some(StatusRole::Queued) => Some("queued"),
            Some(StatusRole::InProgress) => Some("in-progress"),
            Some(StatusRole::InReview) => Some("in-review"),
            _ => None,
        };
        self.body(
            &json!({
                "batch": self.receipts.batch,
                "verdict": "survivor",
                "ticket": survivor.ticket,
                "title": survivor.title,
                "url": survivor.url,
                "status": survivor.listed.name,
                "claimed_as": claimed_as,
                "duplicates": closed.iter().map(|one| json!({
                    "ticket": one.ticket,
                    "title": one.title,
                    "url": one.url,
                    "root_cause": one.entry.root_cause,
                    "evidence_paths": one.entry.evidence_paths,
                })).collect::<Vec<_>>(),
                "evidence": evidence,
            }),
            GroomMark::Survivor,
            None,
        )
    }

    /// Read back every ticket this batch changed, in one read, and hold each to its receipts.
    fn read_back(&self) -> Result<(usize, Vec<Mismatch>), Error> {
        let key = record_key(&self.receipts.namespace);
        let mut expected: BTreeMap<&str, Vec<Expect<'_>>> = BTreeMap::new();
        for ticket in &self.receipts.tickets {
            let mut expect = Vec::new();
            match ticket.outcome {
                PublishOutcome::Reopened => expect.push(Expect::Status(self.target(ticket))),
                PublishOutcome::Closed => {
                    expect.push(Expect::Status(self.target(ticket)));
                    if let Some(survivor) = ticket
                        .entry
                        .duplicate_of
                        .as_deref()
                        .filter(|_| ticket.action == PublishAction::Fold)
                    {
                        expect.push(Expect::DuplicateOf(survivor));
                    }
                }
                PublishOutcome::Recorded => {}
                _ => continue,
            }
            if let Some(record) = &ticket.record {
                expect.push(Expect::Record(record.to_value()));
            }
            if let Some(expiry) = ticket
                .expiry
                .as_ref()
                .filter(|_| ticket.outcome == PublishOutcome::Closed)
            {
                expect.push(Expect::Expiry(expiry.by.clone()));
            }
            if let Some(comment) = &ticket.comment {
                expect.push(Expect::Comment(comment));
            }
            expected.entry(&ticket.ticket).or_default().extend(expect);
        }
        for survivor in &self.receipts.survivors {
            if let Some(comment) = &survivor.comment {
                expected
                    .entry(&survivor.ticket)
                    .or_default()
                    .push(Expect::Comment(comment));
            }
        }
        if expected.is_empty() {
            return Ok((0, Vec::new()));
        }
        let ids: Vec<String> = expected.keys().map(|id| (*id).to_owned()).collect();
        let read = self.store.read(&ids, true)?;
        let mut confirmed = 0;
        let mut mismatched = Vec::new();
        for (id, one) in ids.iter().zip(read) {
            let before = mismatched.len();
            let mut differs = |expected: String, found: String| {
                mismatched.push(Mismatch {
                    ticket: id.clone(),
                    expected,
                    found,
                });
            };
            let Some(item) = one.item else {
                differs(
                    "the ticket".to_owned(),
                    one.error.unwrap_or_else(|| "no such ticket".to_owned()),
                );
                continue;
            };
            for expect in &expected[id.as_str()] {
                match expect {
                    Expect::Status(category) if &item.status.category != category => differs(
                        format!("status category `{category}`"),
                        format!(
                            "status category `{}` ({})",
                            item.status.category, item.status.name
                        ),
                    ),
                    Expect::DuplicateOf(survivor) => {
                        let link = item.duplicate_of();
                        if link.as_deref() != Some(*survivor) {
                            differs(
                                format!("a duplicate link to {survivor}"),
                                link.map_or_else(
                                    || "no duplicate link".to_owned(),
                                    |other| format!("a duplicate link to {other}"),
                                ),
                            );
                        }
                    }
                    Expect::Record(record) => {
                        let found = item.metadata.get(&key);
                        if found != Some(record) {
                            differs(
                                format!("`{key}` {record}"),
                                found.map_or_else(
                                    || format!("no `{key}`"),
                                    |value| format!("`{key}` {value}"),
                                ),
                            );
                        }
                    }
                    Expect::Comment(comment) => {
                        let held = one
                            .comments
                            .as_ref()
                            .and_then(|all| all.iter().find(|held| held.id == comment.id));
                        match held {
                            Some(held) if held.body.trim() == comment.body.trim() => {}
                            Some(held) => differs(
                                format!(
                                    "comment {} as posted: {:?}",
                                    comment.id,
                                    comment.body.trim()
                                ),
                                format!("comment {} reading {:?}", comment.id, held.body.trim()),
                            ),
                            None => differs(
                                format!("comment {}", comment.id),
                                "no such comment".to_owned(),
                            ),
                        }
                    }
                    Expect::Expiry(by) => {
                        let key = expiry_key(&self.receipts.namespace);
                        let found = item
                            .metadata
                            .get(&key)
                            .and_then(|value| ExpiryRecord::from_value(value).ok());
                        if found.as_ref().is_none_or(|record| &record.by != by) {
                            differs(
                                format!("an expiry record by {by}"),
                                found.map_or_else(
                                    || format!("no `{key}` this reads"),
                                    |record| format!("an expiry record by {}", record.by),
                                ),
                            );
                        }
                    }
                    Expect::Status(_) => {}
                }
            }
            if mismatched.len() == before {
                confirmed += 1;
            }
        }
        Ok((confirmed, mismatched))
    }

    fn report(&self, confirmed: usize, mismatched: Vec<Mismatch>) -> GroomReport {
        let survivor_of = |ticket: &TicketReceipt| {
            ticket.entry.duplicate_of.clone().or_else(|| {
                self.receipts
                    .survivors
                    .iter()
                    .find(|one| one.ticket != ticket.ticket && one.members.contains(&ticket.ticket))
                    .map(|one| one.ticket.clone())
            })
        };
        let left_for_person = self
            .receipts
            .tickets
            .iter()
            .filter(|one| one.outcome == PublishOutcome::LeftForPerson)
            .filter(|one| {
                one.entry.verdict.closes()
                    || one.entry.verdict == GroomVerdict::Regressed
                    || one.entry.verdict == GroomVerdict::Expired
                    || survivor_of(one).is_some()
            })
            .map(|one| LeftForPerson {
                ticket: one.ticket.clone(),
                title: one.title.clone(),
                url: one.url.clone(),
                status: one.found.clone().unwrap_or_else(|| one.listed.clone()),
                verdict: one.entry.verdict,
                confidence: one.entry.confidence,
                deciding_commit: one.entry.deciding_commit.clone(),
                evidence: one.entry.evidence.clone(),
                survivor: survivor_of(one),
                reason: one.reason.clone().unwrap_or_default(),
            })
            .collect();
        GroomReport {
            schema_version: SCHEMA_VERSION,
            batch: self.receipts.batch.clone(),
            destination: self.receipts.destination.clone(),
            confirmed,
            mismatched,
            outcomes: self
                .receipts
                .tickets
                .iter()
                .map(|one| ReportedTicket {
                    ticket: one.ticket.clone(),
                    title: one.title.clone(),
                    verdict: one.entry.verdict,
                    action: one.action,
                    outcome: one.outcome,
                    duplicate_of: one.entry.duplicate_of.clone(),
                    comment: one.comment.as_ref().map(|comment| comment.id.clone()),
                    reason: one.reason.clone(),
                })
                .collect(),
            survivors: self.receipts.survivors.clone(),
            left_for_person,
            edges: self.receipts.edges.clone(),
        }
    }
}

/// What the read-back holds one ticket to.
enum Expect<'a> {
    Status(String),
    Expiry(String),
    DuplicateOf(&'a str),
    Record(Value),
    Comment(&'a PostedComment),
}

/// `report.md`: what a person reads of the publish.
fn markdown(report: &GroomReport) -> String {
    let count = |outcome: PublishOutcome, action: Option<PublishAction>| {
        report
            .outcomes
            .iter()
            .filter(|one| {
                one.outcome == outcome && action.is_none_or(|action| one.action == action)
            })
            .count()
    };
    let mut text = format!(
        "# Grooming batch `{}`\n\nDestination `{}`: {} closed, {} closed as duplicates, {}{} reopened, {} recorded, {} left for a person, {} failed. The read-back confirmed {} ticket(s) and found {} mismatch(es).\n",
        report.batch,
        report.destination,
        count(PublishOutcome::Closed, Some(PublishAction::Close)),
        count(PublishOutcome::Closed, Some(PublishAction::Fold)),
        // An expiry is named only where the batch planned one.
        match report
            .outcomes
            .iter()
            .filter(|one| one.action == PublishAction::Expire)
            .count()
        {
            0 => String::new(),
            _ => format!(
                "{} expired for no recent evidence, ",
                count(PublishOutcome::Closed, Some(PublishAction::Expire))
            ),
        },
        count(PublishOutcome::Reopened, None),
        count(PublishOutcome::Recorded, None),
        report.left_for_person.len(),
        count(PublishOutcome::Failed, None),
        report.confirmed,
        report.mismatched.len(),
    );
    if !report.mismatched.is_empty() {
        text.push_str("\n## Mismatches\n\n| Ticket | Expected | Found |\n|---|---|---|\n");
        for one in &report.mismatched {
            text.push_str(&format!(
                "| `{}` | {} | {} |\n",
                one.ticket,
                cell(&one.expected),
                cell(&one.found)
            ));
        }
    }
    if !report.left_for_person.is_empty() {
        text.push_str("\n## Left for a person\n\nEach ticket below has a closing or duplicate verdict this pass did not act on; a person decides it.\n");
        for one in &report.left_for_person {
            text.push_str(&format!(
                "\n### `{}` — {}\n\n- Status: {}\n- Verdict: {} at {} confidence\n- Deciding commit: {}\n- Survivor: {}\n- Why left: {}\n- Evidence: {}\n",
                one.ticket,
                one.url.as_ref().map_or_else(|| one.title.clone(), |url| format!("[{}]({url})", one.title)),
                one.status.name,
                one.verdict.as_str(),
                one.confidence.as_str(),
                one.deciding_commit.as_deref().unwrap_or("none"),
                one.survivor.as_deref().map_or_else(|| "none".to_owned(), |one| format!("`{one}`")),
                one.reason,
                one.evidence.trim().replace('\n', " "),
            ));
        }
    }
    let failed: Vec<&ReportedTicket> = report
        .outcomes
        .iter()
        .filter(|one| one.outcome == PublishOutcome::Failed)
        .collect();
    if !failed.is_empty() {
        text.push_str("\n## Failed\n\nRun `groom publish` again to send these.\n\n");
        for one in failed {
            text.push_str(&format!(
                "- `{}`: {}\n",
                one.ticket,
                one.reason.as_deref().unwrap_or("refused")
            ));
        }
    }
    if !report.edges.is_empty() {
        text.push_str("\n## Cause links\n\n");
        for one in &report.edges {
            let outcome = one.outcome.as_ref().map_or_else(
                || "not sent".to_owned(),
                |outcome| match &outcome.error {
                    Some(error) => format!("failed: {}", error.message),
                    None => match outcome.action {
                        EdgeAction::Exists => "already held".to_owned(),
                        _ => "written".to_owned(),
                    },
                },
            );
            text.push_str(&format!(
                "- `{}` caused by `{}` (`{}`): {outcome}\n",
                one.edge.ticket, one.edge.cause, one.edge.relation
            ));
        }
    }
    let reopened: Vec<&ReportedTicket> = report
        .outcomes
        .iter()
        .filter(|one| one.outcome == PublishOutcome::Reopened)
        .collect();
    if !reopened.is_empty() {
        text.push_str("\n## Reopened\n\n");
        for one in reopened {
            text.push_str(&format!("- `{}` regressed: {}\n", one.ticket, one.title));
        }
    }
    let closed: Vec<&ReportedTicket> = report
        .outcomes
        .iter()
        .filter(|one| one.outcome == PublishOutcome::Closed)
        .collect();
    if !closed.is_empty() {
        text.push_str("\n## Closed\n\n");
        for one in closed {
            text.push_str(&format!(
                "- `{}` {}: {}\n",
                one.ticket,
                one.duplicate_of.as_deref().map_or_else(
                    || if one.verdict == GroomVerdict::Expired {
                        "expired: no recent evidence".to_owned()
                    } else {
                        one.verdict.as_str().to_owned()
                    },
                    |survivor| format!("duplicate of `{survivor}`")
                ),
                one.title
            ));
        }
    }
    text
}

fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

/// Remove every working file of the batch but what a re-run reads and its reports.
fn retire(directory: &Path) -> Result<(), Error> {
    let unreadable = |error: std::io::Error| {
        Error::Failed(format!(
            "{}: could not be read: {error}",
            directory.display()
        ))
    };
    for entry in std::fs::read_dir(directory).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        let path = entry.path();
        if KEPT.iter().any(|kept| entry.file_name() == *kept) {
            continue;
        }
        let removed = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        removed.map_err(|error| {
            Error::Failed(format!("{}: could not be removed: {error}", path.display()))
        })?;
    }
    Ok(())
}

/// Run `groom publish`.
///
/// # Errors
///
/// A batch id that is not one, a batch no passing check planned, receipts of another batch, a
/// file that cannot be read or written, the store's refusal of a whole call — or, at exit 1 with
/// its answer printed, a write the destination refused or a ticket read back otherwise than its
/// receipts say.
pub fn run(settings: &Settings, args: GroomPublishArgs) -> Result<GroomPublished, Error> {
    let groom = Groom::new(settings)?;
    let id = batch_id(&args.batch)?;
    let directory = groom.batch(id);
    let plan_path = directory.join(PLAN_RECORD);
    let text = std::fs::read_to_string(&plan_path).map_err(|_| {
        Error::Refused(format!(
            "{}: no passing `groom check` planned batch {id}; next: run `onefollowup groom check --batch {id}` until it passes",
            plan_path.display()
        ))
    })?;
    let plan: PlanRecord = parse_schema(&text, "grooming plan", BATCH_SCHEMA_VERSION)?;
    if plan.batch != id {
        return Err(Error::Refused(format!(
            "{} is batch {}'s plan, not {id}'s; next: run `onefollowup groom check --batch {id}`",
            plan_path.display(),
            plan.batch
        )));
    }
    let path = directory.join(RECEIPTS_RECORD);
    let (receipts, rerun) = match work::read_text(&path)? {
        Some(text) => {
            let receipts: GroomReceipts = parse(&text, "grooming receipts")?;
            if receipts.batch != id {
                return Err(Error::Refused(format!(
                    "{} holds batch {}'s receipts, not {id}'s",
                    path.display(),
                    receipts.batch
                )));
            }
            (receipts, true)
        }
        None => (first_receipts(&groom, &directory, &plan)?, false),
    };
    let store = groom.store()?;
    let mut publishing = Publishing {
        groom: &groom,
        store: &store,
        receipts,
        path,
    };
    publishing.preflight()?;
    if !rerun {
        publishing.save()?;
    }
    let sent = publishing.send(rerun);
    // Whatever the writes came to, what landed is read back and reported.
    let (confirmed, mismatched) = publishing.read_back()?;
    sent?;
    let report = publishing.report(confirmed, mismatched.clone());
    let report_json = directory.join(REPORT_RECORD);
    let report_md = directory.join(REPORT);
    work::write_text(&report_json, &render(&report))?;
    work::write_text(&report_md, &markdown(&report))?;
    retire(&directory)?;
    let failed: BTreeSet<&str> = report
        .outcomes
        .iter()
        .filter(|one| one.outcome == PublishOutcome::Failed)
        .map(|one| one.ticket.as_str())
        .collect();
    let published = GroomPublished {
        batch: id.to_owned(),
        confirmed,
        mismatched,
        report: report_md,
        report_json,
        store_operations: store.operations(),
        governed: crate::api::Governed::of(&store),
    };
    if failed.is_empty() && published.mismatched.is_empty() {
        return Ok(published);
    }
    Err(Error::Unpublished {
        message: format!(
            "the grooming batch {id} is not fully published: {} write(s) refused{}, {} mismatch(es) read back; next: {}",
            failed.len(),
            if failed.is_empty() {
                String::new()
            } else {
                format!(" ({})", failed.into_iter().collect::<Vec<_>>().join(", "))
            },
            published.mismatched.len(),
            if published.mismatched.is_empty() {
                format!(
                    "run `onefollowup groom publish --batch {id}` again, which sends only those"
                )
            } else {
                format!(
                    "read {} for each, and decide it",
                    published.report.display()
                )
            }
        ),
        answer: Box::new(published),
    })
}
