//! The two ticket metadata records expiry rests on, each `schema_version` 1 and refusing
//! unknown keys and any other schema:
//!
//! - the **expiry record**, at `<namespace>.expiry` ([`expiry_key`]): that a ticket was
//!   closed for having no recent evidence, when, the newest evidence it held then, who closed
//!   it (`by`: a grooming batch id, or another writer's label), and when evidence reopened it
//!   (`reopened_at`, `null` until then). Grooming writes it when it expires a ticket; any other
//!   writer may put it on a ticket it closed for the same reason, and `publish` reopens such a
//!   ticket when evidence lands on it. Older releases ignore it.
//! - the **evidence record**, at `<namespace>.evidence` ([`evidence_key`]): the newest evidence
//!   grooming saw on a ticket, which only grooming writes, beside a `groom` record it writes.
//!
//! **A ticket's latest evidence** ([`latest_evidence`]) is the newest of its creation, its
//! follow-up record's `verified_at`, its expiry record's `reopened_at`, and the last change of
//! its newest onefollowup evidence comment: a `follow-up-comment` marker naming a root cause,
//! neither a reply nor grooming's own.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::FormatError;
use super::markers;

/// The schema of both records.
pub const SCHEMA_VERSION: u64 = 1;

/// The metadata key a ticket's expiry record sits under: `<namespace>.expiry`.
#[must_use]
pub fn expiry_key(namespace: &str) -> String {
    format!("{namespace}.expiry")
}

/// The metadata key a ticket's evidence record sits under: `<namespace>.evidence`.
#[must_use]
pub fn evidence_key(namespace: &str) -> String {
    format!("{namespace}.evidence")
}

/// An RFC 3339 time, as these records spell one.
#[must_use]
pub fn stamp(at: &DateTime<Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)
}

/// `text` read as an RFC 3339 time.
#[must_use]
pub fn instant(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|at| at.with_timezone(&Utc))
}

/// That a ticket was closed for having no recent evidence: `<namespace>.expiry`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpiryRecord {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u64,
    /// When it was closed, RFC 3339.
    pub expired_at: String,
    /// The newest evidence it held when it was closed, RFC 3339.
    pub latest_evidence_at: String,
    /// Who closed it: the grooming batch, or another writer's label. Never empty.
    pub by: String,
    /// When evidence reopened it, RFC 3339; `null` until then.
    #[serde(default)]
    pub reopened_at: Option<String>,
}

/// The newest evidence grooming saw on a ticket: `<namespace>.evidence`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceRecord {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u64,
    /// The newest evidence, RFC 3339.
    pub latest_evidence_at: String,
}

/// Check `value`'s `schema_version` is [`SCHEMA_VERSION`], then read it as `T`.
fn read<T: serde::de::DeserializeOwned>(
    value: &Value,
    format: &'static str,
) -> Result<T, FormatError> {
    let schema = value.get("schema_version");
    if schema.and_then(Value::as_u64) != Some(SCHEMA_VERSION) || schema.is_some_and(Value::is_f64) {
        return Err(FormatError::Schema {
            format,
            found: schema.map_or_else(|| "absent".to_owned(), ToString::to_string),
            reads: SCHEMA_VERSION,
        });
    }
    serde_json::from_value(value.clone()).map_err(|error| FormatError::Malformed {
        format,
        message: error.to_string(),
    })
}

fn time(format: &'static str, key: &str, text: &str) -> Result<(), FormatError> {
    if instant(text).is_some() {
        Ok(())
    } else {
        Err(FormatError::Malformed {
            format,
            message: format!("`{key}` {text:?} is not an RFC 3339 time"),
        })
    }
}

impl ExpiryRecord {
    /// The format's name, as an error names it.
    pub const FORMAT: &'static str = "expiry record";

    /// A record of a ticket closed now by `by`, its latest evidence `latest_evidence_at`.
    #[must_use]
    pub fn new(expired_at: &DateTime<Utc>, latest_evidence_at: &DateTime<Utc>, by: &str) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            expired_at: stamp(expired_at),
            latest_evidence_at: stamp(latest_evidence_at),
            by: by.to_owned(),
            reopened_at: None,
        }
    }

    /// Read the record a ticket's metadata holds at its key.
    ///
    /// # Errors
    ///
    /// [`FormatError::Schema`] for a record of another schema, and [`FormatError::Malformed`]
    /// for an unknown key, a time that is not RFC 3339, an empty `by`, or anything else that is
    /// not this record.
    pub fn from_value(value: &Value) -> Result<Self, FormatError> {
        let record: Self = read(value, Self::FORMAT)?;
        time(Self::FORMAT, "expired_at", &record.expired_at)?;
        time(
            Self::FORMAT,
            "latest_evidence_at",
            &record.latest_evidence_at,
        )?;
        if let Some(reopened) = &record.reopened_at {
            time(Self::FORMAT, "reopened_at", reopened)?;
        }
        if record.by.trim().is_empty() {
            return Err(FormatError::Malformed {
                format: Self::FORMAT,
                message: "`by` is empty: it names who closed the ticket".to_owned(),
            });
        }
        Ok(record)
    }

    /// The record as a ticket's metadata holds it, `reopened_at` always present.
    #[must_use]
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// The record of its ticket reopened at `at`.
    #[must_use]
    pub fn reopened(&self, at: &DateTime<Utc>) -> Self {
        Self {
            reopened_at: Some(stamp(at)),
            ..self.clone()
        }
    }
}

impl EvidenceRecord {
    /// The format's name, as an error names it.
    pub const FORMAT: &'static str = "evidence record";

    /// A record of evidence as new as `at`.
    #[must_use]
    pub fn new(at: &DateTime<Utc>) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            latest_evidence_at: stamp(at),
        }
    }

    /// Read the record a ticket's metadata holds at its key.
    ///
    /// # Errors
    ///
    /// [`FormatError::Schema`] for a record of another schema, and [`FormatError::Malformed`]
    /// for an unknown key, a time that is not RFC 3339, or anything else that is not this
    /// record.
    pub fn from_value(value: &Value) -> Result<Self, FormatError> {
        let record: Self = read(value, Self::FORMAT)?;
        time(
            Self::FORMAT,
            "latest_evidence_at",
            &record.latest_evidence_at,
        )?;
        Ok(record)
    }

    /// The record as a ticket's metadata holds it.
    #[must_use]
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// Its time.
    #[must_use]
    pub fn at(&self) -> Option<DateTime<Utc>> {
        instant(&self.latest_evidence_at)
    }
}

/// Whether `body` is a onefollowup evidence comment's: its marker names a root cause, and it is
/// neither a reply nor grooming's own.
#[must_use]
pub fn is_evidence_comment(body: &str, namespace: &str) -> bool {
    markers::owner(body, namespace).is_some_and(|marker| {
        !marker.root_cause.is_empty() && marker.reply.is_none() && marker.groom.is_none()
    })
}

/// What a ticket's latest evidence is reckoned from, beside its comments.
#[derive(Debug, Clone, Copy, Default)]
pub struct Reckoned<'a> {
    /// When it was created, as its source says.
    pub created_at: Option<&'a str>,
    /// Its follow-up record's `verified_at`.
    pub verified_at: Option<&'a str>,
    /// Its expiry record's `reopened_at`.
    pub reopened_at: Option<&'a str>,
}

/// The newest of `facts` and the last change of each evidence comment of `comments` — each a
/// body and its last change — as `namespace`'s markers name them.
#[must_use]
pub fn latest_evidence<'a>(
    facts: Reckoned<'_>,
    comments: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
    namespace: &str,
) -> Option<DateTime<Utc>> {
    let commented = comments
        .into_iter()
        .filter(|(body, _)| is_evidence_comment(body, namespace))
        .filter_map(|(_, at)| instant(at?));
    [facts.created_at, facts.verified_at, facts.reopened_at]
        .into_iter()
        .flatten()
        .filter_map(instant)
        .chain(commented)
        .max()
}

/// The follow-up record's `verified_at` in `metadata`, read leniently: only the one key.
#[must_use]
pub fn follow_up_verified_at<'a>(
    metadata: &'a std::collections::BTreeMap<String, Value>,
    namespace: &str,
) -> Option<&'a str> {
    metadata
        .get(&format!("{namespace}.follow-up"))?
        .get("verified_at")?
        .as_str()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_expiry_record_round_trips_and_refuses_what_it_does_not_read() {
        let value = json!({
            "schema_version": 1,
            "expired_at": "2026-12-01T00:00:00Z",
            "latest_evidence_at": "2026-10-01T00:00:00Z",
            "by": "groom-20261201T000000000Z",
            "reopened_at": null,
        });
        let record = ExpiryRecord::from_value(&value).expect("read");
        assert_eq!(record.to_value(), value);
        let mut absent = value.clone();
        absent.as_object_mut().map(|map| map.remove("reopened_at"));
        assert_eq!(
            ExpiryRecord::from_value(&absent).expect("read").reopened_at,
            None
        );
        for (broken, why) in [
            (json!({"schema_version": 2}), "schema"),
            (
                {
                    let mut one = value.clone();
                    one["extra"] = json!(1);
                    one
                },
                "unknown field",
            ),
            (
                {
                    let mut one = value.clone();
                    one["by"] = json!(" ");
                    one
                },
                "`by` is empty",
            ),
            (
                {
                    let mut one = value.clone();
                    one["reopened_at"] = json!("yesterday");
                    one
                },
                "RFC 3339",
            ),
        ] {
            let error = ExpiryRecord::from_value(&broken).expect_err("refused");
            assert!(error.to_string().contains(why), "{error}");
        }
    }

    #[test]
    fn an_evidence_record_round_trips_and_refuses_unknown_keys() {
        let value = json!({"schema_version": 1, "latest_evidence_at": "2026-10-01T00:00:00Z"});
        assert_eq!(
            EvidenceRecord::from_value(&value).expect("read").to_value(),
            value
        );
        let mut extra = value.clone();
        extra["by"] = json!("x");
        assert!(EvidenceRecord::from_value(&extra).is_err());
        assert!(EvidenceRecord::from_value(&json!({"schema_version": "1"})).is_err());
    }
}
