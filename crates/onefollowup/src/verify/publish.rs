//! `publish`: send the outbox the latest passing `check` held, exactly as it held it, in a
//! handful of batched store calls — one create-only copy of the batch's new tickets and one
//! version-held copy of its bound ones per destination, one `update-many` of its
//! re-estimates and one `comment add-many` of its evidence comments — and receipt every
//! outcome.
//!
//! Under a configuration with relations, a ticket whose edges point to another new ticket is
//! copied after it, so the record it lands with names that ticket's item in its `edges`; the
//! batch's edges are then written in one `task parent set-many` and one `task link add-many`,
//! each edge receipted. An existing item the batch relates, or whose estimate its related
//! tickets now move, is re-estimated in the same `update-many`, which also carries each
//! existing item's assignee, held to what onefollowup last wrote there.
//!
//! An evidence comment on an expired ticket reopens it in that `update-many` (see
//! [`crate::verify::reopen`]); after the comments, one status read and one more `update-many` per
//! board reopen any target grooming expired meanwhile, made only when a target was near expiry.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use indexmap::IndexMap;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{BatchArgs, PublishOutcome, Published, SCHEMA_VERSION, StagedOp};
use crate::comments::ownership::Board;
use crate::config::{Priority, RelationStore, Route, Settings, StatusRole};
use crate::error::Error;
use crate::formats::batch::{BatchState, PublishRecord};
use crate::formats::outbox::{Outbox, StagedWrite};
use crate::formats::pending::{Pending, PendingEntry, PendingState};
use crate::formats::receipts::{AWAITING_TAKEOVER, HELD_TO_BOARD, REASSIGNED_AWAY, RUNS_SHORTENED};
use crate::formats::receipts::{
    AssignAction, AssignOutcome, BOUNDARY_REFUSED, BoundaryDetail, BoundarySurface, CommentOutcome,
    Condition, CopyAction, CopyOutcome, EdgeAction, EdgeStore, Outcome, ReEstimateOutcome,
    ReEstimateWrite, Receipt, ReceiptError, ReceiptJournal, ReceiptResult, ReceiptStatus,
    RelateOutcome, ReopenAction, ReopenOutcome, WriteKind,
};
use crate::formats::ticket::{Edge as RecordEdge, TicketRecord};
use crate::formats::{HeldPriority, Level};
use crate::store::{
    BoardRead, CommentPost, Copied, CopyBatch, EdgeAnswer, EdgeWrite, HeldUpdate, PlannedScreen,
    ScreenWord, Store, StoreError, StoreItem, WriteState,
};
use crate::verify::check::{self, named};
use crate::verify::command;
use crate::verify::context::Batch;
use crate::verify::decide::{self, Bound, Decision, priority_of};
use crate::verify::journal;
use crate::verify::landing::{self, Landing, Recorded, Standing};
use crate::verify::relations::{self, End, Graph, Scope};
use crate::verify::reopen::{self, Reopen};
use crate::verify::routes::{self, Facts};
use crate::verify::screen;
use crate::verify::ticket;

/// What a route's command may print to override its `set`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Override {
    #[serde(default)]
    status_role: Option<StatusRole>,
    #[serde(default)]
    priority: Option<Priority>,
    #[serde(default)]
    labels: Option<Vec<String>>,
    #[serde(default)]
    assignee: Option<String>,
}

/// One ticket's copy, ready to send.
struct Planned {
    index: usize,
    decision: Decision,
    title: String,
    record: Value,
    digest: String,
    item: String,
    /// When it is copied: after every new ticket its edges point to.
    level: usize,
    /// Whether an earlier landed copy of the same content makes it write nothing.
    unchanged: bool,
}

/// What every part of one publish reads.
struct Publishing<'a, 'b> {
    batch: &'a Batch<'b>,
    state: &'a BatchState,
    outbox: &'a Outbox,
    latest: &'a BTreeMap<String, String>,
    bound: &'a Bound,
    graph: &'a Graph,
    store: &'a Store,
    /// Each ticket's card this publish's copies landed, by its root cause.
    cards: &'a BTreeMap<String, String>,
    /// The board's fields of each existing item it writes.
    hosting: &'a Hosting<'a>,
}

/// The receipt kind of a write withheld because its route's command failed.
const ROUTE_COMMAND_FAILED: &str = "route-command-failed";

/// A write held to the board: its receipt's error kind and message.
type Held = (String, String);

/// The board's Host and Owning runs fields of each existing item this publish writes, read by
/// those items' ids in one batched detail read per destination projecting a Host field, the first
/// time a write there needs them — never by listing the board, which reads every ticket to check
/// a handful. Only the host an item's Host field names writes it, and none but the comment pass's
/// takeover-ending write reaches an item under takeover; an evidence comment is no such write,
/// and never asks.
struct Hosting<'a> {
    store: &'a Store,
    host: String,
    key: String,
    drafts: String,
    /// The existing items this publish means to write, read together.
    expected: RefCell<BTreeSet<String>>,
    /// What the read of each item answered.
    read: RefCell<BTreeMap<String, Result<BoardRead, String>>>,
    /// The items this publish's copies created: this host's by their record.
    created: RefCell<BTreeSet<String>>,
}

impl<'a> Hosting<'a> {
    fn new(batch: &Batch<'_>, store: &'a Store) -> Self {
        Self {
            store,
            host: batch.config.host_label.clone(),
            key: batch.record_key(),
            drafts: batch.config.drafts_source.clone(),
            expected: RefCell::new(BTreeSet::new()),
            read: RefCell::new(BTreeMap::new()),
            created: RefCell::new(BTreeSet::new()),
        }
    }

    /// Note `item` as created by this publish.
    fn created(&self, item: &str) {
        self.created.borrow_mut().insert(item.to_owned());
    }

    /// Note each of `items` as one this publish means to write, so the read the first of them
    /// needs reads them all.
    fn expect(&self, items: impl IntoIterator<Item = String>) {
        self.expected.borrow_mut().extend(items);
    }

    /// Whether `item`'s Host field is the board's to say: not an item of the drafts source, one
    /// this publish created, or one of a destination projecting no Host field — which has no Host
    /// but the record's, which prepare read and the version hold keeps, and nothing a person
    /// reassigns.
    fn governs(&self, item: &str) -> bool {
        let source = source_of(item);
        source != self.drafts
            && !self.created.borrow().contains(item)
            && self
                .store
                .projects(source, &self.key, &[crate::comments::ownership::HOST])
    }

    /// Read `item`'s board fields, and with it every expected item of its source not read yet.
    fn read(&self, item: &str) {
        if self.read.borrow().contains_key(item) {
            return;
        }
        let source = source_of(item);
        let mut ids = vec![item.to_owned()];
        ids.extend(
            self.expected
                .borrow()
                .iter()
                .filter(|one| {
                    *one != item
                        && source_of(one) == source
                        && !self.read.borrow().contains_key(*one)
                        && self.governs(one)
                })
                .cloned(),
        );
        let phase = self.store.phase(
            "publish",
            "ownership read",
            &format!("{} items to write on {source}", ids.len()),
        );
        let answered = self.store.read_boards(&ids);
        phase.finish();
        let mut read = self.read.borrow_mut();
        match answered {
            Ok(boards) => read.extend(ids.into_iter().zip(boards.into_iter().map(Ok))),
            Err(error) => {
                let refusal = error.to_string();
                read.extend(ids.into_iter().map(|id| (id, Err(refusal.clone()))));
            }
        }
    }

    /// Whether this host may write `item` now: its board fields, to carry into the write's
    /// record — `None` for an item whose Host field the board does not say — or the kind and
    /// message the write is withheld under.
    fn hold(&self, item: &str) -> Result<Option<Board>, Held> {
        if !self.governs(item) {
            return Ok(None);
        }
        self.read(item);
        let host = &self.host;
        let away = |why: String| {
            (
                REASSIGNED_AWAY.to_owned(),
                format!(
                    "{item} is reassigned away: {why}, so this host (`{host}`) writes nothing to it; publish sends it once its Host field names this host"
                ),
            )
        };
        let board = match self.read.borrow().get(item) {
            Some(Ok(BoardRead::Held(task))) => Board::of(task, &self.key),
            Some(Ok(BoardRead::Gone)) => {
                return Err(away(format!("it is gone from `{}`", source_of(item))));
            }
            answered => {
                let why = match answered {
                    Some(Ok(BoardRead::Failed(why)) | Err(why)) => why.as_str(),
                    _ => "the store answered nothing for it",
                };
                return Err((
                    "store-refused".to_owned(),
                    format!(
                        "reading the Host field of {item} failed, so nothing was written to it: {why}"
                    ),
                ));
            }
        };
        if !board.hosted_by(host) {
            return Err(away(match &board.host {
                Some(other) => format!("its Host field names `{other}`"),
                None => "its Host field names no host".to_owned(),
            }));
        }
        if board.takeover(host) {
            return Err((
                AWAITING_TAKEOVER.to_owned(),
                format!(
                    "{item} is awaiting the takeover: its Host field names this host while its record names {}, so this write waits until the comment pass answers every person's comment on it by a verified reply and ends the takeover; publish sends it then",
                    board
                        .record_host
                        .as_deref()
                        .map_or_else(|| "no host".to_owned(), |old| format!("`{old}`"))
                ),
            ));
        }
        Ok(Some(board))
    }

    /// `record` holding the Host field's host and the Owning runs field's batches a person left
    /// there — so a record read before a takeover ended never writes its old host back — or why
    /// no write may carry them.
    fn carry(board: &Board, item: &str, record: &mut TicketRecord) -> Result<(), Held> {
        if let Some(host) = &board.host {
            record.host.clone_from(host);
        }
        record.owning_batches = board.carried_runs(&record.owning_batches).map_err(|why| {
            (
                RUNS_SHORTENED.to_owned(),
                format!(
                    "{item}: {why}, so no write may carry it or send the record's own value over it"
                ),
            )
        })?;
        Ok(())
    }
}

/// The source `item` is on.
fn source_of(item: &str) -> &str {
    item.split_once(':').map_or("", |(source, _)| source)
}

/// Name in `pending.json` each staged write this publish held to the board, withheld until a
/// later publish sends it, and drop the entry of each such write it sent now, whatever the
/// store answered. Whether `pending` changed.
fn held_to_board(
    batch: &Batch<'_>,
    outbox: &Outbox,
    planned: &[Planned],
    receipts: &[(usize, Receipt)],
    pending: &mut Pending,
) -> bool {
    let recorded_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let journal = batch.work.receipts(&batch.batch).display().to_string();
    let before = pending.entries.clone();
    for (index, receipt) in receipts {
        let Some(write) = outbox.writes.get(*index) else {
            continue;
        };
        // Sent now, or held again: its earlier entry goes either way, the store's own answer
        // standing in the journal for a write that reached it.
        let held =
            receipt_error(receipt).filter(|error| HELD_TO_BOARD.contains(&error.kind.as_str()));
        pending
            .entries
            .retain(|entry| !landing::held_to_board(batch, entry, write));
        let Some(error) = held else {
            continue;
        };
        let withdrawal = planned
            .iter()
            .any(|plan| plan.index == *index && plan.decision.withdrawal);
        pending.entries.push(PendingEntry {
            snapshot: journal.clone(),
            batch: batch.batch.clone(),
            item: receipt
                .card
                .clone()
                .or_else(|| receipt.ticket.clone())
                .unwrap_or_default(),
            write: landing::pending_kind(write, withdrawal),
            state: PendingState::Withheld,
            snapshot_version: None,
            seen_version: None,
            intended: landing::intended(write),
            parts: Vec::new(),
            error: Some(format!("{}: {}", error.kind, error.message)),
            recorded_at: recorded_at.clone(),
        });
    }
    // An entry re-recorded unchanged keeps its first time, so a resend leaves the file as it was.
    for entry in &mut pending.entries {
        if let Some(earlier) = before.iter().find(|one| {
            one.batch == entry.batch
                && one.item == entry.item
                && one.write == entry.write
                && one.intended == entry.intended
                && one.error == entry.error
        }) {
            entry.recorded_at.clone_from(&earlier.recorded_at);
        }
    }
    pending.entries != before
}

/// The error a receipt records, whatever its write.
fn receipt_error(receipt: &Receipt) -> Option<&ReceiptError> {
    match &receipt.outcome {
        Outcome::Copy(copy) => copy.error.as_ref(),
        Outcome::Comment(comment) => comment.error.as_ref(),
        Outcome::ReEstimate(estimate) => estimate.error.as_ref(),
        Outcome::Relate(edge) => edge.error.as_ref(),
        Outcome::Assign(assign) => assign.error.as_ref(),
        Outcome::Reopen(reopen) => reopen.error.as_ref(),
    }
}

/// An existing item's assignee to write, held to what onefollowup last wrote there.
struct Assignment {
    index: usize,
    item: String,
    ticket: Option<String>,
    person: String,
    recorded: Option<String>,
    record: TicketRecord,
}

/// The receipts and outcomes a publish gathers, each in its write's place.
#[derive(Default)]
struct Answers {
    receipts: Vec<(usize, Receipt)>,
    outcomes: Vec<PublishOutcome>,
}

impl Answers {
    fn push(&mut self, index: usize, receipt: Receipt, published: PublishOutcome) {
        self.receipts.push((index, receipt));
        self.outcomes.push(published);
    }
}

/// Whether the store's configuration has the source `name` hold assignees.
fn holds_assignees(store: &Store, name: &str) -> bool {
    store.source_setting(name, "assignees") == Some(Value::Bool(true))
}

/// Run a matched route's `command` before its ticket's write, with `document` on stdin, and
/// read what it overrides; an assignee it names must land on sources that hold one.
///
/// # Errors
///
/// Why the ticket's write is withheld: the command could not run, exited non-zero, printed
/// something else than an override, or assigned someone where `sources` hold no assignee.
fn route_command(
    batch: &Batch<'_>,
    store: &Store,
    route: &Route,
    argv: &[String],
    document: &Value,
    sources: &[&str],
) -> Result<Override, String> {
    let ran = command::run(
        argv,
        &document.to_string(),
        batch.settings.working_directory(),
        batch.settings.environment(),
    );
    let given: Override = match ran {
        Err(error) => return Err(error),
        Ok(ran) if ran.exit != 0 => {
            return Err(format!(
                "the route `{}` command exited {}: {}",
                route.name,
                ran.exit,
                ran.stderr.trim()
            ));
        }
        Ok(ran) if ran.stdout.trim().is_empty() => Override::default(),
        Ok(ran) => serde_json::from_str(&ran.stdout).map_err(|error| {
            format!(
                "the route `{}` command printed what is not an override of `status_role`, `priority`, `labels` and `assignee`: {error}",
                route.name
            )
        })?,
    };
    let unheld = sources
        .iter()
        .find(|source| !holds_assignees(store, source));
    match (&given.assignee, unheld) {
        (Some(person), Some(source)) => Err(format!(
            "the route `{}` command assigned `{person}`, and the source `{source}` does not set `config.assignees: true`, so it holds no assignee",
            route.name
        )),
        _ => Ok(given),
    }
}

fn held(word: &str) -> HeldPriority {
    serde_json::from_value(Value::from(word)).unwrap_or(HeldPriority::None)
}

fn result_of(state: &WriteState) -> ReceiptResult {
    ReceiptResult {
        priority: state.priority.as_deref().map(held),
        status: state.status.as_ref().map(|status| ReceiptStatus {
            category: status.category.clone(),
            name: status.name.clone(),
        }),
        version: state.version.clone(),
    }
}

fn outcome(
    index: usize,
    op: StagedOp,
    item: Option<String>,
    word: &str,
    error: Option<String>,
) -> PublishOutcome {
    PublishOutcome {
        index,
        op,
        item,
        outcome: word.to_owned(),
        error,
    }
}

fn level_word(level: Level) -> &'static str {
    ticket::level_word(level)
}

/// Send the batch's checked outbox.
///
/// # Errors
///
/// A batch not prepared; an outbox the latest passing `check` did not hold exactly as it
/// stands, refused with nothing written; or a journal that could not record every answer,
/// after every write was sent.
#[allow(
    clippy::too_many_lines,
    reason = "one pass over the outbox: plan, persist, send in batched calls, receipt"
)]
pub fn run(settings: &Settings, args: BatchArgs) -> Result<Published, Error> {
    let batch = Batch::new(settings, &args.batch)?;
    let mut state = batch.state()?;
    let staged = batch.outbox()?;
    let receipts_path = batch.work.receipts(&batch.batch);
    let journal = journal::read(&batch)?;
    let mut pending = landing::pending(&batch)?;
    let recorded = landing::recorded(&batch, &state, &journal, &pending);
    // An earlier publish's open writes were each held by a passing `check` when it sent them,
    // so they are resumed with no check since; anything staged since needs one.
    if state.checked.is_none() && (!staged.writes.is_empty() || recorded.is_empty()) {
        return Err(Error::Refused(format!(
            "no `check` of batch `{}` has passed since it was last prepared or published, so nothing was written: run `onefollowup check --batch {}` until it passes",
            batch.batch, batch.batch
        )));
    }
    let current = if staged.writes.is_empty() {
        Vec::new()
    } else {
        check::digests(&batch, &staged)?
    };
    if !staged.writes.is_empty() {
        let checked = state.checked.clone().unwrap_or_default();
        let unchecked: Vec<String> = staged
            .writes
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                checked.get(*index) != current.get(*index) || checked.len() != current.len()
            })
            .map(|(index, write)| named(index, write))
            .collect();
        if !unchecked.is_empty() {
            return Err(Error::Refused(format!(
                "publish sends only what the latest passing `check` held, and {} was staged or changed since; nothing was written: run `onefollowup check --batch {}` until it passes",
                unchecked.join(", "),
                batch.batch
            )));
        }
    }
    let mut bound = journal::bound(&journal);
    let mut opened: Option<Store> = None;
    let mut read_back: BTreeMap<String, StoreItem> = BTreeMap::new();
    let resumed = resume(
        &batch,
        &recorded,
        &mut bound,
        &mut opened,
        &mut pending,
        &mut read_back,
    )?;
    let mut writes = staged.writes.clone();
    // What a passing check held of each write sent, carried into this publish's record; a
    // resumed copy whose ticket changed since is withheld, as is a legacy one whose content
    // renders otherwise than its record says it was sent.
    let mut held_by_check = current;
    let mut unchecked: Vec<usize> = Vec::new();
    let mut rendered: BTreeMap<usize, String> = BTreeMap::new();
    for one in &resumed {
        if writes.contains(&one.write) {
            continue;
        }
        // A comment rewritten on the same item for the same root cause supersedes the recorded
        // one the boundary refuses: the rewrite is sent, and the refused body never.
        if staged
            .writes
            .iter()
            .any(|again| screen::rewrites(again, &one.write))
        {
            if opened.is_none() {
                opened = Some(batch.store()?);
            }
            if opened
                .as_ref()
                .is_some_and(|store| screen::refuses_comment(store, &one.write))
            {
                continue;
            }
        }
        let index = writes.len();
        writes.push(one.write.clone());
        let now = check::digests(
            &batch,
            &Outbox {
                batch: batch.batch.clone(),
                writes: vec![one.write.clone()],
            },
        )?
        .pop()
        .unwrap_or_default();
        match (&one.write, &one.checked) {
            (StagedWrite::Copy { .. }, Some(held)) => {
                if *held != now {
                    unchecked.push(index);
                }
                held_by_check.push(held.clone());
            }
            (StagedWrite::Copy { .. }, None) => {
                if let Some(digest) = &one.digest {
                    rendered.insert(index, digest.clone());
                }
                held_by_check.push(String::new());
            }
            _ => held_by_check.push(now),
        }
    }
    let resumed_count = writes.len() - staged.writes.len();
    if writes.is_empty() {
        return Ok(Published {
            schema_version: SCHEMA_VERSION,
            batch: batch.batch,
            receipts: receipts_path,
            outcomes: Vec::new(),
            resumed: 0,
            store_operations: opened.as_ref().map(Store::operations).unwrap_or_default(),
            governed: opened
                .as_ref()
                .map(crate::api::Governed::of)
                .unwrap_or_default(),
        });
    }
    let outbox = Outbox {
        batch: batch.batch.clone(),
        writes,
    };
    let bound = bound;
    let latest = journal::latest(&journal, state.read_at_receipt);
    let store = match opened {
        Some(store) => store,
        None => batch.store()?,
    };
    let graph = Graph::of(&batch, &state, &outbox, &bound, Scope::Staged)?;
    let hosting = Hosting::new(&batch, &store);
    let mut answers = Answers::default();
    let mut planned: Vec<Planned> = Vec::new();
    let drafts = batch.config.drafts_source.clone();

    // Every copy, decided from the ticket, its kind, its route and prepare's read.
    for (index, write) in outbox.writes.iter().enumerate() {
        let StagedWrite::Copy { ticket: key, .. } = write else {
            continue;
        };
        if unchecked.contains(&index) {
            let message = unchecked_message(&batch, key);
            answers.push(
                index,
                journal::refused_copy(&batch.batch, key, None, "unchecked", &message),
                outcome(index, StagedOp::Copy, None, "unchecked", Some(message)),
            );
            continue;
        }
        let slug = batch.ticket_slug(key).unwrap_or_default();
        let file = batch.ticket(&slug)?;
        let mut decision =
            match decide::decide(&batch, &state, &bound, &latest, &graph, &outbox, &file) {
                Ok(decision) => decision,
                Err(message) => {
                    answers.push(
                        index,
                        journal::refused_copy(&batch.batch, key, None, "invalid", &message),
                        outcome(index, StagedOp::Copy, None, "invalid", Some(message)),
                    );
                    continue;
                }
            };
        let ticket_id = decision.item.clone().unwrap_or_else(|| key.clone());
        if let Some((_, route)) = &decision.route
            && let Some(argv) = &route.command
        {
            let overridden = route_command(
                &batch,
                &store,
                route,
                argv,
                &json!({
                    "schema_version": 1,
                    "ticket": ticket::record_value(&decision.record),
                    "kind": decision.kind.name,
                    "severity": decision.severity,
                    "repository": decision.record.repository,
                    "paths": decision.paths,
                    "route": route.name,
                }),
                &[decision.destination.as_str(), drafts.as_str()],
            );
            match overridden {
                Err(message) => {
                    answers.push(
                        index,
                        journal::refused_copy(
                            &batch.batch,
                            &ticket_id,
                            decision.card.clone(),
                            ROUTE_COMMAND_FAILED,
                            &message,
                        ),
                        outcome(
                            index,
                            StagedOp::Copy,
                            decision.card.clone(),
                            ROUTE_COMMAND_FAILED,
                            Some(message),
                        ),
                    );
                    continue;
                }
                Ok(given) => {
                    if decision.card.is_none()
                        && let Some(role) = given.status_role
                    {
                        decision.status_role = role;
                    }
                    if !decision.priority_kept
                        && let Some(priority) = given.priority
                    {
                        decision.priority = priority;
                        decision.record.board_estimate = match priority {
                            Priority::None => None,
                            other => Some(ticket::level_of(other)),
                        };
                    }
                    if let Some(labels) = given.labels {
                        decision.labels = labels;
                    }
                    if let Some(person) = given.assignee {
                        if decision.card.is_none() {
                            decision.record.board_assignee = Some(person.clone());
                        }
                        decision.assignee = Some(person);
                    }
                }
            }
        }
        if decision.withdrawal {
            match (&decision.card, &decision.read) {
                (None, _) => {
                    let message =
                        "the ticket was never copied, so there is no item to withdraw".to_owned();
                    answers.push(
                        index,
                        journal::refused_copy(
                            &batch.batch,
                            &ticket_id,
                            None,
                            "nothing-to-withdraw",
                            &message,
                        ),
                        outcome(
                            index,
                            StagedOp::Copy,
                            None,
                            "nothing-to-withdraw",
                            Some(message),
                        ),
                    );
                    continue;
                }
                (Some(card), Some(read)) if batch.protected(&read.item.status.category) => {
                    let message = format!(
                        "{card} is at `{}`, a protected status a person decided on, so no batch withdraws it",
                        read.item.status.name
                    );
                    let mut receipt = journal::refused_copy(
                        &batch.batch,
                        &ticket_id,
                        Some(card.clone()),
                        "protected",
                        &message,
                    );
                    if let Outcome::Copy(copy) = &mut receipt.outcome {
                        copy.held = Some(ReceiptResult {
                            priority: Some(held(&read.item.priority)),
                            status: Some(ReceiptStatus {
                                category: read.item.status.category.clone(),
                                name: read.item.status.name.clone(),
                            }),
                            version: read.item.version.clone(),
                        });
                    }
                    answers.push(
                        index,
                        receipt,
                        outcome(
                            index,
                            StagedOp::Copy,
                            Some(card.clone()),
                            "protected",
                            Some(message),
                        ),
                    );
                    continue;
                }
                _ => {}
            }
        }
        planned.push(Planned {
            index,
            title: file.title.clone(),
            record: Value::Null,
            digest: String::new(),
            item: ticket_id,
            decision,
            level: 0,
            unchanged: false,
        });
    }
    levels(&state, &bound, &mut planned);
    // Every existing item written below but one only the batch's edges reach, which is not told
    // until the copies land: read together the first time one of them is written.
    hosting.expect(
        planned
            .iter()
            .filter_map(|plan| plan.decision.card.clone())
            .chain(outbox.writes.iter().filter_map(|write| match write {
                StagedWrite::ReEstimate { item, .. } => Some(item.clone()),
                _ => None,
            })),
    );

    // Level by level: each ticket's record, with the items its edges point to; what this
    // publish sends recorded, and the outbox emptied, before anything is sent; each ticket
    // written to the drafts source under the batch's project; then the level's copies — per
    // destination, new tickets in one create-only copy, bound ones in one copy held to their
    // versions, withdrawals in one held copy that writes their status.
    let mut cards: BTreeMap<String, String> = BTreeMap::new();
    let mut digests = IndexMap::new();
    let mut project_written = false;
    let top = planned.iter().map(|plan| plan.level).max().unwrap_or(0);
    for level in 0..=top {
        for plan in planned.iter_mut().filter(|plan| plan.level == level) {
            // A bound ticket's item is written only where its Host field names this host and
            // no takeover is under way; its record carries the person's Owning runs edit.
            if let Some(card) = plan.decision.card.clone() {
                let held = hosting.hold(&card).and_then(|board| match board {
                    Some(board) => Hosting::carry(&board, &card, &mut plan.decision.record),
                    None => Ok(()),
                });
                if let Err((kind, message)) = held {
                    plan.unchanged = true;
                    answers.push(
                        plan.index,
                        journal::refused_copy(
                            &batch.batch,
                            &plan.item,
                            Some(card.clone()),
                            &kind,
                            &message,
                        ),
                        outcome(plan.index, StagedOp::Copy, Some(card), &kind, Some(message)),
                    );
                    continue;
                }
            }
            record_edges(&batch, &state, &bound, &cards, plan);
            // The record is final now — its edges, priority and assignee decided — so the
            // projections and the body every template sees it in are rendered from it.
            let file = batch.ticket(&plan.decision.slug)?;
            plan.decision.body = decide::rendered(
                &batch,
                &file,
                &plan.decision.kind,
                &plan.decision.destination,
                &mut plan.decision.record,
                &plan.decision.estimate,
            )
            .map_err(Error::Failed)?;
            let landing = decide::landing(&store, &plan.decision)?;
            plan.record =
                ticket::record_value(&decide::carried(&store, &landing, &plan.decision.record));
            plan.digest = ticket::digest(&plan.title, &plan.decision.body, &plan.record);
            digests.insert(plan.index.to_string(), plan.digest.clone());
            if rendered
                .get(&plan.index)
                .is_some_and(|sent| *sent != plan.digest)
            {
                plan.unchanged = true;
                let key = &batch.ticket_key(&plan.decision.slug);
                let message = unchecked_message(&batch, key);
                answers.push(
                    plan.index,
                    journal::refused_copy(
                        &batch.batch,
                        &plan.item,
                        plan.decision.card.clone(),
                        "unchecked",
                        &message,
                    ),
                    outcome(
                        plan.index,
                        StagedOp::Copy,
                        plan.decision.card.clone(),
                        "unchecked",
                        Some(message),
                    ),
                );
                continue;
            }
            // A withdrawal changes the item's status, which the digest does not hold, so it is
            // never an unchanged re-copy.
            if plan.decision.card.is_some()
                && !plan.decision.withdrawal
                && let Some(item) = &plan.decision.item
                && let Some((line, Some(landed))) = journal::last_landed(&journal, item)
                && landed == plan.digest
            {
                plan.unchanged = true;
                answers.push(
                    plan.index,
                    Receipt {
                        batch: batch.batch.clone(),
                        ticket: Some(item.clone()),
                        card: plan.decision.card.clone(),
                        outcome: Outcome::Copy(CopyOutcome {
                            action: CopyAction::SkippedUnchanged,
                            result: None,
                            status_condition: None,
                            priority_condition: None,
                            error: None,
                            held: None,
                            digest: Some(plan.digest.clone()),
                            unchanged_since: Some(line),
                        }),
                    },
                    outcome(
                        plan.index,
                        StagedOp::Copy,
                        plan.decision.card.clone(),
                        "skipped-unchanged",
                        None,
                    ),
                );
            }
        }
        if level == 0 {
            state.publishes.push(PublishRecord {
                journal_from: journal.receipts.len(),
                writes: outbox.writes.clone(),
                digests: digests.clone(),
                checked: held_by_check.clone(),
                saved: IndexMap::new(),
                settled: false,
            });
            state.checked = None;
            batch.save_state(&state)?;
            batch.save_outbox(&Outbox {
                batch: batch.batch.clone(),
                writes: Vec::new(),
            })?;
        } else if let Some(publish) = state.publishes.last_mut() {
            publish.digests = digests.clone();
            batch.save_state(&state)?;
        }
        let sending: Vec<usize> = (0..planned.len())
            .filter(|at| planned[*at].level == level && !planned[*at].unchanged)
            .collect();
        if !project_written
            && sending
                .iter()
                .any(|at| !state.tickets.contains_key(&planned[*at].decision.slug))
        {
            screen::ensure_drafts_project(&batch, &state, &store)?;
            project_written = true;
        }
        for &at in &sending {
            let plan = &mut planned[at];
            plan.item = screen::write_draft(
                &batch,
                &mut state,
                &store,
                &plan.title,
                &plan.decision,
                &plan.record,
            )?;
            // The copy's receipt names the item just saved: its record holds that association
            // before the copy is sent, so settling matches the receipt by it.
            if let Some(publish) = state.publishes.last_mut() {
                publish
                    .saved
                    .insert(plan.index.to_string(), plan.item.clone());
            }
        }
        batch.save_state(&state)?;
        // Each destination's copies screened before any is sent: only the admitted are copied.
        let sending = screened_copies(&batch, &store, &planned, sending, &mut answers);

        let mut groups: BTreeMap<(String, u8), Vec<usize>> = BTreeMap::new();
        for &at in &sending {
            let plan = &planned[at];
            let group = match (&plan.decision.card, plan.decision.withdrawal) {
                (None, _) => 0,
                (Some(_), false) => 1,
                (Some(_), true) => 2,
            };
            groups
                .entry((plan.decision.destination.clone(), group))
                .or_default()
                .push(at);
        }
        for ((destination, group), members) in &groups {
            let plans: Vec<&Planned> = members.iter().map(|at| &planned[*at]).collect();
            let request = CopyBatch {
                destination: destination.clone(),
                items: plans.iter().map(|plan| plan.item.clone()).collect(),
                create: *group == 0,
                preserve_status: *group != 2,
                versions: plans
                    .iter()
                    .filter_map(|plan| {
                        plan.decision
                            .hold
                            .clone()
                            .map(|hold| (plan.item.clone(), hold))
                    })
                    .collect(),
            };
            let phase = store.phase(
                "publish",
                "copy",
                &format!(
                    "{} {} to {destination}",
                    plans.len(),
                    match group {
                        0 => "new tickets",
                        1 => "bound tickets",
                        _ => "withdrawals",
                    }
                ),
            );
            let copied = store.copy(&request);
            phase.finish();
            match copied {
                Ok(copied) => {
                    for plan in plans {
                        let answer = copied.iter().find(|one| one.source == plan.item);
                        if let Some(answer) = answer
                            && answer.error.is_none()
                            && let Some(card) = &answer.item
                            && matches!(answer.action.as_str(), "created" | "updated" | "unchanged")
                        {
                            cards.insert(plan.decision.slug.clone(), card.clone());
                            if *group == 0 {
                                hosting.created(card);
                            }
                        }
                        let (receipt, published) = copy_receipt(&batch, plan, answer);
                        answers.push(plan.index, receipt, published);
                    }
                }
                Err(error) => {
                    for plan in plans {
                        let message = error.to_string();
                        answers.push(
                            plan.index,
                            journal::refused_copy(
                                &batch.batch,
                                &plan.item,
                                plan.decision.card.clone(),
                                "store-refused",
                                &message,
                            ),
                            outcome(
                                plan.index,
                                StagedOp::Copy,
                                plan.decision.card.clone(),
                                "store-refused",
                                Some(message),
                            ),
                        );
                    }
                }
            }
        }
    }

    let publishing = Publishing {
        batch: &batch,
        state: &state,
        outbox: &outbox,
        latest: &latest,
        bound: &bound,
        graph: &graph,
        store: &store,
        cards: &cards,
        hosting: &hosting,
    };
    // A bound ticket re-copied keeps its card's assignee; one its route now names another
    // person for is assigned in the `update-many`, held to what onefollowup last wrote.
    let assignments: Vec<Assignment> = planned
        .iter()
        .filter(|plan| !plan.unchanged)
        .filter_map(|plan| {
            let card = plan.decision.card.clone()?;
            let person = plan.decision.assignee.clone()?;
            let recorded = plan.decision.record.board_assignee.clone();
            (recorded.as_deref() != Some(person.as_str())).then(|| Assignment {
                index: plan.index,
                item: card,
                ticket: Some(plan.item.clone()),
                person,
                recorded,
                record: plan.decision.record.clone(),
            })
        })
        .collect();
    let now = chrono::Utc::now();
    let reopens = reopens(
        &batch,
        &state,
        &outbox,
        &journal,
        &read_back,
        &now,
        &mut answers,
    );
    let carried: BTreeSet<String> = reopens.iter().map(|one| one.item.clone()).collect();
    let withheld = updates(&publishing, assignments, reopens, &mut answers);
    comments(&batch, &outbox, &store, &withheld, &mut answers);
    overdue(&publishing, &journal, &carried, &now, &mut answers);
    edges(&publishing, &mut answers);

    let Answers {
        mut receipts,
        mut outcomes,
    } = answers;
    outcomes.sort_by_key(|one| one.index);
    receipts.sort_by_key(|(index, _)| *index);
    let held = held_to_board(&batch, &outbox, &planned, &receipts, &mut pending);
    let receipts: Vec<Receipt> = receipts.into_iter().map(|(_, receipt)| receipt).collect();
    let sent = outcomes.len();
    if let Err(error) = journal::append(&batch, &receipts) {
        return Err(Error::Failed(format!(
            "publish sent the batch's {sent} writes and could not record their {} receipts: {error}; next: make the journal writable again and run `onefollowup settle --batch {}`, which reads back each write whose answer was not recorded",
            receipts.len(),
            batch.batch
        )));
    }
    // A write an earlier release left `unknown` is no longer pending once its resend lands.
    let landed: Vec<StagedWrite> = recorded
        .iter()
        .filter(|one| one.legacy && resumed.iter().any(|again| again.write == one.write))
        .filter(|one| {
            receipts.iter().any(|receipt| {
                landing::answers(&one.write, receipt, one.ticket_item.as_deref())
                    && landing::standing(&landing::Recorded {
                        receipt: Some(receipt.clone()),
                        ..Recorded::clone(one)
                    }) == Standing::Confirmed
            })
        })
        .map(|one| one.write.clone())
        .collect();
    forget_unknown(&batch, &mut pending, &landed)?;
    if held {
        crate::work::write(&batch.work.pending(), &pending)?;
    }
    Ok(Published {
        schema_version: SCHEMA_VERSION,
        batch: batch.batch,
        receipts: receipts_path,
        outcomes,
        resumed: resumed_count,
        store_operations: store.operations(),
        governed: crate::api::Governed::of(&store),
    })
}

/// The open writes of earlier publishes this one sends again: each no receipt confirms that the
/// read-back does not find, and each the store refused as a whole call. A copy the read-back
/// finds binds its ticket to the card found, so nothing creates a second one; an earlier
/// release's `unknown` write found or confirmed leaves `pending.json`. Each is answered as the
/// latest record holding it records it, so its digests say what a check last held of it.
///
/// # Errors
///
/// A read-back that cannot tell whether a write landed — nothing is written then — or a
/// `pending.json` that cannot be written.
fn resume(
    batch: &Batch<'_>,
    recorded: &[Recorded],
    bound: &mut Bound,
    opened: &mut Option<Store>,
    pending: &mut Pending,
    read_back: &mut BTreeMap<String, StoreItem>,
) -> Result<Vec<Recorded>, Error> {
    let asked: Vec<&Recorded> = recorded
        .iter()
        .filter(|one| landing::standing(one) == Standing::Unconfirmed)
        .collect();
    let landings = if asked.is_empty() {
        Vec::new()
    } else {
        let store = batch.store()?;
        let (landings, found) = landing::read_back_reading(batch, &store, bound, &asked);
        *read_back = found;
        *opened = Some(store);
        landings
    };
    let unsure: Vec<String> = asked
        .iter()
        .zip(&landings)
        .filter_map(|(one, landing)| match landing {
            Landing::Inconclusive(why) => Some(format!("{} ({why})", landing::named(one))),
            _ => None,
        })
        .collect();
    if !unsure.is_empty() {
        return Err(Error::Failed(format!(
            "publish could not tell whether {} of batch `{}` landed, so nothing was written and nothing is sent twice: {}; next: run `onefollowup publish --batch {}` again once the store answers its reads",
            if unsure.len() == 1 {
                "an earlier write"
            } else {
                "earlier writes"
            },
            batch.batch,
            unsure.join("; "),
            batch.batch
        )));
    }
    let mut resumed = Vec::new();
    let mut settled = Vec::new();
    for one in recorded {
        let landing = asked
            .iter()
            .position(|asked| std::ptr::eq(*asked, one))
            .and_then(|at| landings.get(at));
        match (landing::standing(one), landing) {
            (Standing::StoreRefused { .. } | Standing::HeldToBoard { .. }, _)
            | (Standing::Unconfirmed, Some(Landing::Missing)) => {
                // The latest record holding a write says what a check last held of it.
                match resumed
                    .iter_mut()
                    .find(|again: &&mut Recorded| again.write == one.write)
                {
                    Some(again) => *again = one.clone(),
                    None => resumed.push(one.clone()),
                }
            }
            (Standing::Unconfirmed, Some(Landing::Landed { card, version })) => {
                if let (Some(item), Some(card)) = (&one.ticket_item, card) {
                    bound
                        .entry(item.clone())
                        .or_insert_with(|| (card.clone(), version.clone()));
                }
                if one.legacy {
                    settled.push(one.write.clone());
                }
            }
            (Standing::Confirmed | Standing::Nothing, _) if one.legacy => {
                settled.push(one.write.clone());
            }
            _ => {}
        }
    }
    forget_unknown(batch, pending, &settled)?;
    Ok(resumed)
}

/// Why a resumed copy was withheld: its ticket no longer holds what the check that held it did.
fn unchecked_message(batch: &Batch<'_>, ticket: &str) -> String {
    let slug = batch.ticket_slug(ticket).unwrap_or_default();
    format!(
        "{ticket} changed since the passing `check` that held its copy, so the change was not sent; next: stage it again with `onefollowup ticket copy --batch {} {slug}` and run `onefollowup check --batch {}` until it passes",
        batch.batch, batch.batch
    )
}

/// Drop from `pending.json` each `unknown` entry an earlier release left for one of `writes`.
///
/// # Errors
///
/// A `pending.json` that cannot be written.
fn forget_unknown(
    batch: &Batch<'_>,
    pending: &mut Pending,
    writes: &[StagedWrite],
) -> Result<(), Error> {
    let before = pending.entries.len();
    pending.entries.retain(|entry| {
        !writes
            .iter()
            .any(|write| landing::leaves_unknown(batch, entry, write))
    });
    if pending.entries.len() != before {
        crate::work::write(&batch.work.pending(), pending)?;
    }
    Ok(())
}

/// What an answer of a batched write is receipted as: its outcome, or `store-refused` for an
/// `error` the source gave about the request itself — onetaskgraph answers each item of a
/// request the source refused whole with that refusal — so the write is resumed.
fn refused_word(answer: &crate::store::BatchAnswer) -> String {
    if answer.outcome == "error"
        && answer
            .reason
            .as_deref()
            .is_some_and(landing::request_refused)
    {
        "store-refused".to_owned()
    } else {
        answer.outcome.clone()
    }
}

/// Give each planned copy its level: one past the deepest new ticket of this publish its
/// edges point to, so that ticket's card exists when its own record is written. A cycle is
/// cut at the number of tickets.
fn levels(state: &BatchState, bound: &Bound, planned: &mut [Planned]) {
    let new: BTreeMap<String, usize> = planned
        .iter()
        .enumerate()
        .filter(|(_, plan)| plan.decision.card.is_none())
        .map(|(at, plan)| (plan.decision.slug.clone(), at))
        .collect();
    let cap = planned.len();
    for _ in 0..cap {
        let mut moved = false;
        for at in 0..planned.len() {
            let level = planned[at]
                .decision
                .edges
                .iter()
                .filter_map(|(_, to)| match to {
                    End::Ticket(slug) if relations::card(state, bound, slug).is_none() => {
                        new.get(slug).copied()
                    }
                    _ => None,
                })
                .filter(|other| *other != at)
                .map(|other| (planned[other].level + 1).min(cap))
                .max()
                .unwrap_or(0);
            if level != planned[at].level {
                planned[at].level = level;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
}

/// The item an end stands for now: an item, or a ticket's card — landed by this publish, or
/// by an earlier one.
fn item_of(
    state: &BatchState,
    bound: &Bound,
    cards: &BTreeMap<String, String>,
    end: &End,
) -> Option<String> {
    match end {
        End::Item(item) => Some(item.clone()),
        End::Ticket(slug) => cards
            .get(slug)
            .cloned()
            .or_else(|| relations::card(state, bound, slug)),
    }
}

/// Record in a ticket's record each edge from it whose `to` has an item, beside the edges its
/// card already records.
fn record_edges(
    batch: &Batch<'_>,
    state: &BatchState,
    bound: &Bound,
    cards: &BTreeMap<String, String>,
    plan: &mut Planned,
) {
    let mut edges: Vec<RecordEdge> = plan
        .decision
        .read
        .as_ref()
        .and_then(|read| decide::item_record(batch, read))
        .and_then(|record| record.edges)
        .unwrap_or_default();
    for (relation, to) in &plan.decision.edges {
        if let Some(to) = item_of(state, bound, cards, to) {
            let edge = RecordEdge {
                relation: relation.clone(),
                to,
            };
            if !edges.contains(&edge) {
                edges.push(edge);
            }
        }
    }
    plan.decision.record.edges = (!edges.is_empty()).then_some(edges);
}

/// The first route an existing item matches, as its record and content state its facts.
fn item_route<'a>(
    publishing: &Publishing<'_, 'a>,
    item: &str,
    record: &TicketRecord,
    content: &str,
) -> Option<&'a Route> {
    let batch = publishing.batch;
    let kind = record
        .kind
        .clone()
        .unwrap_or_else(|| batch.config.default_kind.clone());
    let severity = ticket::severity(record.impact.as_ref(), content, &batch.config.rubric);
    let counts = publishing.graph.counts(
        batch,
        publishing.state,
        publishing.bound,
        &End::Item(item.to_owned()),
    );
    routes::first(
        &batch.config.routes,
        &Facts {
            kind: &kind,
            severity: severity.as_deref(),
            repository: &record.repository,
            paths: &[],
            relations: &counts,
        },
    )
    .map(|(_, route)| route)
}

fn copy_receipt(
    batch: &Batch<'_>,
    plan: &Planned,
    answer: Option<&Copied>,
) -> (Receipt, PublishOutcome) {
    let decision = &plan.decision;
    let priority_condition = decision.read.as_ref().map(|read| Condition {
        held: Some(read.item.priority.clone()),
        met: !decision.priority_kept,
    });
    let Some(answer) = answer else {
        let message = "the copy answered nothing for this ticket".to_owned();
        return (
            journal::refused_copy(
                &batch.batch,
                &plan.item,
                decision.card.clone(),
                "unanswered",
                &message,
            ),
            outcome(
                plan.index,
                StagedOp::Copy,
                decision.card.clone(),
                "unanswered",
                Some(message),
            ),
        );
    };
    let action = match answer.action.as_str() {
        "created" => CopyAction::Created,
        "updated" => CopyAction::Updated,
        "unchanged" => CopyAction::Unchanged,
        "skipped" => CopyAction::Skipped,
        "orphaned" => CopyAction::Orphaned,
        _ => CopyAction::Failed,
    };
    let card = answer.item.clone().or_else(|| decision.card.clone());
    let error = answer.error.as_ref().map(|(kind, message)| ReceiptError {
        kind: kind.clone(),
        message: message.clone(),
        boundary: None,
    });
    let word = error
        .as_ref()
        .map_or_else(|| answer.action.clone(), |error| error.kind.clone());
    let receipt = Receipt {
        batch: batch.batch.clone(),
        ticket: Some(plan.item.clone()),
        card: card.clone(),
        outcome: Outcome::Copy(CopyOutcome {
            action,
            result: answer.result.as_ref().map(result_of),
            status_condition: None,
            priority_condition,
            held: answer.held.as_ref().map(result_of),
            digest: Some(plan.digest.clone()),
            unchanged_since: None,
            error,
        }),
    };
    let message = answer.error.as_ref().map(|(_, message)| message.clone());
    (
        receipt,
        outcome(plan.index, StagedOp::Copy, card, &word, message),
    )
}

/// The existing items the batch's edges reach without a staged re-estimate: each `from`
/// item to record a new edge in, and each `to` item a rollup feeds, with the edges to record.
fn implied(publishing: &Publishing<'_, '_>) -> IndexMap<String, Vec<RecordEdge>> {
    let mut implied: IndexMap<String, Vec<RecordEdge>> = IndexMap::new();
    let Publishing {
        batch,
        state,
        bound,
        cards,
        graph,
        ..
    } = publishing;
    let planned_card = |end: &End| match end {
        End::Ticket(slug) => {
            let key = batch.ticket_key(slug);
            let staged =
                publishing.outbox.writes.iter().any(
                    |write| matches!(write, StagedWrite::Copy { ticket, .. } if *ticket == key),
                );
            (!staged)
                .then(|| relations::card(state, bound, slug))
                .flatten()
        }
        End::Item(item) => Some(item.clone()),
    };
    for edge in &graph.edges {
        let Some(relation) = graph.relation(batch, &edge.relation) else {
            continue;
        };
        if let Some(from) = planned_card(&edge.from)
            && let Some(to) = item_of(state, bound, cards, &edge.to)
        {
            let recorded = decide::read_of(state, &from)
                .and_then(|read| decide::item_record(batch, read))
                .and_then(|record| record.edges)
                .unwrap_or_default();
            let wanted = RecordEdge {
                relation: relation.name.clone(),
                to,
            };
            if !recorded.contains(&wanted) {
                let edges = implied.entry(from).or_default();
                if !edges.contains(&wanted) {
                    edges.push(wanted);
                }
            }
        }
        if relation.rollup != crate::config::Rollup::None
            && let Some(to) = planned_card(&edge.to)
        {
            implied.entry(to).or_default();
        }
    }
    implied
}

/// One write of an item's `update-many`, and what its answer is receipted as: a re-estimate
/// carries the reopen of its item where its evidence comment owes one.
enum Entry {
    ReEstimate(usize, HeldUpdate, ReEstimateOutcome, Option<Box<Reopen>>),
    Assign(usize, HeldUpdate, Box<Assignment>),
    Reopen(HeldUpdate, Box<Reopen>),
}

impl Entry {
    /// Where it goes in its `update-many`: a reopen first, each assignee last, after the item's
    /// other writes, which hold to its version.
    fn order(&self) -> u8 {
        match self {
            Self::Reopen(..) => 0,
            Self::ReEstimate(..) => 1,
            Self::Assign(..) => 2,
        }
    }

    fn update(&self) -> &HeldUpdate {
        match self {
            Self::ReEstimate(_, update, ..)
            | Self::Assign(_, update, _)
            | Self::Reopen(update, _) => update,
        }
    }
}

/// Each reopen the batch's evidence comments owe, from prepare's read of each target and the
/// journal: an expired target not answered before, unless the read-back of a resumed publish
/// finds it reopened, its answer lost — receipted confirmed, never sent again. A target whose
/// expiry record this does not read is receipted with why.
fn reopens(
    batch: &Batch<'_>,
    state: &BatchState,
    outbox: &Outbox,
    journal: &ReceiptJournal,
    read_back: &BTreeMap<String, StoreItem>,
    now: &chrono::DateTime<chrono::Utc>,
    answers: &mut Answers,
) -> Vec<Reopen> {
    let mut owed: Vec<Reopen> = Vec::new();
    for (index, write) in outbox.writes.iter().enumerate() {
        let StagedWrite::Comment {
            item, root_cause, ..
        } = write
        else {
            continue;
        };
        if reopen::answered(journal, item)
            || owed.iter().any(|one| one.item == *item)
            || answers.receipts.iter().any(|(_, receipt)| {
                receipt.card.as_deref() == Some(item.as_str())
                    && matches!(receipt.outcome, Outcome::Reopen(_))
            })
        {
            continue;
        }
        let Some(read) = decide::read_of(state, item) else {
            continue;
        };
        let carried = Reopen {
            index,
            item: item.clone(),
            root_cause: root_cause.clone(),
            version: read.item.version.clone(),
            record: match reopen::standing(batch.config, &read.item) {
                reopen::Standing::Expired(record) => record.reopened(now),
                reopen::Standing::Unreadable(why) => {
                    let message = format!(
                        "{item} is closed with an expiry record this does not read ({why}), so its evidence does not reopen it"
                    );
                    answers.push(
                        index,
                        reopen_receipt(
                            batch,
                            item,
                            root_cause,
                            ReopenAction::Left,
                            None,
                            Some(reopen::error(reopen::UNREADABLE, message.clone())),
                        ),
                        outcome(
                            index,
                            StagedOp::Reopen,
                            Some(item.clone()),
                            reopen::UNREADABLE,
                            Some(message),
                        ),
                    );
                    continue;
                }
                reopen::Standing::Not => continue,
            },
        };
        if read_back
            .get(item)
            .is_some_and(|found| reopen::reads_reopened(batch.config, found))
        {
            answers.push(
                index,
                reopen_receipt(
                    batch,
                    item,
                    root_cause,
                    ReopenAction::Confirmed,
                    read_back.get(item).and_then(|found| found.version.clone()),
                    None,
                ),
                outcome(
                    index,
                    StagedOp::Reopen,
                    Some(item.clone()),
                    "confirmed",
                    None,
                ),
            );
            continue;
        }
        owed.push(carried);
    }
    owed
}

/// A reopen's receipt.
fn reopen_receipt(
    batch: &Batch<'_>,
    item: &str,
    root_cause: &str,
    action: ReopenAction,
    version: Option<String>,
    error: Option<ReceiptError>,
) -> Receipt {
    Receipt {
        batch: batch.batch.clone(),
        ticket: None,
        card: Some(item.to_owned()),
        outcome: Outcome::Reopen(ReopenOutcome {
            root_cause: root_cause.to_owned(),
            action,
            version,
            error,
        }),
    }
}

/// Receipt `reopen` by its `update-many`'s answer: `word` and `error` as the entry it rode in was
/// receipted, `version` what the write left.
fn answer_reopen(
    batch: &Batch<'_>,
    reopen: &Reopen,
    word: &str,
    error: Option<String>,
    version: Option<String>,
    answers: &mut Answers,
) {
    let action = match (word, &error) {
        (_, None) => ReopenAction::Written,
        ("version-moved" | "held", _) => ReopenAction::Left,
        _ => ReopenAction::Failed,
    };
    answers.push(
        reopen.index,
        reopen_receipt(
            batch,
            &reopen.item,
            &reopen.root_cause,
            action,
            version.filter(|_| error.is_none()),
            error
                .as_ref()
                .map(|message| reopen::error(word, message.clone())),
        ),
        outcome(
            reopen.index,
            StagedOp::Reopen,
            Some(reopen.item.clone()),
            word,
            error,
        ),
    );
}

/// After the comments: one status read per board of the targets whose comment landed and that
/// prepare read open and near expiry, or whose reopen found them changed since prepare read
/// them, then one `update-many` per board reopening each that read finds expired, held to its
/// version. Neither is sent without such a target.
fn overdue(
    publishing: &Publishing<'_, '_>,
    journal: &ReceiptJournal,
    carried: &BTreeSet<String>,
    now: &chrono::DateTime<chrono::Utc>,
    answers: &mut Answers,
) {
    let Publishing {
        batch,
        state,
        outbox,
        store,
        ..
    } = publishing;
    let moved: BTreeSet<String> = answers
        .receipts
        .iter()
        .filter(|(_, receipt)| {
            matches!(&receipt.outcome, Outcome::Reopen(one)
                if one.action == ReopenAction::Left
                    && one.error.as_ref().is_some_and(|error| error.kind == reopen::VERSION_MOVED))
        })
        .filter_map(|(_, receipt)| receipt.card.clone())
        .collect();
    let mut by_source: BTreeMap<String, Vec<(usize, String, String)>> = BTreeMap::new();
    for (index, write) in outbox.writes.iter().enumerate() {
        let StagedWrite::Comment {
            item, root_cause, ..
        } = write
        else {
            continue;
        };
        let landed = answers.outcomes.iter().any(|one| {
            one.index == index && one.op == StagedOp::Comment && one.outcome == "written"
        });
        let wanted = moved.contains(item)
            || (!carried.contains(item)
                && !reopen::answered(journal, item)
                && reopen::near_expiry(batch.config, state, item, now));
        if !landed || !wanted || by_source.values().flatten().any(|(_, one, _)| one == item) {
            continue;
        }
        let source = item
            .split_once(':')
            .map(|(source, _)| source.to_owned())
            .unwrap_or_default();
        by_source
            .entry(source)
            .or_default()
            .push((index, item.clone(), root_cause.clone()));
    }
    for (source, targets) in by_source {
        let ids: Vec<String> = targets.iter().map(|(_, item, _)| item.clone()).collect();
        let phase = store.phase(
            "publish",
            "post-comment read",
            &format!("{} items near expiry on {source}", ids.len()),
        );
        let read = store.read(&ids, false);
        phase.finish();
        let Ok(read) = read else {
            // Unread, the targets stand as found; grooming's next pass reads their evidence.
            continue;
        };
        let mut owed: Vec<Reopen> = Vec::new();
        for ((index, item, root_cause), found) in targets.iter().zip(read) {
            let Some(found) = found.item else {
                continue;
            };
            match reopen::standing(batch.config, &found) {
                reopen::Standing::Expired(record) => owed.push(Reopen {
                    index: *index,
                    item: item.clone(),
                    root_cause: root_cause.clone(),
                    version: found.version.clone(),
                    record: record.reopened(now),
                }),
                reopen::Standing::Unreadable(why) => {
                    let message = format!(
                        "{item} is closed with an expiry record this does not read ({why}), so its evidence does not reopen it"
                    );
                    answers.push(
                        *index,
                        reopen_receipt(
                            batch,
                            item,
                            root_cause,
                            ReopenAction::Left,
                            None,
                            Some(reopen::error(reopen::UNREADABLE, message.clone())),
                        ),
                        outcome(
                            *index,
                            StagedOp::Reopen,
                            Some(item.clone()),
                            reopen::UNREADABLE,
                            Some(message),
                        ),
                    );
                }
                reopen::Standing::Not => {}
            }
        }
        if owed.is_empty() {
            continue;
        }
        let updates: Vec<HeldUpdate> = owed
            .iter()
            .map(|one| {
                let (status, metadata) = reopen::write(batch.config, one);
                HeldUpdate {
                    item: one.item.clone(),
                    if_version: one.version.clone(),
                    status: Some(status),
                    metadata,
                    ..HeldUpdate::default()
                }
            })
            .collect();
        let phase = store.phase(
            "publish",
            "reopen",
            &format!("{} expired items on {source}", updates.len()),
        );
        let answered = store.update_many(&source, &updates);
        phase.finish();
        for (at, one) in owed.iter().enumerate() {
            let (word, error, version) = answer_word(&answered, at, None);
            answer_reopen(batch, one, &word, error, version, answers);
        }
    }
}

/// The word, error and resulting version the `update-many` answer `answered` gives its entry
/// `at`; `held` words a `held` answer.
fn answer_word(
    answered: &Result<Vec<crate::store::BatchAnswer>, StoreError>,
    at: usize,
    held: Option<String>,
) -> (String, Option<String>, Option<String>) {
    let answer = answered.as_ref().ok().and_then(|answers| answers.get(at));
    match (answered, answer) {
        (Err(error), _) => ("store-refused".to_owned(), Some(error.to_string()), None),
        (Ok(_), None) => (
            "unanswered".to_owned(),
            Some("the update answered nothing".to_owned()),
            None,
        ),
        (Ok(_), Some(answer)) => (
            refused_word(answer),
            match answer.outcome.as_str() {
                "written" => None,
                "version-moved" => Some(format!(
                    "{} moved to version {} since it was read, so nothing was written over the change",
                    answer.item,
                    answer.current_version.clone().unwrap_or_default()
                )),
                "held" => Some(held.unwrap_or_else(|| {
                    format!(
                        "{} no longer holds what it was read at, so nothing was written",
                        answer.item
                    )
                })),
                _ => Some(answer.reason.clone().unwrap_or_default()),
            },
            answer.version.clone(),
        ),
    }
}

/// One `update-many` per source: each staged re-estimate, each item the batch's edges reach,
/// and each existing item's assignee, after them and held to what onefollowup last wrote.
#[allow(
    clippy::too_many_lines,
    reason = "one pass: decide each item's update, send per source, receipt each answer"
)]
fn updates(
    publishing: &Publishing<'_, '_>,
    assignments: Vec<Assignment>,
    reopens: Vec<Reopen>,
    answers: &mut Answers,
) -> Vec<(String, String, String)> {
    let Publishing {
        batch,
        state,
        outbox,
        latest,
        bound,
        graph,
        store,
        hosting,
        ..
    } = publishing;
    let mut targets: Vec<(usize, String, Vec<RecordEdge>, bool)> = outbox
        .writes
        .iter()
        .enumerate()
        .filter_map(|(index, write)| match write {
            StagedWrite::ReEstimate { item, .. } => Some((index, item.clone(), Vec::new(), true)),
            _ => None,
        })
        .collect();
    let mut next = outbox.writes.len();
    for (item, edges) in implied(publishing) {
        match targets.iter_mut().find(|(_, one, _, _)| *one == item) {
            Some(target) => target.2 = edges,
            None => {
                targets.push((next, item, edges, false));
                next += 1;
            }
        }
    }
    let mut by_source: BTreeMap<String, Vec<Entry>> = BTreeMap::new();
    let mut withheld: Vec<(String, String, String)> = Vec::new();
    hosting.expect(targets.iter().map(|(_, item, _, _)| item.clone()));
    for (index, item, edges, staged) in targets {
        let board = match hosting.hold(&item) {
            Ok(board) => board,
            Err((kind, message)) => {
                answers.push(
                    index,
                    re_estimate_refused(batch, &item, None, &kind, &message),
                    outcome(
                        index,
                        StagedOp::ReEstimate,
                        Some(item.clone()),
                        &kind,
                        Some(message.clone()),
                    ),
                );
                withheld.push((item.clone(), kind, message));
                continue;
            }
        };
        let (estimated, count, mut record, read) =
            match decide::re_estimate(batch, state, outbox, bound, graph, &item) {
                Ok(found) => found,
                Err(message) => {
                    answers.push(
                        index,
                        re_estimate_refused(batch, &item, None, "invalid", &message),
                        outcome(
                            index,
                            StagedOp::ReEstimate,
                            Some(item.clone()),
                            "invalid",
                            Some(message),
                        ),
                    );
                    continue;
                }
            };
        if let Some(board) = &board
            && let Err((kind, message)) = Hosting::carry(board, &item, &mut record)
        {
            answers.push(
                index,
                re_estimate_refused(batch, &item, None, &kind, &message),
                outcome(
                    index,
                    StagedOp::ReEstimate,
                    Some(item.clone()),
                    &kind,
                    Some(message.clone()),
                ),
            );
            withheld.push((item.clone(), kind, message));
            continue;
        }
        let unrecorded = edges.is_empty();
        if !edges.is_empty() {
            let mut held_edges = record.edges.take().unwrap_or_default();
            held_edges.extend(edges);
            record.edges = Some(held_edges);
        }
        let held_now = priority_of(&read.item.priority);
        let stored = record
            .board_estimate
            .map_or(Priority::None, |level| match level {
                Level::Urgent => Priority::Urgent,
                Level::High => Priority::High,
                Level::Medium => Priority::Medium,
                Level::Low => Priority::Low,
            });
        let following = held_now == stored;
        // The route the item now matches sets its priority over the estimate, as it does a
        // copy's, and names the person it is assigned to.
        let route = if batch.config.routes.is_empty() {
            None
        } else {
            item_route(publishing, &item, &record, &read.item.content)
        };
        let mut written = route
            .and_then(|route| route.set.priority)
            .map_or(estimated.level, ticket::level_of);
        let mut person = route.and_then(|route| route.set.assignee.clone());
        // Its route's command runs before its write, as before a copy's; what it prints
        // overrides the route's `set`, and its failure withholds this item's writes alone.
        if let Some(route) = route
            && let Some(argv) = &route.command
        {
            let kind = record
                .kind
                .clone()
                .unwrap_or_else(|| batch.config.default_kind.clone());
            let document = json!({
                "schema_version": 1,
                "ticket": ticket::record_value(&record),
                "kind": kind,
                "severity": ticket::severity(
                    record.impact.as_ref(),
                    &read.item.content,
                    &batch.config.rubric,
                ),
                "repository": record.repository,
                "paths": Vec::<String>::new(),
                "route": route.name,
            });
            match route_command(batch, store, route, argv, &document, &[source_of(&item)]) {
                Err(message) => {
                    answers.push(
                        index,
                        re_estimate_refused(
                            batch,
                            &item,
                            Some(read.item.title.clone()),
                            ROUTE_COMMAND_FAILED,
                            &message,
                        ),
                        outcome(
                            index,
                            StagedOp::ReEstimate,
                            Some(item.clone()),
                            ROUTE_COMMAND_FAILED,
                            Some(message.clone()),
                        ),
                    );
                    withheld.push((item.clone(), ROUTE_COMMAND_FAILED.to_owned(), message));
                    continue;
                }
                Ok(given) => {
                    if let Some(priority) = given.priority {
                        written = ticket::level_of(priority);
                    }
                    if given.assignee.is_some() {
                        person = given.assignee;
                    }
                }
            }
        }
        // An item only the batch's edges reach is written when they move something of it.
        if !staged
            && unrecorded
            && estimated.level == record.priority_estimate
            && (!following || record.board_estimate == Some(written))
            && person
                .as_deref()
                .is_none_or(|person| record.board_assignee.as_deref() == Some(person))
        {
            continue;
        }
        record.priority_estimate = estimated.level;
        if following {
            record.board_estimate = Some(written);
        }
        // A record 0.5.0 wrote carries no `impact`: what the legacy read found is written there.
        if record.impact.is_none() {
            record.impact = ticket::legacy_impact(&read.item.content, &batch.config.rubric);
        }
        let body = estimated
            .line
            .as_ref()
            .and_then(|line| {
                ticket::replace_estimate_line(
                    &read.item.content,
                    line,
                    &batch.config.estimate.line_label,
                )
            })
            .unwrap_or_else(|| read.item.content.clone());
        let update = HeldUpdate {
            item: item.clone(),
            if_version: latest
                .get(&item)
                .cloned()
                .or_else(|| read.item.version.clone()),
            title: None,
            body: Some(body),
            status: None,
            repositories: None,
            priority: following.then(|| level_word(written).to_owned()),
            when_priority: if following {
                vec![read.item.priority.clone()]
            } else {
                Vec::new()
            },
            metadata: BTreeMap::from([(
                batch.record_key(),
                ticket::record_value(&decide::carried(store, source_of(&item), &record)),
            )]),
            assignee: None,
            when_assignees: None,
            duplicate_of: None,
        };
        let summary = ReEstimateOutcome {
            estimate_line: estimated.line.clone().unwrap_or_default(),
            frequency: record.frequency,
            occurrences: count,
            priority: if following {
                held(level_word(written))
            } else {
                held(&read.item.priority)
            },
            priority_estimate: estimated.level,
            root_cause: Some(record.root_cause.clone()),
            severity_with_workaround: ticket::with_workaround(
                record.impact.as_ref(),
                &read.item.content,
                &batch.config.rubric,
            )
            .unwrap_or_default(),
            title: Some(read.item.title.clone()),
            writes: Vec::new(),
            error: None,
        };
        let assignment = person
            .filter(|person| record.board_assignee.as_deref() != Some(person.as_str()))
            .map(|person| Assignment {
                index,
                item: item.clone(),
                ticket: None,
                person,
                recorded: record.board_assignee.clone(),
                record: record.clone(),
            });
        let entries = by_source.entry(source_of(&item).to_owned()).or_default();
        entries.push(Entry::ReEstimate(index, update, summary, None));
        if let Some(assignment) = assignment {
            entries.push(assign_entry(batch, store, assignment));
        }
    }
    for assignment in assignments {
        by_source
            .entry(source_of(&assignment.item).to_owned())
            .or_default()
            .push(assign_entry(batch, store, assignment));
    }
    // Each reopen rides its item's re-estimate where one is sent, and is an entry of its own
    // otherwise — beside a withheld re-estimate among them, since the board's fields never hold
    // evidence. One whose comment its route's command withheld is withheld with it.
    for reopen in reopens {
        if withheld
            .iter()
            .any(|(item, kind, _)| *item == reopen.item && kind == ROUTE_COMMAND_FAILED)
        {
            continue;
        }
        let (status, metadata) = reopen::write(batch.config, &reopen);
        let entries = by_source
            .entry(source_of(&reopen.item).to_owned())
            .or_default();
        let estimate = entries.iter_mut().find_map(|entry| match entry {
            Entry::ReEstimate(_, update, _, carried) if update.item == reopen.item => {
                Some((update, carried))
            }
            _ => None,
        });
        match estimate {
            Some((update, carried)) => {
                update.status = Some(status);
                update.metadata.extend(metadata);
                *carried = Some(Box::new(reopen));
            }
            None => entries.push(Entry::Reopen(
                HeldUpdate {
                    item: reopen.item.clone(),
                    if_version: reopen.version.clone(),
                    status: Some(status),
                    metadata,
                    ..HeldUpdate::default()
                },
                Box::new(reopen),
            )),
        }
    }
    for (source, mut entries) in by_source {
        entries.sort_by_key(Entry::order);
        let updates: Vec<HeldUpdate> = entries.iter().map(|entry| entry.update().clone()).collect();
        let phase = store.phase(
            "publish",
            "update-many",
            &format!("{} updates on {source}", updates.len()),
        );
        let answered = store.update_many(&source, &updates);
        phase.finish();
        for (at, entry) in entries.into_iter().enumerate() {
            let answer = answered.as_ref().ok().and_then(|answers| answers.get(at));
            let item = &entry.update().item;
            let held = match &entry {
                Entry::Assign(..) => format!(
                    "{item} is no longer assigned to exactly whom onefollowup last assigned, so a person's assignment stands and nothing was written"
                ),
                Entry::ReEstimate(..) | Entry::Reopen(..) => {
                    format!(
                        "{item} no longer holds the priority it was read at, so nothing was written"
                    )
                }
            };
            let (word, error, written) = answer_word(&answered, at, Some(held));
            match entry {
                Entry::Reopen(_, reopen) => {
                    answer_reopen(batch, &reopen, &word, error, written, answers);
                }
                Entry::ReEstimate(index, update, mut summary, carried) => {
                    if let Some(reopen) = carried {
                        answer_reopen(
                            batch,
                            &reopen,
                            &word,
                            error.clone(),
                            written.clone(),
                            answers,
                        );
                    }
                    match &error {
                        None => {
                            let version = answer.and_then(|answer| answer.version.clone());
                            let result = ReceiptResult {
                                priority: Some(summary.priority),
                                status: None,
                                version,
                            };
                            let mut parts = Vec::new();
                            if update.priority.is_some() {
                                parts.push(WriteKind::Priority);
                            }
                            parts.push(WriteKind::Content);
                            parts.push(WriteKind::Metadata);
                            summary.writes = parts
                                .into_iter()
                                .map(|write| ReEstimateWrite {
                                    result: Some(result.clone()),
                                    write,
                                })
                                .collect();
                        }
                        Some(message) => {
                            summary.error = Some(ReceiptError {
                                kind: word.clone(),
                                message: message.clone(),
                                boundary: None,
                            });
                        }
                    }
                    answers.push(
                        index,
                        Receipt {
                            batch: batch.batch.clone(),
                            ticket: None,
                            card: Some(update.item.clone()),
                            outcome: Outcome::ReEstimate(summary),
                        },
                        outcome(
                            index,
                            StagedOp::ReEstimate,
                            Some(update.item.clone()),
                            &word,
                            error,
                        ),
                    );
                }
                Entry::Assign(index, _, assignment) => {
                    let (action, word) = match word.as_str() {
                        "written" => (AssignAction::Written, "written".to_owned()),
                        "held" => (AssignAction::Held, "assignee-held".to_owned()),
                        _ => (AssignAction::Failed, word),
                    };
                    answers.push(
                        index,
                        Receipt {
                            batch: batch.batch.clone(),
                            ticket: assignment.ticket.clone(),
                            card: Some(assignment.item.clone()),
                            outcome: Outcome::Assign(AssignOutcome {
                                assignee: assignment.person.clone(),
                                when: assignment.recorded.clone().into_iter().collect(),
                                action,
                                error: error.as_ref().map(|message| ReceiptError {
                                    kind: word.clone(),
                                    message: message.clone(),
                                    boundary: None,
                                }),
                            }),
                        },
                        outcome(
                            index,
                            StagedOp::Assign,
                            Some(assignment.item.clone()),
                            &word,
                            error,
                        ),
                    );
                }
            }
        }
    }
    withheld
}

/// An existing item's assignee as its `update-many` writes it: the one person, held to the
/// people onefollowup last wrote there — none, when it never assigned it — and its record
/// naming that person once it lands.
fn assign_entry(batch: &Batch<'_>, store: &Store, assignment: Assignment) -> Entry {
    let landing = assignment
        .item
        .split_once(':')
        .map_or("", |(source, _)| source);
    let mut record = decide::carried(store, landing, &assignment.record);
    record.board_assignee = Some(assignment.person.clone());
    Entry::Assign(
        assignment.index,
        HeldUpdate {
            item: assignment.item.clone(),
            if_version: None,
            title: None,
            body: None,
            status: None,
            repositories: None,
            priority: None,
            when_priority: Vec::new(),
            metadata: BTreeMap::from([(batch.record_key(), ticket::record_value(&record))]),
            assignee: Some(assignment.person.clone()),
            when_assignees: Some(assignment.recorded.clone().into_iter().collect()),
            duplicate_of: None,
        },
        Box::new(assignment),
    )
}

/// The batch's edges, derived and asserted, each written once: every parent in one
/// `task parent set-many`, every link in one `task link add-many`, and each receipted — one
/// whose end has no item, its ticket's copy not having landed, receipted without a write.
/// The receipt of the edge at `at` of one many-edge write: written, already held (`exists`, a
/// parent `unchanged` among it), or failed with why — the store's refusal of the whole call, no
/// answer for it, or the store's own outcome. `answered` is `None` for a call never made.
/// Grooming's publish receipts its edges with this too.
#[must_use]
pub fn edge_receipt(
    answered: Option<&Result<Vec<EdgeAnswer>, StoreError>>,
    at: usize,
) -> (EdgeAction, Option<ReceiptError>) {
    let answer = match answered {
        Some(Ok(answers)) => Ok(answers.get(at).cloned()),
        Some(Err(error)) => Err(error.to_string()),
        None => Ok(None),
    };
    match answer {
        Err(message) => (
            EdgeAction::Failed,
            Some(ReceiptError {
                kind: "store-refused".to_owned(),
                message,
                boundary: None,
            }),
        ),
        Ok(None) => (
            EdgeAction::Failed,
            Some(ReceiptError {
                kind: "unanswered".to_owned(),
                message: "the edge batch answered nothing for this edge".to_owned(),
                boundary: None,
            }),
        ),
        Ok(Some(answer)) => match answer.outcome.as_str() {
            "written" => (EdgeAction::Written, None),
            "exists" | "unchanged" => (EdgeAction::Exists, None),
            other => (
                EdgeAction::Failed,
                Some(ReceiptError {
                    kind: other.to_owned(),
                    message: answer.reason.clone().unwrap_or_else(|| other.to_owned()),
                    boundary: None,
                }),
            ),
        },
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "one pass: resolve each edge, send per kind of store, receipt each answer"
)]
fn edges(publishing: &Publishing<'_, '_>, answers: &mut Answers) {
    let Publishing {
        batch,
        state,
        outbox,
        bound,
        graph,
        store,
        cards,
        ..
    } = publishing;
    struct Sending {
        index: usize,
        relation: String,
        store: RelationStore,
        from: String,
        to: String,
        derived: bool,
        write: Option<EdgeWrite>,
    }
    let mut sending: Vec<Sending> = Vec::new();
    let mut seen: Vec<(String, String, String)> = Vec::new();
    for edge in &graph.edges {
        let Some(relation) = graph.relation(batch, &edge.relation) else {
            continue;
        };
        let index = edge.asserted.unwrap_or_else(|| match &edge.from {
            End::Ticket(slug) => {
                let key = batch.ticket_key(slug);
                outbox
                    .writes
                    .iter()
                    .position(
                        |write| matches!(write, StagedWrite::Copy { ticket, .. } if *ticket == key),
                    )
                    .unwrap_or(outbox.writes.len())
            }
            End::Item(_) => outbox.writes.len(),
        });
        let from = item_of(state, bound, cards, &edge.from);
        let to = item_of(state, bound, cards, &edge.to);
        let write = match (from, to) {
            (Some(from), Some(to)) => {
                let identity = (relation.name.clone(), from.clone(), to.clone());
                if seen.contains(&identity) {
                    continue;
                }
                seen.push(identity);
                Some(EdgeWrite {
                    from,
                    to,
                    link_type: relation.name.clone(),
                })
            }
            _ => None,
        };
        sending.push(Sending {
            index,
            relation: relation.name.clone(),
            store: relation.store,
            from: relations::spelled(batch, &edge.from),
            to: relations::spelled(batch, &edge.to),
            derived: edge.asserted.is_none(),
            write,
        });
    }
    let parents: Vec<EdgeWrite> = sending
        .iter()
        .filter(|one| one.store == RelationStore::Parent)
        .filter_map(|one| one.write.clone())
        .collect();
    let links: Vec<EdgeWrite> = sending
        .iter()
        .filter(|one| one.store == RelationStore::Link)
        .filter_map(|one| one.write.clone())
        .collect();
    let phase = (!parents.is_empty() || !links.is_empty()).then(|| {
        store.phase(
            "publish",
            "edges",
            &format!("{} parents, {} links", parents.len(), links.len()),
        )
    });
    let parents_answered = (!parents.is_empty()).then(|| store.set_parents(&parents));
    let links_answered = (!links.is_empty()).then(|| store.add_links(&links));
    if let Some(phase) = phase {
        phase.finish();
    }
    let (mut parent_at, mut link_at) = (0, 0);
    for one in sending {
        let (card, to_card, action, error) = match &one.write {
            None => (
                None,
                None,
                EdgeAction::Failed,
                Some(ReceiptError {
                    kind: "endpoint-not-written".to_owned(),
                    message: format!(
                        "the edge {} -> {} has an end whose ticket's copy did not land, so there is no item to join; it is written when that copy lands",
                        one.from, one.to
                    ),
                    boundary: None,
                }),
            ),
            Some(write) => {
                let (answered, at) = match one.store {
                    RelationStore::Parent => (&parents_answered, &mut parent_at),
                    RelationStore::Link => (&links_answered, &mut link_at),
                };
                let (action, error) = edge_receipt(answered.as_ref(), *at);
                *at += 1;
                (
                    Some(write.from.clone()),
                    Some(write.to.clone()),
                    action,
                    error,
                )
            }
        };
        let word = match (&action, &error) {
            (_, Some(error)) => error.kind.clone(),
            (EdgeAction::Exists, None) => "exists".to_owned(),
            _ => "written".to_owned(),
        };
        let message = error.as_ref().map(|error| error.message.clone());
        answers.push(
            one.index,
            Receipt {
                batch: batch.batch.clone(),
                ticket: None,
                card: card.clone(),
                outcome: Outcome::Relate(RelateOutcome {
                    relation: one.relation,
                    store: match one.store {
                        RelationStore::Parent => EdgeStore::Parent,
                        RelationStore::Link => EdgeStore::Link,
                    },
                    from: one.from,
                    to: one.to,
                    to_card,
                    derived: one.derived,
                    action,
                    error,
                }),
            },
            outcome(one.index, StagedOp::Relate, card, &word, message),
        );
    }
}

fn re_estimate_refused(
    batch: &Batch<'_>,
    item: &str,
    title: Option<String>,
    kind: &str,
    message: &str,
) -> Receipt {
    Receipt {
        batch: batch.batch.clone(),
        ticket: None,
        card: Some(item.to_owned()),
        outcome: Outcome::ReEstimate(ReEstimateOutcome {
            estimate_line: String::new(),
            frequency: None,
            occurrences: 0,
            priority: HeldPriority::None,
            priority_estimate: Level::Low,
            root_cause: None,
            severity_with_workaround: String::new(),
            title,
            writes: Vec::new(),
            error: Some(ReceiptError {
                kind: kind.to_owned(),
                message: message.to_owned(),
                boundary: None,
            }),
        }),
    }
}

/// One `comment add-many` per source of the batch's evidence comments. An evidence comment
/// reaches an item whichever host its Host field names, takeover or not, so it reads no board
/// field; only a comment on an item whose route command failed is withheld with that item's
/// other writes.
fn comments(
    batch: &Batch<'_>,
    outbox: &Outbox,
    store: &Store,
    withheld: &[(String, String, String)],
    answers: &mut Answers,
) {
    let mut by_source: BTreeMap<String, Vec<(usize, CommentPost, String)>> = BTreeMap::new();
    for (index, write) in outbox.writes.iter().enumerate() {
        let StagedWrite::Comment {
            item,
            root_cause,
            body,
        } = write
        else {
            continue;
        };
        let held = withheld
            .iter()
            .find(|(one, kind, _)| one == item && kind == ROUTE_COMMAND_FAILED)
            .map(|(_, kind, message)| (kind.clone(), message.clone()));
        if let Some((kind, message)) = held {
            answers.push(
                index,
                Receipt {
                    batch: batch.batch.clone(),
                    ticket: None,
                    card: Some(item.clone()),
                    outcome: Outcome::Comment(CommentOutcome {
                        id: None,
                        item: Some(item.clone()),
                        root_cause: Some(root_cause.clone()),
                        url: None,
                        error: Some(ReceiptError {
                            kind: kind.clone(),
                            message: message.clone(),
                            boundary: None,
                        }),
                    }),
                },
                outcome(
                    index,
                    StagedOp::Comment,
                    Some(item.clone()),
                    &kind,
                    Some(message),
                ),
            );
            continue;
        }
        let source = item
            .split_once(':')
            .map(|(source, _)| source.to_owned())
            .unwrap_or_default();
        by_source.entry(source).or_default().push((
            index,
            CommentPost {
                item: item.clone(),
                body: body.clone(),
            },
            root_cause.clone(),
        ));
    }
    for (source, entries) in by_source {
        let entries = screened_comments(batch, store, &source, entries, answers);
        if entries.is_empty() {
            continue;
        }
        let posts: Vec<CommentPost> = entries.iter().map(|(_, post, _)| post.clone()).collect();
        let phase = store.phase(
            "publish",
            "comment add-many",
            &format!("{} comments on {source}", posts.len()),
        );
        let answered = store.add_comments(&source, &posts);
        phase.finish();
        for (at, (index, post, root_cause)) in entries.into_iter().enumerate() {
            let answer = answered.as_ref().ok().and_then(|answers| answers.get(at));
            let written = answer.and_then(|answer| answer.comment.as_ref());
            let (word, error) = match (&answered, answer) {
                (Err(error), _) => ("store-refused".to_owned(), Some(error.to_string())),
                (Ok(_), None) => (
                    "unanswered".to_owned(),
                    Some("the comment batch answered nothing".to_owned()),
                ),
                (Ok(_), Some(answer)) if answer.outcome == "written" && written.is_some() => {
                    ("written".to_owned(), None)
                }
                (Ok(_), Some(answer)) => (
                    refused_word(answer),
                    Some(
                        answer
                            .reason
                            .clone()
                            .unwrap_or_else(|| answer.outcome.clone()),
                    ),
                ),
            };
            let receipt = Receipt {
                batch: batch.batch.clone(),
                ticket: None,
                card: Some(post.item.clone()),
                outcome: Outcome::Comment(CommentOutcome {
                    id: written.map(|comment| comment.id.clone()),
                    item: Some(post.item.clone()),
                    root_cause: Some(root_cause),
                    url: written.map(|comment| comment.url.clone()),
                    error: error.as_ref().map(|message| ReceiptError {
                        kind: word.clone(),
                        message: message.clone(),
                        boundary: None,
                    }),
                }),
            };
            answers.push(
                index,
                receipt,
                outcome(index, StagedOp::Comment, Some(post.item), &word, error),
            );
        }
    }
}

/// A receipt's record of a write the public boundary refused where it lands: its detail, which
/// stays in the journal under `.onefollowup/`, and a message naming no term.
fn boundary_error(
    lands_on: Option<String>,
    verdict: &ScreenWord,
) -> Option<(ReceiptError, String)> {
    let (surface, terms, reason) = match verdict {
        ScreenWord::Admitted => return None,
        ScreenWord::Refused {
            surface,
            terms,
            reason,
        } => (*surface, terms.clone(), reason.clone()),
        ScreenWord::Unplaceable { reason } => {
            (BoundarySurface::Unplaceable, Vec::new(), reason.clone())
        }
    };
    let message = format!(
        "the public boundary refused this write where it lands on `{}`, so it was not sent: {reason}; it awaits a rewrite of its text, staged again and held by a passing `check`",
        lands_on.as_deref().unwrap_or("no source declared private")
    );
    Some((
        ReceiptError {
            kind: BOUNDARY_REFUSED.to_owned(),
            message: message.clone(),
            boundary: Some(Box::new(BoundaryDetail {
                destination: lands_on,
                surface,
                terms,
            })),
        },
        message,
    ))
}

/// Screen each destination's copies of `sending` once, before any is sent, receipting each the
/// public boundary refuses `boundary-refused` and each a failed screen leaves unjudged
/// `store-refused`, which the next publish resends. Answers the copies to send. A store whose
/// boundary is inactive sends them all unscreened.
fn screened_copies(
    batch: &Batch<'_>,
    store: &Store,
    planned: &[Planned],
    sending: Vec<usize>,
    answers: &mut Answers,
) -> Vec<usize> {
    if sending.is_empty() || !store.boundary_active() {
        return sending;
    }
    let mut by_destination: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for &at in &sending {
        by_destination
            .entry(planned[at].decision.destination.clone())
            .or_default()
            .push(at);
    }
    let mut admitted = Vec::new();
    for (destination, members) in by_destination {
        let writes: Vec<PlannedScreen> = members
            .iter()
            .map(|at| PlannedScreen::Task(planned[*at].item.clone()))
            .collect();
        let phase = store.phase(
            "publish",
            "screen",
            &format!("{} tickets to {destination}", writes.len()),
        );
        let screened = store.screen(&destination, &writes);
        phase.finish();
        match screened {
            Err(error) => {
                let message = error.to_string();
                for at in members {
                    let plan = &planned[at];
                    answers.push(
                        plan.index,
                        journal::refused_copy(
                            &batch.batch,
                            &plan.item,
                            plan.decision.card.clone(),
                            "store-refused",
                            &message,
                        ),
                        outcome(
                            plan.index,
                            StagedOp::Copy,
                            plan.decision.card.clone(),
                            "store-refused",
                            Some(message.clone()),
                        ),
                    );
                }
            }
            Ok(screened) => {
                for (at, one) in members.into_iter().zip(screened) {
                    let plan = &planned[at];
                    let Some((error, message)) = boundary_error(one.lands_on, &one.verdict) else {
                        admitted.push(at);
                        continue;
                    };
                    let mut receipt = journal::refused_copy(
                        &batch.batch,
                        &plan.item,
                        plan.decision.card.clone(),
                        BOUNDARY_REFUSED,
                        &message,
                    );
                    if let Outcome::Copy(copy) = &mut receipt.outcome {
                        copy.error = Some(error);
                    }
                    answers.push(
                        plan.index,
                        receipt,
                        outcome(
                            plan.index,
                            StagedOp::Copy,
                            plan.decision.card.clone(),
                            BOUNDARY_REFUSED,
                            Some(message),
                        ),
                    );
                }
            }
        }
    }
    admitted.sort_unstable();
    admitted
}

/// Screen the comments of `entries`, all on items of `source`, in one call before any is sent,
/// receipting each the public boundary refuses `boundary-refused` and each a failed screen
/// leaves unjudged `store-refused`, which the next publish resends. Answers the comments to
/// send. A store whose boundary is inactive sends them all unscreened.
fn screened_comments(
    batch: &Batch<'_>,
    store: &Store,
    source: &str,
    entries: Vec<(usize, CommentPost, String)>,
    answers: &mut Answers,
) -> Vec<(usize, CommentPost, String)> {
    if entries.is_empty() || !store.boundary_active() {
        return entries;
    }
    let writes: Vec<PlannedScreen> = entries
        .iter()
        .map(|(_, post, _)| PlannedScreen::Comment {
            on: post.item.clone(),
            body: post.body.clone(),
        })
        .collect();
    let phase = store.phase(
        "publish",
        "screen",
        &format!("{} comments on {source}", writes.len()),
    );
    let screened = store.screen(source, &writes);
    phase.finish();
    let refuse = |answers: &mut Answers,
                  (index, post, root_cause): (usize, CommentPost, String),
                  error: ReceiptError| {
        let word = error.kind.clone();
        let message = error.message.clone();
        answers.push(
            index,
            Receipt {
                batch: batch.batch.clone(),
                ticket: None,
                card: Some(post.item.clone()),
                outcome: Outcome::Comment(CommentOutcome {
                    id: None,
                    item: Some(post.item.clone()),
                    root_cause: Some(root_cause),
                    url: None,
                    error: Some(error),
                }),
            },
            outcome(
                index,
                StagedOp::Comment,
                Some(post.item),
                &word,
                Some(message),
            ),
        );
    };
    match screened {
        Err(error) => {
            for entry in entries {
                refuse(
                    answers,
                    entry,
                    ReceiptError {
                        kind: "store-refused".to_owned(),
                        message: error.to_string(),
                        boundary: None,
                    },
                );
            }
            Vec::new()
        }
        Ok(screened) => {
            let mut admitted = Vec::new();
            for (entry, one) in entries.into_iter().zip(screened) {
                match boundary_error(one.lands_on, &one.verdict) {
                    None => admitted.push(entry),
                    Some((error, _)) => refuse(answers, entry, error),
                }
            }
            admitted
        }
    }
}
