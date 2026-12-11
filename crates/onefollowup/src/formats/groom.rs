//! The grooming pass's records: the `groom` record a groomed ticket carries in its metadata,
//! with the digest it is compared by; the verdict record a verifying agent writes, one per line
//! of a shard's `verdicts.jsonl`; the batch and plan `groom prepare` and `groom check` write; and
//! the receipts and report `groom publish` writes; and the selection hook's stdin and stdout
//! ([`SelectionRequest`], [`SelectionAnswer`], schema [`SELECTION_SCHEMA_VERSION`]).
//!
//! The batch, its snapshots and its plan are `schema_version` 2 ([`BATCH_SCHEMA_VERSION`]);
//! every other record is `schema_version` 1 ([`SCHEMA_VERSION`]). Each refuses unknown keys. The `groom` record is the contract every
//! later pass reads off the tickets, on any machine: `groom publish` writes it with
//! [`GroomRecord`] and [`content_digest`], and nothing restates them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest as _, Sha256};

use super::FormatError;

/// The schema of the `groom` record, the verdict record, the receipts and the report.
pub const SCHEMA_VERSION: u64 = 1;

/// The schema of the batch, its snapshots and its plan: 2 since a batch lists several boards,
/// each shard holds one board's tickets and each board group has its own snapshot.
pub const BATCH_SCHEMA_VERSION: u64 = 2;

/// The metadata key a groomed ticket's record sits under: `<namespace>.groom`.
#[must_use]
pub fn record_key(namespace: &str) -> String {
    format!("{namespace}.groom")
}

/// The digest a ticket's record holds: `sha256:<hex>` over its title and its content as the
/// store reads it, which never holds the metadata block, so recording a ticket never makes it
/// look changed. Comments are not in it. Leading and trailing whitespace of each is ignored.
#[must_use]
pub fn content_digest(title: &str, content: &str) -> String {
    let document = Value::Array(vec![Value::from(title.trim()), Value::from(content.trim())]);
    let hash = Sha256::digest(document.to_string().as_bytes());
    let hex: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("sha256:{hex}")
}

/// A verifying agent's verdict on one ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GroomVerdict {
    /// The ticket still stands.
    Keep,
    /// Its root cause is fixed on its repository's default branch.
    Fixed,
    /// It no longer applies to its repository's default branch.
    Obsolete,
    /// The agent could not decide.
    Unresolved,
}

impl GroomVerdict {
    /// Every verdict, as the record spells it.
    pub const ALL: [&'static str; 4] = ["keep", "fixed", "obsolete", "unresolved"];

    /// Whether the verdict closes the ticket: `fixed` or `obsolete`.
    #[must_use]
    pub const fn closes(self) -> bool {
        matches!(self, Self::Fixed | Self::Obsolete)
    }

    /// The verdict as the record spells it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Keep => "keep",
            Self::Fixed => "fixed",
            Self::Obsolete => "obsolete",
            Self::Unresolved => "unresolved",
        }
    }
}

/// How sure the agent is of its verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Confidence {
    /// Sure.
    High,
    /// Fairly sure.
    Medium,
    /// Unsure: never enough to close a ticket.
    Low,
}

impl Confidence {
    /// Every confidence, as the record spells it.
    pub const ALL: [&'static str; 3] = ["high", "medium", "low"];

    /// The confidence as the record spells it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        Self::ALL[self as usize]
    }
}

/// A rule `groom check` holds a batch to, as a problem names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GroomRule {
    /// A verdict line is not one JSON object.
    VerdictRecord,
    /// A verdict record is not schema 1.
    SchemaVersion,
    /// A verdict record carries a key the record does not have.
    UnknownKey,
    /// A verdict record leaves out a key.
    MissingField,
    /// A value is outside its enum or shape.
    InvalidValue,
    /// A verdict's evidence is empty.
    EvidenceRequired,
    /// A closing verdict names no deciding commit, or another verdict names one.
    DecidingCommit,
    /// A verdict names a duplicate and no root cause.
    RootCauseRequired,
    /// A verdict names its own ticket as its duplicate.
    DuplicateOfSelf,
    /// A verdict names a duplicate that is no open ticket of the snapshot.
    DuplicateOfUnknown,
    /// A verdict names a duplicate on another board, in its board group or another.
    DuplicateAcrossBoards,
    /// A verdict names a ticket its shard does not list.
    UnknownTicket,
    /// A shard's ticket has no verdict.
    MissingVerdict,
    /// A shard's ticket has more than one verdict.
    DuplicateVerdict,
    /// A closing verdict is `low` confidence.
    LowConfidenceClose,
    /// A closing verdict's deciding commit is not on the fetched default branch.
    CommitNotOnMain,
    /// A plan closes a Queued, In Progress or In Review ticket.
    ClaimedClosed,
    /// A plan folds a Queued, In Progress or In Review ticket as a duplicate.
    ClaimedFolded,
    /// A plan folds a Todo ticket as a duplicate.
    TodoFolded,
    /// A plan closes a Todo ticket short of definitely outdated.
    TodoCloseBelowBar,
    /// The batch's plan is not this batch's, or plans a ticket it did not list.
    PlanRecord,
}

impl GroomRule {
    /// Every rule, in the order `README.md` states them.
    pub const ALL: [Self; 21] = [
        Self::VerdictRecord,
        Self::SchemaVersion,
        Self::UnknownKey,
        Self::MissingField,
        Self::InvalidValue,
        Self::EvidenceRequired,
        Self::DecidingCommit,
        Self::RootCauseRequired,
        Self::DuplicateOfSelf,
        Self::DuplicateOfUnknown,
        Self::DuplicateAcrossBoards,
        Self::UnknownTicket,
        Self::MissingVerdict,
        Self::DuplicateVerdict,
        Self::LowConfidenceClose,
        Self::CommitNotOnMain,
        Self::ClaimedClosed,
        Self::ClaimedFolded,
        Self::TodoFolded,
        Self::TodoCloseBelowBar,
        Self::PlanRecord,
    ];

    /// The rule as a problem spells it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::VerdictRecord => "verdict-record",
            Self::SchemaVersion => "schema-version",
            Self::UnknownKey => "unknown-key",
            Self::MissingField => "missing-field",
            Self::InvalidValue => "invalid-value",
            Self::EvidenceRequired => "evidence-required",
            Self::DecidingCommit => "deciding-commit",
            Self::RootCauseRequired => "root-cause-required",
            Self::DuplicateOfSelf => "duplicate-of-self",
            Self::DuplicateOfUnknown => "duplicate-of-unknown",
            Self::DuplicateAcrossBoards => "duplicate-across-boards",
            Self::UnknownTicket => "unknown-ticket",
            Self::MissingVerdict => "missing-verdict",
            Self::DuplicateVerdict => "duplicate-verdict",
            Self::LowConfidenceClose => "low-confidence-close",
            Self::CommitNotOnMain => "commit-not-on-main",
            Self::ClaimedClosed => "claimed-closed",
            Self::ClaimedFolded => "claimed-folded",
            Self::TodoFolded => "todo-folded",
            Self::TodoCloseBelowBar => "todo-close-below-bar",
            Self::PlanRecord => "plan-record",
        }
    }
}

/// One comment a record holds as verified inside the comment overlap before its
/// `verified_at`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverlapComment {
    /// The comment's id.
    pub id: String,
    /// When it was last edited, or created when never edited, RFC 3339.
    pub edited_at: String,
}

/// What a groomed ticket records of its last verification, at `<namespace>.groom`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroomRecord {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u64,
    /// The grooming batch that verified it.
    pub batch: String,
    /// When that batch's comment read began, RFC 3339: never its publish time.
    pub verified_at: String,
    /// The verdict it was given.
    pub verdict: GroomVerdict,
    /// The repository it was verified in, `host/owner/name`.
    pub repository: String,
    /// The default-branch commit it was verified against, 40 hex.
    pub commit: String,
    /// The repository-relative paths its verdict rests on.
    pub evidence_paths: Vec<String>,
    /// Its [`content_digest`] when it was verified.
    pub content_digest: String,
    /// Each comment, not grooming's own, created or last edited inside the overlap before
    /// `verified_at`.
    pub overlap_comments: Vec<OverlapComment>,
}

impl GroomRecord {
    /// The format's name, as an error names it.
    pub const FORMAT: &'static str = "groom record";

    /// Read the record a ticket's metadata holds at its key.
    ///
    /// # Errors
    ///
    /// [`FormatError::Schema`] for a record of another schema, and [`FormatError::Malformed`]
    /// for anything else that is not this record.
    pub fn from_value(value: &Value) -> Result<Self, FormatError> {
        let schema = value.get("schema_version");
        if schema.and_then(Value::as_u64) != Some(SCHEMA_VERSION)
            || schema.is_some_and(Value::is_f64)
        {
            return Err(FormatError::Schema {
                format: Self::FORMAT,
                found: schema.map_or_else(|| "absent".to_owned(), ToString::to_string),
                reads: SCHEMA_VERSION,
            });
        }
        let record: Self =
            serde_json::from_value(value.clone()).map_err(|error| FormatError::Malformed {
                format: Self::FORMAT,
                message: error.to_string(),
            })?;
        let malformed = |message: String| FormatError::Malformed {
            format: Self::FORMAT,
            message,
        };
        if !is_commit(&record.commit) {
            return Err(malformed(format!(
                "`commit` is {:?}, not a full 40-hex commit id",
                record.commit
            )));
        }
        if !is_repository(&record.repository) {
            return Err(malformed(format!(
                "`repository` is {:?}, not `host/owner/name`",
                record.repository
            )));
        }
        let times = std::iter::once(&record.verified_at)
            .chain(record.overlap_comments.iter().map(|one| &one.edited_at));
        for time in times {
            if chrono::DateTime::parse_from_rfc3339(time).is_err() {
                return Err(malformed(format!("{time:?} is not an RFC 3339 time")));
            }
        }
        if let Some(path) = record
            .evidence_paths
            .iter()
            .find(|path| !is_relative_path(path))
        {
            return Err(malformed(format!(
                "the evidence path {path:?} is not repository-relative"
            )));
        }
        if !record.content_digest.starts_with("sha256:") {
            return Err(malformed(format!(
                "`content_digest` is {:?}, not `sha256:<hex>`",
                record.content_digest
            )));
        }
        Ok(record)
    }

    /// The record as a ticket's metadata holds it.
    #[must_use]
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// One verdict record, as a verifying agent writes it on one line of `verdicts.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerdictRecord {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u64,
    /// The ticket, as prepare listed it.
    pub ticket: String,
    /// The verdict.
    pub verdict: GroomVerdict,
    /// How sure the agent is.
    pub confidence: Confidence,
    /// What the verdict rests on.
    pub evidence: String,
    /// The default-branch commit that fixed or obsoleted it, 40 hex; `None` for `keep` and
    /// `unresolved`.
    pub deciding_commit: Option<String>,
    /// The repository-relative paths the verdict rests on.
    pub evidence_paths: Vec<String>,
    /// The ticket it shares one root cause with.
    pub duplicate_of: Option<String>,
    /// That root cause, one line; set exactly when `duplicate_of` is.
    pub root_cause: Option<String>,
    /// The repository owning the seam, `host/owner/name`.
    pub seam_repository: Option<String>,
}

/// One rule a verdict record breaks, and what is wrong.
pub type Broken = (GroomRule, String);

/// The keys a verdict record holds, every one required.
pub const VERDICT_KEYS: [&str; 10] = [
    "schema_version",
    "ticket",
    "verdict",
    "confidence",
    "evidence",
    "deciding_commit",
    "evidence_paths",
    "duplicate_of",
    "root_cause",
    "seam_repository",
];

/// Whether `text` is a full 40-hex commit id.
#[must_use]
pub fn is_commit(text: &str) -> bool {
    text.len() == 40
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Whether `text` is a `host/owner/name` repository.
#[must_use]
pub fn is_repository(text: &str) -> bool {
    let parts: Vec<&str> = text.split('/').collect();
    parts.len() == 3
        && parts.iter().all(|part| {
            !part.is_empty()
                && part != &"."
                && part != &".."
                && part
                    .chars()
                    .all(|one| one.is_ascii_alphanumeric() || "-_.".contains(one))
        })
}

/// Whether `text` is a repository-relative path: not empty, not absolute, never leaving the
/// repository.
#[must_use]
pub fn is_relative_path(text: &str) -> bool {
    !text.trim().is_empty()
        && !text.starts_with('/')
        && !text.contains('\\')
        && !text.split('/').any(|part| part == "..")
}

impl VerdictRecord {
    /// Read one line of `verdicts.jsonl`: the record, or the ticket it names (when it names
    /// one) and every rule it breaks.
    ///
    /// # Errors
    ///
    /// The ticket the line names, when it names one, and every rule it breaks.
    pub fn parse_line(line: &str) -> Result<Self, (Option<String>, Vec<Broken>)> {
        let value: Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(error) => {
                return Err((
                    None,
                    vec![(
                        GroomRule::VerdictRecord,
                        format!("the line is not one JSON object: {error}"),
                    )],
                ));
            }
        };
        let Value::Object(map) = value else {
            return Err((
                None,
                vec![(
                    GroomRule::VerdictRecord,
                    "the line is not a JSON object".to_owned(),
                )],
            ));
        };
        let ticket = map
            .get("ticket")
            .and_then(Value::as_str)
            .filter(|ticket| !ticket.trim().is_empty())
            .map(str::to_owned);
        let mut broken = Vec::new();
        Self::shape(&map, &mut broken);
        if broken.is_empty() {
            match serde_json::from_value::<Self>(Value::Object(map)) {
                Ok(record) => {
                    record.rules(&mut broken);
                    if broken.is_empty() {
                        return Ok(record);
                    }
                }
                Err(error) => broken.push((GroomRule::InvalidValue, error.to_string())),
            }
        }
        Err((ticket, broken))
    }

    /// Every key, type and enum rule `map` breaks.
    fn shape(map: &Map<String, Value>, broken: &mut Vec<Broken>) {
        for key in map.keys() {
            if !VERDICT_KEYS.contains(&key.as_str()) {
                broken.push((
                    GroomRule::UnknownKey,
                    format!(
                        "`{key}` is not a verdict record key; the keys are {}",
                        VERDICT_KEYS.join(", ")
                    ),
                ));
            }
        }
        for key in VERDICT_KEYS {
            if !map.contains_key(key) {
                broken.push((
                    GroomRule::MissingField,
                    format!("`{key}` is required (write `null` where the schema allows it)"),
                ));
            }
        }
        if let Some(schema) = map.get("schema_version")
            && (schema.as_u64() != Some(SCHEMA_VERSION) || schema.is_f64())
        {
            broken.push((
                GroomRule::SchemaVersion,
                format!(
                    "the verdict record is schema {schema}, and this reads schema {SCHEMA_VERSION}"
                ),
            ));
        }
        let text = |key: &str| map.get(key).map(|value| (value, value.as_str()));
        if let Some((value, None)) = text("ticket") {
            broken.push((
                GroomRule::InvalidValue,
                format!("`ticket` is {value}, not a ticket id"),
            ));
        }
        for (key, allowed) in [
            ("verdict", &GroomVerdict::ALL[..]),
            ("confidence", &Confidence::ALL[..]),
        ] {
            if let Some((value, word)) = text(key)
                && !word.is_some_and(|word| allowed.contains(&word))
            {
                broken.push((
                    GroomRule::InvalidValue,
                    format!("`{key}` is {value}; it is one of {}", allowed.join(", ")),
                ));
            }
        }
        if let Some((value, None)) = text("evidence") {
            broken.push((
                GroomRule::InvalidValue,
                format!("`evidence` is {value}, not text"),
            ));
        }
        if let Some((value, word)) = text("deciding_commit")
            && !value.is_null()
            && !word.is_some_and(is_commit)
        {
            broken.push((
                GroomRule::InvalidValue,
                format!("`deciding_commit` is {value}, not a full 40-hex commit id or null"),
            ));
        }
        if let Some(paths) = map.get("evidence_paths") {
            let valid = paths.as_array().is_some_and(|paths| {
                paths
                    .iter()
                    .all(|path| path.as_str().is_some_and(is_relative_path))
            });
            if !valid {
                broken.push((
                    GroomRule::InvalidValue,
                    format!("`evidence_paths` is {paths}, not a list of repository-relative paths"),
                ));
            }
        }
        for key in ["duplicate_of", "root_cause"] {
            if let Some((value, word)) = text(key)
                && !value.is_null()
                && !word.is_some_and(|word| !word.trim().is_empty() && !word.contains('\n'))
            {
                broken.push((
                    GroomRule::InvalidValue,
                    format!("`{key}` is {value}, not one line of text or null"),
                ));
            }
        }
        if let Some((value, word)) = text("seam_repository")
            && !value.is_null()
            && !word.is_some_and(is_repository)
        {
            broken.push((
                GroomRule::InvalidValue,
                format!("`seam_repository` is {value}, not `host/owner/name` or null"),
            ));
        }
    }

    /// Every rule between the record's fields it breaks.
    fn rules(&self, broken: &mut Vec<Broken>) {
        if self.evidence.trim().is_empty() {
            broken.push((
                GroomRule::EvidenceRequired,
                format!(
                    "a `{}` verdict states its evidence: `evidence` is empty",
                    self.verdict.as_str()
                ),
            ));
        }
        match (self.verdict.closes(), &self.deciding_commit) {
            (true, None) => broken.push((
                GroomRule::DecidingCommit,
                format!(
                    "a `{}` verdict names the default-branch commit that decided it in `deciding_commit`",
                    self.verdict.as_str()
                ),
            )),
            (false, Some(_)) => broken.push((
                GroomRule::DecidingCommit,
                format!(
                    "a `{}` verdict's `deciding_commit` is null",
                    self.verdict.as_str()
                ),
            )),
            _ => {}
        }
        if self.duplicate_of.is_some() && self.root_cause.is_none() {
            broken.push((
                GroomRule::RootCauseRequired,
                "a verdict naming `duplicate_of` states the shared root cause in `root_cause`"
                    .to_owned(),
            ));
        }
        if self.verdict.closes() && self.confidence == Confidence::Low {
            broken.push((
                GroomRule::LowConfidenceClose,
                format!(
                    "a `{}` verdict closes the ticket, which `low` confidence never does: raise the evidence to `medium` or `high`, or answer `keep` or `unresolved`",
                    self.verdict.as_str()
                ),
            ));
        }
        if self.duplicate_of.as_deref() == Some(self.ticket.as_str()) {
            broken.push((
                GroomRule::DuplicateOfSelf,
                "`duplicate_of` names the ticket itself".to_owned(),
            ));
        }
    }
}

/// Which protection a ticket's status gives it, by onefollowup's status roles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Protection {
    /// At a non-claimable status (the proposal or deferred role's, or one no role maps): it
    /// may be closed or folded as a duplicate.
    Unprotected,
    /// At the accepted role's status (Todo): never folded, and closed only when definitely
    /// outdated.
    Todo,
    /// At the queued or in-progress role's status: never closed or folded.
    Claimed,
}

/// A status as the destination held it when prepare listed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeldStatus {
    /// The store category.
    pub category: String,
    /// The destination's own name for it.
    pub name: String,
}

/// One repository a batch fetched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FetchedRepository {
    /// `host/owner/name`.
    pub repository: String,
    /// Its clone's absolute path.
    pub clone: String,
    /// The default-branch commit prepare fetched.
    pub commit: String,
}

/// One ticket a batch selected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectedTicket {
    /// Its qualified id.
    pub ticket: String,
    /// Its title.
    pub title: String,
    /// Its status when listed.
    pub status: HeldStatus,
    /// The protection that status gives it.
    pub protection: Protection,
    /// Its repositories, `host/owner/name`.
    pub repositories: Vec<String>,
    /// When it was created, where its source says.
    pub created_at: Option<String>,
    /// Its [`content_digest`] when listed.
    pub content_digest: String,
    /// The comments its record holds as verified inside the overlap.
    pub overlap_comments: Vec<OverlapComment>,
    /// Why it was selected.
    pub reasons: Vec<String>,
}

/// One shard of a batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shard {
    /// `<batch>-<k>`.
    pub shard: String,
    /// Its task's absolute path.
    pub task: String,
    /// The absolute path of the verdicts its agent writes.
    pub verdicts: String,
    /// The board its tickets are all of.
    pub source: String,
    /// The absolute path of its board group's snapshot, which its task names.
    pub snapshot: String,
    /// Its tickets, by qualified id.
    pub tickets: Vec<String>,
}

/// One board a batch listed: its group and that group's snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroomBoard {
    /// The board's source.
    pub source: String,
    /// Its board group: `shared`, or `private-<board>` for a board the store declares private.
    pub group: String,
    /// The absolute path of its group's snapshot.
    pub snapshot: String,
}

/// What `groom prepare` found on one listed board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceCount {
    /// The board's source.
    pub source: String,
    /// Every open ticket its listing found.
    pub open: usize,
    /// How many of them hold no follow-up record, on a board other than the top-level
    /// destination: never groomed.
    pub not_filed: usize,
    /// How many of them it selected.
    pub selected: usize,
}

/// One open ticket as a batch's snapshot holds it, for duplicate detection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotTicket {
    /// Its qualified id.
    pub ticket: String,
    /// Its title.
    pub title: String,
    /// Its status.
    pub status: HeldStatus,
    /// Where a person opens it.
    pub url: Option<String>,
    /// Its repositories.
    pub repositories: Vec<String>,
    /// When it was created, where its source says.
    pub created_at: Option<String>,
    /// Its content.
    pub content: String,
}

/// A grooming batch, as `groom prepare` wrote it: `batch.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroomBatch {
    /// [`BATCH_SCHEMA_VERSION`].
    pub schema_version: u64,
    /// The batch id.
    pub batch: String,
    /// The top-level destination source.
    pub destination: String,
    /// Every board it listed, in order.
    pub boards: Vec<GroomBoard>,
    /// The namespace its record key is under.
    pub namespace: String,
    /// When its comment read began, RFC 3339: every record it publishes says so.
    pub verified_at: String,
    /// Each repository it fetched.
    pub repositories: Vec<FetchedRepository>,
    /// Every groomable open ticket it listed, by qualified id, with its protection.
    pub open: BTreeMap<String, Protection>,
    /// Each ticket it selected.
    pub selected: Vec<SelectedTicket>,
    /// Its shards.
    pub shards: Vec<Shard>,
}

/// One ticket of a plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanEntry {
    /// Its qualified id.
    pub ticket: String,
    /// Its status category when listed.
    pub status: String,
    /// The verdict it was given.
    pub verdict: GroomVerdict,
    /// How sure the agent was.
    pub confidence: Confidence,
    /// What the verdict rests on.
    pub evidence: String,
    /// The commit that decided a closing verdict.
    pub deciding_commit: Option<String>,
    /// The paths the verdict rests on.
    pub evidence_paths: Vec<String>,
    /// The repository it was verified in, where it names one.
    pub repository: Option<String>,
    /// That repository's fetched default-branch commit.
    pub commit: Option<String>,
    /// For a duplicate, its cluster's survivor.
    pub duplicate_of: Option<String>,
    /// For a duplicate, the shared root cause.
    pub root_cause: Option<String>,
    /// Why a person, not this pass, decides what its verdict asks, when it is left to one.
    pub left_for_person: Option<String>,
}

/// The rule of the survivor order that chose a cluster's survivor over the runner-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SurvivorRule {
    /// It is claimed (Queued, In Progress or In Review) and the runner-up is not.
    Claimed,
    /// It is Todo and the runner-up is not.
    Todo,
    /// It is in the repository most members name as the seam's, and the runner-up is not.
    SeamRepository,
    /// It has more evidence: more evidence paths, then longer evidence.
    MostEvidence,
    /// It is the older, or, where no creation time tells them apart, the first by id.
    Oldest,
}

/// One duplicate cluster's survivor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Survivor {
    /// The survivor.
    pub ticket: String,
    /// Every member of its cluster, the survivor among them.
    pub members: Vec<String>,
    /// Why it survived: the first rule of the priority order that decided it.
    pub chosen_by: SurvivorRule,
}

/// What a passing `groom check` plans: `plan.json`, what `groom publish` sends.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroomPlan {
    /// Closed as fixed.
    pub fixed: Vec<PlanEntry>,
    /// Closed as obsolete.
    pub obsolete: Vec<PlanEntry>,
    /// Folded as duplicates of their cluster's survivor.
    pub duplicates: Vec<PlanEntry>,
    /// Each cluster's survivor.
    pub survivors: Vec<Survivor>,
    /// Every ticket not closed or folded, those left for a person among them.
    pub kept: Vec<PlanEntry>,
    /// Each ticket whose verdict is `unresolved`, kept and listed for the report.
    pub unresolved: Vec<PlanEntry>,
}

/// A plan as the batch holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanRecord {
    /// [`BATCH_SCHEMA_VERSION`].
    pub schema_version: u64,
    /// The batch.
    pub batch: String,
    /// The plan.
    pub plan: GroomPlan,
}

/// Read a record of schema [`SCHEMA_VERSION`] named `format`.
///
/// # Errors
///
/// A record of another schema, or not of the shape.
pub fn parse<T: serde::de::DeserializeOwned>(
    text: &str,
    format: &'static str,
) -> Result<T, FormatError> {
    parse_schema(text, format, SCHEMA_VERSION)
}

/// Read a record of schema `reads` named `format`: the batch, a snapshot and the plan are
/// [`BATCH_SCHEMA_VERSION`].
///
/// # Errors
///
/// A record of another schema, or not of the shape.
pub fn parse_schema<T: serde::de::DeserializeOwned>(
    text: &str,
    format: &'static str,
    reads: u64,
) -> Result<T, FormatError> {
    let value: Value = serde_json::from_str(text).map_err(|error| FormatError::Malformed {
        format,
        message: format!("it is not JSON: {error}"),
    })?;
    let schema = value.get("schema_version");
    if schema.and_then(Value::as_u64) != Some(reads) {
        return Err(FormatError::Schema {
            format,
            found: schema.map_or_else(|| "absent".to_owned(), ToString::to_string),
            reads,
        });
    }
    serde_path_to_error::deserialize(value).map_err(|error| FormatError::Malformed {
        format,
        message: format!("`{}`: {}", error.path(), error.inner()),
    })
}

/// Write a batch record as indented JSON, ending in a newline.
#[must_use]
pub fn render<T: Serialize>(record: &T) -> String {
    let mut text = serde_json::to_string_pretty(record).unwrap_or_default();
    text.push('\n');
    text
}

/// Every groomable open ticket of one board group, for duplicate detection: `snapshot.json`
/// where the listed boards are one group, else `snapshot-<group>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroomSnapshot {
    /// [`BATCH_SCHEMA_VERSION`].
    pub schema_version: u64,
    /// The batch.
    pub batch: String,
    /// The board group: `shared`, or `private-<board>`.
    pub group: String,
    /// The group's listed boards, in order.
    pub sources: Vec<String>,
    /// Every groomable open ticket of those boards, by qualified id.
    pub tickets: Vec<SnapshotTicket>,
}

/// What `groom publish` does with one ticket of a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PublishAction {
    /// Close it as `fixed` or `obsolete`, writing its record, when its status read admits it.
    Close,
    /// Close it as a duplicate of its survivor, writing its record, when its status read admits
    /// it.
    Fold,
    /// Write its record, and nothing else.
    Record,
    /// Write nothing: check left it for a person, or its record names no repository.
    Keep,
}

/// Where one ticket of a publish stands, as its receipt holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PublishOutcome {
    /// Nothing about it is confirmed yet: no publish sent its write, or none heard the answer.
    Pending,
    /// Its close landed with its record.
    Closed,
    /// Its record landed.
    Recorded,
    /// Nothing was or will be written to it.
    Kept,
    /// It is left for a person: what its verdict asks is a person's to do.
    LeftForPerson,
    /// The destination refused its write; a later publish sends it again.
    Failed,
}

/// A grooming comment publish posted, as its answer said it landed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostedComment {
    /// The comment's id.
    pub id: String,
    /// The body posted, its marker line last.
    pub body: String,
}

/// One ticket of a publish: what the plan asks of it, everything its record and comment are
/// written from, and where it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TicketReceipt {
    /// Its qualified id.
    pub ticket: String,
    /// Its title when prepare listed it.
    pub title: String,
    /// Where a person opens it.
    pub url: Option<String>,
    /// Its status when prepare listed it.
    pub listed: HeldStatus,
    /// What publish does with it.
    pub action: PublishAction,
    /// Its plan entry.
    pub entry: PlanEntry,
    /// Whether its verdict is definitely outdated: `fixed` or `obsolete` at `high` confidence,
    /// its deciding commit verified an ancestor of the fetched default branch. Only such a verdict
    /// closes a Todo ticket.
    pub definitely_outdated: bool,
    /// The record its write carries; `None` for a ticket it writes nothing to.
    pub record: Option<GroomRecord>,
    /// Where it stands.
    pub outcome: PublishOutcome,
    /// Its status as publish's status read found it, when it was read.
    pub found: Option<HeldStatus>,
    /// Why it is left for a person, or why its write failed.
    pub reason: Option<String>,
    /// Its evidence comment, once posted.
    pub comment: Option<PostedComment>,
}

/// One cluster's survivor in a publish.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurvivorReceipt {
    /// Its qualified id.
    pub ticket: String,
    /// Its title when prepare listed it.
    pub title: String,
    /// Where a person opens it.
    pub url: Option<String>,
    /// Its status when prepare listed it.
    pub listed: HeldStatus,
    /// Every member of its cluster, itself among them.
    pub members: Vec<String>,
    /// The rule of the survivor order that chose it.
    pub chosen_by: SurvivorRule,
    /// The closed duplicates its consolidation comment names.
    pub named: Vec<String>,
    /// Its consolidation comment, once posted.
    pub comment: Option<PostedComment>,
}

/// What `groom publish` has sent of a batch and heard back: `receipts.json`, written before
/// the first store operation and after each write, so a publish run again sends only what no
/// receipt confirms, from this and `plan.json` alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroomReceipts {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u64,
    /// The batch.
    pub batch: String,
    /// The destination source.
    pub destination: String,
    /// The namespace its markers and record key are under.
    pub namespace: String,
    /// Every ticket the plan names, in the order publish reads and writes them.
    pub tickets: Vec<TicketReceipt>,
    /// Every cluster's survivor.
    pub survivors: Vec<SurvivorReceipt>,
}

/// One way a ticket read back differs from what publish's receipts say landed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mismatch {
    /// Its qualified id.
    pub ticket: String,
    /// What the receipts say landed.
    pub expected: String,
    /// What the read-back found.
    pub found: String,
}

/// One ticket a publish left for a person to decide, as its report lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeftForPerson {
    /// Its qualified id.
    pub ticket: String,
    /// Its title.
    pub title: String,
    /// Where a person opens it.
    pub url: Option<String>,
    /// Its status: as publish's status read found it, or as prepare listed it.
    pub status: HeldStatus,
    /// Its verdict.
    pub verdict: GroomVerdict,
    /// How sure the agent was.
    pub confidence: Confidence,
    /// The commit that decided a closing verdict.
    pub deciding_commit: Option<String>,
    /// What the verdict rests on.
    pub evidence: String,
    /// For a duplicate, its cluster's survivor.
    pub survivor: Option<String>,
    /// Why it is left.
    pub reason: String,
}

/// One ticket's outcome, as a publish's report lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportedTicket {
    /// Its qualified id.
    pub ticket: String,
    /// Its title.
    pub title: String,
    /// Its verdict.
    pub verdict: GroomVerdict,
    /// What publish did with it.
    pub action: PublishAction,
    /// Where it stands.
    pub outcome: PublishOutcome,
    /// For a duplicate, its cluster's survivor.
    pub duplicate_of: Option<String>,
    /// Its grooming comment's id, once posted.
    pub comment: Option<String>,
    /// Why it is left or failed.
    pub reason: Option<String>,
}

/// What a `groom publish` did: `report.json`, beside the `report.md` a person reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroomReport {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u64,
    /// The batch.
    pub batch: String,
    /// The destination source.
    pub destination: String,
    /// How many tickets the read-back confirmed in full.
    pub confirmed: usize,
    /// Each way a ticket read back differs from its receipts.
    pub mismatched: Vec<Mismatch>,
    /// Every ticket the plan names, with its outcome.
    pub outcomes: Vec<ReportedTicket>,
    /// Every cluster's survivor, with the closed duplicates its comment names.
    pub survivors: Vec<SurvivorReceipt>,
    /// Every ticket with a closing or duplicate verdict left open, for a person to decide.
    pub left_for_person: Vec<LeftForPerson>,
}

/// The schema of the selection hook's stdin and stdout.
pub const SELECTION_SCHEMA_VERSION: u64 = 1;

/// One groomable open ticket as the selection hook is handed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectionTicket {
    /// Its qualified id.
    pub id: String,
    /// Its board, the source it was listed from.
    pub board: String,
    /// Its title.
    pub title: String,
    /// Its status when listed.
    pub status: HeldStatus,
    /// Its follow-up record's kind, else the configured `default_kind`.
    pub kind: String,
    /// Its repositories, `host/owner/name`.
    pub repositories: Vec<String>,
    /// Its `groom` record, `null` when it holds none this reads.
    pub groom: Option<GroomRecord>,
    /// The built-in reasons that already select it, `[]` when none.
    pub selected: Vec<String>,
}

/// What `groom prepare` hands `groom.select_command` on stdin, once per board group: every
/// groomable open ticket of that group's boards, each once, and the default-branch commit
/// prepare fetched of each repository they name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectionRequest {
    /// [`SELECTION_SCHEMA_VERSION`].
    pub schema_version: u64,
    /// The batch being prepared.
    pub batch: String,
    /// The group's groomable open tickets.
    pub tickets: Vec<SelectionTicket>,
    /// Each repository those tickets name that prepare fetched, `host/owner/name` → 40 hex.
    pub commits: BTreeMap<String, String>,
}

impl SelectionRequest {
    /// The format's name, as an error names it.
    pub const FORMAT: &'static str = "grooming selection request";

    /// Read a request.
    ///
    /// # Errors
    ///
    /// A request of another schema, or not of the shape.
    pub fn parse(text: &str) -> Result<Self, FormatError> {
        parse_schema(text, Self::FORMAT, SELECTION_SCHEMA_VERSION)
    }

    /// The request as the hook's stdin carries it: compact JSON, ending in a newline.
    #[must_use]
    pub fn render(&self) -> String {
        let mut text = serde_json::to_string(self).unwrap_or_default();
        text.push('\n');
        text
    }
}

/// One ticket the selection hook selects, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostSelection {
    /// The ticket's qualified id, one of the request's.
    pub ticket: String,
    /// Why the host selects it: one non-empty line, recorded as `host: <reason>`.
    pub reason: String,
}

/// What `groom.select_command` prints on stdout: each ticket it selects, with its reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectionAnswer {
    /// [`SELECTION_SCHEMA_VERSION`].
    pub schema_version: u64,
    /// The tickets it selects; `[]` selects none.
    pub selected: Vec<HostSelection>,
}

impl SelectionAnswer {
    /// The format's name, as an error names it.
    pub const FORMAT: &'static str = "grooming selection answer";

    /// Read an answer: schema [`SELECTION_SCHEMA_VERSION`], each reason one non-empty line.
    ///
    /// # Errors
    ///
    /// An answer of another schema, not of the shape, or with an empty or multi-line reason.
    pub fn parse(text: &str) -> Result<Self, FormatError> {
        let answer: Self = parse_schema(text, Self::FORMAT, SELECTION_SCHEMA_VERSION)?;
        if let Some(one) = answer
            .selected
            .iter()
            .find(|one| one.reason.trim().is_empty() || one.reason.contains('\n'))
        {
            return Err(FormatError::Malformed {
                format: Self::FORMAT,
                message: format!(
                    "the reason for `{}` is {:?}, not one non-empty line",
                    one.ticket, one.reason
                ),
            });
        }
        Ok(answer)
    }

    /// The answer as a hook prints it: compact JSON, ending in a newline.
    #[must_use]
    pub fn render(&self) -> String {
        let mut text = serde_json::to_string(self).unwrap_or_default();
        text.push('\n');
        text
    }
}
