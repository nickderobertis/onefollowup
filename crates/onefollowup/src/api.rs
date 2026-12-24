//! The library's verbs: **one public function per command of the CLI**, each taking the
//! resolved [`Settings`] and the same arguments the command parses, and returning the typed
//! result the command prints. The CLI is a thin layer over these (`tests/parity.rs` holds
//! that), so anything the command line does, a Rust caller does by calling the function.
//!
//! The verify loop — [`draft`], [`snapshot`], [`prepare`], the agent's `ticket_*` tools, [`check`],
//! [`publish`] and [`settle`] — the comment pass — [`comments_gather`],
//! [`comments_launches`], [`comments_check`], [`comments_settle`] and [`comments_answer`],
//! which runs gather, launches and settle in sequence — and [`config_show`]
//! and [`kinds`] are implemented; every other verb refuses with [`Error::NotImplemented`],
//! after its arguments are parsed.

use std::path::PathBuf;

use clap::{ArgGroup, Args};
use indexmap::IndexMap;
use serde::Serialize;

use crate::config::{
    Config, Disposition, Duplicates, FieldDeclaration, Origin, PriorityModel, Relation, Route,
    Settings, StatusRole,
};
use crate::error::Error;
use crate::formats::outbox::StagedWrite;
use crate::formats::receipts::BoundarySurface;
use crate::formats::{HeldPriority, Level};
use crate::governor::Report;
use crate::store::{Store, StoreOperation};
pub use crate::verify::candidates::{Candidate as DuplicateCandidate, QueryKind};
pub use crate::verify::relations::{Absent, MissingLink};
use crate::{comments, usage, verify};

fn no_operations(operations: &[StoreOperation]) -> bool {
    operations.is_empty()
}

fn no_reads(count: &u64) -> bool {
    *count == 0
}

/// What the quota governor did for a verb, reported beside its store operations and counted
/// in none of them: each is absent while the verb reached no destination.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Governed {
    /// How many quota readings the governor took, one per destination asked.
    #[serde(skip_serializing_if = "no_reads")]
    pub quota_reads: u64,
    /// Every wait it made; `{"waits": []}` when quota was ample throughout.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub governor: Option<Report>,
}

impl Governed {
    /// What `store`'s governor did so far.
    #[must_use]
    pub fn of(store: &Store) -> Self {
        Self {
            quota_reads: store.quota_reads(),
            governor: store.governor_report(),
        }
    }

    /// This and then `later`, as one verb's.
    #[must_use]
    pub fn and(self, later: Self) -> Self {
        let governor = match (self.governor, later.governor) {
            (Some(mut first), Some(second)) => {
                first.waits.extend(second.waits);
                Some(first)
            }
            (first, second) => first.or(second),
        };
        Self {
            quota_reads: self.quota_reads + later.quota_reads,
            governor,
        }
    }
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

fn is_false(flag: &bool) -> bool {
    !*flag
}

/// The version of every JSON document a verb prints.
pub const SCHEMA_VERSION: u32 = 1;

fn not_implemented<T>(verb: &'static str) -> Result<T, Error> {
    Err(Error::NotImplemented { verb })
}

/// A `KEY=VALUE` argument, refused at parse time when it is not one.
fn key_value(text: &str) -> Result<String, String> {
    match text.split_once('=') {
        Some((key, _)) if !key.is_empty() => Ok(text.to_owned()),
        _ => Err(format!("`{text}` is not KEY=VALUE")),
    }
}

/// An RFC 3339 instant argument, refused at parse time when it is not one.
fn rfc3339(text: &str) -> Result<String, String> {
    chrono::DateTime::parse_from_rfc3339(text)
        .map(|_| text.to_owned())
        .map_err(|_| format!("`{text}` is not an RFC 3339 instant such as 2026-11-01T12:00:00Z"))
}

/// The status an item holds: the store's category and the destination's own name for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ItemStatus {
    /// The store status category.
    pub category: String,
    /// The destination's own name for it.
    pub name: String,
}

/// What `draft` recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Drafted {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The batch.
    pub batch: String,
    /// The draft, as the store qualifies it.
    pub draft: String,
    /// The draft's file.
    pub path: PathBuf,
}

/// What `ticket validate` found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TicketValidated {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The batch.
    pub batch: String,
    /// The ticket.
    pub ticket: String,
    /// Whether it breaks no rule.
    pub sound: bool,
    /// Each rule it breaks.
    pub problems: Vec<String>,
    /// Each edge its fields derive whose target does not exist: the ticket to write and
    /// stage, which `check` requires.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub absent_targets: Vec<Absent>,
    /// Each store operation it made.
    #[serde(default, skip_serializing_if = "no_operations")]
    pub store_operations: Vec<StoreOperation>,
    /// What the quota governor did, beside the store operations.
    #[serde(flatten)]
    pub governed: Governed,
}

/// One comment on a destination item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BoardComment {
    /// The comment's id.
    pub id: String,
    /// Its author, when the destination names one.
    pub author: Option<String>,
    /// Its URL.
    pub url: Option<String>,
    /// When it last changed.
    pub last_changed: String,
    /// Its text.
    pub body: String,
}

/// What `ticket board-status` read of one item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BoardStatus {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The batch.
    pub batch: String,
    /// The item, qualified.
    pub item: String,
    /// Its title.
    pub title: String,
    /// Its status.
    pub status: Option<ItemStatus>,
    /// Its priority.
    pub priority: HeldPriority,
    /// Its version.
    pub version: Option<String>,
    /// Its URL.
    pub url: Option<String>,
    /// Its comments.
    pub comments: Vec<BoardComment>,
    /// The status role it is at, or a ticket would be copied at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_role: Option<StatusRole>,
    /// The priority its facts estimate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority_estimate: Option<Level>,
    /// For a ticket of an estimated kind: the `## Impact` estimate line its copy carries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate_line: Option<String>,
}

/// One item a search found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchHit {
    /// The item, qualified.
    pub item: String,
    /// Its title.
    pub title: String,
    /// Its status.
    pub status: Option<ItemStatus>,
    /// Its URL.
    pub url: Option<String>,
}

/// What `ticket search` found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchResults {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The batch.
    pub batch: String,
    /// The ticket the question is for.
    pub ticket: String,
    /// The question.
    pub query: String,
    /// What it found.
    pub hits: Vec<SearchHit>,
    /// Each store operation it made.
    #[serde(default, skip_serializing_if = "no_operations")]
    pub store_operations: Vec<StoreOperation>,
    /// What the quota governor did, beside the store operations.
    #[serde(flatten)]
    pub governed: Governed,
}

/// What `ticket copy|comment|re-estimate|relate` staged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Staged {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The batch.
    pub batch: String,
    /// The write's position in the batch's outbox.
    pub index: usize,
    /// The outbox entry staged.
    pub write: StagedWrite,
    /// For a copy of a ticket of a `same` kind: the item or staged ticket it was treated as,
    /// the write above being its evidence there (or that ticket's own copy).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched: Option<String>,
    /// Each store operation it made.
    #[serde(default, skip_serializing_if = "no_operations")]
    pub store_operations: Vec<StoreOperation>,
    /// What the quota governor did, beside the store operations.
    #[serde(flatten)]
    pub governed: Governed,
}

/// One rule a batch breaks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// What breaks it: an input, a ticket or a staged write.
    pub subject: String,
    /// The rule, and what to do.
    pub message: String,
}

/// What `check` found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Checked {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The batch.
    pub batch: String,
    /// Whether the batch breaks no rule.
    pub sound: bool,
    /// Each rule it breaks.
    pub problems: Vec<Problem>,
    /// Each write the next `publish` would send, or that awaits a rewrite, which the public
    /// boundary refuses where it lands; omitted when there is none. Its terms are printed on
    /// this host alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<RefusedWrite>,
}

/// Why a write [`RefusedWrite`] names is not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RefusedVerdict {
    /// The public boundary refuses its text where it lands.
    Refused,
    /// The routes leave it nowhere declared private to land.
    Unplaceable,
    /// An earlier publish withheld it for that, and no rewrite of it is staged.
    AwaitingRewrite,
}

/// A write the public boundary refuses where it lands, or one an earlier publish withheld for
/// that and which awaits a rewrite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RefusedWrite {
    /// The write, by its outbox place or its publish record's.
    pub write: String,
    /// What it is.
    pub op: StagedOp,
    /// A copy's ticket, by its root-cause slug.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket: Option<String>,
    /// A comment's item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// A comment's root cause.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_cause: Option<String>,
    /// The source it lands on, where the routes place it.
    pub lands_on: Option<String>,
    /// Why it is not sent.
    pub verdict: RefusedVerdict,
    /// Where in the write the boundary stopped, where that is known.
    pub surface: Option<BoundarySurface>,
    /// Each private term the policy named there.
    pub terms: Vec<String>,
    /// The policy's or the routes' reason.
    pub reason: String,
}

/// The operation of a staged write, as the outbox spells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum StagedOp {
    /// A ticket's copy.
    Copy,
    /// A comment.
    Comment,
    /// A re-estimate.
    ReEstimate,
    /// An edge.
    Relate,
    /// An item's assignee, written with the batch's other writes.
    Assign,
    /// An expired item's reopen at the `proposal` role's status, carried by the evidence
    /// comment its `index` names.
    Reopen,
}

/// One staged write's outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PublishOutcome {
    /// The write's position in the outbox.
    pub index: usize,
    /// What it was.
    pub op: StagedOp,
    /// The destination item written, qualified.
    pub item: Option<String>,
    /// The receipt's action, or the error's kind.
    pub outcome: String,
    /// Why it did not land, when it did not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// What `publish` sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Published {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The batch.
    pub batch: String,
    /// The receipt journal every outcome is in.
    pub receipts: PathBuf,
    /// Each staged write's outcome.
    pub outcomes: Vec<PublishOutcome>,
    /// How many of the outcomes, after the outbox's, are an earlier publish's writes it
    /// resumed: each one no receipt confirmed and the read-back did not find, or the store
    /// refused as a whole call.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub resumed: usize,
    /// Each store operation it made.
    #[serde(default, skip_serializing_if = "no_operations")]
    pub store_operations: Vec<StoreOperation>,
    /// What the quota governor did, beside the store operations.
    #[serde(flatten)]
    pub governed: Governed,
}

/// A hook that ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HookRun {
    /// Its argv.
    pub argv: Vec<String>,
    /// Its exit code.
    pub exit: i32,
}

/// What `settle` closed out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Settled {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The batch.
    pub batch: String,
    /// How many writes no answer confirmed, read back.
    pub read_back: usize,
    /// How many of those the read confirmed.
    pub confirmed: usize,
    /// The `batch_settled` hook, when one is configured.
    pub hook: Option<HookRun>,
    /// The working files retired.
    pub retired: Vec<PathBuf>,
    /// How many writes did not certainly land, now in `pending.json`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pending: usize,
    /// Whether any did not, or a write is unresolved: a person should look at `pending.json`,
    /// or `publish` has writes to send.
    #[serde(default, skip_serializing_if = "is_false")]
    pub needs_attention: bool,
    /// Each recorded write not certainly on the destination — unsent, unconfirmed or refused as
    /// a whole call — that keeps its publish open; empty when the batch settled.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unresolved: Vec<UnresolvedWrite>,
    /// Each input whose latest answer names a disposition that does not settle, by qualified
    /// id: while any is, `settle` closes nothing and the batch stays open for another pass.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsettled: Vec<String>,
    /// Each store operation it made.
    #[serde(default, skip_serializing_if = "no_operations")]
    pub store_operations: Vec<StoreOperation>,
    /// What the quota governor did, beside the store operations.
    #[serde(flatten)]
    pub governed: Governed,
}

/// A recorded write `settle` could not close out, which the next `publish` sends or reads back,
/// or which awaits a rewrite of its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnresolvedWrite {
    /// The write, named by where the batch state records it.
    pub write: String,
    /// What it is.
    pub op: StagedOp,
    /// The destination item it writes, where it names one.
    pub item: Option<String>,
    /// Why it is not closed out.
    pub standing: UnresolvedStanding,
    /// Why, where there is more to say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// For a write awaiting rewrite, the source it would land on, where its record says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lands_on: Option<String>,
    /// For a write awaiting rewrite, where the boundary stopped, where its record says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<BoundarySurface>,
    /// For a write awaiting rewrite, each private term its record names: printed on this host
    /// alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub terms: Vec<String>,
}

/// Why a recorded write keeps its publish open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum UnresolvedStanding {
    /// The destination answered, and does not hold it.
    Unsent,
    /// No answer was recorded, and the read-back failed or its answer was incomplete.
    Unconfirmed,
    /// The store refused the whole call it rode in.
    StoreRefused,
    /// The public boundary refused its text where it lands: it is sent only once rewritten.
    AwaitingRewrite,
}

impl UnresolvedStanding {
    /// The word the document spells it as.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Unsent => "unsent",
            Self::Unconfirmed => "unconfirmed",
            Self::StoreRefused => "store-refused",
            Self::AwaitingRewrite => "awaiting-rewrite",
        }
    }
}

/// The version of the comment pass's result documents whose shape board-field ownership
/// changed — `comments gather`'s, `comments settle`'s and `comments answer`'s: version 2 adds
/// `unanswered`, and the gathering's `selection`, `excluded` and `takeovers`.
pub const COMMENTS_SCHEMA_VERSION: u32 = 2;

/// One comment a gathering selected for its owning batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SelectedComment {
    /// The item it is on, qualified.
    pub item: String,
    /// Its id.
    pub comment: String,
    /// Where a person opens it.
    pub url: Option<String>,
}

/// One comment a gathering left out, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Excluded {
    /// The item it is on, qualified.
    pub item: String,
    /// Its id.
    pub comment: String,
    /// Why: an exemption (answered, a onefollowup marker, a bot), or a reason it is unanswered.
    pub reason: String,
}

pub use crate::formats::snapshot::Unanswered;

/// What `comments gather` gathered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Gathered {
    /// [`COMMENTS_SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The snapshot taken — a dry run's too, which `launch_command` launches; `null` for
    /// `comments answer --dry-run`, which writes nothing.
    pub snapshot: Option<PathBuf>,
    /// Whether it was a dry run.
    pub dry_run: bool,
    /// How many items it read.
    pub items: usize,
    /// How many comments each batch is to answer.
    pub selected: IndexMap<String, usize>,
    /// How many comments or items it left out.
    pub left: usize,
    /// Each comment selected, under the batch the board's Owning runs field names last.
    pub selection: IndexMap<String, Vec<SelectedComment>>,
    /// Each comment left out, with its reason.
    pub excluded: Vec<Excluded>,
    /// Each person's comment left out for a reason that does not exempt it: unanswered.
    pub unanswered: Vec<Unanswered>,
    /// Each item reassigned to this host by its Host field and not yet taken over, whose
    /// whole comment history was listed; omitted when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub takeovers: Vec<String>,
    /// For a dry run: the command that launches exactly what it gathered, while the snapshot
    /// is younger than `snapshot.launchable_for`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_command: Option<String>,
    /// Each store operation it made.
    #[serde(default, skip_serializing_if = "no_operations")]
    pub store_operations: Vec<StoreOperation>,
    /// What the quota governor did, beside the store operations.
    #[serde(flatten)]
    pub governed: Governed,
}

/// One answering dispatch a snapshot launches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Launch {
    /// The batch that answers.
    pub batch: String,
    /// Its feedback file.
    pub feedback: PathBuf,
    /// The board group it answers, where the listed boards are more than one group: `shared`,
    /// or `private-<board>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Its group's view of the snapshot, which its command is given as `{snapshot}`, where the
    /// listed boards are more than one group.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<PathBuf>,
}

/// What `comments launches` planned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Launches {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The snapshot.
    pub snapshot: PathBuf,
    /// Each dispatch.
    pub launches: Vec<Launch>,
}

/// What `comments check` found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommentsChecked {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The feedback file.
    pub feedback: PathBuf,
    /// Whether its responses break no rule.
    pub sound: bool,
    /// Each rule they break.
    pub problems: Vec<String>,
}

/// One launched batch's settled answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SettledLaunch {
    /// The batch.
    pub batch: String,
    /// Its feedback file.
    pub feedback: PathBuf,
    /// How many writes it made.
    pub writes: usize,
    /// How many writes are pending.
    pub pending: usize,
    /// How many of its replies the read verified.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub verified: usize,
    /// How many of its replies the read did not show: each in `pending.json`, its comment
    /// answered again by the next unscoped pass.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub outstanding: usize,
    /// Each rule its account breaks, when it is unsound: then nothing of it was written.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,
}

/// What `comments settle` settled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommentsSettled {
    /// [`COMMENTS_SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The snapshot.
    pub snapshot: PathBuf,
    /// Each launched batch.
    pub settled: Vec<SettledLaunch>,
    /// Each person's comment the snapshot listed that no verified reply answers, with why.
    pub unanswered: Vec<Unanswered>,
    /// Each item whose takeover this settle ended, writing its board fields into its record;
    /// omitted when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub taken_over: Vec<String>,
    /// How many writes did not certainly land, now in `pending.json`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pending: usize,
    /// Whether a person should look: a write is pending, or an account was unsound.
    #[serde(default, skip_serializing_if = "is_false")]
    pub needs_attention: bool,
    /// Where the destination's watermark stands, when this settle could move it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watermark: Option<String>,
    /// Each store operation it made.
    #[serde(default, skip_serializing_if = "no_operations")]
    pub store_operations: Vec<StoreOperation>,
    /// What the quota governor did, beside the store operations.
    #[serde(flatten)]
    pub governed: Governed,
}

/// One batch `comments answer` launched, and how its `comments.launch_command` exited.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AnsweredLaunch {
    /// The batch that answered.
    pub batch: String,
    /// Its feedback file.
    pub feedback: PathBuf,
    /// The command's exit code, `-1` when a signal ended it; `null` when it could not start.
    pub exit: Option<i32>,
    /// Why the command could not start, when it could not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl AnsweredLaunch {
    /// Whether the batch's command exited 0.
    #[must_use]
    pub fn succeeded(&self) -> bool {
        self.exit == Some(0)
    }
}

/// What `comments answer` did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum CommentsAnswered {
    /// A dry run: exactly what `comments gather --dry-run` prints; nothing was launched.
    DryRun(Gathered),
    /// A pass that gathered and launched every batch: settled when every command exited 0.
    Pass(AnsweredPass),
}

/// A `comments answer` pass: what it launched, and what it settled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AnsweredPass {
    /// [`COMMENTS_SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The snapshot gathered.
    pub snapshot: PathBuf,
    /// Each launched batch, in the launch list's order, with its command's exit status.
    pub launches: Vec<AnsweredLaunch>,
    /// Each batch whose command did not exit 0, in launch order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<String>,
    /// What the settle settled — every batch whose command exited 0 — as `comments settle`
    /// prints it but for its store operations, which are in this pass's own.
    pub settled: Option<CommentsSettled>,
    /// Each person's comment the pass listed that no verified reply answers, with why: the
    /// gathering's exclusions, each comment of a batch whose command failed, and the settle's.
    pub unanswered: Vec<Unanswered>,
    /// Each store operation the pass made: the gathering's, then the settle's.
    #[serde(default, skip_serializing_if = "no_operations")]
    pub store_operations: Vec<StoreOperation>,
    /// What the quota governor did, beside the store operations.
    #[serde(flatten)]
    pub governed: Governed,
}

/// One status role against the destination.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RoleStatus {
    /// The role.
    pub role: StatusRole,
    /// The store category it maps to.
    pub category: String,
    /// The destination's own names for that category.
    pub destination_names: Vec<String>,
}

/// What `statuses` read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatusesShown {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The destination read.
    pub destination: String,
    /// Each role.
    pub roles: Vec<RoleStatus>,
}

/// `onefollowup draft`: record one draft. Its body is read from stdin.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct DraftArgs {
    /// The batch the draft belongs to.
    #[arg(long, value_name = "ID")]
    pub batch: String,
    /// The draft's title.
    #[arg(long, value_name = "T")]
    pub title: String,
    /// The repository it is about, as an origin.
    #[arg(long, value_name = "ORIGIN")]
    pub repository: String,
    /// A path it names; repeat for each.
    #[arg(long = "path", value_name = "P")]
    pub paths: Vec<String>,
    /// Who drafted it.
    #[arg(long, value_name = "LABEL")]
    pub author: Option<String>,
    /// A stamp recorded with it; repeat for each.
    #[arg(long = "stamp", value_name = "KEY=VALUE", value_parser = key_value)]
    pub stamps: Vec<String>,
    /// A file it carries, which its body references by the file's name as `./<name>` — an
    /// image as `![alt](./<name>)`; repeat for each.
    #[arg(long = "asset", value_name = "PATH")]
    pub assets: Vec<std::path::PathBuf>,
    /// The body; `None` reads it from stdin.
    #[arg(skip)]
    pub body: Option<String>,
}

/// Record one draft.
///
/// # Errors
///
/// A refused batch id, title, repository, author or stamp, an empty body, or the store's
/// refusal.
pub fn draft(settings: &Settings, args: DraftArgs) -> Result<Drafted, Error> {
    let run = args.batch.clone();
    usage::labelled("draft", Some(&run), || verify::draft::run(settings, args))
}

/// `onefollowup snapshot`: snapshot a batch's input set alone and say whether it is empty.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct SnapshotArgs {
    /// The batch.
    #[arg(long, value_name = "ID")]
    pub batch: String,
    /// Another id the batch's drafts were recorded under; repeat for each.
    #[arg(long = "alias", value_name = "ID")]
    pub aliases: Vec<String>,
}

/// What `snapshot` found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Snapshotted {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The batch.
    pub batch: String,
    /// How many drafts the input set holds.
    pub drafts: usize,
    /// How many inputs `hooks.batch_preparing` supplied.
    pub inputs: usize,
    /// Whether the input set holds no draft and no hook input: nothing to verify.
    pub empty: bool,
    /// Each store operation it made.
    pub store_operations: Vec<StoreOperation>,
    /// What the quota governor did, beside the store operations.
    #[serde(flatten)]
    pub governed: Governed,
}

/// Snapshot a batch's input set — its drafts and the `batch_preparing` hook's inputs —
/// exactly as `prepare` does, reading no destination. A non-empty batch's first pass is saved
/// for `prepare` to continue; an empty batch writes nothing.
///
/// # Errors
///
/// A refused batch id or alias, a failing `hooks.batch_preparing` command (nothing written),
/// or the store's refusal.
pub fn snapshot(settings: &Settings, args: SnapshotArgs) -> Result<Snapshotted, Error> {
    let run = args.batch.clone();
    usage::labelled("snapshot", Some(&run), || {
        verify::snapshot::run(settings, args)
    })
}

/// `onefollowup prepare`: snapshot a batch's inputs and write the verifying agent's task.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct PrepareArgs {
    /// The batch.
    #[arg(long, value_name = "ID")]
    pub batch: String,
    /// Another id the batch's drafts were recorded under; repeat for each.
    #[arg(long = "alias", value_name = "ID")]
    pub aliases: Vec<String>,
    /// Prepare only the inputs no answer accounts for yet.
    #[arg(long)]
    pub unanswered: bool,
}

/// What `prepare` prepared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Prepared {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The batch.
    pub batch: String,
    /// How many drafts were snapshotted.
    pub drafts: usize,
    /// How many additional inputs `hooks.batch_preparing` supplied.
    pub inputs: usize,
    /// Where the verifying agent writes its answers.
    pub answers: PathBuf,
    /// The verifying agent's rendered task.
    pub task_template: PathBuf,
    /// Each edge the batch's tickets' fields derive whose target does not exist: the ticket
    /// to write and stage.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub absent_targets: Vec<Absent>,
    /// Each link one end of which no longer holds it: restored when the batch states that
    /// edge again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_links: Vec<MissingLink>,
    /// Each prepared input's search for its duplicates, under a kind whose duplicates the
    /// agent judges: what it asked and the candidates the task renders for it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub duplicate_searches: Vec<DuplicateSearch>,
    /// For a continuing pass, each recorded write the public boundary refuses where it lands,
    /// or that awaits a rewrite: what the task lists for the verifying agent to rewrite.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rewrites: Vec<RefusedWrite>,
    /// Each store operation it made.
    #[serde(default, skip_serializing_if = "no_operations")]
    pub store_operations: Vec<StoreOperation>,
    /// What the quota governor did, beside the store operations.
    #[serde(flatten)]
    pub governed: Governed,
}

/// One input's search for its duplicates, inside `prepare`'s one batched search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DuplicateSearch {
    /// The input's id.
    pub input: String,
    /// Each word of the input the shipped stoplist kept out of its queries.
    pub stoplisted: Vec<String>,
    /// Each query asked for it.
    pub queries: Vec<DuplicateQuery>,
    /// How many candidates its queries found, before the task's bound.
    pub matching: usize,
    /// The candidates the task renders for it, best first: each must be related or dismissed
    /// in an answer that files a ticket.
    pub candidates: Vec<DuplicateCandidate>,
}

/// One query of an input's duplicate search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DuplicateQuery {
    /// What it asked.
    pub text: String,
    /// Where the text came from: the input's `title`, one `term`, or one `file` name.
    pub kind: QueryKind,
    /// How many items the store answered it with.
    pub hits: usize,
    /// How many of them were kept: every one, or past the hit cap only the cap and one more.
    pub retained: usize,
    /// Whether `hits` is over the hit cap, so its candidates rank last.
    pub capped: bool,
}

/// Snapshot a batch's input set, make its destination reads, and write the verifying
/// agent's task.
///
/// # Errors
///
/// A refused batch id or alias, a failing `hooks.batch_preparing` command (nothing
/// snapshotted and nothing read), a template that cannot be rendered, or the store's refusal.
pub fn prepare(settings: &Settings, args: PrepareArgs) -> Result<Prepared, Error> {
    let run = args.batch.clone();
    usage::labelled("prepare", Some(&run), || {
        verify::prepare::run(settings, args)
    })
}

/// `onefollowup ticket validate`: hold one ticket to the rules.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct TicketValidateArgs {
    /// The batch.
    #[arg(long, value_name = "ID")]
    pub batch: String,
    /// The ticket: its root cause, or its file.
    #[arg(value_name = "TICKET")]
    pub ticket: String,
}

/// Hold one ticket to the rules.
///
/// # Errors
///
/// A batch id that is none, or no such ticket file.
pub fn ticket_validate(
    settings: &Settings,
    args: TicketValidateArgs,
) -> Result<TicketValidated, Error> {
    let run = args.batch.clone();
    usage::labelled("ticket validate", Some(&run), || {
        verify::tools::validate(settings, args)
    })
}

/// `onefollowup ticket board-status`: read one destination item's state and comments.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct TicketBoardStatusArgs {
    /// The batch.
    #[arg(long, value_name = "ID")]
    pub batch: String,
    /// The item, qualified.
    #[arg(value_name = "ITEM")]
    pub item: String,
}

/// Read one destination item's state and comments, from the batch's prepared reads.
///
/// # Errors
///
/// A batch not prepared, or an item it did not read.
pub fn ticket_board_status(
    settings: &Settings,
    args: TicketBoardStatusArgs,
) -> Result<BoardStatus, Error> {
    let run = args.batch.clone();
    usage::labelled("ticket board-status", Some(&run), || {
        verify::tools::board_status(settings, args)
    })
}

/// `onefollowup ticket search`: search the destination for a ticket's duplicates.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct TicketSearchArgs {
    /// The batch.
    #[arg(long, value_name = "ID")]
    pub batch: String,
    /// The ticket the question is for.
    #[arg(long, value_name = "TICKET")]
    pub ticket: String,
    /// What to search for.
    #[arg(value_name = "QUERY")]
    pub query: String,
    /// A further question, asked in the same search; repeat for each.
    #[arg(long = "query", value_name = "QUERY")]
    pub queries: Vec<String>,
}

/// Search the destination, from the batch's prepared reads.
///
/// # Errors
///
/// A batch not prepared, a question narrowed by nothing, or the store's refusal.
pub fn ticket_search(settings: &Settings, args: TicketSearchArgs) -> Result<SearchResults, Error> {
    let run = args.batch.clone();
    usage::labelled("ticket search", Some(&run), || {
        verify::tools::search(settings, args)
    })
}

/// `onefollowup ticket copy`: stage a ticket's copy to its destination.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct TicketCopyArgs {
    /// The batch.
    #[arg(long, value_name = "ID")]
    pub batch: String,
    /// The ticket: its root cause, or its file.
    #[arg(value_name = "TICKET")]
    pub ticket: String,
}

/// Stage a ticket's copy into the batch's outbox; nothing is written to the destination.
///
/// # Errors
///
/// A batch not prepared, or a ticket `ticket validate` refuses: nothing is staged.
pub fn ticket_copy(settings: &Settings, args: TicketCopyArgs) -> Result<Staged, Error> {
    let run = args.batch.clone();
    usage::labelled("ticket copy", Some(&run), || {
        verify::tools::copy(settings, args)
    })
}

/// `onefollowup ticket comment`: stage the batch's evidence comment on an item. The
/// comment's text is read from stdin.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct TicketCommentArgs {
    /// The batch.
    #[arg(long, value_name = "ID")]
    pub batch: String,
    /// The item, qualified; `None` with `--field` is the most specific existing ticket the
    /// fields name.
    #[arg(long, value_name = "ITEM", required_unless_present = "fields")]
    pub item: Option<String>,
    /// The root cause the evidence is for; `None` is the item's own.
    #[arg(long, value_name = "ROOT_CAUSE")]
    pub root_cause: Option<String>,
    /// A declared field the evidence observed, and its value; repeat for each.
    #[arg(long = "field", value_name = "NAME=VALUE", value_parser = key_value)]
    pub fields: Vec<String>,
    /// A JSON file of the comment's sources: one object of exactly `host`, `basis`, `drafts`
    /// and `witnesses`, validated as a ticket record's are; each draft's source and transcript
    /// are read from the draft.
    #[arg(long, value_name = "FILE")]
    pub sources_file: Option<PathBuf>,
    /// A file holding the paragraph saying what the evidence bears on in the ticket.
    #[arg(long, value_name = "FILE")]
    pub bears_on_file: Option<PathBuf>,
    /// A file holding the question the comment asks.
    #[arg(long, value_name = "FILE")]
    pub question_file: Option<PathBuf>,
    /// The evidence; `None` reads it from stdin.
    #[arg(skip)]
    pub evidence: Option<String>,
}

/// Stage an evidence comment into the batch's outbox — given the declared fields observed,
/// on the most specific existing ticket they name.
///
/// # Errors
///
/// A batch not prepared, a root cause that is not a slug, an item the batch did not
/// read or that is its own, empty evidence, or an item less specific than the existing
/// ticket the fields name: nothing is staged.
pub fn ticket_comment(settings: &Settings, args: TicketCommentArgs) -> Result<Staged, Error> {
    let run = args.batch.clone();
    usage::labelled("ticket comment", Some(&run), || {
        verify::tools::comment(settings, args)
    })
}

/// `onefollowup ticket re-estimate`: stage an item's re-estimate.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct TicketReEstimateArgs {
    /// The batch.
    #[arg(long, value_name = "ID")]
    pub batch: String,
    /// The item, qualified.
    #[arg(value_name = "ITEM")]
    pub item: String,
}

/// Stage a re-estimate into the batch's outbox.
///
/// # Errors
///
/// A batch not prepared, or an item whose occurrences it did not read: nothing is staged.
pub fn ticket_re_estimate(
    settings: &Settings,
    args: TicketReEstimateArgs,
) -> Result<Staged, Error> {
    let run = args.batch.clone();
    usage::labelled("ticket re-estimate", Some(&run), || {
        verify::tools::re_estimate(settings, args)
    })
}

/// `onefollowup ticket relate`: stage an edge of a configured relation.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct TicketRelateArgs {
    /// The batch.
    #[arg(long, value_name = "ID")]
    pub batch: String,
    /// The relation's name.
    #[arg(long, value_name = "NAME")]
    pub relation: String,
    /// The `from` ticket.
    #[arg(long, value_name = "TICKET")]
    pub from: String,
    /// The `to` ticket.
    #[arg(long, value_name = "TICKET")]
    pub to: String,
}

/// Stage an edge of a relation the agent decides into the batch's outbox.
///
/// # Errors
///
/// A batch not prepared, an unknown relation, one decided by matching fields, ends of the
/// wrong kinds, or a second edge from one ticket of a many-to-one relation: nothing is
/// staged.
pub fn ticket_relate(settings: &Settings, args: TicketRelateArgs) -> Result<Staged, Error> {
    let run = args.batch.clone();
    usage::labelled("ticket relate", Some(&run), || {
        verify::tools::relate(settings, args)
    })
}

/// The arguments of a verb over one batch.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct BatchArgs {
    /// The batch.
    #[arg(long, value_name = "ID")]
    pub batch: String,
}

/// Hold the batch's dispositions, tickets and staged writes to the rules.
///
/// # Errors
///
/// A batch not prepared, a working file that cannot be read or written, or an unsound batch:
/// [`Error::Screened`] where the public boundary refuses a write, else [`Error::Unsound`], each
/// carrying the [`Checked`] document.
pub fn check(settings: &Settings, args: BatchArgs) -> Result<Checked, Error> {
    let run = args.batch.clone();
    usage::labelled("check", Some(&run), || verify::check::run(settings, args))
}

/// Send the batch's staged writes, with every write an earlier publish of the pass left
/// unresolved, and receipt every outcome.
///
/// # Errors
///
/// A batch not prepared; an outbox the latest passing `check` did not hold exactly as it
/// stands, refused with nothing written; a read-back that cannot tell whether an earlier write
/// landed, with nothing written; or a journal that could not record every answer.
pub fn publish(settings: &Settings, args: BatchArgs) -> Result<Published, Error> {
    let run = args.batch.clone();
    usage::labelled("publish", Some(&run), || {
        verify::publish::run(settings, args)
    })
}

/// Close out a published batch.
///
/// # Errors
///
/// A batch not prepared, or a `hooks.batch_settled` command that could not run;
/// [`Error::Unresolved`], carrying the settle's answer as the CLI prints it, while a recorded
/// write is unsent, unconfirmed or refused as a whole call — then nothing was closed out.
pub fn settle(settings: &Settings, args: BatchArgs) -> Result<Settled, Error> {
    let run = args.batch.clone();
    usage::labelled("settle", Some(&run), || verify::settle::run(settings, args))
}

/// `onefollowup comments gather`: gather people's comments to answer.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
#[command(group(ArgGroup::new("scope").args(["batch", "item"])))]
pub struct CommentsGatherArgs {
    /// Only this batch's tickets.
    #[arg(long, value_name = "ID")]
    pub batch: Option<String>,
    /// Only this item.
    #[arg(long, value_name = "ID")]
    pub item: Option<String>,
    /// Start an unscoped gathering's listing at this RFC 3339 instant in place of the stored
    /// watermark; refused beside `--item` or `--batch`.
    #[arg(long, value_name = "RFC3339", value_parser = rfc3339)]
    pub since: Option<String>,
    /// Gather a snapshot `comments launches` may launch within `snapshot.launchable_for`.
    #[arg(long)]
    pub dry_run: bool,
}

/// Gather comments into a snapshot: one comments-since listing of each destination, the
/// comments selected for each owning batch, and what was left out and why.
///
/// # Errors
///
/// A scope naming an item no batch of this host filed, or a batch that filed none; the
/// store's refusal; or a working file that cannot be read or written.
pub fn comments_gather(settings: &Settings, args: CommentsGatherArgs) -> Result<Gathered, Error> {
    let run = args.batch.clone();
    usage::labelled("comments gather", run.as_deref(), || {
        comments::gather::run(settings, args)
    })
}

/// `onefollowup comments launches`: the answering dispatches a snapshot launches.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct CommentsLaunchesArgs {
    /// The snapshot.
    #[arg(long, value_name = "S")]
    pub snapshot: PathBuf,
}

/// Claim a snapshot once and write one feedback file per batch it selected comments for.
///
/// # Errors
///
/// A snapshot already launched, a dry run's older than `snapshot.launchable_for`, or one
/// gathered before another sharing a comment was launched; or a file that cannot be written.
pub fn comments_launches(
    settings: &Settings,
    args: CommentsLaunchesArgs,
) -> Result<Launches, Error> {
    usage::labelled("comments launches", None, || {
        comments::launch::run(settings, args)
    })
}

/// `onefollowup comments check`: hold a gathering's responses to the rules.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct CommentsCheckArgs {
    /// The feedback file.
    #[arg(long, value_name = "F")]
    pub feedback: PathBuf,
}

/// Hold a feedback dispatch's response account to its snapshot.
///
/// # Errors
///
/// A feedback file `comments launches` did not write, or a snapshot that does not read.
pub fn comments_check(
    settings: &Settings,
    args: CommentsCheckArgs,
) -> Result<CommentsChecked, Error> {
    usage::labelled("comments check", None, || {
        comments::check::run(settings, args)
    })
}

/// `onefollowup comments settle`: settle a snapshot's answers.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct CommentsSettleArgs {
    /// The snapshot.
    #[arg(long, value_name = "S")]
    pub snapshot: PathBuf,
    /// A launched batch and its feedback file; repeat for each.
    #[arg(long = "launched", value_name = "BATCH=FEEDBACK", value_parser = key_value)]
    pub launched: Vec<String>,
}

/// Settle a snapshot's answers: one batched read verifying every reply, one `update-many`
/// of every ticket change, `pending.json` for what did not certainly land, and the watermark.
///
/// # Errors
///
/// A snapshot never launched, a `--launched` naming another snapshot's feedback, the store's
/// refusal of the read, or a working file that cannot be read or written.
pub fn comments_settle(
    settings: &Settings,
    args: CommentsSettleArgs,
) -> Result<CommentsSettled, Error> {
    usage::labelled("comments settle", None, || {
        comments::settle::run(settings, args)
    })
}

/// `onefollowup comments answer`: gather, launch every batch's answering, and settle.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct CommentsAnswerArgs {
    /// Start the gathering's listing at this RFC 3339 instant in place of the stored watermark.
    #[arg(long, value_name = "RFC3339", value_parser = rfc3339)]
    pub since: Option<String>,
    /// Print the selection, the exclusions and the comments the pass would leave unanswered,
    /// writing no file and launching and settling nothing.
    #[arg(long)]
    pub dry_run: bool,
}

/// Gather as `comments gather`, plan the launches as `comments launches`, run
/// `comments.launch_command` once per launch in order, and — only when every one exited 0 —
/// settle as `comments settle`.
///
/// # Errors
///
/// No `comments.launch_command` (refused before anything is gathered); what gather, launches
/// or settle refuses with; or [`Error::Unsettled`], carrying the pass's answer, when a batch's
/// command did not exit 0: then nothing was settled.
pub fn comments_answer(
    settings: &Settings,
    args: CommentsAnswerArgs,
) -> Result<CommentsAnswered, Error> {
    usage::labelled("comments answer", None, || {
        comments::answer::run(settings, args)
    })
}

/// `onefollowup groom prepare`: select a destination's open tickets to verify, and write
/// one task per shard.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct GroomPrepareArgs {
    /// Verify every open ticket, whatever its record says.
    #[arg(long)]
    pub full: bool,
    /// Answer the same counts and write no batch.
    #[arg(long)]
    pub dry_run: bool,
    /// How many tickets one shard holds, over `groom.shard_size`.
    #[arg(long, value_name = "N")]
    pub shard_size: Option<usize>,
}

/// One shard `groom prepare` wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GroomShard {
    /// `<batch>-<k>`.
    pub shard: String,
    /// The absolute path of its `task.md`.
    pub task: PathBuf,
    /// The absolute path of the `verdicts.jsonl` its agent writes.
    pub verdicts: PathBuf,
    /// How many tickets it holds.
    pub tickets: usize,
}

/// What `groom prepare` selected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GroomPrepared {
    /// [`crate::formats::groom::BATCH_SCHEMA_VERSION`].
    pub schema_version: u64,
    /// `groom-<UTC stamp>`.
    pub batch: String,
    /// The destination source.
    pub destination: String,
    /// How many groomable open tickets it selected.
    pub selected: usize,
    /// How many groomable open tickets it left unselected.
    pub unchanged: usize,
    /// How many selected tickets are claimed (Queued, In Progress or In Review), never closed
    /// or folded.
    pub protected: usize,
    /// Each listed board, in order: its open tickets, those holding no follow-up record on a
    /// board other than the top-level destination, and those selected.
    pub sources: Vec<crate::formats::groom::SourceCount>,
    /// Each shard; `[]` when nothing is selected.
    pub shards: Vec<GroomShard>,
    /// How many closed tickets the selection hook named, each a reopen candidate. Omitted when
    /// none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub candidates: usize,
    /// Each selected ticket a kind's fix check is run for — under `--dry-run`, would be run
    /// for, and is not. Omitted when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fix_checks: Vec<crate::groom::fix_check::Planned>,
    /// How many open tickets it expires under `groom.expire_after_days`: their latest evidence
    /// is older than that, so no agent is asked about them, and a batch is written for them even
    /// when `shards` is `[]`. Omitted when none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub expiring: usize,
    /// Under `--dry-run`: each ticket whose expiry only the written pass decides, its comments
    /// read whole only there. Omitted when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expiry_unread: Vec<String>,
    /// Each store operation it made.
    #[serde(default, skip_serializing_if = "no_operations")]
    pub store_operations: Vec<StoreOperation>,
    /// What the quota governor did, beside the store operations.
    #[serde(flatten)]
    pub governed: Governed,
}

/// Select a destination's open tickets to verify, fetch the repositories they name, and write
/// the batch: a snapshot of every open ticket and one task per shard.
///
/// # Errors
///
/// A shard size of 0, the store's refusal, a repository that cannot be fetched, or a batch
/// that cannot be written.
pub fn groom_prepare(settings: &Settings, args: GroomPrepareArgs) -> Result<GroomPrepared, Error> {
    usage::labelled("groom prepare", None, || {
        crate::groom::prepare::run(settings, args)
    })
}

/// `onefollowup groom check`: hold a grooming batch's verdicts to the rules.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct GroomCheckArgs {
    /// The batch `groom prepare` answered.
    #[arg(long, value_name = "ID")]
    pub batch: String,
}

/// One rule a grooming batch breaks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GroomProblem {
    /// The ticket that breaks it, where one does.
    pub ticket: Option<String>,
    /// The rule.
    pub rule: crate::formats::groom::GroomRule,
    /// What is wrong, and where.
    pub detail: String,
}

/// What `groom check` found and planned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GroomChecked {
    /// The batch.
    pub batch: String,
    /// Each rule it breaks; check exits 2 while any stands.
    pub problems: Vec<GroomProblem>,
    /// What publish sends, written in the batch when no problem stands.
    pub plan: crate::formats::groom::GroomPlan,
}

/// Hold every shard's verdicts to the rules, and plan the closes, duplicates and survivors.
///
/// # Errors
///
/// A batch not prepared, a file that cannot be read or written, or [`Error::Unpassed`] — at
/// exit 2, its answer printed — while any problem stands.
pub fn groom_check(settings: &Settings, args: GroomCheckArgs) -> Result<GroomChecked, Error> {
    usage::labelled("groom check", None, || {
        crate::groom::check::run(settings, args)
    })
}

/// `onefollowup groom publish`: send what a grooming batch's passing check planned.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct GroomPublishArgs {
    /// The batch `groom prepare` answered and `groom check` passed.
    #[arg(long, value_name = "B")]
    pub batch: String,
}

/// What `groom publish` sent and read back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GroomPublished {
    /// The batch.
    pub batch: String,
    /// How many tickets the read-back confirmed in full.
    pub confirmed: usize,
    /// Each way a ticket read back differs from what its receipts say landed.
    pub mismatched: Vec<crate::formats::groom::Mismatch>,
    /// The batch's `report.md`.
    pub report: PathBuf,
    /// The batch's `report.json`.
    pub report_json: PathBuf,
    /// Each store operation it made.
    #[serde(default, skip_serializing_if = "no_operations")]
    pub store_operations: Vec<StoreOperation>,
    /// What the quota governor did, beside the store operations.
    #[serde(flatten)]
    pub governed: Governed,
}

/// Send what a grooming batch's passing check planned — its closes, duplicate closes and every
/// verified ticket's `groom` record, then its comments — receipting every outcome, read back
/// every ticket it changed, and write the batch's report. Run again, it sends only what no
/// receipt confirms.
///
/// # Errors
///
/// A batch no passing check planned, a file that cannot be read or written, the store's
/// refusal of a whole call, or [`Error::Unpublished`] — at exit 1, its answer printed — while a
/// refused write or a read-back mismatch stands.
pub fn groom_publish(settings: &Settings, args: GroomPublishArgs) -> Result<GroomPublished, Error> {
    usage::labelled("groom publish", None, || {
        crate::groom::publish::run(settings, args)
    })
}

/// The arguments of a verb that takes none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Args)]
pub struct NoArgs {}

/// Read the destination's statuses against the configured status roles.
///
/// # Errors
///
/// [`Error::NotImplemented`] in this release.
pub fn statuses(_settings: &Settings, _args: NoArgs) -> Result<StatusesShown, Error> {
    not_implemented("statuses")
}

/// `onefollowup kinds`: the effective kinds, relations, dispositions and routes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KindsShown {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The declared fields.
    pub fields: IndexMap<String, FieldDeclaration>,
    /// Every kind, as the verifying agent reads it.
    pub kinds: Vec<KindShown>,
    /// The kind a record without one is read as.
    pub default_kind: String,
    /// The relations.
    pub relations: Vec<Relation>,
    /// The disposition catalogue.
    pub dispositions: Vec<Disposition>,
    /// The dispositions every kind allows unless it lists its own.
    pub default_dispositions: Option<Vec<String>>,
    /// The routes, in order.
    pub routes: Vec<Route>,
}

/// One kind with every default applied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KindShown {
    /// The kind's name.
    pub name: String,
    /// What it is.
    pub description: String,
    /// Its ticket template (`builtin:` names the shipped one).
    pub ticket_template: String,
    /// How its duplicates are found.
    pub duplicates: Duplicates,
    /// How its tickets are given a priority.
    pub priority: PriorityModel,
    /// The role a new ticket is copied in.
    pub initial_status: StatusRole,
    /// The source its tickets go to.
    pub destination: String,
    /// The dispositions its inputs may be given.
    pub dispositions: Vec<String>,
    /// Where `dispositions` came from.
    pub dispositions_from: DispositionsFrom,
}

/// Where a kind's allowed dispositions came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DispositionsFrom {
    /// The kind's own `dispositions`.
    Kind,
    /// The top-level `default_dispositions`.
    DefaultDispositions,
    /// Neither, so every catalogued disposition.
    Catalogue,
}

/// The shipped ticket template's name.
pub const BUILTIN_TICKET_TEMPLATE: &str = "builtin:ticket-template.md.j2";

/// The effective kinds, relations, dispositions and routes, as the verifying agent reads
/// them: each kind with its ticket template, destination and allowed dispositions resolved.
///
/// # Errors
///
/// Never in this release; the signature leaves room for a store read.
pub fn kinds(settings: &Settings, _args: NoArgs) -> Result<KindsShown, Error> {
    let config: &Config = settings.config();
    let catalogue: Vec<String> = config
        .dispositions
        .iter()
        .map(|one| one.name.clone())
        .collect();
    let kinds = config
        .kinds
        .iter()
        .map(|kind| {
            let (dispositions, from) = match (&kind.dispositions, &config.default_dispositions) {
                (Some(own), _) => (own.clone(), DispositionsFrom::Kind),
                (None, Some(defaults)) => (defaults.clone(), DispositionsFrom::DefaultDispositions),
                (None, None) => (catalogue.clone(), DispositionsFrom::Catalogue),
            };
            KindShown {
                name: kind.name.clone(),
                description: kind.description.clone(),
                ticket_template: kind
                    .ticket_template
                    .clone()
                    .unwrap_or_else(|| BUILTIN_TICKET_TEMPLATE.to_owned()),
                duplicates: kind.duplicates.clone(),
                priority: kind.priority.clone(),
                initial_status: kind.initial_status,
                destination: kind
                    .destination
                    .clone()
                    .unwrap_or_else(|| config.destination.clone()),
                dispositions,
                dispositions_from: from,
            }
        })
        .collect();
    Ok(KindsShown {
        schema_version: SCHEMA_VERSION,
        fields: config.fields.clone(),
        kinds,
        default_kind: config.default_kind.clone(),
        relations: config.relations.clone(),
        dispositions: config.dispositions.clone(),
        default_dispositions: config.default_dispositions.clone(),
        routes: config.routes.clone(),
    })
}

/// `onefollowup config show`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Args)]
pub struct ConfigShowArgs {
    /// Also name the layer each top-level key's effective value came from.
    #[arg(long)]
    pub sources: bool,
}

/// The effective configuration.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConfigShown {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The effective configuration.
    pub config: Config,
    /// With `--sources`: each top-level key and the layer its value came from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sources: Option<IndexMap<String, Origin>>,
}

/// The effective configuration, and with `sources` where each key came from.
///
/// # Errors
///
/// Never in this release; the signature is every verb's.
pub fn config_show(settings: &Settings, args: ConfigShowArgs) -> Result<ConfigShown, Error> {
    Ok(ConfigShown {
        schema_version: SCHEMA_VERSION,
        config: settings.config().clone(),
        sources: args
            .sources
            .then(|| settings.sources().iter().cloned().collect()),
    })
}
