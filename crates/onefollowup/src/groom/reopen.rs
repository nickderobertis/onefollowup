//! Reopening a ticket grooming closed: whether its `groom` record shows grooming closed it, and
//! whether a person has acted on it since — read by `groom prepare` from its batched read, and
//! again by `groom publish` from its status read, so a person acting in between still leaves the
//! ticket to them.
//!
//! **Grooming closed it** when its record's verdict is `fixed` or `obsolete`. **A person acted**
//! when a comment carrying no onefollowup marker, not written by a bot, was made or edited after
//! the record's `verified_at`, or when the ticket stands at another status category than the one
//! that verdict closes to. A status changed and put back does not count: the ticket stands where
//! grooming left it, the store keeps no status history, and a reopen puts it only at the
//! `proposal` role's status for a person to decide.
//!
//! **A ticket grooming did not close** is reopened only under `groom.reopen_ungroomed`. Its close
//! is itself a person's, so nothing before prepare's read counts as acting on it; between that
//! read and publish's, a comment of a person's or any status change still leaves it to them.

use chrono::{DateTime, Utc};

use super::Groom;
use crate::config::Config;
use crate::formats::groom::{GroomRecord, GroomVerdict, ReopenCandidate};
use crate::formats::markers;
use crate::store::{StoreComment, StoreItem};

/// The word a reopen left for a person opens its reason with.
pub const PERSON_ACTED: &str = "reopen-person-acted";

fn instant(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|at| at.with_timezone(&Utc))
}

/// The status category grooming closes a ticket to on `verdict`, when it closes one.
#[must_use]
pub fn closed_to(groom: &Groom<'_>, verdict: GroomVerdict) -> Option<String> {
    let statuses = &groom.config.statuses;
    match verdict {
        GroomVerdict::Fixed => Some(statuses.done.category.clone()),
        GroomVerdict::Obsolete => Some(statuses.cancelled.category.clone()),
        _ => None,
    }
}

/// Whether `record` shows grooming closed its ticket.
#[must_use]
pub fn groomed(record: Option<&GroomRecord>) -> bool {
    record.is_some_and(|record| record.verdict.closes())
}

/// Whether grooming may reopen `candidate`: grooming closed it, or `groom.reopen_ungroomed` lets
/// it reopen one it did not.
#[must_use]
pub fn may_reopen(config: &Config, candidate: &ReopenCandidate) -> bool {
    candidate.groomed || config.groom.reopen_ungroomed
}

/// The first of `comments` a person made or edited after `since` (RFC 3339), with when.
#[must_use]
pub fn person_commented<'a>(
    groom: &Groom<'_>,
    since: &str,
    comments: &'a [StoreComment],
) -> Option<(&'a str, &'a str)> {
    let since = instant(since)?;
    let namespace = &groom.config.namespace;
    comments
        .iter()
        .filter(|comment| markers::owner(&comment.body, namespace).is_none() && !comment.is_bot())
        .find_map(|comment| {
            let at = comment.last_changed.as_deref()?;
            (instant(at)? > since).then_some((comment.id.as_str(), at))
        })
}

/// What a person did to `item` since grooming closed it as `record` says, or `None`: a comment of
/// theirs made or edited after `verified_at`, or a status other than the one grooming closed it
/// to.
#[must_use]
pub fn person_acted(
    groom: &Groom<'_>,
    item: &StoreItem,
    record: &GroomRecord,
    comments: &[StoreComment],
) -> Option<String> {
    if let Some(category) = closed_to(groom, record.verdict)
        && item.status.category != category
    {
        return Some(format!(
            "{PERSON_ACTED}: it stands at `{}` ({}), not the `{category}` grooming closed it to in {}",
            item.status.name, item.status.category, record.batch
        ));
    }
    person_commented(groom, &record.verified_at, comments).map(|(id, at)| {
        format!(
            "{PERSON_ACTED}: comment {id} was made or edited at {at}, after grooming closed it in {}",
            record.batch
        )
    })
}
