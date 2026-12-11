//! `settle`: close out a published batch. A write whose answer named the item's resulting
//! version is confirmed by that answer; only the writes no answer confirmed are read back,
//! in one batched read. A write refused for its own item is recorded in `pending.json`.
//!
//! A publish record is closed out — marked settled — only once every write of it is
//! confirmed, found by the read-back, skipped as unchanged or refused for its own item. While
//! any write is unsent, unconfirmed or refused as a whole call, settle closes out nothing
//! else: it runs no `batch_settled` hook, retires no working file, names each such write and
//! the next action, and fails with its document, so the pass stays open for the next
//! `publish` to send them.

use serde_json::json;

use crate::api::{
    BatchArgs, HookRun, SCHEMA_VERSION, Settled, UnresolvedStanding, UnresolvedWrite,
};
use crate::config::CONTEXT_FILE;
use crate::config::Settings;
use crate::error::Error;
use crate::formats::dispositions::{self, CarriedDispositions, Dispositions};
use crate::formats::outbox::StagedWrite;
use crate::formats::pending::{PendingEntry, PendingState};
use crate::formats::receipts::{BoundaryDetail, BoundarySurface, Outcome, Receipt};
use crate::verify::context::Batch;
use crate::verify::hook;
use crate::verify::journal;
use crate::verify::landing::{self, Landing, Recorded, Standing};
use crate::work;

/// The index a derived edge's [`Recorded`] carries: it answers no staged write, so no
/// `publish` resends it, and a refusal of it is pending however it was refused.
const DERIVED: usize = usize::MAX;

/// Where one write stands once its receipt and the read-back are both weighed.
enum Settles {
    /// It is on the destination, or meant to write nothing.
    Resolved,
    /// It did not land for a reason of its own item: recorded in `pending.json`.
    Pending(PendingState, String, Option<String>),
    /// It was withheld because the board's fields did not let this host write its item:
    /// recorded in `pending.json` as withheld, and its publish kept open so the next `publish`
    /// holds it to the board again and sends it once they do.
    HeldToBoard(String, Option<String>),
    /// The next `publish` sends it or reads it back.
    Unresolved(UnresolvedStanding, Option<String>),
    /// The public boundary refused its text: it is sent once rewritten.
    Rewrite(Option<BoundaryDetail>, String),
}

fn settles(one: &Recorded, landing: Option<&Landing>) -> Settles {
    match landing::standing(one) {
        Standing::Confirmed | Standing::Nothing => Settles::Resolved,
        Standing::Refused {
            kind,
            message,
            card,
        } => Settles::Pending(
            if kind == "route-command-failed" || kind == "protected" {
                PendingState::Withheld
            } else {
                PendingState::Failed
            },
            format!("{kind}: {message}"),
            card.or_else(|| landing::write_item(&one.write)),
        ),
        Standing::StoreRefused { message } => {
            Settles::Unresolved(UnresolvedStanding::StoreRefused, Some(message))
        }
        Standing::HeldToBoard { message, card } => {
            Settles::HeldToBoard(message, card.or_else(|| landing::write_item(&one.write)))
        }
        Standing::AwaitingRewrite { detail, message } => Settles::Rewrite(detail, message),
        Standing::Unconfirmed => match landing {
            Some(Landing::Landed { .. }) => Settles::Resolved,
            Some(Landing::Missing) | None => Settles::Unresolved(UnresolvedStanding::Unsent, None),
            Some(Landing::Inconclusive(why)) => Settles::Unresolved(
                UnresolvedStanding::Unconfirmed,
                Some(format!(
                    "the store's answer was not recorded, and reading the item back could not tell: {why}"
                )),
            ),
        },
    }
}

/// The item a recorded write names: the destination item it writes, or a copy's ticket.
fn written_item(one: &Recorded) -> Option<String> {
    landing::write_item(&one.write).or_else(|| match &one.write {
        StagedWrite::Copy { ticket, .. } => Some(ticket.clone()),
        _ => None,
    })
}

/// Whether `pending` already holds `entry` but for when it was recorded.
fn holds(pending: &[PendingEntry], entry: &PendingEntry) -> bool {
    pending.iter().any(|held| {
        held.batch == entry.batch
            && held.item == entry.item
            && held.write == entry.write
            && held.state == entry.state
            && held.intended == entry.intended
            && held.error == entry.error
    })
}

/// Close out the batch.
///
/// # Errors
///
/// A batch not prepared, the store's refusal of the read-back, or a working file that cannot
/// be written; [`Error::Unresolved`], carrying the settle's answer, while a recorded write is
/// unsent, unconfirmed or refused as a whole call.
#[allow(
    clippy::too_many_lines,
    reason = "one pass: match receipts, read back what nothing confirmed, record, hook, retire"
)]
pub fn run(settings: &Settings, args: BatchArgs) -> Result<Settled, Error> {
    let batch = Batch::new(settings, &args.batch)?;
    hook::check_owner(&batch, batch.config.hooks.batch_settled.as_ref())?;
    let unsettled = unsettled(&batch)?;
    if !unsettled.is_empty() {
        let message = format!(
            "batch `{}` is not settled: {} {} a disposition that does not settle — {}; nothing was read back or closed out, no hook ran and nothing was retired, so the batch stays open; next: run `onefollowup prepare --batch {}`, which asks for {} again, answer {} once {} root cause is ready, then run `onefollowup check`, `onefollowup publish` and `onefollowup settle --batch {}`",
            batch.batch,
            unsettled.len(),
            if unsettled.len() == 1 {
                "input is answered with"
            } else {
                "inputs are answered with"
            },
            unsettled.join(", "),
            batch.batch,
            if unsettled.len() == 1 { "it" } else { "each" },
            if unsettled.len() == 1 { "it" } else { "each" },
            if unsettled.len() == 1 {
                "its"
            } else {
                "each one's"
            },
            batch.batch
        );
        return Err(Error::Unresolved {
            message,
            answer: Box::new(Settled {
                schema_version: SCHEMA_VERSION,
                batch: batch.batch.clone(),
                read_back: 0,
                confirmed: 0,
                hook: None,
                retired: Vec::new(),
                pending: 0,
                needs_attention: true,
                unresolved: Vec::new(),
                unsettled,
                store_operations: Vec::new(),
                governed: crate::api::Governed::default(),
            }),
        });
    }
    let mut state = batch.state()?;
    let journal = journal::read(&batch)?;
    let mut pending = landing::pending(&batch)?;
    let mut sent = landing::recorded(&batch, &state, &journal, &pending);
    // An edge derived from the tickets' fields answers no staged write of its own: it stands
    // as its receipt says, pending when it did not land. (An assignee's receipt is the
    // journal's alone: pending writes name no assignee.)
    let mut derived: Vec<usize> = Vec::new();
    for (at, publish) in state.publishes.iter().enumerate() {
        if publish.settled {
            continue;
        }
        for (position, receipt) in journal
            .receipts
            .iter()
            .enumerate()
            .skip(publish.journal_from)
        {
            let Outcome::Relate(edge) = &receipt.outcome else {
                continue;
            };
            if !edge.derived || derived.contains(&position) {
                continue;
            }
            derived.push(position);
            sent.push(Recorded {
                publish: at,
                index: DERIVED,
                write: StagedWrite::Relate {
                    relation: edge.relation.clone(),
                    from: edge.from.clone(),
                    to: edge.to.clone(),
                },
                receipt: Some(Receipt::clone(receipt)),
                digest: None,
                ticket_item: None,
                checked: None,
                legacy: false,
            });
        }
    }

    // Read back, in one read, only what no answer confirmed.
    let asked: Vec<&Recorded> = sent
        .iter()
        .filter(|one| landing::standing(one) == Standing::Unconfirmed)
        .collect();
    let read_back = asked.len();
    let mut store = if asked.is_empty() {
        None
    } else {
        Some(batch.store()?)
    };
    let landings = match &store {
        Some(store) => landing::read_back(&batch, store, &journal::bound(&journal), &asked),
        None => Vec::new(),
    };
    let landing_of = |one: &Recorded| {
        asked
            .iter()
            .position(|asked| std::ptr::eq(*asked, one))
            .and_then(|at| landings.get(at))
    };
    let confirmed = landings
        .iter()
        .filter(|landing| matches!(landing, Landing::Landed { .. }))
        .count();

    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let journal_path = batch.work.receipts(&batch.batch).display().to_string();
    let mut entries: Vec<PendingEntry> = Vec::new();
    let mut unresolved: Vec<UnresolvedWrite> = Vec::new();
    let mut open_records: Vec<usize> = Vec::new();
    let mut resolved_legacy: Vec<StagedWrite> = Vec::new();
    for one in &sent {
        let withdrawal = matches!(&one.write, StagedWrite::Copy { ticket, .. }
            if batch.ticket_slug(ticket).and_then(|slug| batch.ticket(&slug).ok()).is_some_and(|file| file.withdrawn()));
        let verdict = match settles(one, landing_of(one)) {
            Settles::Unresolved(kind, error) if one.index == DERIVED => Settles::Pending(
                PendingState::Failed,
                format!("{}: {}", kind.word(), error.unwrap_or_default()),
                None,
            ),
            other => other,
        };
        match verdict {
            Settles::Resolved => {}
            Settles::HeldToBoard(error, card) => {
                open_records.push(one.publish);
                entries.push(PendingEntry {
                    snapshot: journal_path.clone(),
                    batch: batch.batch.clone(),
                    item: card.or_else(|| one.ticket_item.clone()).unwrap_or_default(),
                    write: landing::pending_kind(&one.write, withdrawal),
                    state: PendingState::Withheld,
                    snapshot_version: None,
                    seen_version: None,
                    intended: landing::intended(&one.write),
                    parts: Vec::new(),
                    error: Some(error),
                    recorded_at: now.clone(),
                });
                continue;
            }
            Settles::Pending(state_of, error, card) => {
                entries.push(PendingEntry {
                    snapshot: journal_path.clone(),
                    batch: batch.batch.clone(),
                    item: card.or_else(|| one.ticket_item.clone()).unwrap_or_default(),
                    write: landing::pending_kind(&one.write, withdrawal),
                    state: state_of,
                    snapshot_version: None,
                    seen_version: None,
                    intended: landing::intended(&one.write),
                    parts: Vec::new(),
                    error: Some(error),
                    recorded_at: now.clone(),
                });
            }
            Settles::Unresolved(standing, error) => {
                open_records.push(one.publish);
                unresolved.push(UnresolvedWrite {
                    write: landing::named(one),
                    op: landing::op_of(&one.write),
                    item: written_item(one),
                    standing,
                    error,
                    lands_on: None,
                    surface: None,
                    terms: Vec::new(),
                });
                continue;
            }
            Settles::Rewrite(detail, message) => {
                open_records.push(one.publish);
                unresolved.push(UnresolvedWrite {
                    write: landing::named(one),
                    op: landing::op_of(&one.write),
                    item: written_item(one),
                    standing: UnresolvedStanding::AwaitingRewrite,
                    error: Some(message),
                    lands_on: detail
                        .as_ref()
                        .and_then(|detail| detail.destination.clone())
                        .or_else(|| {
                            landing::write_item(&one.write).and_then(|item| {
                                item.split_once(':').map(|(source, _)| source.to_owned())
                            })
                        }),
                    surface: detail.as_ref().map(|detail| detail.surface),
                    terms: detail.map(|detail| detail.terms).unwrap_or_default(),
                });
                continue;
            }
        }
        if one.legacy {
            resolved_legacy.push(one.write.clone());
        }
    }
    // A write an earlier release left `unknown` is settled now: its entry goes, and a refusal
    // of its own item stands in its place.
    let before = pending.entries.len();
    pending.entries.retain(|entry| {
        !resolved_legacy
            .iter()
            .any(|write| landing::leaves_unknown(&batch, entry, write))
    });
    let mut changed = pending.entries.len() != before;
    // A write resent by a later publish stands in each record holding it: it is pended once.
    let mut counted: Vec<PendingEntry> = Vec::new();
    for entry in entries {
        if holds(&counted, &entry) {
            continue;
        }
        if !holds(&pending.entries, &entry) {
            pending.entries.push(entry.clone());
            changed = true;
        }
        counted.push(entry);
    }
    let pending_count = counted.len();
    if changed {
        work::write(&batch.work.pending(), &pending)?;
    }
    for (at, publish) in state.publishes.iter_mut().enumerate() {
        if !open_records.contains(&at) {
            publish.settled = true;
        }
    }
    batch.save_state(&state)?;

    let needs_attention = pending_count > 0 || !unresolved.is_empty();
    let mut settled = Settled {
        schema_version: SCHEMA_VERSION,
        batch: batch.batch.clone(),
        read_back,
        confirmed,
        hook: None,
        retired: Vec::new(),
        pending: pending_count,
        needs_attention,
        unresolved,
        unsettled: Vec::new(),
        store_operations: Vec::new(),
        governed: crate::api::Governed::default(),
    };
    let rewrites: Vec<String> = settled
        .unresolved
        .iter()
        .filter(|one| one.standing == UnresolvedStanding::AwaitingRewrite)
        .map(|one| {
            format!(
                "{} (awaiting rewrite: refused where it lands on `{}`, at its {}{})",
                one.write,
                one.lands_on.as_deref().unwrap_or("its destination"),
                one.surface.map_or("text", BoundarySurface::word),
                if one.terms.is_empty() {
                    String::new()
                } else {
                    format!(", for {}", quoted(&one.terms))
                }
            )
        })
        .collect();
    if !rewrites.is_empty() {
        let message = format!(
            "batch `{}` is not settled: {} recorded {} awaiting a rewrite, the public boundary having refused {} text where {} — {}; no hook ran and nothing was retired, so the pass stays open; next: run `onefollowup prepare --batch {}`, which lists each in the verifying agent's task, rewrite each there (edit a ticket and stage it again with `onefollowup ticket copy`; stage a comment again with `onefollowup ticket comment` carrying the rewritten body), then run `onefollowup check --batch {}` until it passes, `onefollowup publish --batch {}` and `onefollowup settle --batch {}`",
            batch.batch,
            rewrites.len(),
            if rewrites.len() == 1 {
                "write is"
            } else {
                "writes are"
            },
            if rewrites.len() == 1 { "its" } else { "their" },
            if rewrites.len() == 1 {
                "it lands"
            } else {
                "they land"
            },
            rewrites.join("; "),
            batch.batch,
            batch.batch,
            batch.batch,
            batch.batch
        );
        if let Some(store) = &store {
            settled.store_operations = store.operations();
            settled.governed = crate::api::Governed::of(store);
        }
        return Err(Error::Unresolved {
            message,
            answer: Box::new(settled),
        });
    }
    if !settled.unresolved.is_empty() {
        let named: Vec<String> = settled
            .unresolved
            .iter()
            .map(|one| match &one.error {
                Some(error) => format!("{} ({}: {error})", one.write, one.standing.word()),
                None => format!("{} ({})", one.write, one.standing.word()),
            })
            .collect();
        let message = format!(
            "batch `{}` is not settled: {} recorded {} not certainly on the destination — {}; no hook ran and nothing was retired, so the pass stays open; next: run `onefollowup publish --batch {}`, which sends each unsent write and reads back the rest, then `onefollowup settle --batch {}`",
            batch.batch,
            named.len(),
            if named.len() == 1 {
                "write is"
            } else {
                "writes are"
            },
            named.join("; "),
            batch.batch,
            batch.batch
        );
        if let Some(store) = &store {
            settled.store_operations = store.operations();
            settled.governed = crate::api::Governed::of(store);
        }
        return Err(Error::Unresolved {
            message,
            answer: Box::new(settled),
        });
    }

    if let Some(argv) = &batch.config.hooks.batch_settled {
        let summary = json!({
            "schema_version": 1,
            "batch": batch.batch,
            "writes": sent.len(),
            "read_back": read_back,
            "confirmed": confirmed,
            "pending": pending_count,
            "needs_attention": needs_attention,
            "receipts": batch.work.receipts(&batch.batch),
        });
        // A context file reads the batch's tickets: through the store the read-back
        // opened, or one opened for it, so the read is counted with the verb's own.
        if store.is_none() && argv.iter().any(|one| one.contains(CONTEXT_FILE)) {
            store = Some(batch.store()?);
        }
        let ran = hook::run(&batch, store.as_ref(), "batch_settled", argv, &summary)?;
        settled.hook = Some(HookRun {
            argv: argv.clone(),
            exit: ran.exit,
        });
    }

    for path in [
        batch.work.outbox(&batch.batch),
        batch.work.task(&batch.batch),
        batch.work.existing_tickets(&batch.batch),
    ] {
        if work::remove(&path)? {
            settled.retired.push(path);
        }
    }
    if let Some(store) = &store {
        settled.store_operations = store.operations();
        settled.governed = crate::api::Governed::of(store);
    }
    Ok(settled)
}

/// Each input whose latest answer does not settle it, by qualified id, sorted.
fn unsettled(batch: &Batch<'_>) -> Result<Vec<String>, Error> {
    let config = batch.config;
    let carried: Option<CarriedDispositions> = work::read(&batch.work.carried(&batch.batch))?;
    let written: Option<Dispositions> = work::read(&batch.work.dispositions(&batch.batch))?;
    let mut inputs: Vec<String> = dispositions::answers(
        carried
            .as_ref()
            .map_or(&[][..], |carried| &carried.dispositions),
        written
            .as_ref()
            .map_or(&[][..], |written| &written.dispositions),
        |name| config.files_ticket(name),
    )
    .into_iter()
    .filter(|answer| !config.settles(&answer.entry.disposition))
    .map(|answer| answer.entry.draft)
    .collect();
    inputs.sort();
    inputs.dedup();
    Ok(inputs)
}

/// `terms`, each in backticks, joined by commas.
fn quoted(terms: &[String]) -> String {
    terms
        .iter()
        .map(|term| format!("`{term}`"))
        .collect::<Vec<_>>()
        .join(", ")
}
