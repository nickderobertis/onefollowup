//! A kind's fix check: the host's own command deciding whether a ticket of the kind is fixed on
//! the default branch, and how — run counts, pass rates or repeated suites live inside it.
//!
//! **It runs once per ticket per pass**, in `groom prepare` alone: one ticket at a time, after
//! every repository is fetched, in onefollowup's working directory and environment, with no
//! deadline of its own, since a host may run a test suite many times inside it. Its answer is
//! recorded in `groom/<batch>/fix-checks.jsonl`, the only place `groom check`, `plan.md` and
//! `groom publish` read an outcome from: no other verb runs it, no agent can ask for it, and a
//! step of the pass run again reads the recorded answer. A non-zero exit or another document is
//! recorded as `cannot_tell`, its evidence naming the failure, and the pass goes on.

use std::collections::BTreeMap;
use std::path::Path;

use super::Groom;
use crate::error::Error;
use crate::formats::groom::{
    FIX_CHECK_SCHEMA_VERSION, FetchedRepository, FixCheckAnswer, FixCheckRecord, FixCheckRequest,
    FixOutcome,
};
use crate::store::StoreItem;
use crate::verify::command;

/// The file a batch's fix-check answers are recorded in.
pub const FIX_CHECKS: &str = "fix-checks.jsonl";

/// One ticket a fix check is run for: what a dry run lists.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Planned {
    /// The ticket, qualified.
    pub ticket: String,
    /// Its kind.
    pub kind: String,
    /// The repository it is checked in.
    pub repository: String,
}

/// The argv of `kind`'s fix check, when it declares one.
#[must_use]
pub fn command_of<'a>(groom: &'a Groom<'_>, kind: &str) -> Option<&'a [String]> {
    groom
        .config
        .kinds
        .iter()
        .find(|one| one.name == kind)
        .and_then(|one| one.fix_check.as_ref())
        .map(|check| check.command.as_slice())
}

/// The repository `item` is checked in: the first it names that prepare fetched.
#[must_use]
pub fn repository_of<'a>(
    item: &StoreItem,
    fetched: &'a BTreeMap<String, FetchedRepository>,
) -> Option<&'a FetchedRepository> {
    item.repositories
        .iter()
        .find_map(|repository| fetched.get(repository))
}

/// Run `argv` for one ticket and record its answer: the command's, or `cannot_tell` naming what
/// failed.
#[must_use]
pub fn run(
    groom: &Groom<'_>,
    argv: &[String],
    request: &FixCheckRequest,
    checked_at: &str,
) -> FixCheckRecord {
    let named = format!("the fix check `{}`", argv.join(" "));
    let settings = groom.settings;
    let answered = command::run(
        argv,
        &request.render(),
        settings.working_directory(),
        settings.environment(),
    )
    .map_err(|error| format!("{named} could not run: {error}"))
    .and_then(|ran| {
        if ran.exit == 0 {
            FixCheckAnswer::parse(&ran.stdout).map_err(|error| {
                format!(
                    "{named} printed a document that is not {{\"schema_version\": {FIX_CHECK_SCHEMA_VERSION}, \"outcome\", \"evidence\"}}: {error}"
                )
            })
        } else {
            Err(format!(
                "{named} exited {}: {}",
                ran.exit,
                ran.stderr.trim()
            ))
        }
    });
    let (outcome, evidence) = match answered {
        Ok(answer) => (answer.outcome, answer.evidence),
        Err(failure) => (FixOutcome::CannotTell, failure),
    };
    FixCheckRecord {
        schema_version: FIX_CHECK_SCHEMA_VERSION,
        ticket: request.ticket.clone(),
        repository: request.repository.clone(),
        commit: request.commit.clone(),
        outcome,
        evidence,
        checked_at: checked_at.to_owned(),
    }
}

/// The answers a batch recorded, by ticket; none when it recorded none.
///
/// # Errors
///
/// A `fix-checks.jsonl` that cannot be read, or a line that is not a record.
pub fn recorded(directory: &Path) -> Result<BTreeMap<String, FixCheckRecord>, Error> {
    let path = directory.join(FIX_CHECKS);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => {
            return Err(Error::Failed(format!(
                "{}: could not be read: {error}",
                path.display()
            )));
        }
    };
    Ok(FixCheckRecord::parse_lines(&text)?
        .into_iter()
        .map(|record| (record.ticket.clone(), record))
        .collect())
}
