//! What `groom prepare` selects beyond a ticket's own record: a cause whose every symptom has
//! closed, and the tickets the host's selection hook names.
//!
//! **Re-checking a cause.** For each configured relation, whatever its `rollup`, an open ticket
//! of its `to` kind is selected with the reason `symptoms-closed` when every ticket related to
//! it by that relation is closed, at least one exists, and at least one closed after its
//! `groom` record's `verified_at` (or it holds none). A symptom closed after that time is one
//! whose own `groom` record was verified at or after it — grooming verified it open then, and it
//! is closed now — or whose source says it changed after it. Prepare learns this from one
//! `task relations` read of the open `to`-kind tickets and one batched read of their related
//! tickets, made only when a relation is configured. Grooming never closes a cause for this
//! reason: its agent judges it like any selected ticket. Its task names only the symptoms on
//! boards of its own board group, and gives only the number of the rest.
//!
//! **The selection hook**, `groom.select_command`, runs once per board group of the listed
//! boards, after the built-in selection, with that group's groomable open tickets on stdin
//! ([`SelectionRequest`]). Each ticket its stdout ([`SelectionAnswer`]) names is selected, with
//! `host: <reason>` added to its reasons. It only adds: nothing it says unselects a ticket. A
//! ticket it names on a listed board of its group that is not open is a **reopen candidate**,
//! read in prepare's batched read, which refuses the pass unless it is closed (and, on a shared
//! board, holds the follow-up record).

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::{Groom, OPEN_CATEGORIES};
use crate::boards::{Boards, source_of};
use crate::config::RelationStore;
use crate::error::Error;
use crate::formats::groom::{
    FetchedRepository, GroomRecord, HeldStatus, SELECTION_SCHEMA_VERSION, SelectionAnswer,
    SelectionRequest, SelectionTicket,
};
use crate::store::{ItemRelations, Store, StoreItem};
use crate::verify::command;

/// The reason a cause whose every symptom has closed is selected with, before its detail.
pub const SYMPTOMS_CLOSED: &str = "symptoms-closed";

/// The prefix of a reason the selection hook gives.
pub const HOST_REASON: &str = "host: ";

/// One closed symptom of a re-checked cause, as its task shows it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Symptom {
    /// Its qualified id.
    pub ticket: String,
    /// Its title.
    pub title: String,
    /// Where a person opens it.
    pub url: Option<String>,
    /// Its status as read.
    pub status: HeldStatus,
    /// The relation it is related to the cause by.
    pub relation: String,
}

/// The closed symptoms of a cause selected `symptoms-closed`: those its task may show, and how
/// many more sit on boards outside its board group.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Symptoms {
    /// Each symptom on a listed board of the cause's own board group.
    pub shown: Vec<Symptom>,
    /// How many symptoms sit on any other board.
    pub hidden: usize,
}

/// When an RFC 3339 time is.
fn instant(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|at| at.with_timezone(&Utc))
}

/// The kind of `item`: its follow-up record's `kind`, else the configured `default_kind`.
#[must_use]
pub fn kind_of(groom: &Groom<'_>, item: &StoreItem) -> String {
    item.metadata
        .get(&groom.follow_up_key())
        .and_then(|record| record.get("kind"))
        .and_then(Value::as_str)
        .map_or_else(|| groom.config.default_kind.clone(), str::to_owned)
}

/// The ends of `relation` that `held` names as related to it: its children under a parent
/// relation, the other end of each incoming link named after it under a link relation.
fn ends(held: &ItemRelations, relation: &str, store: RelationStore) -> Vec<String> {
    match store {
        RelationStore::Parent => held.children.clone(),
        RelationStore::Link => held
            .links
            .iter()
            .filter(|link| link.link_type == relation && !link.outgoing)
            .map(|link| link.other.clone())
            .collect(),
    }
}

/// Whether the closed `symptom` closed after `since`: its own `groom` record was verified at
/// or after it — grooming read it open then — or its source says it changed after it.
fn closed_after(groom: &Groom<'_>, symptom: &StoreItem, since: &DateTime<Utc>) -> bool {
    let recorded = symptom
        .metadata
        .get(&crate::formats::groom::record_key(&groom.config.namespace))
        .and_then(|value| GroomRecord::from_value(value).ok())
        .and_then(|record| instant(&record.verified_at))
        .is_some_and(|at| at >= *since);
    let changed = symptom
        .updated_at
        .as_deref()
        .and_then(instant)
        .is_some_and(|at| at > *since);
    recorded || changed
}

/// Each open cause whose every symptom has closed, by id: its `symptoms-closed` reasons and
/// the symptoms its task may show. Makes no store call unless a relation is configured and an
/// open ticket is of a relation's `to` kind.
///
/// # Errors
///
/// The store's refusal of the relations read or of the related tickets' read.
pub fn symptoms_closed(
    groom: &Groom<'_>,
    store: &Store,
    boards: &Boards,
    items: &[StoreItem],
    records: &[Option<Result<GroomRecord, String>>],
    kinds: &[String],
) -> Result<BTreeMap<String, (Vec<String>, Symptoms)>, Error> {
    let relations = &groom.config.relations;
    let causes: Vec<usize> = (0..items.len())
        .filter(|at| relations.iter().any(|relation| relation.to == kinds[*at]))
        .collect();
    if causes.is_empty() {
        return Ok(BTreeMap::new());
    }
    let ids: Vec<String> = causes.iter().map(|at| items[*at].id.clone()).collect();
    let held = store.relations(&ids)?;
    let mut others: Vec<String> = Vec::new();
    for one in &held {
        for relation in relations {
            for end in ends(one, &relation.name, relation.store) {
                if !others.contains(&end) {
                    others.push(end);
                }
            }
        }
    }
    let related: BTreeMap<String, StoreItem> = if others.is_empty() {
        BTreeMap::new()
    } else {
        store
            .read(&others, false)?
            .into_iter()
            .filter_map(|read| read.item)
            .map(|item| (item.id.clone(), item))
            .collect()
    };
    let mut found = BTreeMap::new();
    for at in causes {
        let cause = &items[at];
        let Some(one) = held.iter().find(|one| one.item == cause.id) else {
            continue;
        };
        let since = match &records[at] {
            Some(Ok(record)) => instant(&record.verified_at),
            _ => None,
        };
        let group = boards.item_group(&cause.id);
        let mut reasons = Vec::new();
        let mut symptoms = Symptoms::default();
        for relation in relations.iter().filter(|relation| relation.to == kinds[at]) {
            let symptoms_of: Vec<&StoreItem> = ends(one, &relation.name, relation.store)
                .iter()
                .filter_map(|end| related.get(end))
                .filter(|symptom| kind_of(groom, symptom) == relation.from)
                .collect();
            let closed =
                |symptom: &&StoreItem| !OPEN_CATEGORIES.contains(&symptom.status.category.as_str());
            if symptoms_of.is_empty()
                || !symptoms_of.iter().all(closed)
                || !since.is_none_or(|since| {
                    symptoms_of
                        .iter()
                        .any(|symptom| closed_after(groom, symptom, &since))
                })
            {
                continue;
            }
            reasons.push(format!(
                "{SYMPTOMS_CLOSED}: every ticket related to it by `{}` ({}) is closed, one or more since {}",
                relation.name,
                symptoms_of.len(),
                if since.is_some() {
                    "its record"
                } else {
                    "it was filed, and it holds no record"
                }
            ));
            for symptom in symptoms_of {
                let board = source_of(&symptom.id);
                let listed = boards.listed().iter().any(|one| one == board);
                if listed && boards.board_group(board) == group {
                    symptoms.shown.push(Symptom {
                        ticket: symptom.id.clone(),
                        title: symptom.title.clone(),
                        url: symptom.url.clone(),
                        status: HeldStatus {
                            category: symptom.status.category.clone(),
                            name: symptom.status.name.clone(),
                        },
                        relation: relation.name.clone(),
                    });
                } else {
                    symptoms.hidden += 1;
                }
            }
        }
        if !reasons.is_empty() {
            found.insert(cause.id.clone(), (reasons, symptoms));
        }
    }
    Ok(found)
}

/// The problem of a hook naming `ticket`, which is neither a groomable open ticket nor a closed
/// one grooming may reopen, of the board group `group`; `why` adds what was read of it.
#[must_use]
pub fn not_groomable(ticket: &str, group: &str, why: &str) -> String {
    format!(
        "named `{ticket}`, which is not a groomable open ticket of the board group `{group}` it was run for, nor a closed ticket of it grooming may reopen{why}"
    )
}

/// The refusal of a hook's named reopen candidate, `problem` saying what was read of it.
#[must_use]
pub fn refused_candidate(groom: &Groom<'_>, problem: &str) -> Error {
    let argv = groom
        .config
        .groom
        .select_command
        .clone()
        .unwrap_or_default();
    Error::Refused(format!(
        "the `groom.select_command` command `{}` {problem}; no batch was written; next: correct the command, then run `groom prepare` again",
        argv.join(" ")
    ))
}

/// What the selection hook is run with.
pub struct Hook<'a> {
    /// The pass.
    pub groom: &'a Groom<'a>,
    /// The listed boards.
    pub boards: &'a Boards,
    /// The batch being prepared.
    pub batch: &'a str,
    /// Every groomable open ticket.
    pub items: &'a [StoreItem],
    /// Each one's `groom` record, as read.
    pub records: &'a [Option<Result<GroomRecord, String>>],
    /// Each one's kind.
    pub kinds: &'a [String],
    /// Each repository fetched.
    pub fetched: &'a BTreeMap<String, FetchedRepository>,
}

impl Hook<'_> {
    /// Run `groom.select_command`, when configured, once per board group, adding `host:
    /// <reason>` to the reasons of each ticket it names; answer each ticket it names that is not
    /// a groomable open ticket but sits on a listed board of its own group, a reopen candidate,
    /// with its `host:` reason, for prepare's batched read to settle.
    ///
    /// # Errors
    ///
    /// Refused (exit 2), naming the command and the problem: a command that cannot run or
    /// exits non-zero, stdout that is not a [`SelectionAnswer`], or a ticket named on no listed
    /// board of that invocation's own board group.
    pub fn run(&self, reasons: &mut [Vec<String>]) -> Result<Vec<(String, String)>, Error> {
        let mut candidates: Vec<(String, String)> = Vec::new();
        let Some(argv) = &self.groom.config.groom.select_command else {
            return Ok(candidates);
        };
        let named = format!("the `groom.select_command` command `{}`", argv.join(" "));
        let refused = |problem: String| {
            Error::Refused(format!(
                "{named} {problem}; no batch was written; next: correct the command, then run `groom prepare` again"
            ))
        };
        for group in self.boards.groups() {
            let members: Vec<usize> = (0..self.items.len())
                .filter(|at| self.boards.item_group(&self.items[*at].id) == group)
                .collect();
            let request = self.request(&members, reasons);
            let settings = self.groom.settings;
            let ran = command::run(
                argv,
                &request.render(),
                settings.working_directory(),
                settings.environment(),
            )
            .map_err(|error| refused(format!("could not run: {error}")))?;
            if ran.exit != 0 {
                return Err(refused(format!(
                    "exited {} for the board group `{}`: {}",
                    ran.exit,
                    group.key(),
                    ran.stderr.trim()
                )));
            }
            let answer = SelectionAnswer::parse(&ran.stdout).map_err(|error| {
                refused(format!(
                    "printed a document that is not {{\"schema_version\": {SELECTION_SCHEMA_VERSION}, \"selected\": [{{\"ticket\", \"reason\"}}]}} for the board group `{}`: {error}",
                    group.key()
                ))
            })?;
            for one in answer.selected {
                let reason = format!("{HOST_REASON}{}", one.reason.trim());
                let Some(at) = members
                    .iter()
                    .copied()
                    .find(|at| self.items[*at].id == one.ticket)
                else {
                    let board = source_of(&one.ticket);
                    let listed = self.boards.listed().iter().any(|listed| listed == board);
                    if !listed || self.boards.board_group(board) != group {
                        return Err(refused(not_groomable(&one.ticket, &group.key(), "")));
                    }
                    if !candidates.iter().any(|(ticket, _)| *ticket == one.ticket) {
                        candidates.push((one.ticket, reason));
                    }
                    continue;
                };
                if !reasons[at].contains(&reason) {
                    reasons[at].push(reason);
                }
            }
        }
        Ok(candidates)
    }

    /// The request for the tickets at `members`, one board group's.
    fn request(&self, members: &[usize], reasons: &[Vec<String>]) -> SelectionRequest {
        let named: BTreeSet<&str> = members
            .iter()
            .flat_map(|at| self.items[*at].repositories.iter().map(String::as_str))
            .collect();
        SelectionRequest {
            schema_version: SELECTION_SCHEMA_VERSION,
            batch: self.batch.to_owned(),
            tickets: members
                .iter()
                .map(|at| {
                    let item = &self.items[*at];
                    SelectionTicket {
                        id: item.id.clone(),
                        board: source_of(&item.id).to_owned(),
                        title: item.title.clone(),
                        status: HeldStatus {
                            category: item.status.category.clone(),
                            name: item.status.name.clone(),
                        },
                        kind: self.kinds[*at].clone(),
                        repositories: item.repositories.clone(),
                        groom: self.records[*at]
                            .as_ref()
                            .and_then(|record| record.as_ref().ok())
                            .cloned(),
                        selected: reasons[*at].clone(),
                    }
                })
                .collect(),
            commits: named
                .into_iter()
                .filter_map(|repository| {
                    self.fetched
                        .get(repository)
                        .map(|one| (one.repository.clone(), one.commit.clone()))
                })
                .collect(),
        }
    }
}
