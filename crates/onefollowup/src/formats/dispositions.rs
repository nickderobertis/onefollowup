//! A batch's dispositions (schema 2), `dispositions/<batch>.json`: what each input became,
//! and the carried dispositions, `dispositions/<batch>.carried.json`, that a re-opened
//! account keeps.
//!
//! Schema 2 adds each entry's optional `dismissed`; both formats still read schema 1, whose
//! entries are schema 2's without it, so an answers file a host's agent wrote to schema 1, or
//! a batch in flight across the upgrade, is read as it stands.

use serde::{Deserialize, Serialize};

use super::Versioned;
use super::pyjson::Style;

/// A batch's dispositions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dispositions {
    /// The batch.
    #[serde(rename = "run")]
    pub batch: String,
    /// Every input the batch was prepared with, by qualified id, sorted.
    pub drafts: Vec<String>,
    /// What each became.
    pub dispositions: Vec<DispositionEntry>,
}

/// What one input became.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DispositionEntry {
    /// The input's qualified id.
    pub draft: String,
    /// The disposition's name.
    pub disposition: String,
    /// The root causes it supports, for a disposition that files a ticket.
    pub root_causes: Vec<String>,
    /// What the disposition requires it to say.
    pub detail: String,
    /// The input's kind; `check` refuses an entry without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Each duplicate candidate `prepare` rendered for the input that is not its root cause,
    /// with why; omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dismissed: Vec<Dismissal>,
}

impl DispositionEntry {
    /// Whether this answer adds root causes to `carried`, an earlier pass's answer to the same
    /// input: it names the same disposition and kind, and every carried root cause plus at
    /// least one more. Whether that disposition files a ticket is the caller's to hold.
    #[must_use]
    pub fn adds_to(&self, carried: &Self) -> bool {
        self.draft == carried.draft
            && self.disposition == carried.disposition
            && self.kind == carried.kind
            && carried
                .root_causes
                .iter()
                .all(|root_cause| self.root_causes.contains(root_cause))
            && self
                .root_causes
                .iter()
                .any(|root_cause| !carried.root_causes.contains(root_cause))
    }
}

/// One answer a batch holds, and whether an earlier pass gave it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The answer.
    pub entry: DispositionEntry,
    /// Whether it is carried from an earlier pass as it stands.
    pub carried: bool,
}

/// Every answer a batch holds: each carried one, an addition to it (see
/// [`DispositionEntry::adds_to`]) standing in its place where `files_ticket` says its
/// disposition files a ticket, then every other written answer the carried ones do not
/// already hold. A second answer to an input is kept beside the first, for `check` to refuse.
#[must_use]
pub fn answers(
    carried: &[DispositionEntry],
    written: &[DispositionEntry],
    files_ticket: impl Fn(&str) -> bool,
) -> Vec<Answer> {
    let mut held: Vec<Answer> = carried
        .iter()
        .map(|entry| Answer {
            entry: entry.clone(),
            carried: true,
        })
        .collect();
    for entry in written {
        if carried.contains(entry) || held.iter().any(|one| one.entry == *entry) {
            continue;
        }
        let added = held.iter_mut().find(|one| {
            one.carried && files_ticket(&one.entry.disposition) && entry.adds_to(&one.entry)
        });
        match added {
            Some(one) => {
                *one = Answer {
                    entry: entry.clone(),
                    carried: false,
                };
            }
            None => held.push(Answer {
                entry: entry.clone(),
                carried: false,
            }),
        }
    }
    held
}

/// A duplicate candidate an answer dismisses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dismissal {
    /// The candidate's qualified id.
    pub item: String,
    /// Why it is not the input's root cause.
    pub reason: String,
}

impl Versioned for Dispositions {
    const FORMAT: &'static str = "dispositions";
    const SCHEMA: u64 = 2;
    const ALSO_READS: &'static [u64] = &[1];
    const STYLE: Style = Style::INDENTED;
}

/// The dispositions a re-opened account carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CarriedDispositions {
    /// The batch.
    #[serde(rename = "run")]
    pub batch: String,
    /// The entries carried.
    pub dispositions: Vec<DispositionEntry>,
}

impl Versioned for CarriedDispositions {
    const FORMAT: &'static str = "carried dispositions";
    const SCHEMA: u64 = 2;
    const ALSO_READS: &'static [u64] = &[1];
    const STYLE: Style = Style::INDENTED;
}
