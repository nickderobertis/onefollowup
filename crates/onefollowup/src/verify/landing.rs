//! Which of a batch's recorded writes stand where: what `publish` resumes and what `settle`
//! closes out, decided once for both.
//!
//! A write is open while its publish record is: not yet settled, or — a record an earlier
//! release marked settled — while `pending.json` still holds the write as `unknown` for the
//! batch. An open write's latest answering receipt says how it stands; a write no receipt
//! confirms is read back from the destination, in one batched read, and found there, found
//! missing, or not settled either way when the read failed or its answer was incomplete.

use indexmap::IndexMap;
use serde_json::Value;

use crate::api::StagedOp;
use crate::error::Error;
use crate::formats::Versioned as _;
use crate::formats::markers;
use crate::formats::outbox::StagedWrite;
use crate::formats::pending::{Pending, PendingEntry, PendingState, PendingWrite};
use crate::formats::receipts::{
    AssignAction, BOUNDARY_REFUSED, BoundaryDetail, CopyAction, HELD_TO_BOARD, Outcome, Receipt,
    ReceiptError, ReceiptJournal,
};
use crate::formats::ticket::TicketRecord;
use crate::store::{Search, Store, StoreItem};
use crate::verify::context::Batch;
use crate::verify::decide::Bound;
use crate::verify::ticket;
use crate::work;

/// One open write of a publish record, and the latest receipt answering it.
#[derive(Debug, Clone)]
pub struct Recorded {
    /// Its publish record's position in the batch state.
    pub publish: usize,
    /// Its position in that record's writes.
    pub index: usize,
    /// The write.
    pub write: StagedWrite,
    /// The latest receipt answering it, past its record's `journal_from`.
    pub receipt: Option<Receipt>,
    /// Its copy's recorded digest.
    pub digest: Option<String>,
    /// Its digest as the passing `check` that held it computed it, where its record says.
    pub checked: Option<String>,
    /// Its ticket's drafts-source item, for a copy.
    pub ticket_item: Option<String>,
    /// Whether its record was marked settled by an earlier release, the write left `unknown`.
    pub legacy: bool,
}

/// How a write stands by its receipt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    /// Its answer confirmed it landed.
    Confirmed,
    /// It wrote nothing on purpose (skipped as unchanged).
    Nothing,
    /// It was refused or withheld for its own item: it did not land, and resending it would
    /// be refused again.
    Refused {
        /// The refusal's kind.
        kind: String,
        /// Its message.
        message: String,
        /// The item it was for.
        card: Option<String>,
    },
    /// The store refused the whole call it rode in: nothing of it was written.
    StoreRefused {
        /// The store's refusal.
        message: String,
    },
    /// The public boundary refused its text where it lands: nothing of it was written, and it
    /// awaits a rewrite, sent only once a passing `check` holds the rewritten write staged.
    AwaitingRewrite {
        /// Where it was refused, as recorded; `None` for a refusal an earlier release recorded,
        /// which named nothing more than its message.
        detail: Option<BoundaryDetail>,
        /// The refusal's message.
        message: String,
    },
    /// It was withheld because the board's fields did not let this host write its item then —
    /// reassigned away, or awaiting the takeover: nothing of it was written, and the next
    /// publish holds it to the board again and sends it once they do.
    HeldToBoard {
        /// Why, as recorded.
        message: String,
        /// The item it was for.
        card: Option<String>,
    },
    /// Nothing confirmed it: it is read back.
    Unconfirmed,
}

/// What reading a write back found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Landing {
    /// It is on the destination; a copy's card and version as read.
    Landed {
        /// The copy's card.
        card: Option<String>,
        /// The card's version.
        version: Option<String>,
    },
    /// The destination answered, and does not hold it.
    Missing,
    /// The read failed, or its answer was incomplete: it may or may not have landed.
    Inconclusive(String),
}

/// What `kind` names: a refusal of the whole call, which a resend may get past.
fn store_refused(kind: &str) -> bool {
    kind == "store-refused"
}

/// Whether `message` is onetaskgraph's refusal of a write for a private repository's term at a
/// destination not declared private — what 0.16.0 recorded, as the write's own error, for a
/// comment the boundary refused.
#[must_use]
pub fn boundary_message(message: &str) -> bool {
    message.contains("which is not verified private")
        && message.contains("carries a term of a private repository")
}

/// Whether `error` records a write the public boundary refused for its own text: this
/// release's [`BOUNDARY_REFUSED`] record, or an earlier release's per-write error carrying the
/// boundary's refusal.
fn boundary_refused(error: &ReceiptError) -> bool {
    error.kind == BOUNDARY_REFUSED
        || (!store_refused(&error.kind) && boundary_message(&error.message))
}

/// How `recorded` stands by its receipt.
#[must_use]
pub fn standing(recorded: &Recorded) -> Standing {
    let Some(receipt) = &recorded.receipt else {
        return Standing::Unconfirmed;
    };
    let rewrite = |error: &ReceiptError| Standing::AwaitingRewrite {
        detail: error.boundary.as_deref().cloned(),
        message: error.message.clone(),
    };
    let refused = |kind: &str, message: &str| {
        if HELD_TO_BOARD.contains(&kind) {
            Standing::HeldToBoard {
                message: format!("{kind}: {message}"),
                card: receipt.card.clone(),
            }
        } else if store_refused(kind) {
            Standing::StoreRefused {
                message: message.to_owned(),
            }
        } else {
            Standing::Refused {
                kind: kind.to_owned(),
                message: message.to_owned(),
                card: receipt.card.clone(),
            }
        }
    };
    match &receipt.outcome {
        Outcome::Copy(copy) => match (&copy.error, copy.action) {
            (Some(error), _) if boundary_refused(error) => rewrite(error),
            (Some(error), _) => refused(&error.kind, &error.message),
            (None, CopyAction::SkippedUnchanged) => Standing::Nothing,
            (None, _)
                if copy
                    .result
                    .as_ref()
                    .is_some_and(|result| result.version.is_some()) =>
            {
                Standing::Confirmed
            }
            (None, _) => Standing::Unconfirmed,
        },
        Outcome::Comment(comment) => match &comment.error {
            Some(error) if boundary_refused(error) => rewrite(error),
            Some(error) => refused(&error.kind, &error.message),
            None if comment.id.is_some() => Standing::Confirmed,
            None => Standing::Unconfirmed,
        },
        Outcome::ReEstimate(estimate) => match &estimate.error {
            Some(error) => refused(&error.kind, &error.message),
            None if estimate.writes.iter().any(|write| {
                write
                    .result
                    .as_ref()
                    .is_some_and(|result| result.version.is_some())
            }) =>
            {
                Standing::Confirmed
            }
            None => Standing::Unconfirmed,
        },
        Outcome::Relate(edge) => match &edge.error {
            Some(error) => refused(&error.kind, &error.message),
            None => Standing::Confirmed,
        },
        // A held assignee is a person's own assignment standing, which is what was meant.
        Outcome::Assign(assign) => match &assign.error {
            Some(error) if assign.action == AssignAction::Failed => {
                refused(&error.kind, &error.message)
            }
            _ => Standing::Confirmed,
        },
        // A reopen answers no staged write: it rides its evidence comment, which `publish`
        // weighs it beside, and a reopen answered is never sent again.
        Outcome::Reopen(_) => Standing::Confirmed,
    }
}

/// Whether `receipt` answers `write`.
#[must_use]
pub fn answers(write: &StagedWrite, receipt: &Receipt, ticket_item: Option<&str>) -> bool {
    match (write, &receipt.outcome) {
        (StagedWrite::Copy { ticket, .. }, Outcome::Copy(_)) => {
            receipt.ticket.as_deref() == Some(ticket.as_str())
                || (ticket_item.is_some() && receipt.ticket.as_deref() == ticket_item)
        }
        (
            StagedWrite::Comment {
                item, root_cause, ..
            },
            Outcome::Comment(comment),
        ) => {
            receipt.card.as_deref() == Some(item.as_str())
                && comment.root_cause.as_deref() == Some(root_cause.as_str())
        }
        (StagedWrite::ReEstimate { item, .. }, Outcome::ReEstimate(_)) => {
            receipt.card.as_deref() == Some(item.as_str())
        }
        (StagedWrite::Relate { relation, from, to }, Outcome::Relate(edge)) => {
            !edge.derived && edge.relation == *relation && edge.from == *from && edge.to == *to
        }
        _ => false,
    }
}

/// What a write is, as `pending.json` names it.
#[must_use]
pub fn pending_kind(write: &StagedWrite, withdrawal: bool) -> PendingWrite {
    match write {
        StagedWrite::Copy { .. } if withdrawal => PendingWrite::Withdrawal,
        StagedWrite::Copy { .. } | StagedWrite::Relate { .. } => PendingWrite::TicketCopy,
        StagedWrite::Comment { .. } => PendingWrite::Comment,
        StagedWrite::ReEstimate { .. } => PendingWrite::Priority,
    }
}

/// What a write meant to set, as `pending.json` records it.
#[must_use]
pub fn intended(write: &StagedWrite) -> IndexMap<String, Value> {
    match write {
        StagedWrite::Copy {
            ticket,
            destination,
        } => IndexMap::from([
            ("ticket".to_owned(), Value::from(ticket.as_str())),
            ("destination".to_owned(), Value::from(destination.as_str())),
        ]),
        StagedWrite::Comment {
            root_cause, body, ..
        } => IndexMap::from([
            ("root_cause".to_owned(), Value::from(root_cause.as_str())),
            ("body".to_owned(), Value::from(body.as_str())),
        ]),
        StagedWrite::ReEstimate {
            priority_estimate, ..
        } => IndexMap::from([(
            "priority_estimate".to_owned(),
            serde_json::to_value(priority_estimate).unwrap_or(Value::Null),
        )]),
        StagedWrite::Relate { relation, from, to } => IndexMap::from([
            ("relation".to_owned(), Value::from(relation.as_str())),
            ("from".to_owned(), Value::from(from.as_str())),
            ("to".to_owned(), Value::from(to.as_str())),
        ]),
    }
}

/// The destination item a comment or re-estimate writes.
#[must_use]
pub fn write_item(write: &StagedWrite) -> Option<String> {
    match write {
        StagedWrite::Comment { item, .. } | StagedWrite::ReEstimate { item, .. } => {
            Some(item.clone())
        }
        StagedWrite::Copy { .. } | StagedWrite::Relate { .. } => None,
    }
}

/// The op a write's outcome is reported under.
#[must_use]
pub fn op_of(write: &StagedWrite) -> StagedOp {
    match write {
        StagedWrite::Copy { .. } => StagedOp::Copy,
        StagedWrite::Comment { .. } => StagedOp::Comment,
        StagedWrite::ReEstimate { .. } => StagedOp::ReEstimate,
        StagedWrite::Relate { .. } => StagedOp::Relate,
    }
}

/// A recorded write named by where the batch state holds it.
#[must_use]
pub fn named(recorded: &Recorded) -> String {
    let what = match &recorded.write {
        StagedWrite::Copy { ticket, .. } => format!("the copy of {ticket}"),
        StagedWrite::Comment { item, .. } => format!("the comment on {item}"),
        StagedWrite::ReEstimate { item, .. } => format!("the re-estimate of {item}"),
        StagedWrite::Relate { from, to, .. } => format!("the edge {from} -> {to}"),
    };
    format!(
        "publishes[{}].writes[{}]: {what}",
        recorded.publish, recorded.index
    )
}

/// Whether `entry` is the `unknown` entry an earlier release's settle left for `write` of
/// this batch.
#[must_use]
pub fn leaves_unknown(batch: &Batch<'_>, entry: &PendingEntry, write: &StagedWrite) -> bool {
    entry.batch == batch.batch
        && entry.state == PendingState::Unknown
        && matches!(
            (entry.write, write),
            (
                PendingWrite::TicketCopy | PendingWrite::Withdrawal,
                StagedWrite::Copy { .. }
            ) | (PendingWrite::TicketCopy, StagedWrite::Relate { .. })
                | (PendingWrite::Comment, StagedWrite::Comment { .. })
                | (PendingWrite::Priority, StagedWrite::ReEstimate { .. })
        )
        && entry.intended == intended(write)
        && write_item(write).is_none_or(|item| entry.item == item)
}

/// Whether `entry` is the withheld entry `publish` or `settle` left for `write` of this batch,
/// held to the board's fields.
#[must_use]
pub fn held_to_board(batch: &Batch<'_>, entry: &PendingEntry, write: &StagedWrite) -> bool {
    entry.batch == batch.batch
        && entry.state == PendingState::Withheld
        && entry.error.as_deref().is_some_and(|error| {
            HELD_TO_BOARD
                .iter()
                .any(|kind| error.starts_with(&format!("{kind}: ")))
        })
        && entry.intended == intended(write)
}

/// `pending.json`, or none when it was never written.
///
/// # Errors
///
/// A `pending.json` that does not read.
pub fn pending(batch: &Batch<'_>) -> Result<Pending, Error> {
    Ok(work::read(&batch.work.pending())?.unwrap_or(Pending {
        entries: Vec::new(),
    }))
}

/// Whether the batch's pass is still open: no publish yet, or a publish with an open write.
#[must_use]
pub fn pass_open(
    batch: &Batch<'_>,
    state: &crate::formats::batch::BatchState,
    pending: &Pending,
) -> bool {
    state.publishes.is_empty()
        || state.publishes.iter().any(|publish| {
            !publish.settled
                || publish.writes.iter().any(|write| {
                    pending
                        .entries
                        .iter()
                        .any(|entry| leaves_unknown(batch, entry, write))
                })
        })
}

/// Every open write of the batch's publish records, oldest first, each with the latest
/// receipt past its record's `journal_from` answering it — a receipt answering one write of a
/// record at most.
#[must_use]
pub fn recorded(
    batch: &Batch<'_>,
    state: &crate::formats::batch::BatchState,
    journal: &ReceiptJournal,
    pending: &Pending,
) -> Vec<Recorded> {
    let mut open = Vec::new();
    for (at, publish) in state.publishes.iter().enumerate() {
        let after: Vec<&Receipt> = journal.receipts.iter().skip(publish.journal_from).collect();
        let mut used = vec![false; after.len()];
        for (index, write) in publish.writes.iter().enumerate() {
            let legacy = publish.settled;
            if legacy
                && !pending
                    .entries
                    .iter()
                    .any(|entry| leaves_unknown(batch, entry, write))
            {
                continue;
            }
            // The item this record saved the copy's ticket as, where it recorded one; a record
            // an earlier release wrote names none, and its copy's item is the ticket's own.
            let ticket_item = match write {
                StagedWrite::Copy { ticket, .. } => {
                    publish.saved.get(&index.to_string()).cloned().or_else(|| {
                        batch
                            .ticket_slug(ticket)
                            .and_then(|slug| state.tickets.get(&slug).cloned())
                    })
                }
                _ => None,
            };
            let found = after.iter().enumerate().rposition(|(position, receipt)| {
                !used[position] && answers(write, receipt, ticket_item.as_deref())
            });
            if let Some(position) = found {
                used[position] = true;
            }
            open.push(Recorded {
                publish: at,
                index,
                write: write.clone(),
                receipt: found.map(|position| after[position].clone()),
                digest: publish.digests.get(&index.to_string()).cloned(),
                checked: publish
                    .checked
                    .get(index)
                    .filter(|digest| !digest.is_empty())
                    .cloned(),
                ticket_item,
                legacy,
            });
        }
    }
    // A copy a later record sent again — resent, or its ticket rewritten — is read back as that
    // record sent it, since the latest receipt answering it is that send's.
    for at in 0..open.len() {
        let later = open[at + 1..]
            .iter()
            .rev()
            .find(|one| one.write == open[at].write && one.digest.is_some())
            .and_then(|one| one.digest.clone());
        if let (StagedWrite::Copy { .. }, Some(digest)) = (&open[at].write, later) {
            open[at].digest = Some(digest);
        }
    }
    open
}

/// The item a write no receipt confirmed is read back at: its receipt's card, its own item,
/// or the card its ticket is bound to.
fn read_at(recorded: &Recorded, bound: &Bound) -> Option<String> {
    recorded
        .receipt
        .as_ref()
        .and_then(|receipt| receipt.card.clone())
        .or_else(|| write_item(&recorded.write))
        .or_else(|| {
            recorded
                .ticket_item
                .as_ref()
                .and_then(|item| bound.get(item))
                .map(|(card, _)| card.clone())
        })
}

/// Read back each of `asked` — writes no receipt confirmed — in one read of the items they
/// name and one search by origin per destination for the copies of tickets bound to no card.
/// A read the store refuses leaves what it was to settle inconclusive.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "one read-back: gather the items and origins, read once, judge each write"
)]
pub fn read_back(
    batch: &Batch<'_>,
    store: &Store,
    bound: &Bound,
    asked: &[&Recorded],
) -> Vec<Landing> {
    read_back_reading(batch, store, bound, asked).0
}

/// [`read_back`], and every item its batched read found, by id: what `publish` confirms a
/// reopen whose answer was lost by, at no further request.
pub fn read_back_reading(
    batch: &Batch<'_>,
    store: &Store,
    bound: &Bound,
    asked: &[&Recorded],
) -> (Vec<Landing>, std::collections::BTreeMap<String, StoreItem>) {
    let mut ids: Vec<String> = Vec::new();
    let mut origins: IndexMap<String, Vec<(usize, String)>> = IndexMap::new();
    for (at, one) in asked.iter().enumerate() {
        match (&one.write, read_at(one, bound)) {
            (StagedWrite::Relate { .. }, _) => {}
            (_, Some(item)) => {
                if !ids.contains(&item) {
                    ids.push(item);
                }
            }
            (StagedWrite::Copy { destination, .. }, None) => {
                if let Some(item) = &one.ticket_item {
                    origins
                        .entry(destination.clone())
                        .or_default()
                        .push((at, item.clone()));
                }
            }
            _ => {}
        }
    }
    let read = if ids.is_empty() {
        Ok(Vec::new())
    } else {
        store.read(&ids, true).map_err(|error| error.to_string())
    };
    let items: std::collections::BTreeMap<String, StoreItem> = match &read {
        Ok(read) => read
            .iter()
            .filter_map(|one| one.item.clone())
            .map(|item| (item.id.clone(), item))
            .collect(),
        Err(_) => std::collections::BTreeMap::new(),
    };
    let mut found: Vec<Option<Result<Option<StoreItem>, String>>> = vec![None; asked.len()];
    for (destination, searched) in origins {
        let searches: Vec<Search> = searched
            .iter()
            .map(|(at, item)| Search {
                key: format!("sent:{at}"),
                origin: Some(item.clone()),
                ..Search::default()
            })
            .collect();
        match store.find(&destination, &searches) {
            Err(error) => {
                for (at, _) in &searched {
                    found[*at] = Some(Err(error.to_string()));
                }
            }
            Ok(answered) => {
                for one in answered {
                    let at: usize = one
                        .key
                        .trim_start_matches("sent:")
                        .parse()
                        .unwrap_or(usize::MAX);
                    if let Some(slot) = found.get_mut(at) {
                        *slot = Some(match &one.incomplete {
                            Some(why) if one.items.is_empty() => Err(why.clone()),
                            _ => Ok(one.items.into_iter().next()),
                        });
                    }
                }
            }
        }
    }
    let landings = asked
        .iter()
        .enumerate()
        .map(|(at, one)| {
            let detail = match &read {
                Err(error) => Err(error.clone()),
                Ok(read) => Ok(read_at(one, bound).and_then(|item| {
                    ids.iter()
                        .position(|id| *id == item)
                        .and_then(|position| read.get(position))
                })),
            };
            // An item the store holds no such task for is missing, not unread.
            let item_of =
                |detail: Option<&crate::store::ReadItem>| -> Result<Option<StoreItem>, String> {
                    match detail {
                        None => Ok(None),
                        Some(detail) => match (&detail.item, &detail.error) {
                            (Some(item), _) => Ok(Some(item.clone())),
                            (None, Some(error)) if !is_absent(error) => Err(error.clone()),
                            (None, _) => Ok(None),
                        },
                    }
                };
            match &one.write {
                StagedWrite::Relate { .. } => Landing::Missing,
                StagedWrite::Copy { .. } => {
                    let by_card = read_at(one, bound).is_some();
                    let item = if by_card {
                        detail.and_then(item_of)
                    } else if one.ticket_item.is_none() {
                        // No drafts-source item: nothing was ever copied from it.
                        Ok(None)
                    } else {
                        found[at].clone().unwrap_or(Ok(None))
                    };
                    match item {
                        Err(error) => Landing::Inconclusive(error),
                        Ok(None) => Landing::Missing,
                        // A card found by origin is the copy's own: a create landed it, whatever
                        // a person has made of its content since. A card the ticket was already
                        // bound to holds this write only when it reads as it wrote it.
                        Ok(Some(item)) if !by_card || copy_digest(batch, &item) == one.digest => {
                            Landing::Landed {
                                card: Some(item.id.clone()),
                                version: item.version.clone(),
                            }
                        }
                        Ok(Some(_)) => Landing::Missing,
                    }
                }
                StagedWrite::Comment {
                    root_cause, body, ..
                } => match detail {
                    Err(error) => Landing::Inconclusive(error),
                    Ok(None) => Landing::Missing,
                    Ok(Some(detail)) => match (&detail.comments, item_of(Some(detail))) {
                        (Some(comments), _) => {
                            if comments.iter().any(|comment| {
                                markers::owner(&comment.body, &batch.config.namespace).is_some_and(
                                    |held| {
                                        held.reply.is_none()
                                            && held.batch == batch.batch
                                            && &held.root_cause == root_cause
                                    },
                                ) && comment.body.trim() == body.trim()
                            }) {
                                Landing::Landed {
                                    card: None,
                                    version: None,
                                }
                            } else {
                                Landing::Missing
                            }
                        }
                        (None, Ok(None)) => Landing::Missing,
                        (None, Err(error)) => Landing::Inconclusive(error),
                        (None, Ok(Some(_))) => Landing::Inconclusive(
                            "the item was read without its comments".to_owned(),
                        ),
                    },
                },
                StagedWrite::ReEstimate {
                    priority_estimate, ..
                } => match detail.and_then(item_of) {
                    Err(error) => Landing::Inconclusive(error),
                    Ok(None) => Landing::Missing,
                    Ok(Some(item)) => {
                        let holds = item
                            .metadata
                            .get(&batch.record_key())
                            .and_then(|value| TicketRecord::parse(&value.to_string()).ok())
                            .is_some_and(|record| record.priority_estimate == *priority_estimate);
                        if holds {
                            Landing::Landed {
                                card: None,
                                version: None,
                            }
                        } else {
                            Landing::Missing
                        }
                    }
                },
            }
        })
        .collect();
    (landings, items)
}

/// Whether a write's error is the source's refusal of the request it rode in rather than of its
/// item: its credential rejected, its rate limit hit, or the source unreachable — as
/// onetaskgraph's source errors word them. Nothing of such a request was written, and a resend
/// may get past it.
#[must_use]
pub fn request_refused(reason: &str) -> bool {
    [
        "authentication for this source failed",
        "the source rate-limited the request",
        "the source could not be reached",
    ]
    .iter()
    .any(|wording| reason.contains(wording))
}

/// Whether a read's error says the source holds no such task — onetaskgraph answers a read of
/// one with a refusal naming "no task with the id" — rather than that the read failed.
fn is_absent(error: &str) -> bool {
    error.to_lowercase().contains("no task with the id")
}

/// The digest of a copied ticket's card as read.
fn copy_digest(batch: &Batch<'_>, item: &StoreItem) -> Option<String> {
    let record = item
        .metadata
        .get(&batch.record_key())
        .cloned()
        .unwrap_or(Value::Null);
    Some(ticket::digest(&item.title, &item.content, &record))
}
