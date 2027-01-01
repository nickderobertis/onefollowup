//! The store: every access onefollowup makes to drafts, tickets and destinations.
//!
//! **This is the one module that calls onetaskgraph**, and it calls only the public API of
//! its crates (`tests/architecture.rs` holds that). Nothing here names a destination's API,
//! a plugin's internals, or branches on a plugin or destination name: a destination is a
//! source onetaskgraph's configuration declares, and what it can do is onetaskgraph's to say.
//!
//! **It is also the one counting point.** Every call this module makes to onetaskgraph is one
//! [`StoreOperation`] in [`Store::operations`], tagged with the source it reached and whether
//! that source is the local drafts source, so what a verb spent at a destination is read off
//! the operations it reports rather than estimated.
//!
//! **And the one governed point.** Every destination call is admitted by the store's
//! [`Governor`] before it is sent (`Store::send`), and every backend request inside it
//! through the [`RequestGate`] installed on the engine, so a store call any verb adds is paced
//! without the verb knowing (README.md, "The quota governor"). The governor's quota reads are
//! not store operations: a verb reports them as `quota_reads` beside its `store_operations`.
//!
//! **Calls to several boards go side by side where their allowances differ.** A find or a detail
//! read of several boards ([`Store::find_each`], [`Store::read`]) makes one call per board: boards
//! of different backend kinds draw on different allowances, so their calls overlap, each kind on
//! a lane of its own; boards of one backend kind share one token, so their calls take turns, in
//! the order given, and no token ever has two metered requests in flight (`Store::side_by_side`).

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, OnceLock, Weak};

use chrono::{DateTime, SecondsFormat, Utc};
use futures_util::future::join_all;
use indexmap::IndexMap;
use onetaskgraph_core::config::{self, Layer, Routes, SourceVisibility};
use onetaskgraph_core::{
    BATCH_SCHEMA_VERSION, Body, CommentBatch, CommentBatchItem, CommentsSinceRequest, CopyAction,
    CopyConditions, CopyItems, CopyRequest, CopyScope, Engine, EngineError, Environment, Filters,
    FindIn, FindQuery, FindRequest, FoundTasks, GlobalId, LinkBatch, LinkItem, LocateLookup,
    LocateRequest, OtherEnd, Paging, ParentBatch, ParentEdge, PlannedWrite, ProjectCreate,
    ProjectSelector, Qualified, RELATIONS_SCHEMA_VERSION, RefusedSurface, ScreenRequest,
    ScreenVerdict, SourceState, StatusPolicy, TaskCreate, TaskDetail, TaskRequest, UpdateBatch,
    UpdateBatchItem,
};
use onetaskgraph_plugin_api::{
    AssetName, AssetPayload, AuthorKind, Classification, CommentBody, GatedRequest, LinkDirection,
    Location, MetadataKey, MetadataMatch, NativeId, Priority, QuotaReading, ReportedCost,
    Repository, RequestGate, SourceError, SourceName, Status, StatusCategory, Task, TaskLink,
    TaskUpdate,
};
use serde::Serialize;
use serde_json::Value;

use crate::config::GovernorSettings;
use crate::formats::receipts::BoundarySurface;
use crate::governor::{self, Clock, Governor, Kind, Pending, Reading, Readings, Report, Request};

/// The store status categories, in onetaskgraph's spelling, that a status role may map to.
/// `tests/store.rs` reconciles this list with onetaskgraph's own vocabulary.
pub const STATUS_CATEGORIES: &[&str] = &[
    "draft",
    "backlog",
    "todo",
    "queued",
    "in-progress",
    "in-review",
    "done",
    "cancelled",
];

/// The store a snapshot records it was gathered through: onetaskgraph at the version this
/// crate pins. `tests/store.rs` holds it to the workspace's pin.
pub const STORE_LINE: &str = "onetaskgraph 0.23.1";

/// The name of the onetaskgraph configuration document a `store` directory holds.
pub const STORE_DOCUMENT: &str = "onetaskgraph.yaml";

/// How many tasks one page of a search asks for.
const PAGE_SIZE: u32 = 100;

/// The type of the link onetaskgraph records from a task closed as a duplicate to its
/// survivor, on both of them.
pub const DUPLICATE_LINK: &str = "duplicate";

/// Whether `name` is a store status category a status role may map to: one onetaskgraph's
/// status vocabulary names, other than the `unknown` it reports for a status it cannot place.
#[must_use]
pub fn is_status_category(name: &str) -> bool {
    category(name).is_some_and(|category| category != StatusCategory::Unknown)
}

fn category(name: &str) -> Option<StatusCategory> {
    serde_json::from_value::<StatusCategory>(Value::from(name)).ok()
}

fn word<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|word| word.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// A store that could not be opened or used.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The `store` setting names something that is not an onetaskgraph configuration.
    #[error(
        "the store `{0}` is not an onetaskgraph configuration: name an onetaskgraph.yaml or the directory holding one"
    )]
    NotAConfiguration(PathBuf),
    /// No `onetaskgraph.yaml` was given or found.
    #[error(
        "no onetaskgraph.yaml was found in {0} or any directory above it; set `store` to the onetaskgraph configuration"
    )]
    NotFound(PathBuf),
    /// onetaskgraph refused its configuration.
    #[error("the store's configuration was refused: {0}")]
    Refused(String),
    /// A value onefollowup handed the store is not one it takes.
    #[error("{0}")]
    Invalid(String),
    /// The store refused or failed an operation.
    #[error("the store refused {operation} on {source_name}: {message}")]
    Failed {
        /// The operation.
        operation: &'static str,
        /// The source it reached.
        source_name: String,
        /// What the store said.
        message: String,
    },
    /// The store refused an operation because the item is private and where it would land is
    /// not: a source not declared private, or a project held public.
    #[error("the store refused {operation} on {source_name}: {message}")]
    Private {
        /// The operation.
        operation: &'static str,
        /// The source it reached.
        source_name: String,
        /// What the store said.
        message: String,
    },
}

/// Who a source's configuration declares can read it: its `visibility` key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    /// Declared `public`.
    Public,
    /// Declared `private`: the one visibility onetaskgraph writes a private item to.
    Private,
    /// The key left off, which onetaskgraph never treats as private.
    Unknown,
}

impl Visibility {
    /// The value as the store's configuration spells it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "private",
            Self::Unknown => "unknown",
        }
    }
}

/// One source the store offers.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Source {
    /// The source's name.
    pub name: String,
    /// Whether it built.
    pub available: bool,
}

/// One call onefollowup made to onetaskgraph: what it was, the source it reached, and how
/// many items it read or wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct StoreOperation {
    /// The call: `list`, `find`, `read`, `copy`, `comment-add-many`, `update-many`, `create-task`,
    /// `update-task`, `create-project`, `relations`, `parent-set-many`, `link-add-many`,
    /// `comments-since`, `comment-edit`, `task-assets` (the files a task holds), `locate` (where a refused copy's tasks land) or
    /// `screen` (which reaches no destination).
    pub op: String,
    /// The source it reached; for a call over several, their names joined by `,`.
    pub source: String,
    /// Whether that source is a destination — anything but the drafts source.
    pub destination: bool,
    /// How many items it read or wrote.
    pub items: usize,
    /// For a `find`, how many searches it carried.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub searches: Option<usize>,
}

/// A status as a source holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct ItemStatus {
    /// The store category.
    pub category: String,
    /// The source's own name for it.
    pub name: String,
}

/// One task as a source reported it.
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
pub struct StoreItem {
    /// `<source>:<native>`.
    pub id: String,
    /// Its title.
    pub title: String,
    /// Its content.
    pub content: String,
    /// Its status.
    pub status: ItemStatus,
    /// Its priority, in the store's vocabulary (`none` for none).
    pub priority: String,
    /// Its labels' names.
    pub labels: Vec<String>,
    /// Its change token.
    pub version: Option<String>,
    /// Where a person opens it.
    pub url: Option<String>,
    /// Its caller-defined metadata.
    pub metadata: BTreeMap<String, Value>,
    /// The project it is filed under, by its source's own id.
    pub project: Option<String>,
    /// The file it is read from, for a source that says.
    pub path: Option<PathBuf>,
    /// Its repositories, as normalized origins (`host/owner/name`). Not part of any record a
    /// verb writes, so a record holding a store item reads and writes as before.
    #[serde(skip)]
    pub repositories: Vec<String>,
    /// When its source says it was created, RFC 3339. Not part of any record, as above.
    #[serde(skip)]
    pub created_at: Option<String>,
    /// When its source says it last changed, RFC 3339; a source that does not say (local-md)
    /// gives none. Not part of any record, as above.
    #[serde(skip)]
    pub updated_at: Option<String>,
}

impl StoreItem {
    fn of(qualified: Qualified<Task>) -> Self {
        let task = qualified.item;
        Self {
            id: qualified.id.to_string(),
            title: task.title,
            content: task.content.unwrap_or_default(),
            status: ItemStatus {
                category: word(&task.status.category),
                name: task.status.name,
            },
            priority: word(&task.priority),
            labels: task.labels.into_iter().map(|label| label.name).collect(),
            version: task.version,
            url: task.url,
            metadata: task.metadata,
            project: task.project.map(|project| project.to_string()),
            path: match task.location {
                Some(Location::Path(path)) => Some(PathBuf::from(path)),
                _ => None,
            },
            repositories: task
                .repositories
                .iter()
                .map(|repository| repository.as_str().to_owned())
                .collect(),
            created_at: task
                .created_at
                .map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)),
            updated_at: task
                .updated_at
                .map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)),
        }
    }
}

impl StoreItem {
    /// The survivor this task's metadata links it to as a duplicate, qualified: what a
    /// duplicate close records. `None` when it holds no such link, or holds links that are not
    /// onetaskgraph's list of them.
    #[must_use]
    pub fn duplicate_of(&self) -> Option<String> {
        TaskLink::held(&self.metadata)
            .ok()?
            .into_iter()
            .find(|link| link.link_type == DUPLICATE_LINK && link.direction == LinkDirection::Out)
            .map(|link| link.other)
    }
}

/// One comment as a source reported it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct StoreComment {
    /// Its id.
    pub id: String,
    /// Its author, where the source names one.
    pub author: Option<String>,
    /// Where it is shown.
    pub url: Option<String>,
    /// When it last changed, RFC 3339.
    pub last_changed: Option<String>,
    /// Its text.
    pub body: String,
}

impl StoreComment {
    /// Whether its author is a bot, an integration or an app, as the store reads its name.
    #[must_use]
    pub fn is_bot(&self) -> bool {
        AuthorKind::of_name(self.author.as_deref()) == AuthorKind::Bot
    }
}

/// One item read with its comments.
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
pub struct ReadItem {
    /// The item, `None` when the source holds no such task.
    pub item: Option<StoreItem>,
    /// Its comments, oldest first; `None` when they could not be read.
    pub comments: Option<Vec<StoreComment>>,
    /// Why it could not be read, when it could not.
    pub error: Option<String>,
}

/// Which text fields a search's text is looked for in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchIn {
    /// Titles.
    Title,
    /// Contents.
    Content,
    /// Either.
    #[default]
    Both,
}

/// One narrowed search of one source.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Search {
    /// The caller's name for it, unique within a call.
    pub key: String,
    /// Text the task holds.
    pub text: Option<String>,
    /// Where the text is looked for.
    pub within: SearchIn,
    /// Metadata values the task holds, each at `<KEY>[/<SEGMENT>…]`.
    pub metadata: Vec<(String, String)>,
    /// The qualified id the task was copied from.
    pub origin: Option<String>,
    /// The status categories kept; empty keeps every one.
    pub statuses: Vec<String>,
    /// The most items of its answer kept; `None` keeps every one. Handed to onetaskgraph's
    /// `task find` as the search's limit, so the store stops reading once it holds this many,
    /// and [`Found::total`] counts what it answered, at most this.
    pub limit: Option<usize>,
}

/// What one search found.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// The search's key.
    pub key: String,
    /// The tasks it matched, in the store's order, at most its search's limit.
    pub items: Vec<StoreItem>,
    /// How many tasks the store answered it with: every match, or for a limited search at most
    /// its limit, the store having stopped there.
    pub total: usize,
    /// Why it stopped short, when it did.
    pub incomplete: Option<String>,
}

/// A task to create.
#[derive(Debug, Clone, PartialEq)]
pub struct NewTask {
    /// The source.
    pub source: String,
    /// The project it is filed under, by the source's own id.
    pub project: String,
    /// Its title.
    pub title: String,
    /// Its content.
    pub body: String,
    /// Its status category.
    pub status: String,
    /// Its priority, in the store's vocabulary.
    pub priority: String,
    /// Its labels.
    pub labels: Vec<String>,
    /// Its repositories, as normalized origins.
    pub repositories: Vec<String>,
    /// Its metadata.
    pub metadata: BTreeMap<String, Value>,
    /// The one person it is assigned to, for a source holding assignees.
    pub assignee: Option<String>,
    /// The files it carries, each referenced by its body as `./<name>`: an image a hosted
    /// destination uploads and shows, a copy carrying them on.
    pub assets: Vec<AssetFile>,
}

/// One file a record carries beside its content, which references it as `./<name>`: an image
/// referenced as `![alt](./<name>)`, or another file linked as `[text](./<name>)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetFile {
    name: AssetName,
    bytes: Vec<u8>,
}

impl AssetFile {
    /// The file `name` holding `bytes`.
    ///
    /// # Errors
    ///
    /// [`StoreError::Invalid`] naming `name` when it is not a bare file name with an extension
    /// the store takes — no directory, whitespace or parenthesis in it.
    pub fn new(name: &str, bytes: Vec<u8>) -> Result<Self, StoreError> {
        Ok(Self {
            name: AssetName::new(name).map_err(StoreError::Invalid)?,
            bytes,
        })
    }

    /// The name its record references it by.
    #[must_use]
    pub fn name(&self) -> &str {
        self.name.as_str()
    }

    /// Its bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Whether it is an image, by its name's extension, rather than another file.
    #[must_use]
    pub fn is_image(&self) -> bool {
        self.name.is_image()
    }

    fn payload(&self) -> AssetPayload {
        AssetPayload::of(self.name.clone(), self.bytes.clone())
    }
}

/// The names of the files `content` references as `./<name>`, each once, in the order it first
/// references them — onetaskgraph's own reading of an asset reference: an image's
/// `![alt](./<name>)` and a file's `[text](./<name>)`, outside code.
#[must_use]
pub fn asset_references(content: &str) -> Vec<String> {
    onetaskgraph_plugin_api::asset_references(content)
        .into_iter()
        .map(String::from)
        .collect()
}

/// A change to one task: every field named is written, the rest kept.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TaskChange {
    /// Its title.
    pub title: Option<String>,
    /// Its content, replaced whole.
    pub body: Option<String>,
    /// Its status category.
    pub status: Option<String>,
    /// Its priority.
    pub priority: Option<String>,
    /// Its repositories.
    pub repositories: Option<Vec<String>>,
    /// Metadata keys set.
    pub metadata: BTreeMap<String, Value>,
    /// The one person it is assigned to, replacing whoever it held.
    pub assignee: Option<String>,
}

/// A many-item copy into one destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyBatch {
    /// The destination source.
    pub destination: String,
    /// The tasks copied, qualified.
    pub items: Vec<String>,
    /// Whether the caller asserts none has a counterpart there: no origin lookup is made.
    pub create: bool,
    /// Whether an existing counterpart keeps its own status.
    pub preserve_status: bool,
    /// The version each named task's counterpart must be at, keyed by the task.
    pub versions: Vec<(String, String)>,
}

impl CopyBatch {
    /// The same copy of `items` alone, each holding the version `self` holds it to.
    fn only(&self, items: &[String]) -> Self {
        Self {
            items: items.to_vec(),
            versions: self
                .versions
                .iter()
                .filter(|(id, _)| items.contains(id))
                .cloned()
                .collect(),
            ..self.clone()
        }
    }
}

/// Each of `items` answered as a copy call refused whole with `refusal` leaves it: `failed`,
/// nothing of it written.
fn refused_each(items: &[String], refusal: &StoreError) -> Vec<Copied> {
    items
        .iter()
        .map(|id| Copied {
            source: id.clone(),
            action: "failed".to_owned(),
            item: None,
            result: None,
            held: None,
            error: Some(("store-refused".to_owned(), refusal.to_string())),
        })
        .collect()
}

/// What one item of a copy came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copied {
    /// The task copied, qualified.
    pub source: String,
    /// `created`, `updated`, `unchanged`, `failed`, `skipped`, `orphaned` or `oversize`.
    pub action: String,
    /// The counterpart written or found.
    pub item: Option<String>,
    /// The counterpart's state after the write, where its answer says.
    pub result: Option<WriteState>,
    /// What the counterpart held, on a refusal after reading it.
    pub held: Option<WriteState>,
    /// Why it failed: the failure's kind and message.
    pub error: Option<(String, String)>,
}

/// An item's state as a write left or found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteState {
    /// Its version.
    pub version: Option<String>,
    /// Its status.
    pub status: Option<ItemStatus>,
    /// Its priority.
    pub priority: Option<String>,
}

/// One comment of a many-comment write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentPost {
    /// The task, qualified.
    pub item: String,
    /// The comment's text.
    pub body: String,
}

/// What became of one comment, or one update, of a batched write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchAnswer {
    /// The task, as named.
    pub item: String,
    /// `written`, `held`, `version-moved` or `error`.
    pub outcome: String,
    /// The comment written, for a comment.
    pub comment: Option<StoreComment>,
    /// The task's version after the write, for an update that says.
    pub version: Option<String>,
    /// The version it was found at, on `version-moved`.
    pub current_version: Option<String>,
    /// Why, on `error`.
    pub reason: Option<String>,
}

/// One held update of a many-update write.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HeldUpdate {
    /// The task, qualified.
    pub item: String,
    /// The version it must be at.
    pub if_version: Option<String>,
    /// Its title.
    pub title: Option<String>,
    /// Its content, replaced whole.
    pub body: Option<String>,
    /// Its status category.
    pub status: Option<String>,
    /// Its repositories, replaced whole.
    pub repositories: Option<Vec<String>>,
    /// Its priority.
    pub priority: Option<String>,
    /// Write only while it holds one of these priorities.
    pub when_priority: Vec<String>,
    /// Metadata keys set.
    pub metadata: BTreeMap<String, Value>,
    /// The one person it is assigned to, replacing whoever it held.
    pub assignee: Option<String>,
    /// Write only while it is assigned to exactly these people, `[]` while unassigned.
    pub when_assignees: Option<Vec<String>>,
    /// Close it as a duplicate of this task, qualified, its survivor: the store writes it
    /// `cancelled` and records a [`DUPLICATE_LINK`] link from it to the survivor.
    pub duplicate_of: Option<String>,
}

/// One task's relations as its source holds them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct ItemRelations {
    /// The task, qualified.
    pub item: String,
    /// Its parent, qualified.
    pub parent: Option<String>,
    /// Its children, qualified.
    pub children: Vec<String>,
    /// Every link it holds.
    pub links: Vec<HeldLink>,
}

/// Who wrote a comment, as its source tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Author {
    /// A person.
    Person,
    /// A bot, an integration or an app.
    Bot,
    /// The source cannot say.
    Unknown,
}

/// One comment of a comments-since listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListedComment {
    /// The task it is on, qualified.
    pub item: String,
    /// Its id, as its source issued it.
    pub id: String,
    /// Where a person opens it.
    pub url: Option<String>,
    /// Who wrote it, in the source's spelling.
    pub author: Option<String>,
    /// Whether that is a person, a bot, or neither the source can tell.
    pub author_kind: Author,
    /// When it last changed, RFC 3339.
    pub updated_at: String,
    /// Its version: when it last changed, at the backend's own precision.
    pub version: String,
    /// Its text.
    pub body: String,
}

/// What one projected board field holds now — `{key, path, text, shortened}` — as a listing
/// reports it: onetaskgraph's own type, so the shape has one declaration.
pub type ProjectedField = onetaskgraph_core::ProjectedField;

/// One task a listing read, with what each field its source projects held at that read.
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListedTask {
    /// The task, qualified.
    pub item: String,
    /// The task as the listing read it, its record and version included.
    pub task: StoreItem,
    /// Each projected field's value now, one per projection the source configures, in
    /// configuration order; empty for a source projecting nothing.
    pub projected: Vec<ProjectedField>,
}

impl ListedTask {
    /// The text of the projected field at `key` and `path`, when the source projects one
    /// there: `Some(None)` for a projected field holding nothing.
    #[must_use]
    pub fn field(&self, key: &str, path: &[&str]) -> Option<&ProjectedField> {
        self.projected.iter().find(|field| {
            field.key == key
                && field
                    .path
                    .iter()
                    .map(String::as_str)
                    .eq(path.iter().copied())
        })
    }
}

/// Every comment one source's tasks hold since an instant, and where a later read starts.
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listing {
    /// The instant a later read may start from, set back by the source's consistency window.
    pub watermark: String,
    /// Every comment made or edited since, oldest first.
    pub comments: Vec<ListedComment>,
    /// Every task a comment of `comments` is on, once, as the listing read it.
    pub tasks: Vec<ListedTask>,
}

/// What one task read by its id answered, for a caller deciding by its board fields.
#[derive(Debug, Clone, PartialEq)]
pub enum BoardRead {
    /// The task, with what each field its source projects held at this read.
    Held(Box<ListedTask>),
    /// The source holds no such task.
    Gone,
    /// It could not be read, and why.
    Failed(String),
}

/// One board's searches among several boards' ([`Store::find_each`]), and the phase they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardFind {
    /// The source searched.
    pub source: String,
    /// What its phase's first line says it covers.
    pub covers: String,
    /// Its searches, in order.
    pub searches: Vec<Search>,
}

/// What a comments-since listing or a task listing keeps.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Narrowing {
    /// Metadata values each task holds, each at `<KEY>[/<SEGMENT>…]`.
    pub metadata: Vec<(String, String)>,
    /// Values each task's board field projecting `<KEY>[/<SEGMENT>…]` holds now — its stored
    /// metadata there on a source projecting no field at that location.
    pub projected: Vec<(String, String)>,
    /// The status categories kept; empty keeps every one.
    pub statuses: Vec<String>,
    /// The tasks kept, qualified; empty keeps every one.
    pub items: Vec<String>,
}

/// Each `<KEY>[/<SEGMENT>…]` and value of `pairs` as onetaskgraph matches metadata.
fn matches(pairs: &[(String, String)]) -> Result<Vec<MetadataMatch>, StoreError> {
    pairs
        .iter()
        .map(|(location, value)| {
            let mut segments = location.split('/').map(str::to_owned);
            let key = segments.next().unwrap_or_default();
            MetadataMatch::new(key, segments.collect(), value.clone()).map_err(StoreError::Invalid)
        })
        .collect()
}

/// One link as one endpoint holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct HeldLink {
    /// The link's type name.
    pub link_type: String,
    /// Whether this endpoint is the link's `from`.
    pub outgoing: bool,
    /// The other endpoint, qualified.
    pub other: String,
    /// Whether the other end holds the link too.
    pub other_end: LinkEnd,
}

/// Whether a link's other end holds it too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LinkEnd {
    /// It does.
    Present,
    /// It was read, and does not: a whole-body rewrite there lost it.
    Missing,
    /// It was not among the items read.
    Unread,
}

/// One edge of a many-edge write: a child's parent, or a typed link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdgeWrite {
    /// The child, or the link's `from`, qualified.
    pub from: String,
    /// The parent, or the link's `to`, qualified.
    pub to: String,
    /// The link's type name; ignored for a parent.
    pub link_type: String,
}

/// What became of one edge of a many-edge write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdgeAnswer {
    /// For a parent: `written`, `unchanged`, `version-moved`, `refused` or `error`; for a
    /// link: `written`, `exists`, `partial` or `error`.
    pub outcome: String,
    /// Why, when it did not land.
    pub reason: Option<String>,
}

/// One write a caller plans, screened before it is made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlannedScreen {
    /// A task, qualified, copied to the screen's destination.
    Task(String),
    /// A comment with `body` written on the item `on`, qualified.
    Comment {
        /// The item it is written on.
        on: String,
        /// Its text.
        body: String,
    },
}

/// Whether the public boundary would admit one planned write, as onetaskgraph's screen says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreenWord {
    /// Admitted where it lands.
    Admitted,
    /// The write policy refuses what it would write: where it stopped, the private terms it
    /// found there (private output, for this host's eyes alone) and the policy's neutral reason.
    Refused {
        /// Where it stopped.
        surface: BoundarySurface,
        /// Each private term found.
        terms: Vec<String>,
        /// The policy's reason.
        reason: String,
    },
    /// The routes leave a private item nowhere declared private to land.
    Unplaceable {
        /// Why, as the copy's own refusal says it.
        reason: String,
    },
}

/// What a screen found of one planned write, in request order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screened {
    /// The source it lands on; `None` only when it is unplaceable.
    pub lands_on: Option<String>,
    /// Whether it would be admitted.
    pub verdict: ScreenWord,
}

/// Where onetaskgraph's screen says the policy stopped a write.
fn surface_of(surface: RefusedSurface) -> BoundarySurface {
    match surface {
        RefusedSurface::Text => BoundarySurface::Text,
        RefusedSurface::Paths => BoundarySurface::Paths,
        RefusedSurface::Metadata => BoundarySurface::Metadata,
        RefusedSurface::Locators => BoundarySurface::Locators,
    }
}

/// An opened store.
pub struct Store {
    engine: Arc<Engine>,
    governor: Arc<Governor>,
    settings: BTreeMap<String, Value>,
    visibilities: BTreeMap<String, Visibility>,
    runtime: tokio::runtime::Runtime,
    local: Option<String>,
    log: RefCell<Vec<StoreOperation>>,
    /// Every source's routes, as the configuration states them.
    routes: Routes,
    /// The classification of each task the store answered, as onetaskgraph holds it: what a
    /// ticket about it would be placed as.
    classified: RefCell<HashMap<String, Classification>>,
    /// What the verb's phases have sent, and where their lines go.
    progress: Arc<Progress>,
}

/// The directory holding the onetaskgraph configuration `store` names, or the nearest one at
/// or above `working_directory` when it names none.
///
/// # Errors
///
/// Refused when `store` is not an onetaskgraph configuration, or none is found.
pub fn directory(store: Option<&Path>, working_directory: &Path) -> Result<PathBuf, StoreError> {
    match store {
        None => working_directory
            .ancestors()
            .find(|directory| directory.join(STORE_DOCUMENT).is_file())
            .map(Path::to_path_buf)
            .ok_or_else(|| StoreError::NotFound(working_directory.to_path_buf())),
        Some(path) if path.is_dir() && path.join(STORE_DOCUMENT).is_file() => {
            Ok(path.to_path_buf())
        }
        Some(path)
            if path.is_file() && path.file_name().is_some_and(|name| name == STORE_DOCUMENT) =>
        {
            Ok(path
                .parent()
                .map_or_else(|| PathBuf::from("."), Path::to_path_buf))
        }
        Some(path) => Err(StoreError::NotAConfiguration(path.to_path_buf())),
    }
}

/// What a store's configuration declares, read from it alone, sending nothing: each source
/// it declares, who it declares can read each, and where each source's routes send items.
pub struct Declared {
    visibilities: BTreeMap<String, Visibility>,
    routes: Routes,
}

fn visibility_of(declared: SourceVisibility) -> Visibility {
    match declared {
        SourceVisibility::Public => Visibility::Public,
        SourceVisibility::Private => Visibility::Private,
        SourceVisibility::Unknown => Visibility::Unknown,
    }
}

/// Every source onetaskgraph's `routes` may send an item of `source` to, `source` first, each
/// once: the boards a ticket filed there can land on.
fn reachable_by(routes: &Routes, source: &str) -> Vec<String> {
    SourceName::new(source).map_or_else(
        |_| vec![source.to_owned()],
        |name| {
            routes
                .reachable(&name)
                .iter()
                .map(ToString::to_string)
                .collect()
        },
    )
}

impl Declared {
    /// Read the onetaskgraph configuration `store` names, or the nearest one at or above
    /// `working_directory`, as [`Store::open`] reads it.
    ///
    /// # Errors
    ///
    /// Refused when `store` is not an onetaskgraph configuration, none is found, or
    /// onetaskgraph refuses it.
    pub fn load(
        store: Option<&Path>,
        working_directory: &Path,
        environment: &[(String, String)],
    ) -> Result<Self, StoreError> {
        let directory = directory(store, working_directory)?;
        let environment = Environment::from_pairs(environment.iter().cloned());
        let loaded = config::load(&directory, &environment, &Layer::new(Vec::new()))
            .map_err(|error| StoreError::Refused(error.to_string()))?;
        Ok(Self {
            visibilities: loaded
                .config
                .sources()
                .iter()
                .map(|(name, source)| (name.to_string(), visibility_of(source.visibility())))
                .collect(),
            routes: loaded.config.routes(),
        })
    }

    /// Whether the configuration declares the source `name`.
    #[must_use]
    pub fn declares(&self, name: &str) -> bool {
        self.visibilities.contains_key(name)
    }

    /// Every source the configuration declares, by name.
    #[must_use]
    pub fn sources(&self) -> Vec<String> {
        self.visibilities.keys().cloned().collect()
    }

    /// Who the configuration declares can read the source `name`; `None` for one it does not
    /// declare.
    #[must_use]
    pub fn declared_visibility(&self, name: &str) -> Option<Visibility> {
        self.visibilities.get(name).copied()
    }

    /// Every source the routes may send an item of `source` to, `source` first, each once.
    #[must_use]
    pub fn reachable(&self, source: &str) -> Vec<String> {
        reachable_by(&self.routes, source)
    }
}

fn source_name(name: &str) -> Result<SourceName, StoreError> {
    SourceName::new(name)
        .map_err(|error| StoreError::Invalid(format!("`{name}` is not a source name: {error}")))
}

fn global(id: &str) -> Result<GlobalId, StoreError> {
    id.parse::<GlobalId>().map_err(|error| {
        StoreError::Invalid(format!(
            "`{id}` is not a qualified id, `<source>:<native>`: {error}"
        ))
    })
}

fn metadata_keys(
    metadata: &BTreeMap<String, Value>,
) -> Result<BTreeMap<MetadataKey, Value>, StoreError> {
    metadata
        .iter()
        .map(|(key, value)| {
            MetadataKey::new(key.as_str())
                .map(|key| (key, value.clone()))
                .map_err(|error| StoreError::Invalid(format!("metadata key `{key}`: {error}")))
        })
        .collect()
}

fn repositories(origins: &[String]) -> Result<Vec<Repository>, StoreError> {
    origins
        .iter()
        .map(|origin| {
            Repository::try_from(origin.clone()).map_err(|error| {
                StoreError::Invalid(format!("`{origin}` is not a repository origin: {error}"))
            })
        })
        .collect()
}

fn priority(word: &str) -> Result<Priority, StoreError> {
    serde_json::from_value(Value::from(word))
        .map_err(|_| StoreError::Invalid(format!("`{word}` is not a priority")))
}

fn status_category(word: &str) -> Result<StatusCategory, StoreError> {
    category(word).ok_or_else(|| StoreError::Invalid(format!("`{word}` is not a status category")))
}

impl Store {
    /// Open the store: the onetaskgraph configuration at `store` (an `onetaskgraph.yaml` or
    /// the directory holding one), or else the nearest one at or above `working_directory`,
    /// read with `environment` as onetaskgraph reads its own.
    ///
    /// # Errors
    ///
    /// Refused when `store` is not an onetaskgraph configuration, none is found, or
    /// onetaskgraph refuses it.
    pub fn open(
        store: Option<&Path>,
        working_directory: &Path,
        environment: &[(String, String)],
    ) -> Result<Self, StoreError> {
        let directory = directory(store, working_directory)?;
        let environment = Environment::from_pairs(environment.iter().cloned());
        let loaded = config::load(&directory, &environment, &Layer::new(Vec::new()))
            .map_err(|error| StoreError::Refused(error.to_string()))?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| StoreError::Refused(format!("no runtime to drive it: {error}")))?;
        let settings = loaded
            .config
            .sources()
            .iter()
            .map(|(name, source)| (name.to_string(), source.config().clone()))
            .collect();
        let visibilities = loaded
            .config
            .sources()
            .iter()
            .map(|(name, source)| (name.to_string(), visibility_of(source.visibility())))
            .collect();
        // Every source of one backend kind shares one governor state on the host.
        let backends = loaded
            .config
            .sources()
            .iter()
            .map(|(name, source)| (name.to_string(), source.plugin().as_str().to_owned()))
            .collect();
        let parts = governor::installed();
        let engine_of_readings = Arc::new(OnceLock::new());
        let readings = parts.readings.clone().unwrap_or_else(|| {
            Arc::new(EngineReadings {
                engine: Arc::clone(&engine_of_readings),
            })
        });
        let progress = Arc::new(Progress::new(
            Arc::clone(&parts.notices),
            Arc::clone(&parts.clock),
        ));
        let governor = Arc::new(Governor::new(
            crate::config::defaults("").governor,
            parts.clock,
            readings,
            parts.notices,
        ));
        governor.set_backends(backends);
        let engine = Arc::new(
            Engine::build(&loaded.config, &loaded.secrets).with_request_gate(Arc::new(Gate {
                lane: Arc::new(Lane::new(Arc::clone(&governor), Arc::clone(&progress))),
            })),
        );
        // Set once, here, before any call can ask for a reading.
        let _ = engine_of_readings.set(Arc::downgrade(&engine));
        let routes = loaded.config.routes();
        Ok(Self {
            routes,
            classified: RefCell::new(HashMap::new()),
            progress,
            engine,
            governor,
            settings,
            visibilities,
            runtime,
            local: None,
            log: RefCell::new(Vec::new()),
        })
    }

    /// The same store, counting operations on `source` as local rather than a destination's.
    #[must_use]
    pub fn with_local(mut self, source: &str) -> Self {
        self.local = Some(source.to_owned());
        self
    }

    /// The same store, its destination calls paced by `settings` rather than the shipped
    /// defaults.
    #[must_use]
    pub fn with_governor(self, settings: &GovernorSettings) -> Self {
        self.governor.configure(settings.clone());
        self
    }

    /// How many quota readings the governor took so far, which no store operation counts.
    #[must_use]
    pub fn quota_reads(&self) -> u64 {
        self.governor.quota_reads()
    }

    /// What the governor did so far: `None` before any destination call.
    #[must_use]
    pub fn governor_report(&self) -> Option<Report> {
        self.governor.report()
    }

    /// The one chokepoint every call to onetaskgraph passes: `call`, to the sources `named`,
    /// sent once the governor admits it to every destination among them.
    fn send<F: Future>(&self, named: &[&str], kind: Kind, call: F) -> F::Output {
        self.send_creating(named, kind, None, call)
    }

    /// [`Self::send`] for a call that may create up to `contents` content items (comments,
    /// issues), which the governor counts against its content-write caps however the source
    /// batches them into requests.
    fn send_creating<F: Future>(
        &self,
        named: &[&str],
        kind: Kind,
        contents: Option<usize>,
        call: F,
    ) -> F::Output {
        self.runtime
            .block_on(self.governed(&self.governor, named, (kind, contents), call))
    }

    /// `call`, to the sources `named`, once `governor` admits it to every destination among them.
    async fn governed<F: Future>(
        &self,
        governor: &Governor,
        named: &[&str],
        (kind, contents): (Kind, Option<usize>),
        call: F,
    ) -> F::Output {
        let mut destinations: Vec<String> = named
            .iter()
            .filter(|source| self.local.as_deref() != Some(**source))
            .map(|source| (*source).to_owned())
            .collect();
        destinations.sort_unstable();
        destinations.dedup();
        if destinations.is_empty() {
            return call.await;
        }
        match contents {
            Some(contents) => {
                governor
                    .admit_content_call(&destinations, kind, contents)
                    .await;
            }
            None => governor.admit_call(&destinations, kind).await,
        }
        let answered = call.await;
        governor.end_call();
        answered
    }

    /// Every read of `calls`, one board's each, answered in the order given.
    ///
    /// **Which overlap is decided here, by allowance.** Calls to boards of different backend
    /// kinds draw on different allowances and run side by side, each kind on a lane of its own.
    /// Calls to boards of one backend kind draw on one shared token, so they stay on one lane and
    /// take turns in the order given, every request admitted against the reading the one before
    /// it refreshed: two metered requests are never in flight on one token. A call's own requests
    /// are in order either way.
    fn side_by_side<T>(&self, calls: Vec<BoardCall<'_, T>>) -> Vec<T> {
        let mut lanes: IndexMap<Option<String>, Vec<(usize, BoardCall<'_, T>)>> = IndexMap::new();
        for (at, call) in calls.into_iter().enumerate() {
            // The local drafts source draws on no allowance.
            let allowance = (self.local.as_deref() != Some(call.source))
                .then(|| self.governor.backend(call.source));
            lanes.entry(allowance).or_default().push((at, call));
        }
        let alone = lanes.len() < 2;
        let (governors, running): (Vec<Arc<Governor>>, Vec<_>) = lanes
            .into_values()
            .map(|calls| {
                let governor = if alone {
                    Arc::clone(&self.governor)
                } else {
                    Arc::new(self.governor.lane())
                };
                let pacing = Arc::clone(&governor);
                let running = async move {
                    let mut answered = Vec::with_capacity(calls.len());
                    for (at, call) in calls {
                        let lane = Arc::new(Lane::new(
                            Arc::clone(&pacing),
                            Arc::clone(call.progress.as_ref().unwrap_or(&self.progress)),
                        ));
                        let sent = async {
                            if let (Some(progress), Some((phase, what))) =
                                (&call.progress, &call.phase)
                            {
                                progress.start(phase, what);
                            }
                            let answer = self
                                .governed(&pacing, &[call.source], (Kind::Read, None), call.call)
                                .await;
                            if let Some(progress) = &call.progress {
                                progress.finish();
                            }
                            answer
                        };
                        answered.push((at, LANE.scope(lane, sent).await));
                    }
                    answered
                };
                (governor, running)
            })
            .unzip();
        let mut answered: Vec<(usize, T)> = self
            .runtime
            .block_on(join_all(running))
            .into_iter()
            .flatten()
            .collect();
        if !alone {
            for lane in &governors {
                self.governor.rejoin(lane);
            }
        }
        answered.sort_by_key(|(at, _)| *at);
        answered.into_iter().map(|(_, answer)| answer).collect()
    }

    /// How many items a call to `named` that may create content takes: the governor's
    /// [`content_chunk`](crate::governor::Governor::content_chunk), so each call's items fit the
    /// content-write caps; all of them for a store governing nothing among `named`.
    fn content_chunk(&self, named: &[&str], items: usize) -> usize {
        let governed = named
            .iter()
            .any(|source| self.local.as_deref() != Some(*source));
        self.governor
            .content_chunk()
            .filter(|_| governed)
            .unwrap_or(items)
            .max(1)
    }

    /// Every source the store's configuration declares, in name order.
    #[must_use]
    pub fn sources(&self) -> Vec<Source> {
        self.engine
            .listing()
            .into_iter()
            .map(|listing| Source {
                name: listing.source.to_string(),
                available: matches!(listing.state, SourceState::Available { .. }),
            })
            .collect()
    }

    /// The setting `key` of the source `name`'s own `config` block, as its configuration
    /// states it — read from the configuration alone, asking the source nothing.
    #[must_use]
    pub fn source_setting(&self, name: &str, key: &str) -> Option<Value> {
        self.settings.get(name)?.get(key).cloned()
    }

    /// Whether the store's configuration has the source `name` project the metadata location
    /// `key`/`path` onto a board field a person can edit — an entry of its `metadata_fields`
    /// naming that key and path. A source projecting nothing there answers a projected match
    /// from each task's stored metadata alone.
    #[must_use]
    pub fn projects(&self, name: &str, key: &str, path: &[&str]) -> bool {
        self.source_setting(name, "metadata_fields")
            .as_ref()
            .and_then(Value::as_array)
            .is_some_and(|fields| {
                fields.iter().any(|field| {
                    field.get("key").and_then(Value::as_str) == Some(key)
                        && field
                            .get("path")
                            .and_then(Value::as_array)
                            .is_some_and(|at| {
                                at.iter()
                                    .map(Value::as_str)
                                    .eq(path.iter().map(|one| Some(*one)))
                            })
                })
            })
    }

    /// Who the store's configuration declares can read the source `name`, as declared, asking
    /// the source nothing. `None` for a source it does not declare.
    #[must_use]
    pub fn declared_visibility(&self, name: &str) -> Option<Visibility> {
        self.visibilities.get(name).copied()
    }

    /// Every source onetaskgraph's `routes` may send an item of `source` to — each route of
    /// `source` that serves no other purpose — `source` first, each once, read from the
    /// configuration alone.
    #[must_use]
    pub fn reachable(&self, source: &str) -> Vec<String> {
        reachable_by(&self.routes, source)
    }

    /// Whether the store's public boundary is active: a `write_policy` it asks before a write
    /// reaches a source not declared private.
    #[must_use]
    pub fn boundary_active(&self) -> bool {
        self.engine.boundary_active()
    }

    /// Whether the store's configuration declares the source `name`.
    #[must_use]
    pub fn declares(&self, name: &str) -> bool {
        self.settings.contains_key(name)
    }

    /// Where the quota governor admits a grooming publish's batch before it is sent: `reads`
    /// tasks of `source` read for their status, then `updates` tasks updated in one
    /// `update-many` and `comments` comments added in one `comment add-many`. `groom publish`
    /// calls it once, immediately before its status read, and sends that read and both writes
    /// back to back.
    ///
    /// It waits until the governor's estimate admits the status read and the `updates` writes
    /// (the closes) together, so no wait falls between that read and the closes it decided on.
    /// It reserves nothing and admits nothing on its own: every request of the batch is still
    /// admitted at the store's chokepoint and its request gate, against the floor, the reserve
    /// and the content-write caps. The comments come after the closes are confirmed, so they
    /// are paced there alone. It sends nothing and is no store operation.
    ///
    /// # Errors
    ///
    /// None: the governor only ever waits.
    pub fn admit_batch(
        &self,
        source: &str,
        reads: usize,
        updates: usize,
        comments: usize,
    ) -> Result<(), StoreError> {
        let _ = comments;
        if self.local.as_deref() == Some(source) {
            return Ok(());
        }
        self.runtime
            .block_on(self.governor.admit_batch(source, reads > 0, updates));
        Ok(())
    }

    /// Where a ticket about each of `inputs` — `(id, repository)` — written to `source` lands:
    /// the source onetaskgraph's routes place it in, by its repository and its classification,
    /// read from configuration alone. An input's classification is what the store holds for
    /// the task it names — a draft, read in the same verb, or read here, in one read of every
    /// one not yet read, only when `source` routes anything — and public for an input naming
    /// no task, as a ticket about it is created. Answers one source per input, in order.
    ///
    /// # Errors
    ///
    /// A source or repository the store does not take, or its refusal of the read.
    pub fn routed(
        &self,
        source: &str,
        inputs: &[(&str, Option<&str>)],
    ) -> Result<Vec<String>, StoreError> {
        let name = source_name(source)?;
        if !self.routes.routes(&name) {
            return Ok(vec![source.to_owned(); inputs.len()]);
        }
        let unread: Vec<String> = inputs
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| !self.classified.borrow().contains_key(*id))
            .filter(|id| {
                id.parse::<GlobalId>()
                    .is_ok_and(|global| self.declares(global.source.as_str()))
            })
            .map(str::to_owned)
            .collect();
        if !unread.is_empty() {
            self.read(&unread, false)?;
        }
        inputs
            .iter()
            .map(|(id, repository)| {
                let classification = self
                    .classified
                    .borrow()
                    .get(*id)
                    .copied()
                    .unwrap_or(Classification::Public);
                let repositories = repositories(
                    &repository
                        .map(str::to_owned)
                        .into_iter()
                        .collect::<Vec<_>>(),
                )?;
                Ok(self
                    .routes
                    .place_classified(&name, classification, &repositories)
                    .destination
                    .to_string())
            })
            .collect()
    }

    /// Start one phase of `verb`: one line on standard error naming it, when it began and `what`
    /// it covers, then one every [`PROGRESS_EVERY`] requests its calls send, with the requests and
    /// points spent so far, until it is finished. For people: no record holds these lines.
    #[must_use]
    pub fn phase(&self, verb: &str, name: &str, what: &str) -> Phase<'_> {
        self.progress
            .start(&format!("onefollowup {verb}: {name}"), what);
        Phase { store: self }
    }

    /// Every operation made so far, in order.
    #[must_use]
    pub fn operations(&self) -> Vec<StoreOperation> {
        self.log.borrow().clone()
    }

    /// `task` as a store item, its classification remembered.
    fn item(&self, task: Qualified<Task>) -> StoreItem {
        self.classified
            .borrow_mut()
            .insert(task.id.to_string(), task.item.classification);
        StoreItem::of(task)
    }

    fn count(&self, op: &str, source: &str, items: usize) {
        self.log.borrow_mut().push(StoreOperation {
            op: op.to_owned(),
            source: source.to_owned(),
            destination: self.local.as_deref() != Some(source),
            items,
            searches: None,
        });
    }

    fn failed(operation: &'static str, source: &str, message: impl ToString) -> StoreError {
        StoreError::Failed {
            operation,
            source_name: source.to_owned(),
            message: message.to_string(),
        }
    }

    /// Every search of `searches` over the tasks of `source`, in one call.
    ///
    /// # Errors
    ///
    /// The store's refusal of the request.
    pub fn find(&self, source: &str, searches: &[Search]) -> Result<Vec<Found>, StoreError> {
        let (name, request) = Self::find_request(source, searches)?;
        let answered = self.send(
            &[source],
            Kind::Read,
            self.engine.find_tasks(&name, &request, page()),
        );
        self.found(source, searches, answered)
    }

    /// Each of `finds`, one board's searches in one call, as [`Self::find`] answers it alone and
    /// in the order given: boards on different allowances side by side, boards on one allowance
    /// in turn. Each is a phase of `verb`, `duplicate find on <source>`.
    ///
    /// # Errors
    ///
    /// The first refusal in the order given, naming its board: a search its source cut short is
    /// one, since a caller looking for duplicates would take what it did not read for none.
    pub fn find_each(
        &self,
        verb: &str,
        finds: &[BoardFind],
    ) -> Result<Vec<Vec<Found>>, StoreError> {
        let requests = finds
            .iter()
            .map(|find| Self::find_request(&find.source, &find.searches))
            .collect::<Result<Vec<_>, _>>()?;
        let calls = finds
            .iter()
            .zip(&requests)
            .map(|(find, (name, request))| BoardCall {
                source: &find.source,
                progress: Some(Arc::new(self.progress.beside())),
                phase: Some((
                    format!("onefollowup {verb}: duplicate find on {}", find.source),
                    find.covers.clone(),
                )),
                call: Box::pin(self.engine.find_tasks(name, request, page())),
            })
            .collect();
        finds
            .iter()
            .zip(self.side_by_side(calls))
            .map(|(find, answered)| {
                let found = self.found(&find.source, &find.searches, answered)?;
                match found.iter().find_map(|one| one.incomplete.as_ref()) {
                    Some(why) => Err(Self::failed("a search", &find.source, why)),
                    None => Ok(found),
                }
            })
            .collect()
    }

    /// `searches` of `source` as onetaskgraph takes them.
    fn find_request(
        source: &str,
        searches: &[Search],
    ) -> Result<(SourceName, FindRequest), StoreError> {
        let name = source_name(source)?;
        let request = FindRequest {
            schema_version: BATCH_SCHEMA_VERSION,
            queries: searches
                .iter()
                .map(|search| {
                    Ok(FindQuery {
                        key: search.key.clone(),
                        text: search.text.clone(),
                        fields: match search.within {
                            SearchIn::Title => FindIn::Title,
                            SearchIn::Content => FindIn::Content,
                            SearchIn::Both => FindIn::Both,
                        },
                        metadata: search.metadata.iter().cloned().collect(),
                        origin: search.origin.as_deref().map(global).transpose()?,
                        status: search
                            .statuses
                            .iter()
                            .map(|word| {
                                category(word).ok_or_else(|| {
                                    StoreError::Invalid(format!(
                                        "`{word}` is not a status category"
                                    ))
                                })
                            })
                            .collect::<Result<_, _>>()?,
                        // The store stops each search's walk once it holds this many.
                        limit: search
                            .limit
                            .map(|limit| {
                                NonZeroU32::new(u32::try_from(limit).unwrap_or(u32::MAX))
                                    .ok_or_else(|| {
                                        StoreError::Invalid(format!(
                                            "the search `{}` keeps no item; a limit is at least 1",
                                            search.key
                                        ))
                                    })
                            })
                            .transpose()?,
                    })
                })
                .collect::<Result<Vec<_>, StoreError>>()?,
        };
        Ok((name, request))
    }

    /// What `answered` holds of `searches` over `source`, counted as the one operation it was.
    fn found(
        &self,
        source: &str,
        searches: &[Search],
        answered: Result<FoundTasks, EngineError>,
    ) -> Result<Vec<Found>, StoreError> {
        let found = answered.map_err(|error| Self::failed("a search", source, error))?;
        // The operation counts every distinct task the store answered, kept or not.
        let mut seen: Vec<String> = found
            .answers
            .iter()
            .flat_map(|answer| answer.items.iter().map(|item| item.id.to_string()))
            .collect();
        seen.sort_unstable();
        seen.dedup();
        let found: Vec<Found> = found
            .answers
            .into_iter()
            .map(|answer| {
                let total = answer.items.len();
                let limit = searches
                    .iter()
                    .find(|search| search.key == answer.key)
                    .and_then(|search| search.limit)
                    .unwrap_or(usize::MAX);
                Found {
                    key: answer.key,
                    items: answer
                        .items
                        .into_iter()
                        .take(limit)
                        .map(|task| self.item(task))
                        .collect(),
                    total,
                    incomplete: answer.reason,
                }
            })
            .collect();
        self.count("find", source, seen.len());
        if let Some(last) = self.log.borrow_mut().last_mut() {
            last.searches = Some(searches.len());
        }
        Ok(found)
    }

    /// Every task of `source` at one of the status categories `statuses`, bodies included, every
    /// page of it, in one listing.
    ///
    /// # Errors
    ///
    /// A value the store does not take, or its refusal of the listing.
    pub fn list(&self, source: &str, statuses: &[String]) -> Result<Vec<StoreItem>, StoreError> {
        let request = TaskRequest {
            sources: vec![source_name(source)?],
            filters: Filters {
                statuses: statuses
                    .iter()
                    .map(|word| status_category(word))
                    .collect::<Result<_, _>>()?,
                ..Filters::default()
            },
            project: ProjectSelector::Any,
            priorities: Vec::new(),
            commented_since: None,
            metadata: Vec::new(),
            origin: None,
            projected: Vec::new(),
            include_members: false,
            paging: Paging {
                limit: page(),
                token: None,
            },
        };
        let answered = self.send(&[source], Kind::Read, self.engine.tasks_all(&request));
        let listed = answered.map_err(|error| Self::failed("a task listing", source, error))?;
        if let Some(failure) = listed.errors.into_iter().next() {
            self.count("list", source, 0);
            return Err(Self::failed("a task listing", source, failure.error));
        }
        self.count("list", source, listed.items.len());
        Ok(listed
            .items
            .into_iter()
            .map(|task| self.item(task))
            .collect())
    }

    /// Every task of `source` that `narrowing` keeps — its projected matches answered by the
    /// board field projecting each location, its statuses and metadata as [`Self::list`] keeps
    /// them — every page of it, in one listing, each with what its projected fields held at
    /// that read. Its `items` are ignored: a task listing names no task.
    ///
    /// # Errors
    ///
    /// A value the store does not take, or its refusal of the listing.
    pub fn list_narrowed(
        &self,
        source: &str,
        narrowing: &Narrowing,
    ) -> Result<Vec<ListedTask>, StoreError> {
        let request = TaskRequest {
            sources: vec![source_name(source)?],
            filters: Filters {
                statuses: narrowing
                    .statuses
                    .iter()
                    .map(|word| status_category(word))
                    .collect::<Result<_, _>>()?,
                ..Filters::default()
            },
            project: ProjectSelector::Any,
            priorities: Vec::new(),
            commented_since: None,
            metadata: matches(&narrowing.metadata)?,
            origin: None,
            projected: matches(&narrowing.projected)?,
            include_members: false,
            paging: Paging {
                limit: page(),
                token: None,
            },
        };
        let answered = self.send(&[source], Kind::Read, self.engine.tasks_all(&request));
        let listed = answered.map_err(|error| Self::failed("a task listing", source, error))?;
        if let Some(failure) = listed.errors.into_iter().next() {
            self.count("list", source, 0);
            return Err(Self::failed("a task listing", source, failure.error));
        }
        self.count("list", source, listed.items.len());
        Ok(listed
            .items
            .into_iter()
            .map(|mut task| {
                let projected = task.projected.take().unwrap_or_default();
                let item = self.item(task);
                ListedTask {
                    item: item.id.clone(),
                    task: item,
                    projected,
                }
            })
            .collect())
    }

    /// Every task of `ids`, in order, each with its comments when `comments` is set, in one read
    /// per source they name: sources on different allowances side by side, sources on one
    /// allowance in turn.
    ///
    /// # Errors
    ///
    /// An id that is not a qualified id.
    pub fn read(&self, ids: &[String], comments: bool) -> Result<Vec<ReadItem>, StoreError> {
        Ok(self
            .details(ids, comments)?
            .into_iter()
            .map(|detail| self.read_item(detail))
            .collect())
    }

    /// [`Self::read`] `ids` with their comments, refused where a board could not be read: an item
    /// its source no longer holds is answered as [`Self::read`] answers it, and any other failure
    /// is that board's.
    ///
    /// # Errors
    ///
    /// An id that is not a qualified id, or the first board in the order of `ids` that could not
    /// be read, by name.
    pub fn read_commented(&self, ids: &[String]) -> Result<Vec<ReadItem>, StoreError> {
        self.details(ids, true)?
            .into_iter()
            .map(|detail| {
                match detail
                    .response
                    .errors
                    .iter()
                    .find(|failure| !matches!(failure.error, SourceError::Refused { .. }))
                {
                    Some(failure) => Err(Self::failed(
                        "a read",
                        failure.source.as_str(),
                        &failure.error,
                    )),
                    None => Ok(self.read_item(detail)),
                }
            })
            .collect()
    }

    fn read_item(&self, detail: TaskDetail) -> ReadItem {
        let error = (!detail.response.errors.is_empty()).then(|| {
            detail
                .response
                .errors
                .iter()
                .map(|failure| failure.error.to_string())
                .collect::<Vec<_>>()
                .join("; ")
        });
        ReadItem {
            item: detail
                .response
                .items
                .into_iter()
                .next()
                .map(|task| self.item(task)),
            comments: detail.comments.map(|list| {
                list.into_iter()
                    .map(|comment| StoreComment {
                        id: comment.id.to_string(),
                        author: comment.author,
                        url: comment.url,
                        last_changed: comment
                            .updated_at
                            .or(comment.created_at)
                            .map(|at| at.to_rfc3339_opts(chrono_seconds(), true)),
                        body: comment.body,
                    })
                    .collect()
            }),
            error,
        }
    }

    /// Every task of `ids`, in order, read by its id as [`Self::read`] reads it without its
    /// comments, each with what its source's projected fields held at this read: what deciding
    /// who may write a few tickets costs, which listing their board would pay for every ticket.
    ///
    /// # Errors
    ///
    /// An id that is not a qualified id.
    pub fn read_boards(&self, ids: &[String]) -> Result<Vec<BoardRead>, StoreError> {
        Ok(self
            .details(ids, false)?
            .into_iter()
            .map(|detail| match detail.response.items.into_iter().next() {
                Some(mut task) => {
                    let projected = task.projected.take().unwrap_or_default();
                    let item = self.item(task);
                    BoardRead::Held(Box::new(ListedTask {
                        item: item.id.clone(),
                        task: item,
                        projected,
                    }))
                }
                // onetaskgraph answers an id its source holds nothing for as refused; a source
                // that could not be asked answers what went wrong.
                None if detail
                    .response
                    .errors
                    .iter()
                    .all(|failure| matches!(failure.error, SourceError::Refused { .. })) =>
                {
                    BoardRead::Gone
                }
                None => BoardRead::Failed(
                    detail
                        .response
                        .errors
                        .iter()
                        .map(|failure| failure.error.to_string())
                        .collect::<Vec<_>>()
                        .join("; "),
                ),
            })
            .collect())
    }

    /// The detail of every task of `ids`, in order, each source asked once for all of its own
    /// and counted as one operation.
    fn details(&self, ids: &[String], comments: bool) -> Result<Vec<TaskDetail>, StoreError> {
        let mut asked: IndexMap<String, (Vec<usize>, Vec<GlobalId>)> = IndexMap::new();
        for (at, id) in ids.iter().enumerate() {
            let id = global(id)?;
            let (places, globals) = asked.entry(id.source.to_string()).or_default();
            places.push(at);
            globals.push(id);
        }
        let calls = asked
            .iter()
            .map(|(source, (_, globals))| BoardCall {
                source,
                progress: None,
                phase: None,
                call: Box::pin(self.engine.task_details(globals, comments)),
            })
            .collect();
        let mut details: Vec<(usize, TaskDetail)> = Vec::with_capacity(ids.len());
        for ((source, (places, _)), read) in asked.iter().zip(self.side_by_side(calls)) {
            self.count("read", source, places.len());
            details.extend(places.iter().copied().zip(read.details));
        }
        details.sort_by_key(|(at, _)| *at);
        Ok(details.into_iter().map(|(_, detail)| detail).collect())
    }

    /// Every comment on each of `tasks` — all of `source`'s, each as a listing read it — in
    /// one batched detail read by id, as a comments-since listing answers them: oldest first,
    /// each comment's version its last change at the backend's precision and its author's
    /// kind told by its name. What a read of a few tasks' whole history costs, which a
    /// comments-since listing from the epoch would pay for every task changed since.
    ///
    /// # Errors
    ///
    /// The store's refusal of the read, or a task whose comments could not be read.
    pub fn comment_history(
        &self,
        source: &str,
        tasks: &[ListedTask],
    ) -> Result<Listing, StoreError> {
        let started = chrono::Utc::now();
        let globals = tasks
            .iter()
            .map(|task| global(&task.item))
            .collect::<Result<Vec<_>, _>>()?;
        let details = self.send(
            &[source],
            Kind::Read,
            self.engine.task_details(&globals, true),
        );
        self.count("read", source, globals.len());
        let mut held = Vec::new();
        for (task, detail) in tasks.iter().zip(details.details) {
            if let Some(failure) = detail.response.errors.first() {
                return Err(Self::failed("a comments read", source, &failure.error));
            }
            let Some(comments) = detail.comments else {
                return Err(Self::failed(
                    "a comments read",
                    source,
                    format!("the comments of {} could not be read", task.item),
                ));
            };
            for comment in comments {
                let Some(created_at) = comment.created_at.or(comment.updated_at) else {
                    continue;
                };
                let updated_at = comment.updated_at.unwrap_or(created_at).max(created_at);
                held.push((updated_at, created_at, task.item.clone(), comment));
            }
        }
        held.sort_by(|a, b| (a.0, a.1, &a.2, &a.3.id).cmp(&(b.0, b.1, &b.2, &b.3.id)));
        Ok(Listing {
            watermark: started.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true),
            comments: held
                .into_iter()
                .map(|(updated_at, _, item, comment)| {
                    let version = updated_at.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true);
                    ListedComment {
                        item,
                        id: comment.id.to_string(),
                        url: comment.url.clone(),
                        author_kind: match AuthorKind::of_name(comment.author.as_deref()) {
                            AuthorKind::Person => Author::Person,
                            AuthorKind::Bot => Author::Bot,
                            AuthorKind::Unknown => Author::Unknown,
                        },
                        author: comment.author,
                        updated_at: version.clone(),
                        version,
                        body: comment.body,
                    }
                })
                .collect(),
            tasks: tasks.to_vec(),
        })
    }

    /// Every comment made or edited at or after `since` on the tasks of `source` that
    /// `narrowing` keeps, every page of each, in one listing, with the watermark a later
    /// listing may start from.
    ///
    /// # Errors
    ///
    /// A value the store does not take, or its refusal of the listing.
    pub fn comments_since(
        &self,
        source: &str,
        since: &chrono::DateTime<chrono::Utc>,
        narrowing: &Narrowing,
    ) -> Result<Listing, StoreError> {
        let request = CommentsSinceRequest {
            source: source_name(source)?,
            since: *since,
            metadata: matches(&narrowing.metadata)?,
            projected: matches(&narrowing.projected)?,
            statuses: narrowing
                .statuses
                .iter()
                .map(|word| status_category(word))
                .collect::<Result<_, _>>()?,
            items: narrowing
                .items
                .iter()
                .map(|id| global(id))
                .collect::<Result<_, _>>()?,
            page_size: NonZeroU32::new(PAGE_SIZE).unwrap_or(NonZeroU32::MIN),
        };
        let answered = self.send(&[source], Kind::Read, self.engine.comments_since(&request));
        let listed = answered.map_err(|error| Self::failed("a comments listing", source, error))?;
        let mut items: Vec<String> = listed
            .comments
            .iter()
            .map(|comment| comment.item.to_string())
            .collect();
        items.sort_unstable();
        items.dedup();
        self.count("comments-since", source, items.len());
        Ok(Listing {
            watermark: listed
                .watermark
                .to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true),
            comments: listed
                .comments
                .into_iter()
                .map(|comment| ListedComment {
                    item: comment.item.to_string(),
                    id: comment.id.to_string(),
                    url: comment.url,
                    author: comment.author,
                    author_kind: match comment.author_kind {
                        AuthorKind::Person => Author::Person,
                        AuthorKind::Bot => Author::Bot,
                        AuthorKind::Unknown => Author::Unknown,
                    },
                    updated_at: comment
                        .updated_at
                        .to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true),
                    version: comment.version,
                    body: comment.body,
                })
                .collect(),
            tasks: listed
                .tasks
                .into_iter()
                .map(|task| {
                    let item = self.item(Qualified {
                        id: task.item,
                        item: task.task,
                        projected: None,
                    });
                    ListedTask {
                        item: item.id.clone(),
                        task: item,
                        projected: task.projected,
                    }
                })
                .collect(),
        })
    }

    /// Replace the body of the comment `comment` on the task `item`, answering with the comment
    /// as its source now holds it.
    ///
    /// # Errors
    ///
    /// A value the store does not take, or its refusal of the edit.
    pub fn edit_comment(
        &self,
        item: &str,
        comment: &str,
        body: &str,
    ) -> Result<StoreComment, StoreError> {
        let task = global(item)?;
        let source = task.source.to_string();
        let body = CommentBody::new(body)
            .map_err(|error| StoreError::Invalid(format!("a comment body: {error}")))?;
        let edited = self.send(
            &[source.as_str()],
            Kind::Write,
            self.engine
                .edit_comment(&task, &NativeId(comment.to_owned()), &body),
        );
        self.count("comment-edit", &source, 1);
        let edited = edited.map_err(|error| Self::failed("a comment edit", &source, error))?;
        Ok(StoreComment {
            id: edited.id.to_string(),
            author: edited.author,
            url: edited.url,
            last_changed: edited
                .updated_at
                .or(edited.created_at)
                .map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)),
            body: edited.body,
        })
    }

    /// Write the project `id` of `source`, creating it or keeping the one there. A `private`
    /// project is created private, or tightened to private when it is held public, so a task
    /// of either classification can be filed under it while each task keeps its own; otherwise
    /// a new project is public and a held one keeps its classification. onetaskgraph writes a
    /// private project only to a source declared private.
    ///
    /// # Errors
    ///
    /// The store's refusal.
    pub fn ensure_project(
        &self,
        source: &str,
        id: &str,
        title: &str,
        metadata: &BTreeMap<String, Value>,
        private: bool,
    ) -> Result<String, StoreError> {
        let request = ProjectCreate {
            source: source_name(source)?,
            id: NativeId(id.to_owned()),
            title: title.to_owned(),
            body: Body::plain(""),
            status: None,
            labels: None,
            repositories: None,
            metadata: metadata_keys(metadata)?,
            classification: private.then_some(Classification::Private),
        };
        let created = self
            .send(&[source], Kind::Write, self.engine.create_project(&request))
            .map_err(|error| Self::failed("a project write", source, error))?;
        self.count("create-project", source, 1);
        Ok(created.id.native.to_string())
    }

    /// Create one task.
    ///
    /// # Errors
    ///
    /// The store's refusal: [`StoreError::Private`] for a task classified private that the
    /// source or its project would not keep private.
    pub fn create_task(&self, task: &NewTask) -> Result<StoreItem, StoreError> {
        let request = TaskCreate {
            source: source_name(&task.source)?,
            project: NativeId(task.project.clone()),
            title: task.title.clone(),
            body: Body::plain(task.body.clone()),
            status: Some(status_category(&task.status)?),
            labels: task.labels.clone(),
            repositories: repositories(&task.repositories)?,
            depends_on: Vec::new(),
            delivers: Vec::new(),
            metadata: metadata_keys(&task.metadata)?,
            assets: task.assets.iter().map(AssetFile::payload).collect(),
            classification: Classification::Public,
            assignee: task.assignee.clone(),
        };
        let created = self
            .send(
                &[task.source.as_str()],
                Kind::Write,
                self.engine.create_task(&request),
            )
            .map_err(|error| match error {
                EngineError::PrivateMemberOfPublicProject { .. }
                | EngineError::NotPrivateDestination { .. } => StoreError::Private {
                    operation: "a task create",
                    source_name: task.source.clone(),
                    message: error.to_string(),
                },
                other => Self::failed("a task create", &task.source, other),
            })?;
        self.count("create-task", &task.source, 1);
        let mut item = StoreItem::of(created.task);
        if task.priority != "none" && item.priority == "none" {
            item = self.update_task(
                &item.id,
                &TaskChange {
                    priority: Some(task.priority.clone()),
                    ..TaskChange::default()
                },
            )?;
        }
        Ok(item)
    }

    /// The files the task `id` holds beside its content, as its source holds them, in the
    /// order its content first references them: onetaskgraph's `Engine::task_assets`, one read
    /// of that source, recorded as a `task-assets` operation.
    ///
    /// # Errors
    ///
    /// The store's refusal: a task it does not hold, or a source that could not answer.
    pub fn task_assets(&self, id: &str) -> Result<Vec<AssetFile>, StoreError> {
        let global = global(id)?;
        let source = global.source.to_string();
        let held = self.send(
            &[source.as_str()],
            Kind::Read,
            self.engine.task_assets(&global),
        );
        self.count("task-assets", &source, 1);
        Ok(held
            .map_err(|error| Self::failed("an asset read", &source, error))?
            .into_iter()
            .map(|asset| AssetFile {
                name: asset.name,
                bytes: asset.bytes,
            })
            .collect())
    }

    /// Write `change` to the task `id`.
    ///
    /// # Errors
    ///
    /// The store's refusal.
    pub fn update_task(&self, id: &str, change: &TaskChange) -> Result<StoreItem, StoreError> {
        let global = global(id)?;
        let source = global.source.to_string();
        let update = TaskUpdate {
            title: change.title.clone(),
            content: change.body.clone(),
            status: change
                .status
                .as_deref()
                .map(|word| {
                    status_category(word).map(|category| Status {
                        category,
                        name: word.to_owned(),
                    })
                })
                .transpose()?,
            priority: change.priority.as_deref().map(priority).transpose()?,
            metadata_set: metadata_keys(&change.metadata)?,
            metadata_remove: std::collections::BTreeSet::new(),
            delivers: None,
            depends_on: None,
            repositories: change
                .repositories
                .as_deref()
                .map(repositories)
                .transpose()?,
            assignees: change.assignee.clone().map(|person| vec![person]),
            duplicate_of: None,
        };
        let updated = self
            .send(
                &[source.as_str()],
                Kind::Write,
                self.engine.update_task(&global, &update),
            )
            .map_err(|error| Self::failed("a task update", &source, error))?;
        self.count("update-task", &source, 1);
        Ok(StoreItem::of(Qualified {
            id: updated.id,
            item: updated.task,
            projected: None,
        }))
    }

    /// Where each of `writes` would land when copied to — or, for a comment, written on an
    /// item of — `destination`, and whether the public boundary would admit it, before any is
    /// made: onetaskgraph's `Engine::screen`, one call. It reads configuration, the tasks named
    /// in the local drafts source and the host's write-policy commands; a body holding a
    /// reference to rewrite makes exactly the reads the copy's own rewriting would, each paced
    /// at the request gate. It is recorded as one operation that reached no destination.
    ///
    /// # Errors
    ///
    /// The store's refusal: a source it does not take, an empty comment, or a policy that could
    /// not decide.
    pub fn screen(
        &self,
        destination: &str,
        writes: &[PlannedScreen],
    ) -> Result<Vec<Screened>, StoreError> {
        let request = ScreenRequest {
            destination: source_name(destination)?,
            writes: writes
                .iter()
                .map(|write| {
                    Ok(match write {
                        PlannedScreen::Task(item) => PlannedWrite::Task {
                            item: global(item)?,
                        },
                        PlannedScreen::Comment { on, body } => PlannedWrite::Comment {
                            on: global(on)?,
                            body: body.clone(),
                            author: None,
                        },
                    })
                })
                .collect::<Result<_, StoreError>>()?,
        };
        let report = self.runtime.block_on(self.engine.screen(&request));
        self.log.borrow_mut().push(StoreOperation {
            op: "screen".to_owned(),
            source: destination.to_owned(),
            destination: false,
            items: writes.len(),
            searches: None,
        });
        let report = report.map_err(|error| Self::failed("a screen", destination, error))?;
        Ok(report
            .writes
            .into_iter()
            .map(|one| Screened {
                lands_on: one.lands_on.map(|source| source.to_string()),
                verdict: match one.verdict {
                    ScreenVerdict::Admitted => ScreenWord::Admitted,
                    ScreenVerdict::Refused(refusal) => ScreenWord::Refused {
                        surface: surface_of(refusal.surface),
                        terms: refusal.terms,
                        reason: refusal.reason,
                    },
                    ScreenVerdict::Unplaceable { reason } => ScreenWord::Unplaceable { reason },
                },
            })
            .collect())
    }

    /// Copy every task `batch` names into its destination: in one call, or — more items than
    /// the governor's content-write caps take in one call, since each may be created — in calls
    /// of as many as they take, in order, every one sent whatever an earlier one came to.
    ///
    /// onetaskgraph's copy is all-or-nothing and routes each task, so one call's tasks can land
    /// on several sources and any one of them refusing takes back the whole call. A call refused
    /// whole whose tasks land on more than one source ([`Self::landings`]) is therefore sent
    /// again within this copy as one call per landing source — `batch`'s destination's own
    /// tasks first, then each routed source's — and a resent call refused again answers each of
    /// its own tasks `failed` with that call's refusal. A refused call whose tasks all land on
    /// one source, or whose landings cannot be read, is not sent again. A refused call of a copy
    /// sent in several answers each of its tasks `failed` with the refusal.
    ///
    /// # Errors
    ///
    /// The store's refusal of a copy sent in one call that was not sent again.
    pub fn copy(&self, batch: &CopyBatch) -> Result<Vec<Copied>, StoreError> {
        let mut named: Vec<&str> = batch
            .items
            .iter()
            .filter_map(|id| id.split_once(':').map(|(source, _)| source))
            .collect();
        named.push(&batch.destination);
        let chunk = self.content_chunk(&[batch.destination.as_str()], batch.items.len());
        if batch.items.len() <= chunk {
            return self.copy_isolating(batch, &named);
        }
        let mut copied = Vec::with_capacity(batch.items.len());
        for items in batch.items.chunks(chunk) {
            let part = batch.only(items);
            match self.copy_isolating(&part, &named) {
                Ok(answered) => copied.extend(answered),
                Err(error) => copied.extend(refused_each(items, &error)),
            }
        }
        Ok(copied)
    }

    /// One copy call of `call`, and — refused whole with its tasks landing on more than one
    /// source — one more for each landing source, its destination's own first, each answered as
    /// a call of its own: a refusal of one answers its tasks `failed`. Answers every task of
    /// `call` in its order.
    ///
    /// # Errors
    ///
    /// The refusal of the one call, when it was not sent again.
    fn copy_isolating(&self, call: &CopyBatch, named: &[&str]) -> Result<Vec<Copied>, StoreError> {
        let refusal = match self.copy_call(call, named) {
            Err(refusal @ StoreError::Failed { .. }) => refusal,
            answered => return answered,
        };
        // A destination declaring no route sends nothing anywhere else: nothing to ask.
        if source_name(&call.destination).is_ok_and(|name| self.routes.of(&name).is_empty()) {
            return Err(refusal);
        }
        let Ok(landings) = self.landings(&call.destination, &call.items) else {
            return Err(refusal);
        };
        let mut sources: Vec<&str> = Vec::new();
        for landing in &landings {
            if !sources.contains(&landing.as_str()) {
                sources.push(landing);
            }
        }
        if sources.len() < 2 {
            return Err(refusal);
        }
        // The destination's own tasks first; the stable sort keeps the routed sources in the
        // order their first tasks were named.
        sources.sort_by_key(|source| *source != call.destination);
        let mut answers: Vec<Copied> = Vec::with_capacity(call.items.len());
        for source in sources {
            let items: Vec<String> = call
                .items
                .iter()
                .zip(&landings)
                .filter(|(_, landing)| landing.as_str() == source)
                .map(|(item, _)| item.clone())
                .collect();
            match self.copy_call(&call.only(&items), named) {
                Ok(answered) => answers.extend(answered),
                Err(error) => answers.extend(refused_each(&items, &error)),
            }
        }
        let place = |answer: &Copied| call.items.iter().position(|item| *item == answer.source);
        answers.sort_by_key(place);
        Ok(answers)
    }

    /// The source a copy of each of `items` to `destination` lands on, in order: onetaskgraph's
    /// own placement of each — `Engine::locate`, looking up no counterpart, which writes
    /// nothing — asked the same way whether or not the store's public boundary is active. It
    /// reads each task and the configuration; where the destination files issues under a
    /// task's project it reads that project there, so it is admitted and counted as a read of
    /// the destination.
    ///
    /// # Errors
    ///
    /// The store's refusal: a source or id it does not take, or a task it cannot place.
    pub fn landings(&self, destination: &str, items: &[String]) -> Result<Vec<String>, StoreError> {
        let request = LocateRequest {
            items: items
                .iter()
                .map(|id| global(id))
                .collect::<Result<_, _>>()?,
            destination: source_name(destination)?,
            lookup: LocateLookup::NoCounterpart,
        };
        let mut named: Vec<&str> = items
            .iter()
            .filter_map(|id| id.split_once(':').map(|(source, _)| source))
            .collect();
        named.push(destination);
        let report = self.send(&named, Kind::Read, self.engine.locate(&request));
        self.count("locate", destination, items.len());
        let report = report.map_err(|error| Self::failed("a placement", destination, error))?;
        if report.items.len() != items.len() {
            return Err(Self::failed(
                "a placement",
                destination,
                format!(
                    "{} tasks were placed of the {} asked",
                    report.items.len(),
                    items.len()
                ),
            ));
        }
        Ok(report
            .items
            .into_iter()
            .map(|located| located.placement.destination.to_string())
            .collect())
    }

    /// One copy call of `batch`, to the sources `named`, declared to create up to every item.
    fn copy_call(&self, batch: &CopyBatch, named: &[&str]) -> Result<Vec<Copied>, StoreError> {
        let ids = batch
            .items
            .iter()
            .map(|id| global(id))
            .collect::<Result<Vec<_>, _>>()?;
        let items = CopyItems::new(ids)
            .ok_or_else(|| StoreError::Invalid("a copy names at least one task".to_owned()))?;
        let versions: HashMap<GlobalId, String> = batch
            .versions
            .iter()
            .map(|(id, version)| Ok((global(id)?, version.clone())))
            .collect::<Result<_, StoreError>>()?;
        let request = CopyRequest {
            items,
            scope: CopyScope::Tasks,
            status_policy: if batch.preserve_status {
                StatusPolicy::PreserveDestination
            } else {
                StatusPolicy::Source
            },
            destination: source_name(&batch.destination)?,
            match_by: None,
            target_task: None,
            into: None,
            recreate: false,
            create: batch.create,
            dry_run: false,
            comments: false,
            no_link: false,
            expect: None,
            statuses: Vec::new(),
            conditions: CopyConditions {
                versions,
                ..CopyConditions::default()
            },
        };
        let report = self.send_creating(
            named,
            Kind::Write,
            Some(batch.items.len()),
            self.engine.copy(&request),
        );
        self.count("copy", &batch.destination, batch.items.len());
        let report = report.map_err(|error| Self::failed("a copy", &batch.destination, error))?;
        Ok(report
            .items
            .into_iter()
            .map(|outcome| {
                let state = |result: &onetaskgraph_core::WriteResult| WriteState {
                    version: result.version.clone(),
                    status: result.status.as_ref().map(|status| ItemStatus {
                        category: word(&status.category),
                        name: status.name.clone(),
                    }),
                    priority: result.priority.as_ref().map(word),
                };
                let item = outcome.action.destination().map(ToString::to_string);
                let (action, error) = match &outcome.action {
                    CopyAction::Failed { error } => (
                        "failed",
                        Some((error.kind().to_owned(), error.message().to_owned())),
                    ),
                    CopyAction::Created { .. } => ("created", None),
                    CopyAction::Updated { .. } => ("updated", None),
                    CopyAction::Unchanged { .. } => ("unchanged", None),
                    CopyAction::Orphaned { .. } => ("orphaned", None),
                    CopyAction::Skipped { reason } => {
                        ("skipped", Some(("skipped".to_owned(), reason.clone())))
                    }
                    CopyAction::Oversize { size, limit } => (
                        "failed",
                        Some((
                            "oversize".to_owned(),
                            format!("the body is {size} bytes and the destination holds {limit}"),
                        )),
                    ),
                };
                Copied {
                    source: outcome.source.to_string(),
                    action: action.to_owned(),
                    item,
                    result: outcome.expected.result.as_ref().map(state),
                    held: outcome.held.as_ref().map(state),
                    error,
                }
            })
            .collect())
    }

    /// Add every comment of `posts`, all on tasks of `source`: in one call, or — more than the
    /// governor's content-write caps take in one call — in calls of as many as they take, in
    /// order. A call refused after an earlier one wrote answers each of its comments `error`
    /// with the refusal, so what the earlier calls wrote is still answered.
    ///
    /// # Errors
    ///
    /// The store's refusal of the whole batch, before anything was written.
    pub fn add_comments(
        &self,
        source: &str,
        posts: &[CommentPost],
    ) -> Result<Vec<BatchAnswer>, StoreError> {
        let chunk = self.content_chunk(&[source], posts.len());
        if posts.len() <= chunk {
            return self.add_comments_call(source, posts);
        }
        let mut answers = Vec::with_capacity(posts.len());
        for (at, part) in posts.chunks(chunk).enumerate() {
            match self.add_comments_call(source, part) {
                Ok(answered) => answers.extend(answered),
                Err(error) if at == 0 => return Err(error),
                // No test drives a later call refused whole: onetaskgraph refuses a comment
                // batch whole only for its schema or a source that takes no comments, which the
                // first call meets first, so only a doubled engine — which no store test uses —
                // could. This keeps the earlier calls' written comments answered regardless.
                Err(error) => answers.extend(part.iter().map(|post| BatchAnswer {
                    item: post.item.clone(),
                    outcome: "error".to_owned(),
                    comment: None,
                    version: None,
                    current_version: None,
                    reason: Some(error.to_string()),
                })),
            }
        }
        Ok(answers)
    }

    /// One call adding every comment of `posts`, declared to create each of them.
    fn add_comments_call(
        &self,
        source: &str,
        posts: &[CommentPost],
    ) -> Result<Vec<BatchAnswer>, StoreError> {
        let batch = CommentBatch {
            schema_version: BATCH_SCHEMA_VERSION,
            comments: posts
                .iter()
                .map(|post| CommentBatchItem {
                    item: post.item.clone(),
                    body: post.body.clone(),
                    if_version: None,
                })
                .collect(),
        };
        let name = source_name(source)?;
        let added = self.send_creating(
            &[source],
            Kind::Write,
            Some(posts.len()),
            self.engine.add_comments(&name, &batch),
        );
        self.count("comment-add-many", source, posts.len());
        let added = added.map_err(|error| Self::failed("a comment batch", source, error))?;
        Ok(added
            .results
            .into_iter()
            .zip(posts)
            .map(|(result, post)| BatchAnswer {
                item: result.item,
                outcome: word(&result.outcome),
                comment: result.comment.map(|comment| StoreComment {
                    id: comment.id.to_string(),
                    author: None,
                    url: comment.url,
                    last_changed: comment.version,
                    body: post.body.clone(),
                }),
                version: None,
                current_version: result.current_version,
                reason: result.reason,
            })
            .collect())
    }

    /// Write every held update of `updates`, all of tasks of `source`, in one call.
    ///
    /// # Errors
    ///
    /// The store's refusal of the whole batch, before anything was written.
    pub fn update_many(
        &self,
        source: &str,
        updates: &[HeldUpdate],
    ) -> Result<Vec<BatchAnswer>, StoreError> {
        let batch = UpdateBatch {
            schema_version: BATCH_SCHEMA_VERSION,
            updates: updates
                .iter()
                .map(|update| {
                    Ok(UpdateBatchItem {
                        item: update.item.clone(),
                        if_version: update.if_version.clone(),
                        title: update.title.clone(),
                        body: update.body.clone(),
                        status: update.status.as_deref().map(status_category).transpose()?,
                        repositories: update
                            .repositories
                            .as_deref()
                            .map(repositories)
                            .transpose()?,
                        priority: update.priority.as_deref().map(priority).transpose()?,
                        when_priority: update
                            .when_priority
                            .iter()
                            .map(|word| priority(word))
                            .collect::<Result<_, _>>()?,
                        metadata: update.metadata.clone(),
                        assignee: update.assignee.clone().map(Some),
                        when_assignees: update.when_assignees.clone(),
                        duplicate_of: update.duplicate_of.clone(),
                        ..UpdateBatchItem::default()
                    })
                })
                .collect::<Result<Vec<_>, StoreError>>()?,
        };
        let name = source_name(source)?;
        let updated = self.send(
            &[source],
            Kind::Write,
            self.engine.update_tasks(&name, &batch),
        );
        self.count("update-many", source, updates.len());
        let updated = updated.map_err(|error| Self::failed("an update batch", source, error))?;
        Ok(updated
            .results
            .into_iter()
            .map(|result| BatchAnswer {
                item: result.item,
                outcome: word(&result.outcome),
                comment: None,
                version: result.version,
                current_version: result.current_version,
                reason: result.reason,
            })
            .collect())
    }

    fn count_over(&self, op: &str, ids: &[&str], items: usize) {
        let mut sources: Vec<&str> = ids
            .iter()
            .filter_map(|id| id.split_once(':').map(|(source, _)| source))
            .collect();
        sources.sort_unstable();
        sources.dedup();
        self.log.borrow_mut().push(StoreOperation {
            op: op.to_owned(),
            source: sources.join(","),
            destination: sources
                .iter()
                .any(|source| self.local.as_deref() != Some(*source)),
            items,
            searches: None,
        });
    }

    /// The relations of every task `ids` names, of any sources, in one call: each one's
    /// parent and links, a link's other end compared when that end is among `ids`.
    ///
    /// # Errors
    ///
    /// An id that is not a qualified id, or the store's refusal of the read.
    pub fn relations(&self, ids: &[String]) -> Result<Vec<ItemRelations>, StoreError> {
        let globals = ids
            .iter()
            .map(|id| global(id))
            .collect::<Result<Vec<_>, _>>()?;
        let named: Vec<&str> = ids.iter().map(String::as_str).collect();
        let answered = self.send(
            &sources_of(&named),
            Kind::Read,
            self.engine.task_relations(&globals, false),
        );
        self.count_over("relations", &named, ids.len());
        let first = named.first().copied().unwrap_or_default();
        let answered = answered.map_err(|error| Self::failed("a relations read", first, error))?;
        Ok(answered
            .items
            .into_iter()
            .map(|item| ItemRelations {
                item: item.item.to_string(),
                parent: item.parent.map(|parent| parent.to_string()),
                children: item.children.iter().map(ToString::to_string).collect(),
                links: item
                    .links
                    .into_iter()
                    .map(|link| HeldLink {
                        link_type: link.link_type,
                        outgoing: link.direction == LinkDirection::Out,
                        other: link.other.to_string(),
                        other_end: match link.other_end {
                            OtherEnd::Present => LinkEnd::Present,
                            OtherEnd::Missing => LinkEnd::Missing,
                            OtherEnd::Unread => LinkEnd::Unread,
                        },
                    })
                    .collect(),
            })
            .collect())
    }

    /// Set each child's parent of `edges`, in one call, each answered on its own.
    ///
    /// # Errors
    ///
    /// The store's refusal of the whole batch, before anything was written.
    pub fn set_parents(&self, edges: &[EdgeWrite]) -> Result<Vec<EdgeAnswer>, StoreError> {
        let batch = ParentBatch {
            schema_version: RELATIONS_SCHEMA_VERSION,
            edges: edges
                .iter()
                .map(|edge| ParentEdge {
                    child: edge.from.clone(),
                    parent: Some(edge.to.clone()),
                    if_version: None,
                })
                .collect(),
        };
        let ends: Vec<&str> = edges
            .iter()
            .flat_map(|edge| [edge.from.as_str(), edge.to.as_str()])
            .collect();
        let answered = self.send(
            &sources_of(&ends),
            Kind::Write,
            self.engine.set_parents(&batch),
        );
        let named: Vec<&str> = edges.iter().map(|edge| edge.from.as_str()).collect();
        self.count_over("parent-set-many", &named, edges.len());
        let first = named.first().copied().unwrap_or_default();
        let answered = answered.map_err(|error| Self::failed("a parent batch", first, error))?;
        Ok(answered
            .results
            .into_iter()
            .map(|result| EdgeAnswer {
                outcome: word(&result.outcome),
                reason: result.reason,
            })
            .collect())
    }

    /// Add each typed link of `links`, in one call, each answered on its own.
    ///
    /// # Errors
    ///
    /// The store's refusal of the whole batch, before anything was written.
    pub fn add_links(&self, links: &[EdgeWrite]) -> Result<Vec<EdgeAnswer>, StoreError> {
        let batch = LinkBatch {
            schema_version: RELATIONS_SCHEMA_VERSION,
            links: links
                .iter()
                .map(|link| LinkItem {
                    from: link.from.clone(),
                    to: link.to.clone(),
                    link_type: link.link_type.clone(),
                })
                .collect(),
        };
        let named: Vec<&str> = links
            .iter()
            .flat_map(|link| [link.from.as_str(), link.to.as_str()])
            .collect();
        let answered = self.send(
            &sources_of(&named),
            Kind::Write,
            self.engine.add_links(&batch),
        );
        self.count_over("link-add-many", &named, links.len());
        let first = named.first().copied().unwrap_or_default();
        let answered = answered.map_err(|error| Self::failed("a link batch", first, error))?;
        Ok(answered
            .results
            .into_iter()
            .map(|result| EdgeAnswer {
                outcome: word(&result.outcome),
                reason: result.reason,
            })
            .collect())
    }
}

/// The sources of qualified ids, each once.
fn sources_of<'a>(ids: &[&'a str]) -> Vec<&'a str> {
    let mut sources: Vec<&str> = ids
        .iter()
        .filter_map(|id| id.split_once(':').map(|(source, _)| source))
        .collect();
    sources.sort_unstable();
    sources.dedup();
    sources
}

/// The governor's readings, taken through the store's own engine: `GET /rate_limit` on a
/// GitHub source, nothing on a source that meters nothing.
struct EngineReadings {
    engine: Arc<OnceLock<Weak<Engine>>>,
}

impl Readings for EngineReadings {
    fn read<'a>(&'a self, source: &'a str) -> Pending<'a, Result<Vec<Reading>, String>> {
        Box::pin(async move {
            let engine = self
                .engine
                .get()
                .and_then(Weak::upgrade)
                .ok_or_else(|| "the store is closed".to_owned())?;
            let name = SourceName::new(source).map_err(|error| error.to_string())?;
            let readings = engine
                .quota(&name)
                .await
                .map_err(|error| error.to_string())?;
            Ok(readings.iter().map(reading).collect())
        })
    }
}

fn reading(reading: &QuotaReading) -> Reading {
    Reading {
        resource: reading.resource.clone(),
        limit: reading.limit,
        remaining: reading.remaining,
        resets_at: reading.resets_at,
    }
}

/// One board's read among several ([`Store::side_by_side`]): its source, the phase it is where it
/// is one of its own, and the call.
struct BoardCall<'a, T> {
    source: &'a str,
    /// Where its requests are counted; the verb's phase in progress when it has none.
    progress: Option<Arc<Progress>>,
    /// Its phase's name and what it covers.
    phase: Option<(String, String)>,
    call: Pin<Box<dyn Future<Output = T> + 'a>>,
}

/// How many tasks one page of a search asks for, as onetaskgraph takes it.
fn page() -> NonZeroU32 {
    NonZeroU32::new(PAGE_SIZE).unwrap_or(NonZeroU32::MIN)
}

/// What one request of a call is asked of and told to: the governor pacing the call's allowance
/// and the phase it is counted in. One request of it is in flight at a time.
struct Lane {
    governor: Arc<Governor>,
    progress: Arc<Progress>,
    sent: std::sync::Mutex<Sent>,
}

/// Where a request went, which is whether a phase counts it.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum SentTo {
    /// A destination's backend: counted.
    Backend,
    /// A source's own files, or nowhere yet: not counted.
    #[default]
    OwnFiles,
}

/// The request a lane last sent, until it ends.
#[derive(Default)]
struct Sent {
    /// Its hint.
    hint: Option<u64>,
    /// Where it went.
    to: SentTo,
    /// What its response said it cost, when it said.
    reported: Option<u64>,
}

impl Lane {
    fn new(governor: Arc<Governor>, progress: Arc<Progress>) -> Self {
        Self {
            governor,
            progress,
            sent: std::sync::Mutex::default(),
        }
    }

    fn sent(&self) -> std::sync::MutexGuard<'_, Sent> {
        self.sent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

tokio::task_local! {
    /// The lane of the board call being driven, when it is one of several: the engine's one gate
    /// is told nothing of which call a request belongs to. A call is driven, and dropped, on the
    /// task that made it, so every request it makes or ends finds its lane here.
    static LANE: Arc<Lane>;
}

/// The governor as the engine's request gate: asked before every backend request a call sends,
/// told every response's reading and what the response said the request cost. It only ever
/// waits, never refuses. Each request is counted toward the phase in progress, too.
struct Gate {
    /// The lane of every call made alone.
    lane: Arc<Lane>,
}

impl Gate {
    fn lane(&self) -> Arc<Lane> {
        LANE.try_with(Arc::clone)
            .unwrap_or_else(|_| Arc::clone(&self.lane))
    }
}

#[async_trait::async_trait]
impl RequestGate for Gate {
    async fn before_request(&self, request: &GatedRequest) -> Result<(), SourceError> {
        let lane = self.lane();
        lane.governor
            .before_request(&Request {
                resource: request.resource.clone(),
                cost_hint: request.cost_hint,
                content_creating: request.content_creating,
            })
            .await;
        // Once admitted: any reading its admission took passed the gate, and ended, first. A
        // source's write to its own files is no request to a destination's backend.
        *lane.sent() = Sent {
            hint: request.cost_hint,
            to: if request.resource == governor::OWN_FILES {
                SentTo::OwnFiles
            } else {
                SentTo::Backend
            },
            reported: None,
        };
        Ok(())
    }

    fn after_response(&self, readings: &[QuotaReading]) {
        let readings: Vec<Reading> = readings.iter().map(reading).collect();
        self.lane().governor.after_response(&readings);
    }

    fn cost_reported(&self, cost: &ReportedCost) {
        let lane = self.lane();
        lane.sent().reported = Some(cost.cost);
        lane.governor.cost_reported(&cost.resource, cost.cost);
    }

    fn request_ended(&self) {
        let lane = self.lane();
        let sent = std::mem::take(&mut *lane.sent());
        if sent.to == SentTo::Backend {
            lane.progress
                .ended(sent.reported.or(sent.hint).unwrap_or(0));
        }
        lane.governor.request_ended();
    }
}

/// How many requests a phase sends between two of its progress lines.
pub const PROGRESS_EVERY: u64 = 20;

/// The phase in progress and what it has sent: its requests, and the points they spent — each
/// request's own cost as its response reported it, or, where none reported one, the request's
/// own hint. Never a window's fall, which every other user of a shared token moves too: a
/// rate-limit read, whose hint is nothing, counts nothing.
struct Counted {
    phase: String,
    began: DateTime<Utc>,
    requests: u64,
    points: u64,
}

impl Counted {
    /// When the phase began and how long it has run by `now`, as each of its lines says it.
    fn timed(&self, now: DateTime<Utc>) -> (String, String) {
        let ran = (now - self.began).num_milliseconds().max(0);
        (
            self.began.to_rfc3339_opts(SecondsFormat::Millis, true),
            format!("{}.{:03} s", ran / 1000, ran % 1000),
        )
    }
}

/// Progress lines for people: one as each phase starts and ends, and one every
/// [`PROGRESS_EVERY`] requests while it runs, on the governor's notices. Every line says when
/// its phase began, and each after the first how long it has run, by the governor's clock.
struct Progress {
    notices: governor::Notices,
    clock: Arc<dyn Clock>,
    counted: std::sync::Mutex<Option<Counted>>,
}

impl Progress {
    fn new(notices: governor::Notices, clock: Arc<dyn Clock>) -> Self {
        Self {
            notices,
            clock,
            counted: std::sync::Mutex::new(None),
        }
    }

    /// Another phase's progress, to run beside this one's.
    fn beside(&self) -> Self {
        Self::new(Arc::clone(&self.notices), Arc::clone(&self.clock))
    }

    fn counted(&self) -> std::sync::MutexGuard<'_, Option<Counted>> {
        self.counted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn start(&self, phase: &str, what: &str) {
        let counted = Counted {
            phase: phase.to_owned(),
            began: self.clock.now(),
            requests: 0,
            points: 0,
        };
        let (began, _) = counted.timed(counted.began);
        *self.counted() = Some(counted);
        (self.notices)(&format!("{phase}: started at {began}: {what}"));
    }

    fn finish(&self) {
        let now = self.clock.now();
        let Some(counted) = self.counted().take() else {
            return;
        };
        let (began, took) = counted.timed(now);
        (self.notices)(&format!(
            "{}: finished: {} requests, {} points, started at {began}, took {took}",
            counted.phase, counted.requests, counted.points
        ));
    }

    /// One request to a destination's backend is over, having cost `cost`.
    fn ended(&self, cost: u64) {
        let now = self.clock.now();
        let line = {
            let mut counted = self.counted();
            let Some(counted) = counted.as_mut() else {
                return;
            };
            counted.requests += 1;
            counted.points += cost;
            let (began, ran) = counted.timed(now);
            counted.requests.is_multiple_of(PROGRESS_EVERY).then(|| {
                format!(
                    "{}: {} requests, {} points so far, started at {began}, {ran} in",
                    counted.phase, counted.requests, counted.points
                )
            })
        };
        if let Some(line) = line {
            (self.notices)(&line);
        }
    }
}

/// One phase of a verb in progress, from [`Store::phase`]: finished, it prints its line.
pub struct Phase<'a> {
    store: &'a Store,
}

impl Phase<'_> {
    /// The phase is over: one line naming the requests and points it spent, when it began and how
    /// long it took.
    pub fn finish(self) {
        self.store.progress.finish();
    }
}

fn chrono_seconds() -> chrono::SecondsFormat {
    chrono::SecondsFormat::Secs
}
