//! `comments gather`: find this host's tickets by their Host field, list their comments since
//! the destination's watermark, select each comment to answer for the batch the ticket's
//! Owning runs field names last, and write the snapshot every later step reads.
//!
//! Each destination is read in one field-narrowed `task list` — every item whose Host field
//! names `host_label` (the stored record's `host` where the destination projects no field) at a
//! status whose comments are answered — and one comments-since listing narrowed the same way.
//! An item the listing finds reassigned here (its Host field names this host, its record
//! another) is under takeover: one more comments-since listing, of those items alone from the
//! epoch, considers every comment on them, not only those after the watermark.
//!
//! A comment is **exempt** — left out and never reported — only when it carries any
//! onefollowup marker (any batch's reply or evidence marker, or a grooming marker), a bot wrote
//! it, or a reply of any batch answers it as it now stands: the version its gathering quoted,
//! where this host's accounts say which, else a reply no older than the comment's last change.
//! Every other comment is selected for its owning batch or, where no batch owns the ticket by
//! the board's fields, left out and named **unanswered** with the reason.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use indexmap::IndexMap;
use serde_json::Value;

use crate::api::{
    COMMENTS_SCHEMA_VERSION, CommentsGatherArgs, Excluded, Gathered, SelectedComment,
};
use crate::comments::ownership::{Board, Owner};
use crate::comments::{
    self, GATHERING_RECORD, LAST_WRITTEN, Owned, Pass, SNAPSHOT_RECORD, Snapshotted, instant,
    last_written_file, last_written_text, precise, spelled,
};
use crate::config::{RelationStore, Rollup, Settings};
use crate::error::Error;
use crate::formats::Versioned as _;
use crate::formats::batch::Read;
use crate::formats::gathering::{Gathering, LastWritten};
use crate::formats::markers::CommentMarker;
use crate::formats::responses::Responses;
use crate::formats::snapshot::{
    Boundary, Chosen, LeftOut, LeftOutcome, Snapshot, SnapshotItem, Start, Unanswered,
};
use crate::formats::watermark::Watermark;
use crate::store::{
    Author, ItemRelations, ListedComment, ListedTask, Narrowing, STORE_LINE, Store,
};
use crate::work;

/// The format a snapshot directory's name is the gathering's instant in.
const STAMP: &str = "%Y%m%dT%H%M%SZ";

/// Gather people's comments to answer into a snapshot.
///
/// # Errors
///
/// `--since` beside a scope, or no instant; a scope naming an item that is not this host's by
/// its Host field, or a batch owning none of this host's tickets; the store's refusal of a
/// listing; or a working file that cannot be read or written.
pub fn run(settings: &Settings, args: CommentsGatherArgs) -> Result<Gathered, Error> {
    gather(settings, &args, true)
}

/// What one gathering read and chose, before anything is written.
struct Collected {
    snapshot: Snapshot,
    gathering: Gathering,
    queried_at: DateTime<Utc>,
    takeovers: Vec<String>,
    store: Store,
}

/// Gather as [`run`] does, writing the snapshot only when `write` is set: `comments answer
/// --dry-run` gathers with it unset, and writes no file at all.
///
/// # Errors
///
/// As [`run`].
pub fn gather(
    settings: &Settings,
    args: &CommentsGatherArgs,
    write: bool,
) -> Result<Gathered, Error> {
    let pass = Pass::new(settings)?;
    let read = collect(&pass, args)?;
    let directory = if write {
        Some(write_snapshot(
            &pass,
            &read.queried_at,
            &read.snapshot,
            &read.gathering,
        )?)
    } else {
        None
    };
    let snapshot = &read.snapshot;
    let selected: IndexMap<String, usize> = snapshot
        .selection
        .iter()
        .map(|(batch, chosen)| (batch.clone(), chosen.len()))
        .collect();
    let url_of = |item: &str, comment: &str| {
        read.gathering
            .listings
            .values()
            .chain(read.gathering.history.values())
            .flat_map(|listing| listing.comments.iter())
            .find(|listed| listed.item == item && listed.id == comment)
            .and_then(|listed| listed.url.clone())
    };
    let selection = snapshot
        .selection
        .iter()
        .map(|(batch, chosen)| {
            (
                batch.clone(),
                chosen
                    .iter()
                    .map(|one| SelectedComment {
                        item: one.issue.clone(),
                        comment: one.comment.clone(),
                        url: url_of(&one.issue, &one.comment),
                    })
                    .collect(),
            )
        })
        .collect();
    let excluded = snapshot
        .left
        .iter()
        .filter_map(|left| {
            left.comment.as_ref().map(|comment| Excluded {
                item: left.issue.clone(),
                comment: comment.clone(),
                reason: left.reason.clone(),
            })
        })
        .collect();
    let launch_command = directory
        .as_ref()
        .filter(|_| args.dry_run)
        .map(|directory| {
            format!(
                "onefollowup comments launches --snapshot {}",
                directory.display()
            )
        });
    Ok(Gathered {
        schema_version: COMMENTS_SCHEMA_VERSION,
        snapshot: directory,
        dry_run: args.dry_run,
        items: snapshot.items.len(),
        selected,
        left: snapshot.left.len(),
        selection,
        excluded,
        unanswered: snapshot.unanswered.clone(),
        takeovers: read.takeovers.clone(),
        launch_command,
        store_operations: read.store.operations(),
        governed: crate::api::Governed::of(&read.store),
    })
}

/// The narrowing every listing of a destination shares: this host's items by their Host
/// field, at a status whose comments are answered, and — given — only `items`.
fn narrowing(pass: &Pass<'_>, items: Vec<String>) -> Narrowing {
    Narrowing {
        metadata: Vec::new(),
        projected: vec![(
            format!("{}/{}", pass.record_key(), comments::ownership::HOST),
            pass.config.host_label.clone(),
        )],
        statuses: pass.answered_categories(),
        items,
    }
}

/// The source an item is of.
fn source_of(item: &str) -> String {
    item.split_once(':')
        .map(|(source, _)| source)
        .unwrap_or_default()
        .to_owned()
}

#[allow(
    clippy::too_many_lines,
    reason = "one gathering: list each destination, select, take each baseline, and record"
)]
fn collect(pass: &Pass<'_>, args: &CommentsGatherArgs) -> Result<Collected, Error> {
    let scope = args.item.is_some() || args.batch.is_some();
    let given_since = match &args.since {
        Some(_) if scope => {
            return Err(Error::Refused(
                "`--since` starts an unscoped gathering's listing in place of the watermark, and a scoped gathering reads every comment of its items: give `--since` without `--item` or `--batch`; nothing was gathered".to_owned(),
            ));
        }
        Some(text) => Some(instant(text).ok_or_else(|| {
            Error::Refused(format!(
                "`--since {text}` is no RFC 3339 instant (e.g. 2026-11-01T12:00:00Z); nothing was gathered"
            ))
        })?),
        None => None,
    };
    if let Some(batch) = &args.batch {
        pass.batch(batch)?;
    }
    let store = pass.store()?;
    let listed = pass.boards(&store).listed().to_vec();
    let boards: Vec<String> = match &args.item {
        Some(item) => {
            let source = source_of(item);
            if !listed.contains(&source) {
                return Err(Error::Refused(format!(
                    "`{item}` is on no destination this host's configuration names, nor any board it lists ({}); nothing was gathered",
                    listed.join(", ")
                )));
            }
            vec![source]
        }
        None => listed,
    };
    let queried_at = Utc::now();
    let host = &pass.config.host_label;
    let key = pass.record_key();
    let admits = |batch: &str| pass.batch(batch).is_ok();
    let epoch = DateTime::<Utc>::UNIX_EPOCH;

    let mut starts = IndexMap::new();
    let mut listings = IndexMap::new();
    let mut history = IndexMap::new();
    let mut tasks: BTreeMap<String, ListedTask> = BTreeMap::new();
    let mut takeovers: Vec<ListedTask> = Vec::new();
    let mut read_boards = Vec::new();
    for board in &boards {
        // This host's items, by their Host field.
        let owned = store.list_narrowed(board, &narrowing(pass, Vec::new()))?;
        let ours: Vec<&ListedTask> = owned
            .iter()
            .filter(|task| Board::of(task, &key).hosted_by(host))
            .collect();
        let scoped: Option<Vec<String>> = if let Some(item) = &args.item {
            Some(vec![item.clone()])
        } else {
            args.batch.as_ref().map(|batch| {
                ours.iter()
                    .filter(|task| {
                        Board::of(task, &key).owner(admits) == Owner::Batch(batch.clone())
                    })
                    .map(|task| task.item.clone())
                    .collect()
            })
        };
        if let Some(item) = &args.item
            && !ours.iter().any(|task| &task.item == item)
        {
            return Err(Error::Refused(format!(
                "`{item}` is not one of this host's items: its Host field does not name `{host}`, or it is not at a status whose comments are answered, so no batch of this host answers its comments; nothing was gathered"
            )));
        }
        for task in &ours {
            if Board::of(task, &key).takeover(host)
                && scoped
                    .as_ref()
                    .is_none_or(|items| items.contains(&task.item))
            {
                takeovers.push((*task).clone());
            }
            tasks.insert(task.item.clone(), (*task).clone());
        }
        if let Some(items) = scoped {
            if items.is_empty() {
                continue;
            }
            let listing = store.comments_since(board, &epoch, &narrowing(pass, items))?;
            starts.insert(
                board.clone(),
                Start {
                    since: spelled(&epoch),
                    origin: "a scoped gathering reads every comment of its items".to_owned(),
                },
            );
            listings.insert(board.clone(), listing);
            read_boards.push(board.clone());
            continue;
        }
        let (since, origin) = match given_since {
            Some(since) => (since, "the `--since` given".to_owned()),
            None => match work::read::<Watermark>(&pass.work.watermark(board))? {
                Some(watermark) => {
                    let since = instant(&watermark.since).ok_or_else(|| {
                        comments::io(
                            &pass.work.watermark(board),
                            "be read",
                            &"its `since` is no instant",
                        )
                    })?;
                    (since, "the destination's watermark".to_owned())
                }
                None => (epoch, "no watermark yet: every comment".to_owned()),
            },
        };
        let listing = store.comments_since(board, &since, &narrowing(pass, Vec::new()))?;
        // Each reassigned ticket's whole history, read by id: its older comments sit behind
        // the watermark, and a listing from the epoch would read every task changed since.
        let reassigned: Vec<crate::store::ListedTask> = takeovers
            .iter()
            .filter(|task| source_of(&task.item) == *board)
            .cloned()
            .collect();
        if !reassigned.is_empty() {
            history.insert(board.clone(), store.comment_history(board, &reassigned)?);
        }
        starts.insert(
            board.clone(),
            Start {
                since: spelled(&since),
                origin,
            },
        );
        listings.insert(board.clone(), listing);
        read_boards.push(board.clone());
    }
    if let Some(batch) = &args.batch
        && read_boards.is_empty()
    {
        return Err(Error::Refused(format!(
            "no item whose Host field names `{host}` has an Owning runs field naming batch `{batch}` last, so it has no comments to answer; nothing was gathered"
        )));
    }

    // Every comment listed, each once, and every task a comment is on.
    let mut all: Vec<ListedComment> = Vec::new();
    for listing in listings.values().chain(history.values()) {
        for comment in &listing.comments {
            if !all
                .iter()
                .any(|held| held.item == comment.item && held.id == comment.id)
            {
                all.push(comment.clone());
            }
        }
        for task in &listing.tasks {
            tasks.insert(task.item.clone(), task.clone());
        }
    }
    let quoted = quoted_versions(pass)?;
    let selection = select(pass, &tasks, &all, &quoted);

    // What onefollowup last wrote to each item a selected comment sits on: the owning batch's
    // own copy of its ticket in the drafts source where it holds one, read in one local read;
    // otherwise the item as the listing read it.
    let owners = comments::owners(pass)?;
    let mut selected_items: Vec<(String, String)> = Vec::new();
    for (batch, chosen) in &selection.chosen {
        for one in chosen {
            if !selected_items.iter().any(|(item, _)| *item == one.issue) {
                selected_items.push((one.issue.clone(), batch.clone()));
            }
        }
    }
    let local: Vec<(&String, &Owned)> = selected_items
        .iter()
        .filter_map(|(item, batch)| {
            owners
                .get(item)
                .filter(|owned| &owned.batch == batch)
                .map(|owned| (item, owned))
        })
        .collect();
    let stored: Vec<String> = local
        .iter()
        .map(|(_, owned)| owned.stored_as.clone())
        .collect();
    let drafts_read = if stored.is_empty() {
        Vec::new()
    } else {
        store.read(&stored, false)?
    };
    let mut last_written = Vec::new();
    for (item, batch) in &selected_items {
        let Some(task) = tasks.get(item) else {
            continue;
        };
        let board = Board::of(task, &key);
        let ticket = board.root_cause.clone().unwrap_or_default();
        let copy = local
            .iter()
            .find(|(held, _)| *held == item)
            .and_then(|(_, owned)| {
                drafts_read
                    .iter()
                    .filter_map(|read| read.item.as_ref())
                    .find(|read| read.id == owned.stored_as)
                    .map(|read| (owned, read))
            });
        last_written.push(match copy {
            Some((owned, read)) => LastWritten {
                item: item.clone(),
                batch: batch.clone(),
                ticket,
                stored_as: Some(owned.stored_as.clone()),
                version: owned.version.clone(),
                title: read.title.clone(),
                content: read.content.clone(),
                record: read.metadata.get(&key).cloned().unwrap_or(Value::Null),
            },
            None => LastWritten {
                item: item.clone(),
                batch: batch.clone(),
                ticket,
                stored_as: None,
                version: task.task.version.clone(),
                title: task.task.title.clone(),
                content: task.task.content.clone(),
                record: task.task.metadata.get(&key).cloned().unwrap_or(Value::Null),
            },
        });
    }
    let selected_ids: Vec<String> = selected_items
        .iter()
        .map(|(item, _)| item.clone())
        .collect();

    // Under a relation with a rollup, the related tickets of each item a selected comment
    // sits on: one `task relations` and one read of their other ends, with their comments.
    let rollups = pass
        .config
        .relations
        .iter()
        .any(|relation| relation.rollup != Rollup::None);
    let (relations, related) = if rollups && !selected_ids.is_empty() {
        let relations = store.relations(&selected_ids)?;
        let others = related_items(pass, &relations);
        let related = if others.is_empty() {
            Vec::new()
        } else {
            store
                .read(&others, true)?
                .into_iter()
                .filter_map(|read| {
                    read.item.map(|item| Read {
                        item,
                        comments: read.comments,
                        found_by: Vec::new(),
                    })
                })
                .collect()
        };
        (relations, related)
    } else {
        (Vec::new(), Vec::new())
    };

    let taken: Vec<String> = takeovers.iter().map(|task| task.item.clone()).collect();
    let mut items: Vec<SnapshotItem> = Vec::new();
    let commented = all.iter().map(|comment| comment.item.clone());
    for id in commented.chain(taken.iter().cloned()) {
        if items.iter().any(|item| item.id == id) {
            continue;
        }
        let task = tasks.get(&id);
        let board = task.map(|task| Board::of(task, &key));
        let written = last_written.iter().find(|written| written.item == id);
        items.push(SnapshotItem {
            id: id.clone(),
            snapshot_id: written
                .map(|written| last_written_file(&written.item))
                .unwrap_or_default(),
            version: task.and_then(|task| task.task.version.clone()),
            title: task.map(|task| task.task.title.clone()).unwrap_or_default(),
            owner: board.as_ref().and_then(|board| match board.owner(admits) {
                Owner::Batch(batch) => Some(batch),
                Owner::Unowned(_) => None,
            }),
            host: board.as_ref().and_then(|board| board.host.clone()),
            url: task.and_then(|task| task.task.url.clone()).or_else(|| {
                all.iter()
                    .find(|comment| comment.item == id)
                    .and_then(|comment| comment.url.as_deref())
                    .map(|url| url.split('#').next().unwrap_or(url).to_owned())
            }),
            takeover: taken.contains(&id),
        });
    }
    let boundaries: IndexMap<String, Boundary> = selection
        .chosen
        .keys()
        .map(|batch| {
            (
                batch.clone(),
                Boundary {
                    boundary: None,
                    computed: false,
                },
            )
        })
        .collect();
    let snapshot = Snapshot {
        queried_at: precise(&queried_at),
        board: read_boards.first().cloned().unwrap_or_default(),
        boards: read_boards,
        named_board: false,
        scope: args.batch.clone(),
        issue: args.item.clone(),
        starts,
        store: STORE_LINE.to_owned(),
        dry_run: args.dry_run,
        items,
        boundaries,
        selection: selection.chosen,
        left: selection.left,
        unanswered: selection.unanswered,
    };
    let gathering = Gathering {
        listings,
        history,
        takeovers,
        last_written,
        relations,
        related,
    };
    Ok(Collected {
        snapshot,
        gathering,
        queried_at,
        takeovers: taken,
        store,
    })
}

/// The comments selected for each batch, those left out, and those of them unanswered.
struct Selection {
    chosen: IndexMap<String, Vec<Chosen>>,
    left: Vec<LeftOut>,
    unanswered: Vec<Unanswered>,
}

/// A reply the listing holds: its id, when it last changed, and the last change of the comment
/// its feedback quoted, where this host's accounts say.
pub type ReplySeen = (String, Option<DateTime<Utc>>, Option<DateTime<Utc>>);

/// Any onefollowup marker `body` carries on a line of its own: a batch's reply or evidence
/// marker, or a grooming marker.
fn marker(body: &str, namespace: &str) -> Option<CommentMarker> {
    body.lines()
        .rev()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .find_map(|line| CommentMarker::parse(line, namespace).ok())
}

/// Whether a comment is exempt from answering, and why: it carries a onefollowup marker, a
/// bot wrote it, or a reply of any batch answers it as it now stands. `replies` is every reply
/// listed, by the issue and the comment it answers.
pub fn exempt(
    comment: &ListedComment,
    namespace: &str,
    replies: &BTreeMap<(String, String), Vec<ReplySeen>>,
) -> Option<String> {
    if let Some(marker) = marker(&comment.body, namespace) {
        return Some(format!("marked by batch {}", marker.batch));
    }
    if comment.author_kind == Author::Bot {
        return Some(format!(
            "bot author {}",
            comment.author.as_deref().unwrap_or("not named")
        ));
    }
    let changed = instant(&comment.version);
    replies
        .get(&(comment.item.clone(), comment.id.clone()))
        .into_iter()
        .flatten()
        .filter(|(_, written, quoted)| match (quoted, written, changed) {
            (Some(quoted), _, Some(changed)) => *quoted >= changed,
            (None, Some(written), Some(changed)) => *written >= changed,
            _ => false,
        })
        .map(|(id, _, _)| id.clone())
        .next_back()
        .map(|reply| format!("answered by reply {reply}"))
}

/// Every reply `comments` hold, by the issue and the comment it answers.
pub fn replies(
    comments: &[ListedComment],
    namespace: &str,
    quoted: &BTreeMap<(String, String), DateTime<Utc>>,
) -> BTreeMap<(String, String), Vec<ReplySeen>> {
    let mut replies: BTreeMap<(String, String), Vec<ReplySeen>> = BTreeMap::new();
    for comment in comments {
        if let Some(marker) = marker(&comment.body, namespace)
            && let Some(reply) = marker.reply
        {
            replies
                .entry((comment.item.clone(), reply.answers))
                .or_default()
                .push((
                    comment.id.clone(),
                    instant(&comment.version),
                    quoted
                        .get(&(comment.item.clone(), comment.id.clone()))
                        .copied(),
                ));
        }
    }
    replies
}

/// The comment as an unanswered entry names it, for `reason`.
pub fn unanswered(comment: &ListedComment, reason: String) -> Unanswered {
    Unanswered {
        item: comment.item.clone(),
        comment: comment.id.clone(),
        url: comment.url.clone(),
        last_changed: comment.version.clone(),
        reason,
    }
}

fn select(
    pass: &Pass<'_>,
    tasks: &BTreeMap<String, ListedTask>,
    comments: &[ListedComment],
    quoted: &BTreeMap<(String, String), DateTime<Utc>>,
) -> Selection {
    let namespace = &pass.config.namespace;
    let key = pass.record_key();
    let host = &pass.config.host_label;
    let replies = replies(comments, namespace, quoted);
    let mut chosen: IndexMap<String, Vec<Chosen>> = IndexMap::new();
    let mut left = Vec::new();
    let mut unanswered_ = Vec::new();
    for comment in comments {
        let leave = |reason: String| LeftOut {
            issue: comment.item.clone(),
            comment: Some(comment.id.clone()),
            reason,
            outcome: LeftOutcome::Comment,
        };
        if let Some(why) = exempt(comment, namespace, &replies) {
            left.push(leave(why));
            continue;
        }
        let board = tasks.get(&comment.item).map(|task| Board::of(task, &key));
        let owner = match &board {
            // A listing read the item's Host field afresh: one a person moved to another host
            // since the board's index last saw it is that host's, and nothing of this host's.
            Some(board) if !board.hosted_by(host) => {
                left.push(leave(format!(
                    "its Host field names {}, not this host",
                    board.host.as_deref().unwrap_or("no host")
                )));
                continue;
            }
            Some(board) if board.root_cause.is_none() => {
                Owner::Unowned("the ticket's record names no root cause".to_owned())
            }
            Some(board) => board.owner(|batch| pass.batch(batch).is_ok()),
            None => Owner::Unowned("the listing read no task for the item".to_owned()),
        };
        match owner {
            Owner::Unowned(why) => {
                left.push(leave(why.clone()));
                unanswered_.push(unanswered(comment, why));
            }
            Owner::Batch(batch) => chosen.entry(batch).or_default().push(Chosen {
                issue: comment.item.clone(),
                comment: comment.id.clone(),
                last_changed: comment.version.clone(),
                body_sha256: comments::body_sha256(&comment.body),
            }),
        }
    }
    Selection {
        chosen,
        left,
        unanswered: unanswered_,
    }
}

/// The comment version each reply this host's accounts record answered: by the issue and the
/// reply, the last change of the comment its feedback quoted.
pub fn quoted_versions(
    pass: &Pass<'_>,
) -> Result<BTreeMap<(String, String), DateTime<Utc>>, Error> {
    let mut quoted = BTreeMap::new();
    for directory in comments::snapshot_directories(&pass.work)? {
        let Ok(snapshotted) = Snapshotted::read(&directory) else {
            continue;
        };
        let Ok(files) = snapshotted.feedback_files(&pass.work) else {
            continue;
        };
        for (batch, feedback) in &files {
            let Some(chosen) = snapshotted.snapshot.selection.get(batch) else {
                continue;
            };
            let path = comments::check::responses_path(feedback);
            let Ok(Some(responses)) = work::read::<Responses>(&path) else {
                continue;
            };
            for response in &responses.responses {
                if let Some(one) = chosen
                    .iter()
                    .find(|one| one.issue == response.issue && one.comment == response.comment)
                    && let Some(at) = instant(&one.last_changed)
                {
                    quoted.insert((response.issue.clone(), response.reply.clone()), at);
                }
            }
        }
    }
    Ok(quoted)
}

/// Every item at the other end of an edge of a relation with a rollup, from the `to` ticket's
/// side: a child of a parent relation, or the `from` of an incoming link of the relation.
fn related_items(pass: &Pass<'_>, relations: &[ItemRelations]) -> Vec<String> {
    let mut found = Vec::new();
    for held in relations {
        for relation in &pass.config.relations {
            if relation.rollup == Rollup::None {
                continue;
            }
            let ends: Vec<String> = match relation.store {
                RelationStore::Parent => held.children.clone(),
                RelationStore::Link => held
                    .links
                    .iter()
                    .filter(|link| link.link_type == relation.name && !link.outgoing)
                    .map(|link| link.other.clone())
                    .collect(),
            };
            for end in ends {
                if !found.contains(&end) {
                    found.push(end);
                }
            }
        }
    }
    found
}

/// Write the snapshot under `feedback/.snapshots/<stamp>[-<n>]/`, staged and renamed into place
/// whole, and answer its directory.
fn write_snapshot(
    pass: &Pass<'_>,
    queried_at: &DateTime<Utc>,
    snapshot: &Snapshot,
    gathering: &Gathering,
) -> Result<std::path::PathBuf, Error> {
    let root = pass.work.snapshots();
    let stamp = queried_at.format(STAMP).to_string();
    let directory = (0..)
        .map(|attempt| match attempt {
            0 => root.join(&stamp),
            _ => root.join(format!("{stamp}-{attempt}")),
        })
        .find(|candidate| !candidate.exists())
        .unwrap_or_else(|| root.join(&stamp));
    // Staged under a name only this process writes, then renamed into place whole.
    let staged = root.join(format!(".staging-{}-{stamp}", std::process::id()));
    work::write_text(&staged.join(SNAPSHOT_RECORD), &snapshot.render())?;
    work::write_text(&staged.join(GATHERING_RECORD), &gathering.render())?;
    let last = staged.join(LAST_WRITTEN);
    std::fs::create_dir_all(&last).map_err(|error| comments::io(&last, "be created", &error))?;
    for written in &gathering.last_written {
        let path = staged.join(last_written_file(&written.item));
        work::write_text(&path, &last_written_text(written))?;
    }
    std::fs::rename(&staged, &directory)
        .map_err(|error| comments::io(&directory, "be put in place", &error))?;
    Ok(directory)
}
