//! The public boundary's screen of a batch's writes, before any is sent: onetaskgraph's
//! `Engine::screen`, through the store, once per destination. `check` holds what the next
//! `publish` would send to it, and `prepare` lists what a continuing pass must rewrite.
//!
//! What the next `publish` sends is the outbox's copies and comments, beside each earlier write
//! it resends — one its store refused as a whole call — and each write a screen refused, which
//! awaits a rewrite: a copy whose ticket is staged again with `ticket copy`, or a comment staged
//! again with `ticket comment` on the same item for the same root cause, supersedes it. A
//! comment staged beside an earlier one the boundary admits is sent beside it. A copy
//! is screened as the ticket its file now holds, written to the local drafts source under the
//! batch's project as `publish` writes it, so a screen places it by its repositories as the
//! copy will. Nothing is sent to a destination: a body holding no reference to rewrite reads no
//! board, and one holding one makes only the reads the copy's own rewriting makes.
//!
//! The private terms a refusal names are this host's alone: they are printed, and recorded in
//! the batch's working files, and never put in a staged write, a ticket or anything sent.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::api::{RefusedVerdict, RefusedWrite, StagedOp};
use crate::error::Error;
use crate::formats::batch::BatchState;
use crate::formats::outbox::{Outbox, StagedWrite};
use crate::formats::receipts::{BoundaryDetail, BoundarySurface};
use crate::store::{AssetFile, NewTask, PlannedScreen, ScreenWord, Store, TaskChange};
use crate::verify::check::named;
use crate::verify::context::Batch;
use crate::verify::decide::{self, Decision};
use crate::verify::journal;
use crate::verify::landing::{self, Standing};
use crate::verify::relations::{Graph, Scope};
use crate::verify::ticket::{self, priority_word};

/// One write a screen holds: what the next `publish` would send, or a write awaiting rewrite.
#[derive(Debug, Clone)]
pub struct Target {
    /// The write as a problem names it: by its outbox place, or by its publish record's.
    pub name: String,
    /// The write.
    pub write: StagedWrite,
    /// For a recorded write the boundary refused, what its record says of the refusal.
    pub awaiting: Option<Awaiting>,
    /// Whether the outbox stages a rewrite of this recorded comment, which supersedes it should
    /// the boundary refuse it.
    pub rewritten: bool,
}

/// What a recorded write awaiting rewrite says of its refusal.
#[derive(Debug, Clone)]
pub struct Awaiting {
    /// Where it was refused, where its record says.
    pub detail: Option<BoundaryDetail>,
    /// The refusal's message.
    pub message: String,
}

/// Whether `staged` is a rewrite of the recorded comment `write`: a comment on the same item for
/// the same root cause with another body. It supersedes `write` only where `write`'s own text
/// is refused — awaiting a rewrite, or refused by a screen — and is sent beside it otherwise.
#[must_use]
pub fn rewrites(staged: &StagedWrite, write: &StagedWrite) -> bool {
    matches!(
        (staged, write),
        (
            StagedWrite::Comment { item, root_cause, body },
            StagedWrite::Comment { item: other, root_cause: cause, body: held },
        ) if item == other && root_cause == cause && body != held
    )
}

/// Whether the public boundary refuses the comment `write` where it lands, by one screen; a
/// store whose boundary is inactive, or a screen that cannot decide, refuses nothing here — the
/// publish screens every comment again before it sends one.
#[must_use]
pub fn refuses_comment(store: &Store, write: &StagedWrite) -> bool {
    let StagedWrite::Comment { item, body, .. } = write else {
        return false;
    };
    store.boundary_active()
        && store
            .screen(
                &destination_of(write),
                &[PlannedScreen::Comment {
                    on: item.clone(),
                    body: body.clone(),
                }],
            )
            .is_ok_and(|screened| {
                screened
                    .iter()
                    .any(|one| !matches!(one.verdict, ScreenWord::Admitted))
            })
}

/// The writes a screen of the batch holds: the outbox's copies and comments when `staged`, then
/// each recorded copy or comment the next `publish` resends — refused as a whole call — or that
/// awaits a rewrite, but one the outbox stages again as it stands and a refused comment a staged
/// rewrite supersedes; each recorded write once, as the latest record holding it records it. A
/// resent comment a staged rewrite would supersede if refused is held as [`Target::rewritten`].
///
/// # Errors
///
/// A journal or `pending.json` that does not read.
pub fn targets(
    batch: &Batch<'_>,
    state: &BatchState,
    outbox: &Outbox,
    staged: bool,
) -> Result<Vec<Target>, Error> {
    let journal = journal::read(batch)?;
    let pending = landing::pending(batch)?;
    let mut found: Vec<Target> = Vec::new();
    if staged {
        for (index, write) in outbox.writes.iter().enumerate() {
            if matches!(
                write,
                StagedWrite::Copy { .. } | StagedWrite::Comment { .. }
            ) {
                found.push(Target {
                    name: named(index, write),
                    write: write.clone(),
                    awaiting: None,
                    rewritten: false,
                });
            }
        }
    }
    let staged_count = found.len();
    for one in landing::recorded(batch, state, &journal, &pending) {
        if !matches!(
            one.write,
            StagedWrite::Copy { .. } | StagedWrite::Comment { .. }
        ) || outbox.writes.contains(&one.write)
        {
            continue;
        }
        let rewritten = outbox
            .writes
            .iter()
            .any(|staged| rewrites(staged, &one.write));
        let awaiting = match landing::standing(&one) {
            Standing::StoreRefused { .. } | Standing::HeldToBoard { .. } => None,
            Standing::AwaitingRewrite { .. } if rewritten => continue,
            Standing::AwaitingRewrite { detail, message } => Some(Awaiting { detail, message }),
            _ => continue,
        };
        let target = Target {
            name: landing::named(&one),
            write: one.write.clone(),
            awaiting,
            rewritten,
        };
        match found[staged_count..]
            .iter_mut()
            .find(|held| held.write == one.write)
        {
            Some(held) => *held = target,
            None => found.push(target),
        }
    }
    Ok(found)
}

/// The source a write is screened against: a copy's destination, a comment's item's source.
fn destination_of(write: &StagedWrite) -> String {
    match write {
        StagedWrite::Copy { destination, .. } => destination.clone(),
        StagedWrite::Comment { item, .. } => item
            .split_once(':')
            .map(|(source, _)| source.to_owned())
            .unwrap_or_default(),
        StagedWrite::ReEstimate { .. } | StagedWrite::Relate { .. } => String::new(),
    }
}

/// Write `decision`'s ticket to the drafts source under the batch's project, as `publish`
/// copies it from: an update of the item the batch state binds its ticket to, or a create
/// recorded there. Answers its drafts-source item.
///
/// # Errors
///
/// The store's refusal.
pub fn write_draft(
    batch: &Batch<'_>,
    state: &mut BatchState,
    store: &Store,
    title: &str,
    decision: &Decision,
    record: &Value,
) -> Result<String, Error> {
    let drafts = batch.config.drafts_source.clone();
    let metadata = BTreeMap::from([(batch.record_key(), record.clone())]);
    let status = batch.category_of(decision.status_role);
    let priority = priority_word(decision.priority).to_owned();
    // Only a ticket not yet on its card carries an assignee: the copy that creates the card
    // writes it there.
    let assignee = decision
        .card
        .is_none()
        .then(|| decision.assignee.clone())
        .flatten();
    let written = match state.tickets.get(&decision.slug) {
        Some(item) => {
            holds_assets(store, item, decision)?;
            store.update_task(
                item,
                &TaskChange {
                    title: Some(title.to_owned()),
                    body: Some(decision.body.clone()),
                    status: Some(status),
                    priority: Some(priority),
                    repositories: Some(vec![decision.record.repository.clone()]),
                    metadata,
                    assignee,
                },
            )?
        }
        None => store.create_task(&NewTask {
            source: drafts,
            project: state.project.clone(),
            title: title.to_owned(),
            body: decision.body.clone(),
            status,
            priority,
            labels: decision.labels.clone(),
            repositories: vec![decision.record.repository.clone()],
            metadata,
            assignee,
            assets: decision.assets.clone(),
        })?,
    };
    state
        .tickets
        .insert(decision.slug.clone(), written.id.clone());
    Ok(written.id)
}

/// Refuse to update the drafts-source `item` of `decision`'s ticket — one an earlier publish
/// wrote — when an image the ticket carries is not the one `item` holds: a task's files are
/// written when it is created, and an update writes its content alone, so the copy would carry
/// the files `item` was created with. A ticket carrying no image reads nothing.
fn holds_assets(store: &Store, item: &str, decision: &Decision) -> Result<(), Error> {
    if !decision.assets.iter().any(AssetFile::is_image) {
        return Ok(());
    }
    let held = store.task_assets(item)?;
    for file in decision.assets.iter().filter(|file| file.is_image()) {
        if !held.contains(file) {
            return Err(Error::Refused(format!(
                "the ticket `{slug}`'s image ./{name} is not the one its drafts-source item {item} holds: the item was written with the ticket's files as they were when it was first published, and an update writes its content alone; nothing was copied\nnext: put back ./{name} as it was when the ticket was first published",
                slug = decision.slug,
                name = file.name(),
            )));
        }
    }
    Ok(())
}

/// Make sure the batch's project is in the drafts source, as `publish` does before writing a
/// ticket there the first time.
///
/// # Errors
///
/// The store's refusal.
pub fn ensure_drafts_project(
    batch: &Batch<'_>,
    state: &BatchState,
    store: &Store,
) -> Result<(), Error> {
    let drafts = &batch.config.drafts_source;
    store.ensure_project(
        drafts,
        &state.project,
        &state.project,
        &BTreeMap::new(),
        crate::verify::draft::drafts_project_private(store, drafts),
    )?;
    Ok(())
}

/// What a screen made of one target.
#[derive(Debug, Clone)]
pub enum Outcome {
    /// The boundary admits it.
    Admitted,
    /// The boundary refuses it, or the routes leave it nowhere to land.
    Refused(RefusedWrite),
    /// It could not be screened: its ticket does not decide, or the screen failed.
    Unscreened(String),
}

/// The write a refusal names, for check's document and prepare's task.
fn refused(
    batch: &Batch<'_>,
    target: &Target,
    lands_on: Option<String>,
    verdict: RefusedVerdict,
    surface: Option<BoundarySurface>,
    terms: Vec<String>,
    reason: String,
) -> RefusedWrite {
    let (op, ticket, item, root_cause) = match &target.write {
        StagedWrite::Copy { ticket, .. } => (StagedOp::Copy, batch.ticket_slug(ticket), None, None),
        StagedWrite::Comment {
            item, root_cause, ..
        } => (
            StagedOp::Comment,
            None,
            Some(item.clone()),
            Some(root_cause.clone()),
        ),
        StagedWrite::ReEstimate { item, .. } => {
            (StagedOp::ReEstimate, None, Some(item.clone()), None)
        }
        StagedWrite::Relate { .. } => (StagedOp::Relate, None, None, None),
    };
    RefusedWrite {
        write: target.name.clone(),
        op,
        ticket,
        item,
        root_cause,
        lands_on,
        verdict,
        surface,
        terms,
        reason,
    }
}

/// Screen every target, one call per destination, each copy's ticket written to the drafts
/// source first as it now stands. A store whose public boundary is inactive admits everything
/// unasked. Answers one outcome per target, in order: a write awaiting rewrite that the screen
/// now admits is still refused, as awaiting its rewrite.
///
/// # Errors
///
/// The store's refusal of a drafts-source write, or a working file that does not read.
pub fn screen(
    batch: &Batch<'_>,
    state: &mut BatchState,
    outbox: &Outbox,
    store: &Store,
    targets: &[Target],
) -> Result<Vec<Outcome>, Error> {
    let mut outcomes: Vec<Option<Outcome>> = vec![None; targets.len()];
    if !store.boundary_active() {
        return Ok(targets
            .iter()
            .map(|target| awaited(batch, target, None, Outcome::Admitted))
            .collect());
    }
    let journal = journal::read(batch)?;
    let bound = journal::bound(&journal);
    let latest = journal::latest(&journal, state.read_at_receipt);
    let graph = Graph::of(batch, state, outbox, &bound, Scope::Staged)?;
    let mut by_destination: BTreeMap<String, Vec<(usize, PlannedScreen)>> = BTreeMap::new();
    let mut project_written = false;
    for (at, target) in targets.iter().enumerate() {
        let planned = match &target.write {
            StagedWrite::Copy { ticket: key, .. } => {
                let Some(slug) = batch.ticket_slug(key) else {
                    outcomes[at] = Some(Outcome::Unscreened(
                        "the copy names no ticket of this batch".to_owned(),
                    ));
                    continue;
                };
                let file = match batch.ticket(&slug) {
                    Ok(file) => file,
                    Err(error) => {
                        outcomes[at] = Some(Outcome::Unscreened(error.to_string()));
                        continue;
                    }
                };
                let decision =
                    match decide::decide(batch, state, &bound, &latest, &graph, outbox, &file) {
                        Ok(decision) => decision,
                        Err(message) => {
                            outcomes[at] = Some(Outcome::Unscreened(message));
                            continue;
                        }
                    };
                if !project_written && !state.tickets.contains_key(&decision.slug) {
                    ensure_drafts_project(batch, state, store)?;
                    project_written = true;
                }
                let landing = decide::landing(store, &decision)?;
                let record =
                    ticket::record_value(&decide::carried(store, &landing, &decision.record));
                let item = write_draft(batch, state, store, &file.title, &decision, &record)?;
                PlannedScreen::Task(item)
            }
            StagedWrite::Comment { item, body, .. } => PlannedScreen::Comment {
                on: item.clone(),
                body: body.clone(),
            },
            StagedWrite::ReEstimate { .. } | StagedWrite::Relate { .. } => {
                outcomes[at] = Some(Outcome::Admitted);
                continue;
            }
        };
        by_destination
            .entry(destination_of(&target.write))
            .or_default()
            .push((at, planned));
    }
    for (destination, planned) in by_destination {
        let writes: Vec<PlannedScreen> = planned.iter().map(|(_, one)| one.clone()).collect();
        match store.screen(&destination, &writes) {
            Err(error) => {
                for (at, _) in &planned {
                    outcomes[*at] = Some(Outcome::Unscreened(error.to_string()));
                }
            }
            Ok(screened) => {
                for ((at, _), one) in planned.iter().zip(screened) {
                    let target = &targets[*at];
                    let outcome = match one.verdict {
                        ScreenWord::Admitted => Outcome::Admitted,
                        // A refused comment a staged rewrite supersedes is never sent.
                        _ if target.rewritten => Outcome::Admitted,
                        ScreenWord::Refused {
                            surface,
                            terms,
                            reason,
                        } => Outcome::Refused(refused(
                            batch,
                            target,
                            one.lands_on.clone(),
                            RefusedVerdict::Refused,
                            Some(surface),
                            terms,
                            reason,
                        )),
                        ScreenWord::Unplaceable { reason } => Outcome::Refused(refused(
                            batch,
                            target,
                            None,
                            RefusedVerdict::Unplaceable,
                            Some(BoundarySurface::Unplaceable),
                            Vec::new(),
                            reason,
                        )),
                    };
                    outcomes[*at] = Some(awaited(batch, target, one.lands_on, outcome));
                }
            }
        }
    }
    Ok(outcomes
        .into_iter()
        .map(|outcome| outcome.unwrap_or(Outcome::Admitted))
        .collect())
}

/// `outcome` for `target`, a write awaiting rewrite that it admits still refused as awaiting
/// one: nothing resends a refused write until a rewrite of it is staged.
fn awaited(
    batch: &Batch<'_>,
    target: &Target,
    lands_on: Option<String>,
    outcome: Outcome,
) -> Outcome {
    match (&target.awaiting, outcome) {
        (Some(awaiting), Outcome::Admitted) => {
            let detail = awaiting.detail.clone();
            Outcome::Refused(refused(
                batch,
                target,
                detail
                    .as_ref()
                    .and_then(|detail| detail.destination.clone())
                    .or(lands_on)
                    .or_else(|| Some(destination_of(&target.write))),
                RefusedVerdict::AwaitingRewrite,
                detail.as_ref().map(|detail| detail.surface),
                detail.map(|detail| detail.terms).unwrap_or_default(),
                awaiting.message.clone(),
            ))
        }
        (_, outcome) => outcome,
    }
}

/// The rewrite a refused write takes, as the task and check's problem say it.
#[must_use]
pub fn rewrite_path(batch: &Batch<'_>, refused: &RefusedWrite) -> String {
    if unplaceable(refused) {
        return routing_path(batch, refused);
    }
    match (&refused.ticket, &refused.item, &refused.root_cause) {
        (Some(slug), _, _) => format!(
            "rewrite the ticket `{slug}` so it names none of it, then stage it again with `onefollowup ticket copy --batch {} {slug}`",
            batch.batch
        ),
        (None, Some(item), Some(root_cause)) => format!(
            "stage the comment again, its body rewritten so it names none of it, with `onefollowup ticket comment --batch {} --item {item} --root-cause {root_cause}`",
            batch.batch
        ),
        _ => "rewrite it so it names none of it, and stage it again".to_owned(),
    }
}

/// Whether the routes, rather than its text, keep `refused` from landing: no rewrite of its
/// text places it.
fn unplaceable(refused: &RefusedWrite) -> bool {
    refused.verdict == RefusedVerdict::Unplaceable
        || refused.surface == Some(BoundarySurface::Unplaceable)
}

/// The recovery for a ticket about a private repository that its destination's routes send
/// nowhere declared private: its repositories say truly what it is about and stay as they are;
/// the store's routing is what places it, or it stays unfiled.
fn routing_path(batch: &Batch<'_>, refused: &RefusedWrite) -> String {
    let slug = refused.ticket.as_deref().unwrap_or("<ticket>");
    format!(
        "keep the ticket `{slug}`'s repositories as they are — never change them to get it filed — and either have the store's onetaskgraph configuration route that repository's tickets to a source declared private, then stage it again with `onefollowup ticket copy --batch {} {slug}` and run `onefollowup check --batch {}`, or stage nothing for it and report it as unfiled",
        batch.batch, batch.batch
    )
}

/// `refused` as one problem's message: where it lands, where the boundary stopped, the terms
/// it found, and the rewrite.
#[must_use]
pub fn problem_message(batch: &Batch<'_>, refused: &RefusedWrite) -> String {
    let terms = if refused.terms.is_empty() {
        String::new()
    } else {
        format!(
            ", for {}",
            refused
                .terms
                .iter()
                .map(|term| format!("`{term}`"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    let lands = refused.lands_on.as_deref().unwrap_or("nowhere");
    let surface = refused.surface.map_or("text", BoundarySurface::word);
    match refused.verdict {
        RefusedVerdict::Unplaceable => format!(
            "the routes leave this write nowhere declared private to land: {}; {}",
            refused.reason,
            routing_path(batch, refused)
        ),
        RefusedVerdict::AwaitingRewrite => format!(
            "an earlier publish withheld this write: the public boundary refused it where it lands on `{lands}`, at its {surface}{terms}; it awaits a rewrite: {}",
            rewrite_path(batch, refused)
        ),
        RefusedVerdict::Refused => format!(
            "the public boundary refuses this write where it lands on `{lands}`, which is not declared private: its {surface} names a private repository{terms} ({}); {}",
            refused.reason,
            rewrite_path(batch, refused)
        ),
    }
}
