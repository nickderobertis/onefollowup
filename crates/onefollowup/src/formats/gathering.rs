//! A comment snapshot's gathering (schema 2), `feedback/.snapshots/<stamp>/gathering.json`:
//! what `comments gather` read beside the snapshot's own record — each destination's
//! comments-since listing as the store answered it, each task a comment is on with its board
//! fields, the whole-history listing of the tickets reassigned to this host and those tickets
//! as listed, the ticket onefollowup last wrote to each item a selected comment sits on, and,
//! under a relation with a rollup, the relations and related tickets of those items.
//!
//! Schema 2 adds each listing's `tasks`, `history`, `takeovers`, and a last-written ticket
//! built from the listed task where no drafts-source copy exists (`stored_as` null).
//!
//! `snapshot.json` says what was selected and why; this holds what every later step reads in
//! place of the destination, so nothing after the gathering reads it again until settle.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Versioned;
use super::batch::Read;
use super::pyjson::Style;
use crate::store::{ItemRelations, ListedTask, Listing};

/// What one gathering read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gathering {
    /// Each destination's listing, by its source.
    pub listings: IndexMap<String, Listing>,
    /// Each destination's listing of every comment on the tickets reassigned to this host, from
    /// the epoch, by its source; omitted when empty.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub history: IndexMap<String, Listing>,
    /// Each ticket reassigned to this host and not yet taken over, as the field-narrowed task
    /// listing read it; omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub takeovers: Vec<ListedTask>,
    /// The ticket onefollowup last wrote to each item a selected comment sits on.
    pub last_written: Vec<LastWritten>,
    /// What the one `task relations` read of those items held, under a relation with a
    /// rollup; omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<ItemRelations>,
    /// The tickets at those relations' other ends, with their comments; omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub related: Vec<Read>,
}

/// The ticket onefollowup last wrote to one destination item: the batch's own copy of it in
/// the drafts source, which the item's copy carried — or, where the drafts source holds no
/// copy of the owning batch's (a ticket filed before onefollowup, or from another clone), the
/// item exactly as the listing read it. It is not the destination's current text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LastWritten {
    /// The destination item, qualified.
    pub item: String,
    /// The batch that owns it.
    pub batch: String,
    /// The ticket's root cause, which names its file.
    pub ticket: String,
    /// The drafts-source item the ticket is stored as; `null` when the baseline is the listed
    /// item itself.
    pub stored_as: Option<String>,
    /// The version the batch's receipts last recorded for the item, or the listed item's.
    pub version: Option<String>,
    /// The ticket's title.
    pub title: String,
    /// Its content.
    pub content: String,
    /// Its record, as stored.
    pub record: Value,
}

impl Versioned for Gathering {
    const FORMAT: &'static str = "gathering";
    const SCHEMA: u64 = 2;
    const STYLE: Style = Style::INDENTED;
}
