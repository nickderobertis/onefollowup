//! The grooming pass's records: the `groom` record a groomed ticket carries in its metadata,
//! with the digest it is compared by; the verdict record a verifying agent writes, one per line
//! of a shard's `verdicts.jsonl`; the batch and plan `groom prepare` and `groom check` write; and
//! the receipts and report `groom publish` writes; and the selection hook's stdin and stdout
//! ([`SelectionRequest`], [`SelectionAnswer`], schema [`SELECTION_SCHEMA_VERSION`]).
//!
//! The batch, its snapshots and its plan are `schema_version` 3 ([`BATCH_SCHEMA_VERSION`]), the
//! verdict record `schema_version` 2 ([`VERDICT_SCHEMA_VERSION`]), and every other record
//! `schema_version` 1 ([`SCHEMA_VERSION`]), a kind's fix check's stdin, stdout and
//! `fix-checks.jsonl` line among them ([`FixCheckRequest`], [`FixCheckAnswer`],
//! [`FixCheckRecord`]). Each refuses unknown keys. The `groom` record is the contract every
//! later pass reads off the tickets, on any machine: `groom publish` writes it with
//! [`GroomRecord`] and [`content_digest`], and nothing restates them.
//!
//! **Expiry** (`groom.expire_after_days`) adds, within the receipts' and report's schema 1,
//! the verdict `expired` — planned by code, never an agent's ([`GroomVerdict::ALL`] omits it)
//! — the action `expire`, and a receipt's optional `expiry`, `listed_version` and `evidence`
//! and the receipts' `reopened`, each omitted when empty, so a pass with the key unset on a
//! board holding no expiry or evidence record writes what it always did.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest as _, Sha256};

use super::FormatError;

/// The schema of the `groom` record, the receipts and the report.
pub const SCHEMA_VERSION: u64 = 1;

/// The schema of the verdict record: 2 since it names a ticket's cause (`caused_by`), carries a
/// kept ticket's `new_evidence`, and its `verdict` may be `regressed`.
pub const VERDICT_SCHEMA_VERSION: u64 = 2;

/// The schema of the batch, its snapshots and its plan: 3 since a batch lists the tickets it
/// expires (`expiring`), the evidence record each verified ticket's write carries and the open
/// tickets whose expiry record it marks reopened, and its plan the tickets it expires; 2 listed
/// several boards, each shard holding one board's tickets and each board group its snapshot.
pub const BATCH_SCHEMA_VERSION: u64 = 3;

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
    /// A ticket grooming closed is broken again on its repository's default branch: it is
    /// reopened at the `proposal` role's status.
    Regressed,
    /// The ticket has had no evidence for `groom.expire_after_days`: closed at the `cancelled`
    /// role's status with an expiry record. Planned by code, never an agent's verdict.
    Expired,
}

impl GroomVerdict {
    /// Every verdict an agent may answer, as the record spells it: [`Self::Expired`] is code's
    /// alone.
    pub const ALL: [&'static str; 5] = ["keep", "fixed", "obsolete", "unresolved", "regressed"];

    /// Whether the verdict closes the ticket: `fixed` or `obsolete`.
    #[must_use]
    pub const fn closes(self) -> bool {
        matches!(self, Self::Fixed | Self::Obsolete)
    }

    /// Whether the verdict rests on a default-branch commit it names: `fixed`, `obsolete` or
    /// `regressed`.
    #[must_use]
    pub const fn names_commit(self) -> bool {
        matches!(self, Self::Fixed | Self::Obsolete | Self::Regressed)
    }

    /// The verdict as the record spells it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Keep => "keep",
            Self::Fixed => "fixed",
            Self::Obsolete => "obsolete",
            Self::Unresolved => "unresolved",
            Self::Regressed => "regressed",
            Self::Expired => "expired",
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
    /// A verdict record is not schema 2.
    SchemaVersion,
    /// A verdict record carries a key the record does not have.
    UnknownKey,
    /// A verdict record leaves out a key.
    MissingField,
    /// A value is outside its enum or shape.
    InvalidValue,
    /// A verdict's evidence is empty.
    EvidenceRequired,
    /// A `fixed`, `obsolete` or `regressed` verdict names no deciding commit, or another verdict
    /// names one.
    DecidingCommit,
    /// A verdict names a duplicate and no root cause.
    RootCauseRequired,
    /// A verdict names its own ticket as its duplicate.
    DuplicateOfSelf,
    /// A verdict names a duplicate that is no open ticket of the snapshot.
    DuplicateOfUnknown,
    /// A verdict names a duplicate on another board, in its board group or another.
    DuplicateAcrossBoards,
    /// A verdict names a duplicate of another kind.
    DuplicateCrossKind,
    /// A verdict names a duplicate of a `same` kind whose listed fields differ from its own.
    DuplicateFieldsDiffer,
    /// A verdict's `caused_by` names a relation not configured, or one whose kinds are not the
    /// ticket's and its cause's, or a cause that is no open ticket of its shard's snapshot.
    CauseRelation,
    /// A verdict's `caused_by` names a relation whose edges are derived from fields.
    CauseDerived,
    /// A verdict's `caused_by` names a `store: parent` relation joining two boards.
    CauseAcrossSources,
    /// A verdict's `caused_by` names a cause of another board group.
    CauseAcrossGroups,
    /// A verdict names both a cause and a duplicate.
    CauseAndDuplicate,
    /// A verdict's `caused_by` gives a second cause under a `many-to-one` relation.
    CauseAlreadySet,
    /// A verdict carries `new_evidence` and is not `keep`.
    NewEvidenceKeepOnly,
    /// A verdict decides what the ticket's fix check decides: `fixed` or `regressed`.
    FixCheckDecides,
    /// A verdict closes as `obsolete` a ticket its fix check answered `not_fixed`.
    FixCheckNotFixed,
    /// A `regressed` verdict on a ticket that is not a reopen candidate, or a reopen candidate
    /// given a verdict other than `regressed` or `keep`.
    ReopenNotCandidate,
    /// A `regressed` verdict on a candidate whose groom record does not show grooming closed it.
    ReopenNotGroomed,
    /// A `regressed` verdict short of `high` confidence.
    ReopenBelowBar,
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
    pub const ALL: [Self; 35] = [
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
        Self::DuplicateCrossKind,
        Self::DuplicateFieldsDiffer,
        Self::CauseRelation,
        Self::CauseDerived,
        Self::CauseAcrossSources,
        Self::CauseAcrossGroups,
        Self::CauseAndDuplicate,
        Self::CauseAlreadySet,
        Self::NewEvidenceKeepOnly,
        Self::FixCheckDecides,
        Self::FixCheckNotFixed,
        Self::ReopenNotCandidate,
        Self::ReopenNotGroomed,
        Self::ReopenBelowBar,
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
            Self::DuplicateCrossKind => "duplicate-cross-kind",
            Self::DuplicateFieldsDiffer => "duplicate-fields-differ",
            Self::CauseRelation => "cause-relation",
            Self::CauseDerived => "cause-derived",
            Self::CauseAcrossSources => "cause-across-sources",
            Self::CauseAcrossGroups => "cause-across-groups",
            Self::CauseAndDuplicate => "cause-and-duplicate",
            Self::CauseAlreadySet => "cause-already-set",
            Self::NewEvidenceKeepOnly => "new-evidence-keep-only",
            Self::FixCheckDecides => "fix-check-decides",
            Self::FixCheckNotFixed => "fix-check-not-fixed",
            Self::ReopenNotCandidate => "reopen-not-candidate",
            Self::ReopenNotGroomed => "reopen-not-groomed",
            Self::ReopenBelowBar => "reopen-below-bar",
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

/// The ticket a verdict names as its ticket's cause, and the relation joining them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CausedBy {
    /// The cause, a ticket id of the shard's snapshot.
    pub ticket: String,
    /// The configured relation the edge is of: its `from` the ticket's kind, its `to` the
    /// cause's.
    pub relation: String,
}

/// One verdict record, as a verifying agent writes it on one line of `verdicts.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerdictRecord {
    /// [`VERDICT_SCHEMA_VERSION`].
    pub schema_version: u64,
    /// The ticket, as prepare listed it.
    pub ticket: String,
    /// The verdict.
    pub verdict: GroomVerdict,
    /// How sure the agent is.
    pub confidence: Confidence,
    /// What the verdict rests on.
    pub evidence: String,
    /// The default-branch commit that fixed, obsoleted or broke again it, 40 hex; `None` for
    /// `keep` and `unresolved`.
    pub deciding_commit: Option<String>,
    /// The repository-relative paths the verdict rests on.
    pub evidence_paths: Vec<String>,
    /// The ticket it shares one root cause with.
    pub duplicate_of: Option<String>,
    /// That root cause, one line; set exactly when `duplicate_of` is.
    pub root_cause: Option<String>,
    /// The repository owning the seam, `host/owner/name`.
    pub seam_repository: Option<String>,
    /// The ticket that causes it, and the relation, or `None`.
    pub caused_by: Option<CausedBy>,
    /// New evidence a `keep` posts on its ticket once, or `None`.
    pub new_evidence: Option<String>,
}

/// One rule a verdict record breaks, and what is wrong.
pub type Broken = (GroomRule, String);

/// The keys a verdict record holds, every one required.
pub const VERDICT_KEYS: [&str; 12] = [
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
    "caused_by",
    "new_evidence",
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
            && (schema.as_u64() != Some(VERDICT_SCHEMA_VERSION) || schema.is_f64())
        {
            broken.push((
                GroomRule::SchemaVersion,
                format!(
                    "the verdict record is schema {schema}, and this reads schema {VERDICT_SCHEMA_VERSION}"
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
        if let Some(caused) = map.get("caused_by")
            && !caused.is_null()
        {
            let line = |key: &str| {
                caused
                    .get(key)
                    .and_then(Value::as_str)
                    .is_some_and(|word| !word.trim().is_empty() && !word.contains('\n'))
            };
            let valid = caused
                .as_object()
                .is_some_and(|object| object.len() == 2 && line("ticket") && line("relation"));
            if !valid {
                broken.push((
                    GroomRule::InvalidValue,
                    format!(
                        "`caused_by` is {caused}, not {{\"ticket\": <a ticket id>, \"relation\": <a relation name>}} or null"
                    ),
                ));
            }
        }
        if let Some((value, word)) = text("new_evidence")
            && !value.is_null()
            && !word.is_some_and(|word| !word.trim().is_empty())
        {
            broken.push((
                GroomRule::InvalidValue,
                format!("`new_evidence` is {value}, not non-empty text or null"),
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
        match (self.verdict.names_commit(), &self.deciding_commit) {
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
        if self.verdict == GroomVerdict::Regressed && self.confidence != Confidence::High {
            broken.push((
                GroomRule::ReopenBelowBar,
                "a `regressed` verdict reopens a ticket grooming closed, which only `high` confidence does: raise the evidence to `high`, or answer `keep`".to_owned(),
            ));
        }
        if self.new_evidence.is_some() && self.verdict != GroomVerdict::Keep {
            broken.push((
                GroomRule::NewEvidenceKeepOnly,
                format!(
                    "a `{}` verdict carries `new_evidence`, which only a `keep` posts: write `null`",
                    self.verdict.as_str()
                ),
            ));
        }
        if let Some(caused) = &self.caused_by {
            if caused.ticket == self.ticket {
                broken.push((
                    GroomRule::CauseRelation,
                    "`caused_by` names the ticket itself".to_owned(),
                ));
            }
            if self.duplicate_of.is_some() {
                broken.push((
                    GroomRule::CauseAndDuplicate,
                    "a verdict names its ticket's cause in `caused_by` or the ticket it duplicates in `duplicate_of`, never both: a duplicate is folded into its survivor, and a symptom is linked to its cause and kept".to_owned(),
                ));
            }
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
    /// Its kind: its follow-up record's `kind`, else `default_kind`. Omitted when empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// Where a person opens it. Omitted when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Whether its kind declares a fix check, which prepare ran for it once and recorded in
    /// `fix-checks.jsonl`. Omitted when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fix_check: bool,
    /// For a closed ticket the selection hook named: what prepare read of it as a reopen
    /// candidate. Omitted for an open ticket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reopen: Option<ReopenCandidate>,
    /// Each edge of a relation an agent decides it holds to another ticket as that edge's
    /// `from`, as prepare's relations read found it. Omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<HeldEdge>,
    /// The digest of the new evidence of each grooming comment on it whose marker carries one,
    /// as prepare's comment read found it. Omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence_posted: Vec<String>,
    /// The latest evidence prepare's comment read found on it, RFC 3339: the evidence record
    /// its `groom` record's write carries — under `groom.expire_after_days`, or where it already
    /// holds one. Omitted when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_at: Option<String>,
}

/// One open ticket a batch expires: its latest evidence is older than
/// `groom.expire_after_days`, so no agent is asked about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpiringTicket {
    /// Its qualified id.
    pub ticket: String,
    /// Its title.
    pub title: String,
    /// Where a person opens it.
    pub url: Option<String>,
    /// Its status when listed.
    pub status: HeldStatus,
    /// The protection that status gives it: only an unprotected one is closed.
    pub protection: Protection,
    /// Its version when listed: its close is held to it, so a change since leaves it open.
    pub version: Option<String>,
    /// Its latest evidence, RFC 3339.
    pub latest_evidence_at: String,
    /// What that was read from: its evidence record and the pass's comment listing, or its
    /// whole comment list.
    pub decided_from: String,
}

/// One listed open ticket whose expiry record still says it is closed: the record a written
/// batch marks it reopened with, in a write it sends anyway.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenExpired {
    /// Its qualified id.
    pub ticket: String,
    /// Its version when listed: the write is held to it.
    pub version: Option<String>,
    /// Its expiry record with `reopened_at` set.
    pub record: super::expiry::ExpiryRecord,
}

/// What prepare read of a closed ticket the selection hook named: a reopen candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReopenCandidate {
    /// Its `groom` record, `None` when it holds none this reads.
    pub record: Option<GroomRecord>,
    /// Whether that record shows grooming closed it: a `fixed` or `obsolete` record at the
    /// status category that verdict closes to.
    pub groomed: bool,
    /// What a person did to it since grooming closed it, as prepare read it, or `None`.
    pub person_acted: Option<String>,
}

/// One edge a ticket holds as its `from`, of a relation an agent decides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeldEdge {
    /// The relation's name.
    pub relation: String,
    /// The other end, qualified.
    pub to: String,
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
    /// Its kind: its follow-up record's `kind`, else `default_kind`. Omitted when empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// Its follow-up record's declared fields, which a `same` kind's duplicates are compared
    /// by. Omitted when empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, String>,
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
    /// Each open ticket it expires, asked of no agent. Omitted when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expiring: Vec<ExpiringTicket>,
    /// Each listed open ticket whose expiry record it marks reopened. Omitted when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open_expired: Vec<OpenExpired>,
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
    /// Whether its ticket's fix check, not an agent, decided its close or reopen: its outcome
    /// is the one `fix-checks.jsonl` records. Omitted when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fix_check: bool,
    /// Whether it is a closed ticket the selection hook named, a reopen candidate. Omitted when
    /// false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub candidate: bool,
    /// New evidence its `keep` posts once. Omitted when none, or when the ticket already holds
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_evidence: Option<String>,
}

/// One edge a plan writes: a ticket's cause, by the relation an agent named.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanEdge {
    /// The ticket, the edge's `from`.
    pub ticket: String,
    /// Its cause, the edge's `to`.
    pub cause: String,
    /// The relation.
    pub relation: String,
    /// How the store holds it.
    pub store: super::receipts::EdgeStore,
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
    /// Each closed ticket reopened as `regressed`. Omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reopened: Vec<PlanEntry>,
    /// Each edge written from a ticket to its cause. Omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<PlanEdge>,
    /// Each ticket closed as expired: no evidence for `groom.expire_after_days`. Omitted when
    /// empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expired: Vec<PlanEntry>,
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
    /// Move it back from the closed status grooming left it at to the `proposal` role's status,
    /// writing its `regressed` record, when its status read still admits it.
    Reopen,
    /// Close it at the `cancelled` role's status with a fresh expiry record and no comment,
    /// held to the version prepare listed, when its status read still admits it.
    Expire,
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
    /// Its reopen landed with its record.
    Reopened,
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
    /// For a close or reopen its fix check decided, that check's answer as `fix-checks.jsonl`
    /// recorded it. Omitted otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix_check: Option<FixCheckRecord>,
    /// For a reopen, the `groom` record it held closed, as prepare read it: the one grooming
    /// closed it with, when grooming did. Omitted otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<GroomRecord>,
    /// Its kind, as prepare read it. Omitted when empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// For an expiry, the expiry record its close writes. Omitted otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expiry: Option<super::expiry::ExpiryRecord>,
    /// For an expiry, the version prepare listed it at, which its close is held to. Omitted
    /// otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listed_version: Option<String>,
    /// The evidence record its `groom` record's write carries. Omitted when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<super::expiry::EvidenceRecord>,
}

/// One listed open ticket a publish marks reopened in its expiry record, in a board's
/// `update-many` it sends anyway.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReopenedReceipt {
    /// What the batch marks.
    pub open: OpenExpired,
    /// `pending` until a write's answer says, then `recorded` or `failed`.
    pub outcome: PublishOutcome,
}

/// One edge of a publish: what the plan asks, and what the store answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeReceipt {
    /// The edge the plan writes.
    pub edge: PlanEdge,
    /// Its receipt, the verify loop's own; `None` until the store answered.
    pub outcome: Option<super::receipts::RelateOutcome>,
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
    /// Every edge the plan writes. Omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<EdgeReceipt>,
    /// Each open ticket whose expiry record the batch marks reopened. Omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reopened: Vec<ReopenedReceipt>,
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
    /// Every ticket with a closing or duplicate verdict left open, or a reopen left closed,
    /// for a person to decide.
    pub left_for_person: Vec<LeftForPerson>,
    /// Every edge the plan wrote, with its receipt. Omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<EdgeReceipt>,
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

/// The schema of a kind's fix check's stdin and stdout, and of a `fix-checks.jsonl` line.
pub const FIX_CHECK_SCHEMA_VERSION: u64 = 1;

/// What a kind's fix check answers of one ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixOutcome {
    /// The ticket is fixed on the default branch.
    Fixed,
    /// It is not.
    NotFixed,
    /// The check cannot tell, or did not answer: it changes nothing.
    CannotTell,
}

impl FixOutcome {
    /// The outcome as the documents spell it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::NotFixed => "not_fixed",
            Self::CannotTell => "cannot_tell",
        }
    }
}

/// What `groom prepare` hands a kind's `fix_check` command on stdin, once per ticket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixCheckRequest {
    /// [`FIX_CHECK_SCHEMA_VERSION`].
    pub schema_version: u64,
    /// The batch being prepared.
    pub batch: String,
    /// The ticket, qualified.
    pub ticket: String,
    /// Its kind.
    pub kind: String,
    /// The repository it is checked in, `host/owner/name`.
    pub repository: String,
    /// The default-branch commit prepare fetched of it, 40 hex.
    pub commit: String,
    /// The repository's clone, checked out nowhere: the path prepare fetched it into.
    pub clone: String,
}

impl FixCheckRequest {
    /// The format's name, as an error names it.
    pub const FORMAT: &'static str = "fix check request";

    /// Read a request.
    ///
    /// # Errors
    ///
    /// A request of another schema, or not of the shape.
    pub fn parse(text: &str) -> Result<Self, FormatError> {
        parse_schema(text, Self::FORMAT, FIX_CHECK_SCHEMA_VERSION)
    }

    /// The request as the command's stdin carries it: compact JSON, ending in a newline.
    #[must_use]
    pub fn render(&self) -> String {
        line(self)
    }
}

/// What a kind's `fix_check` command prints on stdout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixCheckAnswer {
    /// [`FIX_CHECK_SCHEMA_VERSION`].
    pub schema_version: u64,
    /// Whether the ticket is fixed on the default branch.
    pub outcome: FixOutcome,
    /// What the answer rests on: non-empty text.
    pub evidence: String,
}

impl FixCheckAnswer {
    /// The format's name, as an error names it.
    pub const FORMAT: &'static str = "fix check answer";

    /// Read an answer: schema [`FIX_CHECK_SCHEMA_VERSION`], its evidence non-empty.
    ///
    /// # Errors
    ///
    /// An answer of another schema, not of the shape, or with empty evidence.
    pub fn parse(text: &str) -> Result<Self, FormatError> {
        let answer: Self = parse_schema(text, Self::FORMAT, FIX_CHECK_SCHEMA_VERSION)?;
        if answer.evidence.trim().is_empty() {
            return Err(FormatError::Malformed {
                format: Self::FORMAT,
                message: "`evidence` is empty: the answer states what it rests on".to_owned(),
            });
        }
        Ok(answer)
    }

    /// The answer as a command prints it: compact JSON, ending in a newline.
    #[must_use]
    pub fn render(&self) -> String {
        line(self)
    }
}

/// One fix check's answer as prepare recorded it: one line of `groom/<batch>/fix-checks.jsonl`,
/// the only place `groom check`, `plan.md` and `groom publish` read an outcome from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixCheckRecord {
    /// [`FIX_CHECK_SCHEMA_VERSION`].
    pub schema_version: u64,
    /// The ticket, qualified.
    pub ticket: String,
    /// The repository it was checked in.
    pub repository: String,
    /// The default-branch commit it was checked at.
    pub commit: String,
    /// The outcome: the command's, or `cannot_tell` where it failed or did not answer.
    pub outcome: FixOutcome,
    /// What the outcome rests on: the command's evidence, or what failed.
    pub evidence: String,
    /// When prepare recorded it, RFC 3339.
    pub checked_at: String,
}

impl FixCheckRecord {
    /// The format's name, as an error names it.
    pub const FORMAT: &'static str = "fix check record";

    /// Read every line of a `fix-checks.jsonl`.
    ///
    /// # Errors
    ///
    /// A line of another schema, or not of the shape.
    pub fn parse_lines(text: &str) -> Result<Vec<Self>, FormatError> {
        text.lines()
            .filter(|one| !one.trim().is_empty())
            .map(|one| parse_schema(one, Self::FORMAT, FIX_CHECK_SCHEMA_VERSION))
            .collect()
    }

    /// The record as one line of `fix-checks.jsonl`: compact JSON, ending in a newline.
    #[must_use]
    pub fn render(&self) -> String {
        line(self)
    }
}

/// `record` as compact JSON ending in a newline.
fn line<T: Serialize>(record: &T) -> String {
    let mut text = serde_json::to_string(record).unwrap_or_default();
    text.push('\n');
    text
}

/// The digest a kept ticket's new evidence is known by: `sha256:<hex>` over its text, leading
/// and trailing whitespace ignored. Its grooming comment's marker carries it.
#[must_use]
pub fn evidence_digest(evidence: &str) -> String {
    let hash = Sha256::digest(evidence.trim().as_bytes());
    let hex: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("sha256:{hex}")
}
