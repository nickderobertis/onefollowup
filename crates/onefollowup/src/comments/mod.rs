//! The comment-answering pass: `comments gather`, `comments launches`, `comments check` and
//! `comments settle` — and `comments answer`, which runs gather, launches and settle in
//! sequence — which answer people's comments on a host's follow-up tickets, each once,
//! by the batch that owns the ticket, on any destination the store reaches.
//!
//! **Its destination work is three store calls.** Gathering is one comments-since listing of
//! each destination ([`gather`]), narrowed to this host's items at a status whose comments are
//! answered; who owns each item, and what onefollowup last wrote to it, come from this host's
//! own records — each batch's receipts and its tickets in the drafts source. Every step after
//! reads the snapshot the gathering wrote and never the destination. Settle ([`settle`]) makes
//! one batched read of every quoted item, verifying each reply there, and sends every ticket
//! change the answering agents asked for in one `update-many`, each item's change one write
//! held to the version that read returned, and withheld into `pending.json` where the read
//! shows the item differs from what onefollowup last wrote. Under a relation with a rollup,
//! gathering also reads the related tickets of each item a selected comment sits on, in one
//! `task relations` and one `task show-many`.
//!
//! **The watermark moves only in settle**, to the listing's own watermark — the source's time
//! set back by its consistency window — and only for an unscoped snapshot whose every launched
//! batch's account was sound and whose every reply was verified. So a comment no verified
//! reply answers is listed again, and one a verified reply answers is left out as answered.

pub mod answer;
pub mod check;
pub mod gather;
pub mod launch;
pub mod ownership;
pub mod settle;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use sha2::{Digest as _, Sha256};

use crate::boards::Boards;
use crate::config::{Config, Settings};
use crate::error::Error;
use crate::formats::batch::BatchState;
use crate::formats::gathering::{Gathering, LastWritten};
use crate::formats::snapshot::{Chosen, Launched, Snapshot};
use crate::store::ListedComment;
use crate::store::Store;
use crate::verify::context::{Batch, store_directory};
use crate::verify::journal;
use crate::work::{self, Work};

/// The snapshot's record.
pub const SNAPSHOT_RECORD: &str = "snapshot.json";
/// The snapshot's gathering.
pub const GATHERING_RECORD: &str = "gathering.json";
/// The snapshot's launch, written once.
pub const LAUNCHED_RECORD: &str = "launched.json";
/// The directory holding what onefollowup last wrote of each quoted item.
pub const LAST_WRITTEN: &str = "last-written";
/// The directory holding each launched batch's tickets as they stood at the launch.
pub const TICKETS_AT_LAUNCH: &str = "tickets";
/// The directory holding each board group's view of a snapshot, where the listed boards are
/// more than one group.
pub const GROUPS: &str = "groups";

/// `group`'s view of the snapshot at `directory`: `groups/<group>/` under it, holding the
/// snapshot record, the gathering and what onefollowup last wrote, each of only the group's
/// boards, and under `tickets/<batch>/` the tickets each launch of the group changes.
#[must_use]
pub fn group_view(directory: &Path, group: &crate::boards::BoardGroup) -> PathBuf {
    directory.join(GROUPS).join(group.key())
}

/// What every comment verb shares: the settings, the configuration and the working files.
pub struct Pass<'a> {
    /// The settings.
    pub settings: &'a Settings,
    /// The configuration.
    pub config: &'a Config,
    /// The working files.
    pub work: Work,
}

impl<'a> Pass<'a> {
    /// The pass's context.
    ///
    /// # Errors
    ///
    /// No store configuration.
    pub fn new(settings: &'a Settings) -> Result<Self, Error> {
        Ok(Self {
            settings,
            config: settings.config(),
            work: Work::beside(&store_directory(settings)?),
        })
    }

    /// Open the store, counting the drafts source as local.
    ///
    /// # Errors
    ///
    /// A store that cannot be opened.
    pub fn store(&self) -> Result<Store, Error> {
        let named = self
            .config
            .store
            .as_deref()
            .map(|path| self.settings.path("store", path));
        Ok(Store::open(
            named.as_deref(),
            self.settings.working_directory(),
            self.settings.environment(),
        )?
        .with_local(&self.config.drafts_source)
        .with_governor(&self.config.governor))
    }

    /// The batch context of `batch`.
    ///
    /// # Errors
    ///
    /// A batch id the configured pattern refuses.
    pub fn batch(&self, batch: &str) -> Result<Batch<'a>, Error> {
        Batch::new(self.settings, batch)
    }

    /// A path a verb was given, made absolute against the working directory.
    #[must_use]
    pub fn given(&self, path: &Path) -> PathBuf {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.settings.working_directory().join(path)
        }
    }

    /// The metadata key the ticket record sits under.
    #[must_use]
    pub fn record_key(&self) -> String {
        format!("{}.follow-up", self.config.namespace)
    }

    /// The listed boards ([`Boards`]), by what `store` declares.
    #[must_use]
    pub fn boards(&self, store: &Store) -> Boards {
        Boards::of(self.config, store)
    }

    /// The store categories of the status roles whose comments are answered, each once.
    #[must_use]
    pub fn answered_categories(&self) -> Vec<String> {
        let mut categories: Vec<String> = Vec::new();
        for (_, mapping) in self.config.statuses.iter() {
            if mapping.answered && !categories.contains(&mapping.category) {
                categories.push(mapping.category.clone());
            }
        }
        categories
    }
}

/// One item a batch of this host filed, as the batch's own records tell it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owned {
    /// The batch.
    pub batch: String,
    /// The ticket's root cause.
    pub slug: String,
    /// The drafts-source item the ticket is stored as.
    pub stored_as: String,
    /// The latest version a receipt recorded for the item.
    pub version: Option<String>,
}

/// Every destination item a batch of this host filed, by the item: read from each batch's
/// receipt journal and state, never from the destination.
///
/// # Errors
///
/// A journal or state that cannot be read.
pub fn owners(pass: &Pass<'_>) -> Result<BTreeMap<String, Owned>, Error> {
    let mut batches: Vec<String> = entries(&pass.work.receipts_directory())?
        .into_iter()
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "jsonl")
        })
        .filter_map(|path| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
        })
        .collect();
    batches.sort();
    let mut owned = BTreeMap::new();
    for batch in batches {
        let journal = work::journal(&pass.work.receipts(&batch))?;
        let Some(state) = work::read::<BatchState>(&pass.work.state(&batch))? else {
            continue;
        };
        let latest = journal::latest(&journal, 0);
        for (stored_as, (card, version)) in journal::bound(&journal) {
            let Some((slug, _)) = state.tickets.iter().find(|(_, item)| **item == stored_as) else {
                continue;
            };
            owned.entry(card.clone()).or_insert_with(|| Owned {
                batch: batch.clone(),
                slug: slug.clone(),
                stored_as: stored_as.clone(),
                version: latest.get(&card).cloned().or(version),
            });
        }
    }
    Ok(owned)
}

/// A snapshot directory and what it holds.
pub struct Snapshotted {
    /// The directory.
    pub directory: PathBuf,
    /// Its name: the stamp of the instant it was gathered at.
    pub stamp: String,
    /// Its record.
    pub snapshot: Snapshot,
    /// Its gathering.
    pub gathering: Gathering,
}

impl Snapshotted {
    /// Read the snapshot at `directory`.
    ///
    /// # Errors
    ///
    /// No snapshot there, or one that does not read.
    pub fn read(directory: &Path) -> Result<Self, Error> {
        let snapshot = work::read::<Snapshot>(&directory.join(SNAPSHOT_RECORD))?.ok_or_else(|| {
            Error::Refused(format!(
                "{} holds no comment snapshot: name the directory `onefollowup comments gather` printed",
                directory.display()
            ))
        })?;
        let gathering = work::read::<Gathering>(&directory.join(GATHERING_RECORD))?
            .ok_or_else(|| {
                Error::Refused(format!(
                    "{} holds no {GATHERING_RECORD}: gather a fresh snapshot with `onefollowup comments gather`",
                    directory.display()
                ))
            })?;
        let stamp = directory
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(Self {
            directory: directory.to_path_buf(),
            stamp,
            snapshot,
            gathering,
        })
    }

    /// Each launch's feedback file, by its batch, as `comments launches` wrote them: one per
    /// batch it selected comments for, or — where it launched each board group apart — one per
    /// batch and group, the groups in the order of their names.
    ///
    /// # Errors
    ///
    /// A group's view that does not read.
    pub fn feedback_files(&self, work: &Work) -> Result<Vec<(String, PathBuf)>, Error> {
        let views = self.views()?;
        let mut files = Vec::new();
        for batch in self.snapshot.selection.keys() {
            if views.is_empty() {
                files.push((batch.clone(), work.feedback_file(batch, &self.stamp)));
            }
            for (key, view) in &views {
                if view.snapshot.selection.contains_key(batch) {
                    files.push((
                        batch.clone(),
                        work.feedback_file(batch, &format!("{}.{key}", self.stamp)),
                    ));
                }
            }
        }
        Ok(files)
    }

    /// Each board group's view of the snapshot, by its group's name, in name order; none where
    /// the snapshot was launched whole.
    ///
    /// # Errors
    ///
    /// A view that does not read.
    pub fn views(&self) -> Result<Vec<(String, Self)>, Error> {
        let mut found: Vec<PathBuf> = entries(&self.directory.join(GROUPS))?
            .into_iter()
            .filter(|path| path.join(SNAPSHOT_RECORD).is_file())
            .collect();
        found.sort();
        found
            .into_iter()
            .map(|path| {
                let key = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                Ok((key, Self::read(&path)?))
            })
            .collect()
    }

    /// The comments the feedback file `feedback` of `batch` quotes: its group's, where the
    /// snapshot was launched by board group, else every one the snapshot selected for it.
    ///
    /// # Errors
    ///
    /// A group's view that does not read.
    pub fn quoted_in(&self, batch: &str, feedback: &Path) -> Result<Vec<Chosen>, Error> {
        let stem = feedback
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let selection = match stem.strip_prefix(&format!("{}.", self.stamp)) {
            Some(key) => Self::read(&self.directory.join(GROUPS).join(key))?
                .snapshot
                .selection
                .get(batch)
                .cloned(),
            None => self.snapshot.selection.get(batch).cloned(),
        };
        Ok(selection.unwrap_or_default())
    }

    /// Its launch, when it was launched.
    ///
    /// # Errors
    ///
    /// A launch record that does not read.
    pub fn launched(&self) -> Result<Option<Launched>, Error> {
        Ok(work::read::<Launched>(
            &self.directory.join(LAUNCHED_RECORD),
        )?)
    }

    /// When it was gathered.
    ///
    /// # Errors
    ///
    /// A record whose `queried_at` is no instant.
    pub fn gathered_at(&self) -> Result<DateTime<Utc>, Error> {
        instant(&self.snapshot.queried_at).ok_or_else(|| {
            io(
                &self.directory,
                "be read",
                &"its `queried_at` is no instant",
            )
        })
    }

    /// The comment `chosen` names as the listing held it, and what onefollowup last wrote to
    /// the item it sits on.
    ///
    /// # Errors
    ///
    /// A snapshot holding either no longer.
    pub fn quoted(&self, chosen: &Chosen) -> Result<(&ListedComment, &LastWritten), Error> {
        let listed = self.listed(&chosen.issue, &chosen.comment);
        listed.zip(self.last_written(&chosen.issue)).ok_or_else(|| {
            let what = format!(
                "it no longer holds comment {} on {}",
                chosen.comment, chosen.issue
            );
            io(&self.directory, "be read", &what)
        })
    }

    /// The comment `comment` on `item` as the gathering listed it — by the watermark's listing
    /// or the takeover's whole-history listing.
    #[must_use]
    pub fn listed(&self, item: &str, comment: &str) -> Option<&ListedComment> {
        self.gathering
            .listings
            .values()
            .chain(self.gathering.history.values())
            .flat_map(|listing| listing.comments.iter())
            .find(|listed| listed.item == item && listed.id == comment)
    }

    /// What onefollowup last wrote of `item`.
    #[must_use]
    pub fn last_written(&self, item: &str) -> Option<&LastWritten> {
        self.gathering
            .last_written
            .iter()
            .find(|written| written.item == item)
    }

    /// The batch owning `item`, as the snapshot recorded it.
    #[must_use]
    pub fn owner(&self, item: &str) -> Option<&str> {
        self.snapshot
            .items
            .iter()
            .find(|one| one.id == item)
            .and_then(|one| one.owner.as_deref())
    }

    /// Whether the snapshot was scoped to one batch or one item.
    #[must_use]
    pub fn scoped(&self) -> bool {
        self.snapshot.scope.is_some() || self.snapshot.issue.is_some()
    }

    /// Where `batch`'s ticket `slug` stood at the launch.
    #[must_use]
    pub fn ticket_at_launch(&self, batch: &str, slug: &str) -> PathBuf {
        self.directory
            .join(TICKETS_AT_LAUNCH)
            .join(batch)
            .join(format!("{slug}.md"))
    }

    /// Whether `batch`'s ticket `slug` stood at the launch as what onefollowup last wrote to
    /// its item, as the gathering read it — the destination's rendering of the ticket, since
    /// this checkout held no ticket the batch authored — rather than as an authored ticket.
    ///
    /// # Errors
    ///
    /// The ticket as it stood at the launch cannot be read.
    pub fn rendered_at_launch(&self, batch: &str, slug: &str) -> Result<bool, Error> {
        let Some(text) = work::read_text(&self.ticket_at_launch(batch, slug))? else {
            return Ok(false);
        };
        let Some((_, body)) = crate::verify::ticket::front_matter(&text) else {
            return Ok(false);
        };
        Ok(self.gathering.last_written.iter().any(|written| {
            written.batch == batch
                && written.ticket == slug
                && written.content.trim_end() == body.trim_end()
        }))
    }
}

/// Every snapshot directory under `feedback/.snapshots/`, by name.
///
/// # Errors
///
/// A directory that cannot be read.
pub fn snapshot_directories(work: &Work) -> Result<Vec<PathBuf>, Error> {
    let mut found: Vec<PathBuf> = entries(&work.snapshots())?
        .into_iter()
        .filter(|path| path.join(SNAPSHOT_RECORD).is_file())
        .collect();
    found.sort();
    Ok(found)
}

/// `text` read as an instant.
#[must_use]
pub fn instant(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|at| at.with_timezone(&Utc))
}

/// `at` as a record spells an instant: whole seconds, `Z`.
#[must_use]
pub fn spelled(at: &DateTime<Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// `at` to the microsecond, as a snapshot records when it read and when it was launched, so
/// two moments within one second are still ordered.
#[must_use]
pub fn precise(at: &DateTime<Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::Micros, true)
}

/// A `launchable_for` duration — a whole number of `s`, `m`, `h` or `d` — as a span.
#[must_use]
pub fn span(text: &str) -> Option<chrono::TimeDelta> {
    let (count, unit) = text.split_at(text.len().checked_sub(1)?);
    let count: i64 = count.parse().ok()?;
    match unit {
        "s" => chrono::TimeDelta::try_seconds(count),
        "m" => chrono::TimeDelta::try_minutes(count),
        "h" => chrono::TimeDelta::try_hours(count),
        "d" => chrono::TimeDelta::try_days(count),
        _ => None,
    }
}

/// The digest a snapshot's selection records a comment's body under.
#[must_use]
pub fn body_sha256(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// `item`'s file name under the snapshot's `last-written/`.
#[must_use]
pub fn last_written_file(item: &str) -> String {
    let safe: String = item
        .chars()
        .map(|one| {
            if one.is_ascii_alphanumeric() || one == '-' || one == '_' || one == '.' {
                one
            } else {
                '-'
            }
        })
        .collect();
    format!("{LAST_WRITTEN}/{safe}.md")
}

/// The record a [`LastWritten`] holds, as the drafts source wrote it, rendered for a reader.
#[must_use]
pub fn last_written_text(written: &LastWritten) -> String {
    format!(
        "<!-- What onefollowup last wrote to {}: batch `{}`'s ticket `{}`, stored as {}, at version {}. This is not the destination's current text. -->\n---\ntitle: {}\nmetadata: {}\n---\n{}\n",
        written.item,
        written.batch,
        written.ticket,
        written
            .stored_as
            .as_deref()
            .unwrap_or("nothing in the drafts source: the item as the gathering listed it"),
        written.version.as_deref().unwrap_or("none"),
        serde_json::to_string(&written.title).unwrap_or_default(),
        written.record,
        written.content.trim_end()
    )
}

/// Write `text` to `path` only when nothing is there yet: `false` when something was.
///
/// # Errors
///
/// The filesystem's refusal.
pub fn write_once(path: &Path, text: &str) -> Result<bool, Error> {
    use std::io::Write as _;
    let directory = path.parent().unwrap_or(path);
    std::fs::create_dir_all(directory).map_err(|error| io(directory, "be created", &error))?;
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => {
            let written = file.write_all(text.as_bytes()).and_then(|()| file.flush());
            written.map_err(|error| io(path, "be written", &error))?;
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(io(path, "be written", &error)),
    }
}

/// Every entry of the directory `path`, none when there is no such directory.
///
/// # Errors
///
/// A directory that is there and cannot be read.
pub fn entries(path: &Path) -> Result<Vec<PathBuf>, Error> {
    match std::fs::read_dir(path) {
        Ok(entries) => Ok(entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(io(path, "be read", &error)),
    }
}

/// A file or directory the pass could not use, as it is reported.
#[must_use]
pub fn io(path: &Path, could_not: &str, error: &dyn std::fmt::Display) -> Error {
    Error::Failed(format!(
        "{}: could not {could_not}: {error}",
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launchable_span_is_a_whole_number_of_one_unit() {
        assert_eq!(span("90s"), chrono::TimeDelta::try_seconds(90));
        assert_eq!(span("5m"), chrono::TimeDelta::try_minutes(5));
        assert_eq!(span("24h"), chrono::TimeDelta::try_hours(24));
        assert_eq!(span("2d"), chrono::TimeDelta::try_days(2));
        assert_eq!(span("2w"), None);
        assert_eq!(span("h"), None);
        assert_eq!(span(""), None);
    }

    #[test]
    fn instants_read_and_spell_at_the_precision_each_record_keeps() {
        let at = instant("2026-11-01T12:00:00.123456Z").expect("an instant");
        assert_eq!(spelled(&at), "2026-11-01T12:00:00Z");
        assert_eq!(precise(&at), "2026-11-01T12:00:00.123456Z");
        assert_eq!(instant("yesterday"), None);
    }

    #[test]
    fn an_items_last_written_file_is_named_by_its_id_alone() {
        assert_eq!(
            last_written_file("followups:item 42/a"),
            "last-written/followups-item-42-a.md"
        );
    }

    #[test]
    fn a_missing_directory_has_no_entries_and_a_file_is_not_a_directory() {
        let held = tempfile::tempdir().expect("a directory");
        let directory = held.path();
        assert!(entries(&directory.join("absent")).expect("none").is_empty());
        let file = directory.join("file");
        std::fs::write(&file, "x").expect("written");
        assert!(entries(&file).is_err());
        assert!(write_once(&directory.join("once"), "a").expect("written"));
        assert!(!write_once(&directory.join("once"), "b").expect("refused"));
        assert_eq!(
            std::fs::read_to_string(directory.join("once")).expect("read"),
            "a"
        );
    }
}
