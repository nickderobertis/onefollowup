//! `groom prepare`: list every listed board's open tickets, fetch each repository they name,
//! select the tickets to verify, and write the batch the verifying agents work from.
//!
//! **Two store operations per listed board, then one**: each board's open-item listing (every
//! page of its tasks at an open status category, bodies included) and one `comments_since` read
//! of every comment made or edited on its open tickets since the window start; then one batched
//! read across boards of the selected tickets' comments. `--dry-run` skips the last. With a
//! relation configured and an open ticket of its `to` kind, one `task relations` read and one
//! batched read of the related tickets besides; then the selection hook, once per board group
//! (see [`super::select`]). On a shared
//! board only tickets holding a follow-up record are groomed; each shard is one board's, and each
//! board group gets a snapshot of its own (see [`crate::boards`]).
//!
//! **Expiry** (`groom.expire_after_days`) adds no store operation. A filed ticket holding a
//! readable evidence record expires when its latest evidence is older than the period: a ticket
//! whose `groom` record the window covers (its `verified_at` less the overlap at or after the
//! window start) is decided from that record and the pass's comment listing, which holds every
//! comment since; any other is selected anyway (its record absent, unreadable or older than
//! `max_age_days`), so it is decided from its whole comment list in the batched read — which a
//! dry run does not make, so it plans no such ticket's expiry and names it for the written pass.
//! An expiring ticket goes to no agent and is in no snapshot. Every ticket a written batch
//! verifies carries its latest evidence as the evidence record its `groom` record's write
//! carries — with the key set, or where it already holds one.
//!
//! **The comment window is derived on every pass, never stored**: it opens at the earliest
//! `verified_at` among the open tickets' records, less `groom.comment_overlap_seconds`, floored
//! at `now - groom.max_age_days - overlap`, since an older record selects its ticket anyway. So
//! a ticket whose record did not move holds the window back until it does, and no comment on an
//! open ticket is passed over unless a published record of that ticket was taken after it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use chrono::{DateTime, Duration, Utc};
use regex::Regex;
use serde_json::{Value, json};

use super::{BATCH_RECORD, Groom, OPEN_CATEGORIES, TASK, VERDICTS, fix_check, git, reopen, select};
use crate::api::{GroomPrepareArgs, GroomPrepared, GroomShard};
use crate::boards::{Boards, source_of};
use crate::config::{DecidedBy, RelationStore, Settings};
use crate::error::Error;
use crate::formats::expiry::{
    EvidenceRecord, ExpiryRecord, Reckoned, evidence_key, expiry_key, follow_up_verified_at,
    latest_evidence,
};
use crate::formats::groom::{
    BATCH_SCHEMA_VERSION, ExpiringTicket, FIX_CHECK_SCHEMA_VERSION, FetchedRepository,
    FixCheckRecord, FixCheckRequest, FixOutcome, GroomBatch, GroomBoard, GroomRecord,
    GroomSnapshot, HeldEdge, HeldStatus, OpenExpired, OverlapComment, Protection, ReopenCandidate,
    SelectedTicket, Shard, SnapshotTicket, SourceCount, content_digest, is_repository, record_key,
    render,
};
use crate::formats::markers;
use crate::store::{ListedComment, Narrowing, Store, StoreComment, StoreItem};
use crate::verify::template::{self, Located};
use crate::work;

/// When a comment last changed, read from its RFC 3339 time.
fn instant(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|at| at.with_timezone(&Utc))
}

fn stamp(at: &DateTime<Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)
}

/// The pattern a grooming comment's marker line matches: the line `groom publish`'s comment
/// template ends in.
fn grooming_marker(namespace: &str) -> Regex {
    Regex::new(&format!(
        r#"(?m)^<!-- {}:follow-up-comment\b[^\n]*\bkind="groom"[^\n]*-->\s*$"#,
        regex::escape(namespace)
    ))
    .unwrap_or_else(|_| unreachable!("an escaped namespace makes a valid pattern"))
}

/// The latest evidence of `item`, listed open at `now`, by its own facts and `comments` — each
/// a body and its last change. An open ticket whose expiry record names no reopen was reopened
/// by a person: this pass marks it reopened `now` ([`OpenExpired`]), which is its evidence.
fn latest_of<'a>(
    groom: &Groom<'_>,
    item: &StoreItem,
    now: &DateTime<Utc>,
    comments: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
) -> Option<DateTime<Utc>> {
    let namespace = &groom.config.namespace;
    let expiry = item
        .metadata
        .get(&expiry_key(namespace))
        .and_then(|value| ExpiryRecord::from_value(value).ok());
    let reopened = expiry.as_ref().map(|record| {
        record
            .reopened_at
            .clone()
            .unwrap_or_else(|| crate::formats::expiry::stamp(now))
    });
    latest_evidence(
        Reckoned {
            created_at: item.created_at.as_deref(),
            verified_at: follow_up_verified_at(&item.metadata, namespace),
            reopened_at: reopened.as_deref(),
        },
        comments,
        namespace,
    )
}

/// The ticket `item` as a batch expires it, its latest evidence `latest`.
fn expiring(
    groom: &Groom<'_>,
    item: &StoreItem,
    latest: &DateTime<Utc>,
    decided_from: &str,
) -> ExpiringTicket {
    ExpiringTicket {
        ticket: item.id.clone(),
        title: item.title.clone(),
        url: item.url.clone(),
        status: HeldStatus {
            category: item.status.category.clone(),
            name: item.status.name.clone(),
        },
        protection: groom.protection_on(source_of(&item.id), &item.status.category),
        version: item.version.clone(),
        latest_evidence_at: stamp(latest),
        decided_from: decided_from.to_owned(),
    }
}

/// One open ticket as prepare reads it.
struct Open<'a> {
    item: &'a StoreItem,
    record: Option<&'a Result<GroomRecord, String>>,
    activity: Vec<&'a ListedComment>,
}

/// Why `open` is selected, empty when it is not.
fn reasons(
    git: git::Git<'_>,
    open: &Open<'_>,
    fetched: &BTreeMap<String, FetchedRepository>,
    verified_at: &DateTime<Utc>,
    overlap: Duration,
    max_age: Duration,
    full: bool,
) -> Result<Vec<String>, Error> {
    let mut reasons = Vec::new();
    if full {
        reasons.push("`--full` verifies every open ticket".to_owned());
    }
    let record = match open.record {
        None => {
            reasons.push("it holds no groom record".to_owned());
            return Ok(reasons);
        }
        Some(Err(why)) => {
            reasons.push(format!("its groom record is not one this reads: {why}"));
            return Ok(reasons);
        }
        Some(Ok(record)) => record,
    };
    let Some(recorded) = instant(&record.verified_at) else {
        reasons.push(format!(
            "its record's `verified_at` `{}` is not an RFC 3339 time",
            record.verified_at
        ));
        return Ok(reasons);
    };
    if content_digest(&open.item.title, &open.item.content) != record.content_digest {
        reasons.push("its title or content changed since its record".to_owned());
    }
    if *verified_at - recorded > max_age {
        reasons.push(format!(
            "its record, of {}, is older than {} days",
            record.verified_at,
            max_age.num_days()
        ));
    }
    match fetched.get(&record.repository) {
        Some(repository) if open.item.repositories.contains(&record.repository) => {
            if repository.commit != record.commit {
                let clone = PathBuf::from(&repository.clone);
                match git::changed_paths(git, &clone, &record.commit, &repository.commit)? {
                    None => reasons.push(format!(
                        "`{}`'s default branch no longer holds its record's commit {}",
                        record.repository, record.commit
                    )),
                    Some(_) if record.evidence_paths.is_empty() => reasons.push(format!(
                        "`{}`'s default branch moved since {}, and its record names no evidence path",
                        record.repository, record.commit
                    )),
                    Some(changed) => {
                        for path in &record.evidence_paths {
                            if git::touches(&changed, path) {
                                reasons.push(format!(
                                    "`{}`'s default branch changed `{path}` since {}",
                                    record.repository, record.commit
                                ));
                            }
                        }
                    }
                }
            }
        }
        _ => reasons.push(format!(
            "it no longer names its record's repository `{}`",
            record.repository
        )),
    }
    let since = recorded - overlap;
    for comment in &open.activity {
        let Some(at) = instant(&comment.updated_at) else {
            continue;
        };
        if at > recorded {
            reasons.push(format!(
                "comment {} was made or edited at {}, after its record",
                comment.id, comment.updated_at
            ));
        } else if at > since {
            match record
                .overlap_comments
                .iter()
                .find(|held| held.id == comment.id)
            {
                None => reasons.push(format!(
                    "comment {}, of {} inside the overlap before its record, is not one its record verified",
                    comment.id, comment.updated_at
                )),
                Some(held) if instant(&held.edited_at) != Some(at) => reasons.push(format!(
                    "comment {} was edited at {}, and its record verified it as of {}",
                    comment.id, comment.updated_at, held.edited_at
                )),
                Some(_) => {}
            }
        }
    }
    Ok(reasons)
}

/// Every open ticket of the listed boards as prepare reads them: the groomable ones, each
/// with its board, in board order then by id, and each board's counts.
struct Listed {
    boards: Boards,
    items: Vec<StoreItem>,
    counts: Vec<SourceCount>,
}

/// Give `item` the repository its follow-up record names when the store holds none for it: a
/// ticket filed before the store kept repositories names its own only there.
fn name_repository(groom: &Groom<'_>, item: &mut StoreItem) {
    if !item.repositories.is_empty() {
        return;
    }
    if let Some(repository) = item
        .metadata
        .get(&groom.follow_up_key())
        .and_then(|record| record.get("repository"))
        .and_then(serde_json::Value::as_str)
        .filter(|repository| is_repository(repository))
    {
        item.repositories.push(repository.to_owned());
    }
}

/// List each board's open tickets, one listing per board, keeping on a shared board only the
/// tickets holding the follow-up record.
fn list(groom: &Groom<'_>, store: &Store, statuses: &[String]) -> Result<Listed, Error> {
    let boards = Boards::of(groom.config, store);
    let filed = groom.follow_up_key();
    let mut items = Vec::new();
    let mut counts = Vec::new();
    for board in boards.listed() {
        let mut listed = store.list(board, statuses)?;
        listed.retain(|item| OPEN_CATEGORIES.contains(&item.status.category.as_str()));
        listed.sort_by(|one, other| one.id.cmp(&other.id));
        listed.dedup_by(|one, other| one.id == other.id);
        for item in &mut listed {
            name_repository(groom, item);
        }
        let open = listed.len();
        if boards.is_shared(board) {
            listed.retain(|item| item.metadata.contains_key(&filed));
        }
        counts.push(SourceCount {
            source: board.clone(),
            open,
            not_filed: open - listed.len(),
            selected: 0,
        });
        items.extend(listed);
    }
    Ok(Listed {
        boards,
        items,
        counts,
    })
}

/// Run `groom prepare`.
///
/// # Errors
///
/// A refused shard size, the store's refusal, a repository that cannot be fetched, or a batch
/// that cannot be written.
#[allow(
    clippy::too_many_lines,
    reason = "one pass: list each board, read its comments, fetch, select, shard and write"
)]
pub fn run(settings: &Settings, args: GroomPrepareArgs) -> Result<GroomPrepared, Error> {
    let groom = Groom::new(settings)?;
    let config = groom.config;
    let shard_size = args.shard_size.unwrap_or(config.groom.shard_size);
    if shard_size == 0 {
        return Err(Error::Refused(
            "`--shard-size` is 0: a shard holds at least one ticket".to_owned(),
        ));
    }
    let overlap = Duration::seconds(
        i64::try_from(config.groom.comment_overlap_seconds).unwrap_or(i64::MAX / 2_000_000),
    );
    let max_age =
        Duration::days(i64::try_from(config.groom.max_age_days).unwrap_or(i64::MAX / 100_000_000));
    let destination = &config.destination;
    let key = record_key(&config.namespace);
    let store = groom.store()?;
    let statuses: Vec<String> = OPEN_CATEGORIES.iter().map(|&one| one.to_owned()).collect();

    let Listed {
        boards,
        items,
        mut counts,
    } = list(&groom, &store, &statuses)?;

    let records: Vec<Option<Result<GroomRecord, String>>> = items
        .iter()
        .map(|item| {
            item.metadata
                .get(&key)
                .map(|value| GroomRecord::from_value(value).map_err(|error| error.to_string()))
        })
        .collect();

    // The comment read begins: every record this batch publishes says it was verified now.
    let verified_at = Utc::now();
    let earliest = records
        .iter()
        .filter_map(|record| record.as_ref()?.as_ref().ok())
        .filter_map(|record| instant(&record.verified_at))
        .min()
        .map_or(verified_at, |earliest| earliest.min(verified_at));
    let start = (earliest - overlap).max(verified_at - max_age - overlap);
    let mut listings = Vec::new();
    for board in boards.listed() {
        listings.push(store.comments_since(
            board,
            &start,
            &Narrowing {
                statuses: statuses.clone(),
                ..Narrowing::default()
            },
        )?);
    }
    let marker = grooming_marker(&config.namespace);
    let mut activity: BTreeMap<&str, Vec<&ListedComment>> = BTreeMap::new();
    for comment in listings.iter().flat_map(|listing| &listing.comments) {
        if !marker.is_match(&comment.body) {
            activity
                .entry(comment.item.as_str())
                .or_default()
                .push(comment);
        }
    }

    // Expiry, decided where the window covers a ticket's record; any other ticket holding an
    // evidence record is selected, and decided from the batched read's whole comment list.
    let expire = config
        .groom
        .expire_after_days
        .map(|days| Duration::days(i64::try_from(days).unwrap_or(i64::MAX / 100_000_000)));
    let evidence = evidence_key(&config.namespace);
    let filed = groom.follow_up_key();
    let mut expiries: Vec<ExpiringTicket> = Vec::new();
    let mut deferred: Vec<String> = Vec::new();
    let mut uncovered: Vec<usize> = Vec::new();
    if let Some(after) = expire {
        let due = verified_at - after;
        for (at, item) in items.iter().enumerate() {
            if !item.metadata.contains_key(&filed) {
                continue;
            }
            let Some(held) = item
                .metadata
                .get(&evidence)
                .and_then(|value| EvidenceRecord::from_value(value).ok())
            else {
                continue;
            };
            let covered = records[at]
                .as_ref()
                .and_then(|record| record.as_ref().ok())
                .and_then(|record| instant(&record.verified_at))
                .is_some_and(|recorded| recorded - overlap >= start);
            if covered {
                let listed = activity
                    .get(item.id.as_str())
                    .into_iter()
                    .flatten()
                    .map(|comment| (comment.body.as_str(), Some(comment.updated_at.as_str())));
                let latest = latest_of(&groom, item, &verified_at, listed).max(held.at());
                if let Some(latest) = latest.filter(|latest| *latest < due) {
                    expiries.push(expiring(
                        &groom,
                        item,
                        &latest,
                        "its evidence record and the comments made or edited since its groom record",
                    ));
                }
            } else if args.dry_run {
                deferred.push(item.id.clone());
            } else {
                uncovered.push(at);
            }
        }
    }

    let named: BTreeSet<&str> = items
        .iter()
        .flat_map(|item| item.repositories.iter().map(String::as_str))
        // A repository is a path under the clones and part of a URL: only `host/owner/name`.
        .filter(|repository| is_repository(repository))
        .collect();
    // A dry run writes nothing: its clones are made in temporary storage, removed when the
    // verb returns, and the configured clones are neither created nor fetched.
    let scratch = if args.dry_run {
        Some(git::Scratch::new(settings.environment())?)
    } else {
        None
    };
    let clones = scratch
        .as_ref()
        .map_or_else(|| groom.clones(), |scratch| scratch.path().to_path_buf());
    let mut fetched: BTreeMap<String, FetchedRepository> = BTreeMap::new();
    for repository in named {
        let clone = git::clone_path(&clones, repository);
        let commit = if scratch.is_some() {
            git::fetch_temporary(groom.git(), repository, &clone)?
        } else {
            git::fetch(groom.git(), repository, &clone)?
        };
        fetched.insert(
            repository.to_owned(),
            FetchedRepository {
                repository: repository.to_owned(),
                clone: clone.display().to_string(),
                commit,
            },
        );
    }

    let mut why: Vec<Vec<String>> = Vec::new();
    for (item, record) in items.iter().zip(&records) {
        let open = Open {
            item,
            record: record.as_ref(),
            activity: activity.get(item.id.as_str()).cloned().unwrap_or_default(),
        };
        why.push(reasons(
            groom.git(),
            &open,
            &fetched,
            &verified_at,
            overlap,
            max_age,
            args.full,
        )?);
    }
    // A cause whose every symptom has closed, then the host's own selection: each only adds.
    let kinds: Vec<String> = items
        .iter()
        .map(|item| select::kind_of(&groom, item))
        .collect();
    let rechecked = select::symptoms_closed(&groom, &store, &boards, &items, &records, &kinds)?;
    for (at, item) in items.iter().enumerate() {
        if let Some((reasons, _)) = rechecked.get(&item.id) {
            why[at].extend(reasons.iter().cloned());
        }
    }
    let batch = format!("groom-{}", verified_at.format("%Y%m%dT%H%M%S%3fZ"));
    let named_candidates = select::Hook {
        groom: &groom,
        boards: &boards,
        batch: &batch,
        items: &items,
        records: &records,
        kinds: &kinds,
        fetched: &fetched,
    }
    .run(&mut why)?;
    let chosen: Vec<usize> = (0..items.len()).filter(|at| !why[*at].is_empty()).collect();
    for count in &mut counts {
        count.selected = chosen
            .iter()
            .filter(|at| source_of(&items[**at].id) == count.source)
            .count();
    }

    // One batched read of the selected tickets and the hook's reopen candidates, with their
    // comments; a dry run reads only the candidates, without comments, to settle them.
    let directory = groom.batch(&batch);
    let candidate_ids: Vec<String> = named_candidates.iter().map(|(id, _)| id.clone()).collect();
    let reading: Vec<String> = if args.dry_run {
        candidate_ids.clone()
    } else {
        chosen
            .iter()
            .map(|at| items[*at].id.clone())
            .chain(candidate_ids.iter().cloned())
            .collect()
    };
    if !args.dry_run && !reading.is_empty() && directory.exists() {
        // Two passes in one millisecond would share a batch id; this guard keeps the second
        // from writing into the first's batch. Untested: provoking it needs two processes
        // started in the same millisecond, a flaky race to stage for one line that refuses.
        return Err(Error::Failed(format!(
            "{}: the batch {batch} already exists; next: run `groom prepare` again",
            directory.display()
        )));
    }
    let read = if reading.is_empty() {
        Vec::new()
    } else {
        store.read(&reading, !args.dry_run)?
    };
    let mut comments: BTreeMap<String, Vec<StoreComment>> = BTreeMap::new();
    let mut candidates: Vec<(StoreItem, String)> = Vec::new();
    for (id, one) in reading.iter().zip(read) {
        comments.insert(id.clone(), one.comments.clone().unwrap_or_default());
        let Some((_, reason)) = named_candidates.iter().find(|(named, _)| named == id) else {
            continue;
        };
        let mut item = candidate(&groom, &boards, id, one.item)?;
        name_repository(&groom, &mut item);
        candidates.push((item, reason.clone()));
    }
    // Each uncovered ticket holding an evidence record, decided from its whole comment list.
    if let Some(after) = expire {
        let due = verified_at - after;
        for at in uncovered {
            let item = &items[at];
            let Some(read) = comments.get(&item.id) else {
                continue;
            };
            let whole = read
                .iter()
                .map(|comment| (comment.body.as_str(), comment.last_changed.as_deref()));
            if let Some(latest) =
                latest_of(&groom, item, &verified_at, whole).filter(|latest| *latest < due)
            {
                expiries.push(expiring(&groom, item, &latest, "its whole comment list"));
            }
        }
    }
    let expired_ids: BTreeSet<String> = expiries.iter().map(|one| one.ticket.clone()).collect();
    // A listed open ticket whose expiry record names no reopen is marked reopened now.
    let expiry = expiry_key(&config.namespace);
    let open_expired: Vec<OpenExpired> = items
        .iter()
        .filter(|item| !expired_ids.contains(&item.id))
        .filter_map(|item| {
            let record = ExpiryRecord::from_value(item.metadata.get(&expiry)?).ok()?;
            record.reopened_at.is_none().then(|| OpenExpired {
                ticket: item.id.clone(),
                version: item.version.clone(),
                record: record.reopened(&verified_at),
            })
        })
        .collect();

    // A candidate's repositories are fetched too, so its verdict's commit can be verified.
    for (item, _) in &candidates {
        for repository in item.repositories.iter().filter(|one| is_repository(one)) {
            if fetched.contains_key(repository) {
                continue;
            }
            let clone = git::clone_path(&clones, repository);
            let commit = if scratch.is_some() {
                git::fetch_temporary(groom.git(), repository, &clone)?
            } else {
                git::fetch(groom.git(), repository, &clone)?
            };
            fetched.insert(
                repository.clone(),
                FetchedRepository {
                    repository: repository.clone(),
                    clone: clone.display().to_string(),
                    commit,
                },
            );
        }
    }

    // Each selected ticket and candidate, with its reasons and kind; an expiring ticket goes to
    // no agent.
    let mut selected: Vec<Chosen<'_>> = chosen
        .iter()
        .filter(|at| !expired_ids.contains(&items[**at].id))
        .map(|at| Chosen {
            item: &items[*at],
            reasons: why[*at].clone(),
            kind: kinds[*at].clone(),
            candidate: false,
        })
        .collect();
    for (item, reason) in &candidates {
        selected.push(Chosen {
            item,
            reasons: vec![reason.clone()],
            kind: select::kind_of(&groom, item),
            candidate: true,
        });
    }

    // Each kind's fix check, once per selected ticket of the kind; a dry run lists them only.
    let checked_at = stamp(&Utc::now());
    let mut planned_checks: Vec<fix_check::Planned> = Vec::new();
    let mut answers: BTreeMap<String, FixCheckRecord> = BTreeMap::new();
    for one in &selected {
        let Some(argv) = fix_check::command_of(&groom, &one.kind) else {
            continue;
        };
        let Some(repository) = fix_check::repository_of(one.item, &fetched) else {
            answers.insert(
                one.item.id.clone(),
                FixCheckRecord {
                    schema_version: FIX_CHECK_SCHEMA_VERSION,
                    ticket: one.item.id.clone(),
                    repository: one.item.repositories.first().cloned().unwrap_or_default(),
                    commit: String::new(),
                    outcome: FixOutcome::CannotTell,
                    evidence:
                        "it names no repository prepare fetched, so its fix check was not run"
                            .to_owned(),
                    checked_at: checked_at.clone(),
                },
            );
            continue;
        };
        planned_checks.push(fix_check::Planned {
            ticket: one.item.id.clone(),
            kind: one.kind.clone(),
            repository: repository.repository.clone(),
        });
        if args.dry_run {
            continue;
        }
        let request = FixCheckRequest {
            schema_version: FIX_CHECK_SCHEMA_VERSION,
            batch: batch.clone(),
            ticket: one.item.id.clone(),
            kind: one.kind.clone(),
            repository: repository.repository.clone(),
            commit: repository.commit.clone(),
            clone: repository.clone.clone(),
        };
        answers.insert(
            one.item.id.clone(),
            fix_check::run(&groom, argv, &request, &checked_at),
        );
    }
    let checks_decide = |one: &Chosen<'_>| {
        fix_check::command_of(&groom, &one.kind).is_some()
            && (one.candidate
                || answers
                    .get(&one.item.id)
                    .is_some_and(|answer| answer.outcome == FixOutcome::Fixed))
    };
    // A ticket whose fix check decides it is asked of no agent: it is in no shard or snapshot.
    let decided: BTreeSet<String> = selected
        .iter()
        .filter(|one| checks_decide(one))
        .map(|one| one.item.id.clone())
        .collect();

    let groups = boards.groups();
    let snapshot_of = |board: &str| {
        directory
            .join(super::snapshot_file(
                &boards.board_group(board),
                groups.len(),
            ))
            .display()
            .to_string()
    };
    // Each shard holds the tickets of one board, the boards in their listed order.
    let mut shards: Vec<Shard> = Vec::new();
    for board in boards.listed() {
        let of_board: Vec<&Chosen<'_>> = selected
            .iter()
            .filter(|one| source_of(&one.item.id) == board && !decided.contains(&one.item.id))
            .collect();
        for chunk in of_board.chunks(shard_size) {
            let shard = format!("{batch}-{}", shards.len() + 1);
            shards.push(Shard {
                task: directory.join(&shard).join(TASK).display().to_string(),
                verdicts: directory.join(&shard).join(VERDICTS).display().to_string(),
                shard,
                source: board.clone(),
                snapshot: snapshot_of(board),
                tickets: chunk.iter().map(|one| one.item.id.clone()).collect(),
            });
        }
    }
    let protected = chosen
        .iter()
        .filter(|at| {
            let item = &items[**at];
            groom.protection_on(source_of(&item.id), &item.status.category) == Protection::Claimed
        })
        .count();

    if !args.dry_run && (!selected.is_empty() || !expiries.is_empty()) {
        let sharded: Vec<String> = shards.iter().flat_map(|one| one.tickets.clone()).collect();
        let edges = edges(&groom, &store, &kinds, &selected, &sharded)?;
        let listed_boards: Vec<GroomBoard> = boards
            .listed()
            .iter()
            .map(|board| GroomBoard {
                source: board.clone(),
                group: boards.board_group(board).key(),
                snapshot: snapshot_of(board),
            })
            .collect();
        let written = Written {
            groom: &groom,
            batch: &batch,
            verified_at: &verified_at,
            overlap,
            items: &items,
            kinds: &kinds,
            boards: &listed_boards,
            selected: &selected,
            activity: &activity,
            fetched: &fetched,
            comments: &comments,
            marker: &marker,
            rechecked: &rechecked,
            answers: &answers,
            decided: &decided,
            edges: &edges,
            expiring: &expiries,
            open_expired: &open_expired,
            evidence: expire.is_some().then_some(evidence.as_str()),
        };
        written.write(&shards)?;
    }

    Ok(GroomPrepared {
        schema_version: BATCH_SCHEMA_VERSION,
        batch,
        destination: destination.clone(),
        selected: chosen.len(),
        unchanged: items.len() - chosen.len(),
        protected,
        candidates: candidates.len(),
        sources: counts,
        shards: shards
            .into_iter()
            .map(|shard| GroomShard {
                tickets: shard.tickets.len(),
                shard: shard.shard,
                task: PathBuf::from(shard.task),
                verdicts: PathBuf::from(shard.verdicts),
            })
            .collect(),
        fix_checks: planned_checks,
        expiring: expiries.len(),
        expiry_unread: deferred,
        store_operations: store.operations(),
        governed: crate::api::Governed::of(&store),
    })
}

/// One ticket prepare selected — an open one, or a closed one the selection hook named — with
/// why, and its kind.
struct Chosen<'a> {
    item: &'a StoreItem,
    reasons: Vec<String>,
    kind: String,
    candidate: bool,
}

/// The closed ticket `id` the selection hook named, as prepare's batched read found it: a
/// reopen candidate, or the pass's refusal.
fn candidate(
    groom: &Groom<'_>,
    boards: &Boards,
    id: &str,
    item: Option<StoreItem>,
) -> Result<StoreItem, Error> {
    let group = boards.item_group(id).key();
    let refuse =
        |why: &str| select::refused_candidate(groom, &select::not_groomable(id, &group, why));
    let Some(item) = item else {
        return Err(refuse(": the store holds no such ticket"));
    };
    if OPEN_CATEGORIES.contains(&item.status.category.as_str()) {
        return Err(refuse(
            ": it is open and holds no follow-up record, which grooming acts on alone there",
        ));
    }
    if boards.is_shared(source_of(id)) && !item.metadata.contains_key(&groom.follow_up_key()) {
        return Err(refuse(
            ": it is closed and holds no follow-up record, which grooming acts on alone on a shared board",
        ));
    }
    Ok(item)
}

/// The edges each selected ticket a shard holds already has, as their `from`, of each relation
/// an agent decides: read in one `task relations` call, made only when such a relation joins
/// two kinds grooming reads.
fn edges(
    groom: &Groom<'_>,
    store: &Store,
    kinds: &[String],
    selected: &[Chosen<'_>],
    sharded: &[String],
) -> Result<BTreeMap<String, Vec<HeldEdge>>, Error> {
    let read: BTreeSet<&str> = kinds.iter().map(String::as_str).collect();
    let relations: Vec<&crate::config::Relation> = groom
        .config
        .relations
        .iter()
        .filter(|relation| {
            relation.decided_by == DecidedBy::Agent
                && read.contains(relation.from.as_str())
                && read.contains(relation.to.as_str())
        })
        .collect();
    let ids: Vec<String> = selected
        .iter()
        .filter(|one| !one.candidate && sharded.contains(&one.item.id))
        .filter(|one| relations.iter().any(|relation| relation.from == one.kind))
        .map(|one| one.item.id.clone())
        .collect();
    if relations.is_empty() || ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut found = BTreeMap::new();
    for held in store.relations(&ids)? {
        let Some(one) = selected.iter().find(|one| one.item.id == held.item) else {
            continue;
        };
        let mut edges = Vec::new();
        for relation in relations
            .iter()
            .filter(|relation| relation.from == one.kind)
        {
            match relation.store {
                RelationStore::Parent => edges.extend(held.parent.iter().map(|to| HeldEdge {
                    relation: relation.name.clone(),
                    to: to.clone(),
                })),
                RelationStore::Link => edges.extend(
                    held.links
                        .iter()
                        .filter(|link| link.outgoing && link.link_type == relation.name)
                        .map(|link| HeldEdge {
                            relation: relation.name.clone(),
                            to: link.other.clone(),
                        }),
                ),
            }
        }
        found.insert(held.item.clone(), edges);
    }
    Ok(found)
}

/// What a batch is written from.
struct Written<'a> {
    groom: &'a Groom<'a>,
    batch: &'a str,
    verified_at: &'a DateTime<Utc>,
    overlap: Duration,
    items: &'a [StoreItem],
    kinds: &'a [String],
    boards: &'a [GroomBoard],
    selected: &'a [Chosen<'a>],
    activity: &'a BTreeMap<&'a str, Vec<&'a ListedComment>>,
    fetched: &'a BTreeMap<String, FetchedRepository>,
    comments: &'a BTreeMap<String, Vec<StoreComment>>,
    marker: &'a Regex,
    rechecked: &'a BTreeMap<String, (Vec<String>, select::Symptoms)>,
    answers: &'a BTreeMap<String, FixCheckRecord>,
    decided: &'a BTreeSet<String>,
    edges: &'a BTreeMap<String, Vec<HeldEdge>>,
    expiring: &'a [ExpiringTicket],
    open_expired: &'a [OpenExpired],
    /// The evidence record's key under `groom.expire_after_days`, else `None`: every verified
    /// ticket's write carries one then, and otherwise only one already holding one.
    evidence: Option<&'a str>,
}

/// The declared fields of `item`'s follow-up record, each as text.
fn fields_of(groom: &Groom<'_>, item: &StoreItem) -> BTreeMap<String, String> {
    item.metadata
        .get(&groom.follow_up_key())
        .and_then(|record| record.get("fields"))
        .and_then(Value::as_object)
        .map(|fields| {
            fields
                .iter()
                .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

impl Written<'_> {
    fn write(&self, shards: &[Shard]) -> Result<(), Error> {
        let groom = self.groom;
        let directory = groom.batch(self.batch);
        let held = |item: &StoreItem| HeldStatus {
            category: item.status.category.clone(),
            name: item.status.name.clone(),
        };
        // One snapshot per board group, holding only the groomable tickets of its boards; a
        // ticket its fix check decides is asked of no agent, so it is in none.
        let mut snapshots: Vec<(&str, GroomSnapshot)> = Vec::new();
        for board in self.boards {
            let at = match snapshots
                .iter()
                .position(|(path, _)| *path == board.snapshot)
            {
                Some(at) => at,
                None => {
                    snapshots.push((
                        &board.snapshot,
                        GroomSnapshot {
                            schema_version: BATCH_SCHEMA_VERSION,
                            batch: self.batch.to_owned(),
                            group: board.group.clone(),
                            sources: Vec::new(),
                            tickets: Vec::new(),
                        },
                    ));
                    snapshots.len() - 1
                }
            };
            let snapshot = &mut snapshots[at].1;
            snapshot.sources.push(board.source.clone());
            snapshot.tickets.extend(
                self.items
                    .iter()
                    .zip(self.kinds)
                    .filter(|(item, _)| {
                        source_of(&item.id) == board.source
                            && !self.decided.contains(&item.id)
                            && !self.expiring.iter().any(|one| one.ticket == item.id)
                    })
                    .map(|(item, kind)| SnapshotTicket {
                        ticket: item.id.clone(),
                        title: item.title.clone(),
                        status: held(item),
                        url: item.url.clone(),
                        repositories: item.repositories.clone(),
                        created_at: item.created_at.clone(),
                        content: item.content.clone(),
                        kind: kind.clone(),
                        fields: fields_of(groom, item),
                    }),
            );
        }
        let since = *self.verified_at - self.overlap;
        let namespace = &groom.config.namespace;
        let selected: Vec<SelectedTicket> = self
            .selected
            .iter()
            .map(|one| {
                let item = one.item;
                let comments = self.comments.get(&item.id).map_or(&[][..], Vec::as_slice);
                let reopen = one.candidate.then(|| {
                    let record = item
                        .metadata
                        .get(&record_key(namespace))
                        .and_then(|value| GroomRecord::from_value(value).ok());
                    ReopenCandidate {
                        groomed: reopen::groomed(record.as_ref()),
                        person_acted: record
                            .as_ref()
                            .filter(|record| reopen::groomed(Some(record)))
                            .and_then(|record| reopen::person_acted(groom, item, record, comments)),
                        record,
                    }
                });
                SelectedTicket {
                    ticket: item.id.clone(),
                    title: item.title.clone(),
                    status: held(item),
                    protection: groom.protection_on(source_of(&item.id), &item.status.category),
                    repositories: item.repositories.clone(),
                    created_at: item.created_at.clone(),
                    content_digest: content_digest(&item.title, &item.content),
                    overlap_comments: self
                        .activity
                        .get(item.id.as_str())
                        .into_iter()
                        .flatten()
                        .filter(|comment| {
                            instant(&comment.updated_at)
                                .is_some_and(|at| at > since && at <= *self.verified_at)
                        })
                        .map(|comment| OverlapComment {
                            id: comment.id.clone(),
                            edited_at: comment.updated_at.clone(),
                        })
                        .collect(),
                    reasons: one.reasons.clone(),
                    kind: one.kind.clone(),
                    url: item.url.clone(),
                    fix_check: self.answers.contains_key(&item.id),
                    reopen,
                    edges: self.edges.get(&item.id).cloned().unwrap_or_default(),
                    evidence_posted: comments
                        .iter()
                        .filter_map(|comment| markers::owner(&comment.body, namespace)?.evidence)
                        .collect(),
                    evidence_at: self.evidence_at(item, comments),
                }
            })
            .collect();
        let record = GroomBatch {
            schema_version: BATCH_SCHEMA_VERSION,
            batch: self.batch.to_owned(),
            destination: groom.config.destination.clone(),
            boards: self.boards.to_vec(),
            namespace: groom.config.namespace.clone(),
            verified_at: stamp(self.verified_at),
            repositories: self.fetched.values().cloned().collect(),
            open: self
                .items
                .iter()
                .map(|item| {
                    (
                        item.id.clone(),
                        groom.protection_on(source_of(&item.id), &item.status.category),
                    )
                })
                .collect(),
            selected,
            shards: shards.to_vec(),
            expiring: self.expiring.to_vec(),
            open_expired: self.open_expired.to_vec(),
        };
        let persona = self.persona()?;
        for (path, snapshot) in &snapshots {
            work::write_text(std::path::Path::new(path), &render(snapshot))?;
        }
        for shard in shards {
            let task = self.task(shard, &record, &persona)?;
            work::write_text(&PathBuf::from(&shard.task), &task)?;
        }
        if !self.answers.is_empty() {
            let lines: String = self.answers.values().map(FixCheckRecord::render).collect();
            work::write_text(&directory.join(fix_check::FIX_CHECKS), &lines)?;
        }
        work::write_text(&directory.join(BATCH_RECORD), &render(&record))?;
        Ok(())
    }

    /// The latest evidence `item`'s `groom` record's write carries as its evidence record, from
    /// its whole comment list `comments`: under `groom.expire_after_days`, or where it already
    /// holds one.
    fn evidence_at(&self, item: &StoreItem, comments: &[StoreComment]) -> Option<String> {
        let key = evidence_key(&self.groom.config.namespace);
        if self.evidence.is_none() && !item.metadata.contains_key(&key) {
            return None;
        }
        let whole = comments
            .iter()
            .map(|comment| (comment.body.as_str(), comment.last_changed.as_deref()));
        latest_of(self.groom, item, self.verified_at, whole).map(|at| stamp(&at))
    }

    fn persona(&self) -> Result<Value, Error> {
        let located = Located::of(&self.groom.config.groom.persona, |path| {
            self.groom.settings.path("groom", path)
        });
        let text = template::text(&located)?;
        serde_saphyr::from_str::<Value>(&text).map_err(|error| {
            Error::Refused(format!(
                "the persona {}: is not YAML: {error}",
                self.groom.config.groom.persona
            ))
        })
    }

    fn task(&self, shard: &Shard, record: &GroomBatch, persona: &Value) -> Result<String, Error> {
        let tickets: Vec<Value> = shard
            .tickets
            .iter()
            .filter_map(|id| {
                let selected = record.selected.iter().find(|one| &one.ticket == id)?;
                let item = self.selected.iter().find(|one| &one.item.id == id)?.item;
                let comments: Vec<&StoreComment> = self
                    .comments
                    .get(id)
                    .into_iter()
                    .flatten()
                    .filter(|comment| !self.marker.is_match(&comment.body))
                    .collect();
                let symptoms = self
                    .rechecked
                    .get(id)
                    .map(|(_, symptoms)| symptoms.clone())
                    .unwrap_or_default();
                // A fix check's answer reaches only its own ticket's entry.
                let fix_check = self.answers.get(id).map(|answer| {
                    json!({
                        "outcome": answer.outcome.as_str(),
                        "evidence": answer.evidence,
                        "repository": answer.repository,
                        "commit": answer.commit,
                    })
                });
                let reopen = selected.reopen.as_ref().map(|candidate| {
                    json!({
                        "groomed": candidate.groomed,
                        "may_reopen": reopen::may_reopen(self.groom.config, candidate),
                        "closed_by": candidate.record.as_ref().map(|one| one.batch.clone()),
                        "closed_as": candidate.record.as_ref().map(|one| one.verdict.as_str()),
                        "person_acted": candidate.person_acted,
                    })
                });
                Some(json!({
                    "ticket": id,
                    "title": item.title,
                    "url": item.url,
                    "status": selected.status,
                    "protection": selected.protection,
                    "kind": selected.kind,
                    "repositories": item.repositories,
                    "reasons": selected.reasons,
                    "content": item.content,
                    "comments": comments,
                    "symptoms": symptoms.shown,
                    "symptoms_hidden": symptoms.hidden,
                    "fix_check": fix_check,
                    "reopen": reopen,
                    "edges": selected.edges,
                }))
            })
            .collect();
        let named: BTreeSet<&str> = self
            .selected
            .iter()
            .filter(|one| shard.tickets.contains(&one.item.id))
            .flat_map(|one| one.item.repositories.iter().map(String::as_str))
            .collect();
        let repositories: Vec<&FetchedRepository> = named
            .into_iter()
            .filter_map(|repository| self.fetched.get(repository))
            .collect();
        let config = self.groom.config;
        let kinds: Vec<Value> = config
            .kinds
            .iter()
            .map(|kind| {
                json!({
                    "name": kind.name,
                    "description": kind.description,
                    "duplicates": kind.duplicates.same(),
                    "fix_check": kind.fix_check.is_some(),
                })
            })
            .collect();
        let relations: Vec<Value> = config
            .relations
            .iter()
            .filter(|relation| relation.decided_by == DecidedBy::Agent)
            .map(|relation| {
                json!({
                    "name": relation.name,
                    "from": relation.from,
                    "to": relation.to,
                    "cardinality": relation.cardinality,
                    "store": relation.store,
                })
            })
            .collect();
        let located = Located::of(&self.groom.config.groom.task_template, |path| {
            self.groom.settings.path("groom", path)
        });
        Ok(template::render(
            &located,
            &json!({
                "batch": self.batch,
                "shard": shard.shard,
                "destination": self.groom.config.destination,
                "board": shard.source,
                "namespace": self.groom.config.namespace,
                "verdicts": shard.verdicts,
                "snapshot": shard.snapshot,
                "persona": persona,
                "repositories": repositories,
                "tickets": tickets,
                "kinds": kinds,
                "relations": relations,
            }),
        )?)
    }
}
