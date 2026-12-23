//! Reopening an expired ticket when evidence lands on it: what `publish` decides of each
//! evidence comment's target, from prepare's read of it and the batch's journal alone.
//!
//! **A target is expired** when prepare read it at the `cancelled` role's status category,
//! holding an expiry record this reads (`<namespace>.expiry`, whoever wrote it) whose
//! `reopened_at` is null, and no duplicate link. Its evidence comment then also moves it to the
//! `proposal` role's status and sets `reopened_at`, held to the version prepare read, in the
//! `update-many` sent before the comments — in its re-estimate's entry where it has one. A
//! reopen is evidence, so the board's Host field never holds it. One whose expiry record this
//! does not read is never reopened, and receipted with why.
//!
//! **A reopen is sent once.** A reopen any receipt answered — written, confirmed, or left as
//! found — is never sent again; one whose answer was lost is confirmed by the read-back that
//! finds its ticket reopened.
//!
//! **Grooming expiring a target meanwhile** is caught after the comments: one status read per
//! board, comments unread, of only the targets prepare read open whose evidence record is
//! older than now less `groom.expire_after_days` plus a day, and one `update-many` per board of
//! each found expired, held to that read's version. With no such target neither is sent.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use serde_json::Value;

use crate::config::Config;
use crate::formats::batch::BatchState;
use crate::formats::expiry::{EvidenceRecord, ExpiryRecord, evidence_key, expiry_key};
use crate::formats::receipts::{Outcome, ReceiptError, ReceiptJournal, ReopenAction};
use crate::store::StoreItem;
use crate::verify::decide;

/// The error kind of a reopen withheld because the target's expiry record is not one this reads.
pub const UNREADABLE: &str = "expiry-record-unreadable";
/// The error kind of a reopen left because its target changed since it was read.
pub const VERSION_MOVED: &str = "version-moved";

/// One reopen an evidence comment carries.
#[derive(Debug, Clone)]
pub struct Reopen {
    /// The evidence comment's position in the outbox.
    pub index: usize,
    /// The target, qualified.
    pub item: String,
    /// The evidence comment's root cause.
    pub root_cause: String,
    /// The version the reopen is held to.
    pub version: Option<String>,
    /// The expiry record it writes, `reopened_at` set.
    pub record: ExpiryRecord,
}

/// What a target's expiry stands at, as one read of it found it.
#[derive(Debug, Clone)]
pub enum Standing {
    /// Expired, its record naming no reopen: a reopen is owed.
    Expired(ExpiryRecord),
    /// At the `cancelled` role's status holding an expiry record this does not read.
    Unreadable(String),
    /// Anything else: open, fixed, a duplicate, closed by a person, or reopened already.
    Not,
}

/// What `item`, as one read found it, stands at.
#[must_use]
pub fn standing(config: &Config, item: &StoreItem) -> Standing {
    if item.status.category != config.statuses.cancelled.category || item.duplicate_of().is_some() {
        return Standing::Not;
    }
    let Some(value) = item.metadata.get(&expiry_key(&config.namespace)) else {
        return Standing::Not;
    };
    match ExpiryRecord::from_value(value) {
        Ok(record) if record.reopened_at.is_none() => Standing::Expired(record),
        Ok(_) => Standing::Not,
        Err(error) => Standing::Unreadable(error.to_string()),
    }
}

/// Whether `item` reads reopened: at the `proposal` role's status category, its expiry record
/// naming a reopen.
#[must_use]
pub fn reads_reopened(config: &Config, item: &StoreItem) -> bool {
    item.status.category == config.statuses.proposal.category
        && item
            .metadata
            .get(&expiry_key(&config.namespace))
            .and_then(|value| ExpiryRecord::from_value(value).ok())
            .is_some_and(|record| record.reopened_at.is_some())
}

/// Whether `journal` holds an answer to a reopen of `item` that rules out sending it again:
/// any but a refusal of the whole call it rode in.
#[must_use]
pub fn answered(journal: &ReceiptJournal, item: &str) -> bool {
    journal.receipts.iter().any(|receipt| {
        receipt.card.as_deref() == Some(item)
            && match &receipt.outcome {
                Outcome::Reopen(reopen) => {
                    reopen.action != ReopenAction::Failed
                        || !reopen
                            .error
                            .as_ref()
                            .is_some_and(|error| resendable(&error.kind))
                }
                _ => false,
            }
    })
}

/// Whether a reopen failed under `kind` is sent again: the store refused the whole call, or
/// answered nothing for it.
#[must_use]
pub fn resendable(kind: &str) -> bool {
    matches!(kind, "store-refused" | "unanswered")
}

/// The metadata and status a reopen of `item` writes.
#[must_use]
pub fn write(config: &Config, reopen: &Reopen) -> (String, BTreeMap<String, Value>) {
    (
        config.statuses.proposal.category.clone(),
        BTreeMap::from([(expiry_key(&config.namespace), reopen.record.to_value())]),
    )
}

/// The receipt error of a reopen not written, under `kind`.
#[must_use]
pub fn error(kind: &str, message: String) -> ReceiptError {
    ReceiptError {
        kind: kind.to_owned(),
        message,
        boundary: None,
    }
}

/// Whether prepare's read of `item` is a target grooming may expire before the comment lands:
/// open, its evidence record older than `now` less `groom.expire_after_days` plus a day.
#[must_use]
pub fn near_expiry(config: &Config, state: &BatchState, item: &str, now: &DateTime<Utc>) -> bool {
    let Some(days) = config.groom.expire_after_days else {
        return false;
    };
    let Some(read) = decide::read_of(state, item) else {
        return false;
    };
    if !crate::groom::OPEN_CATEGORIES.contains(&read.item.status.category.as_str()) {
        return false;
    }
    let days = i64::try_from(days).unwrap_or(i64::MAX / 100_000_000);
    let due = *now - Duration::days(days) + Duration::days(1);
    read.item
        .metadata
        .get(&evidence_key(&config.namespace))
        .and_then(|value| EvidenceRecord::from_value(value).ok())
        .and_then(|record| record.at())
        .is_some_and(|at| at < due)
}
