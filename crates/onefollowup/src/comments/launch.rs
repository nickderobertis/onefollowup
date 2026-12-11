//! `comments launches`: claim a snapshot once and write one feedback file per batch it selected
//! comments for, from the snapshot alone — no destination read. When the listed boards form more
//! than one board group, one per batch and group instead, each rendered from a view of the
//! snapshot holding only that group's items, so no group's text reaches another's dispatch.
//!
//! Refused, with nothing written, for a snapshot already launched; for a dry run's snapshot
//! older than `snapshot.launchable_for`; and for a snapshot whose gathering preceded the launch
//! of another snapshot sharing any of its comments, in either order — each naming the fresh
//! dry run to take. So no comment is dispatched from two snapshots.

use chrono::Utc;
use serde_json::{Map, Value, json};

use crate::api::{CommentsLaunchesArgs, Launch, Launches, SCHEMA_VERSION};
use std::path::PathBuf;

use crate::boards::BoardGroup;
use crate::comments::{
    GATHERING_RECORD, LAUNCHED_RECORD, Pass, SNAPSHOT_RECORD, Snapshotted, TICKETS_AT_LAUNCH,
    group_view, instant, last_written_file, last_written_text, precise, snapshot_directories, span,
    write_once,
};
use crate::config::Settings;
use crate::error::Error;
use crate::formats::Versioned as _;
use crate::formats::markers::{
    CommentMarker, FeedbackBoundary, FeedbackSnapshot, IssueLine, QuotedAnchor, ReplyTo,
    reply_opening,
};
use crate::formats::snapshot::{Launch as LaunchKind, Launched};
use crate::formats::{Verdict, snapshot::Chosen};
use crate::verify::render::{self, Common};
use crate::verify::template;
use crate::work;

/// What a fresh dry run is, as a refusal names it.
const FRESH: &str =
    "take a fresh `onefollowup comments gather --dry-run` and launch the snapshot it prints";

/// Plan a snapshot's launches.
///
/// # Errors
///
/// A snapshot that does not read, or one refused as above; a template that cannot be
/// rendered; or a working file that cannot be written.
pub fn run(settings: &Settings, args: CommentsLaunchesArgs) -> Result<Launches, Error> {
    let pass = Pass::new(settings)?;
    let directory = pass.given(&args.snapshot);
    let snapshotted = Snapshotted::read(&directory)?;
    let now = Utc::now();
    if let Some(launched) = snapshotted.launched()? {
        return Err(Error::Refused(format!(
            "the snapshot {} was already launched at {}, and its comments are answered from that launch; {FRESH}",
            directory.display(),
            launched.claimed_at
        )));
    }
    let gathered_at = snapshotted.gathered_at()?;
    if snapshotted.snapshot.dry_run {
        let window = span(&pass.config.snapshot.launchable_for).unwrap_or_default();
        if now - gathered_at > window {
            return Err(Error::Refused(format!(
                "the snapshot {} was gathered at {}, longer ago than `snapshot.launchable_for` ({}), so what it read may since have been answered; {FRESH}",
                directory.display(),
                snapshotted.snapshot.queried_at,
                pass.config.snapshot.launchable_for
            )));
        }
    }
    for other in snapshot_directories(&pass.work)? {
        if other == directory {
            continue;
        }
        let Ok(other) = Snapshotted::read(&other) else {
            continue;
        };
        let Some(launched) = other.launched()? else {
            continue;
        };
        let Some(shared) = shared(&snapshotted, &other) else {
            continue;
        };
        let claimed = instant(&launched.claimed_at);
        if claimed.is_some_and(|claimed| gathered_at <= claimed) {
            return Err(Error::Refused(format!(
                "the snapshot {} shares comment {} on {} with the snapshot {}, which was launched at {} after this one was gathered at {}, so launching this one would answer that comment twice; {FRESH}",
                directory.display(),
                shared.comment,
                shared.issue,
                other.directory.display(),
                launched.claimed_at,
                snapshotted.snapshot.queried_at
            )));
        }
    }

    // The claim, written once before anything else, so a second launch is refused.
    let claim = Launched {
        claimed_at: precise(&now),
        launch: if snapshotted.snapshot.dry_run {
            LaunchKind::From
        } else {
            LaunchKind::Fresh
        },
    };
    if !write_once(&directory.join(LAUNCHED_RECORD), &claim.render())? {
        return Err(Error::Refused(format!(
            "the snapshot {} was launched by another process just now; {FRESH}",
            directory.display()
        )));
    }

    let owners = crate::comments::owners(&pass)?;
    // Where the listed boards are more than one board group, each launch is of one batch and
    // one group, and names only that group's view of the snapshot.
    let boards = pass.boards(&pass.store()?);
    let groups = boards.groups();
    let scoped = groups.len() > 1;
    let mut views: Vec<BoardGroup> = Vec::new();
    let mut launches = Vec::new();
    for (batch_id, chosen) in &snapshotted.snapshot.selection {
        let batch = pass.batch(batch_id)?;
        // Each quoted item's ticket file, where the batch holds none: the authored ticket of the
        // batch of this checkout that filed the item, for a batch a person added to its Owning
        // runs field; otherwise built from what onefollowup last wrote to it — a batch filed
        // before onefollowup, or from another clone — which `comments check` and settle then
        // hold as the destination's rendering (`Snapshotted::rendered_at_launch`).
        for one in chosen {
            let Some(written) = snapshotted.last_written(&one.issue) else {
                continue;
            };
            let path = batch.work.ticket(batch_id, &written.ticket);
            if work::read_text(&path)?.is_none() {
                let board = snapshotted
                    .snapshot
                    .items
                    .iter()
                    .find(|item| item.id == one.issue);
                let authored = match owners
                    .get(&one.issue)
                    .filter(|owned| owned.batch != *batch_id)
                {
                    Some(owned) => work::read_text(&pass.work.ticket(&owned.batch, &owned.slug))?
                        .and_then(|text| authored_body(&text)),
                    None => None,
                };
                work::write_text(
                    &path,
                    &ticket_text(
                        &pass.record_key(),
                        written,
                        authored.as_deref(),
                        batch_id,
                        board,
                    ),
                )?;
            }
        }
        // Every ticket of the batch as it stands at the launch, so `comments check` and settle
        // see which the answering agent changed.
        for ticket in batch.tickets()? {
            if let Some(text) = work::read_text(&ticket.path)? {
                work::write_text(&snapshotted.ticket_at_launch(batch_id, &ticket.slug), &text)?;
            }
        }
        if !scoped {
            let feedback = pass.work.feedback_file(batch_id, &snapshotted.stamp);
            let view = View::whole(&batch, &snapshotted);
            let text = render(&pass, &batch, &snapshotted, &view, chosen, &feedback)?;
            work::write_text(&feedback, &text)?;
            launches.push(Launch {
                batch: batch_id.clone(),
                feedback,
                group: None,
                snapshot: None,
            });
            continue;
        }
        for group in &groups {
            let part: Vec<Chosen> = chosen
                .iter()
                .filter(|one| boards.item_group(&one.issue) == *group)
                .cloned()
                .collect();
            if part.is_empty() {
                continue;
            }
            if !views.contains(group) {
                write_view(&snapshotted, &boards, group)?;
                views.push(group.clone());
            }
            let view = View::of_group(&batch, &snapshotted, group);
            // The tickets this launch may change, copied as they stand into its group's view.
            for one in &part {
                if let Some(written) = snapshotted.last_written(&one.issue) {
                    let from = batch.work.ticket(batch_id, &written.ticket);
                    if let Some(text) = work::read_text(&from)? {
                        work::write_text(&view.ticket(&written.ticket), &text)?;
                    }
                }
            }
            let feedback = pass
                .work
                .feedback_file(batch_id, &format!("{}.{}", snapshotted.stamp, group.key()));
            let text = render(&pass, &batch, &snapshotted, &view, &part, &feedback)?;
            work::write_text(&feedback, &text)?;
            launches.push(Launch {
                batch: batch_id.clone(),
                feedback,
                group: Some(group.key()),
                snapshot: Some(view.directory.clone()),
            });
        }
    }
    Ok(Launches {
        schema_version: SCHEMA_VERSION,
        snapshot: directory,
        launches,
    })
}

/// What one launch's feedback names: the snapshot directory it reads, and where the tickets it
/// changes are.
struct View {
    /// The snapshot, or its group's view.
    directory: PathBuf,
    /// The directory holding the tickets the launch changes.
    tickets: PathBuf,
}

impl View {
    /// The whole snapshot and the batch's own tickets: the listed boards are one group.
    fn whole(batch: &crate::verify::context::Batch<'_>, snapshotted: &Snapshotted) -> Self {
        Self {
            directory: snapshotted.directory.clone(),
            tickets: batch.work.tickets(&batch.batch),
        }
    }

    /// `group`'s view of the snapshot, and the copies of the batch's tickets on its boards.
    fn of_group(
        batch: &crate::verify::context::Batch<'_>,
        snapshotted: &Snapshotted,
        group: &BoardGroup,
    ) -> Self {
        let directory = group_view(&snapshotted.directory, group);
        Self {
            tickets: directory.join(TICKETS_AT_LAUNCH).join(&batch.batch),
            directory,
        }
    }

    /// The file of the ticket `slug`.
    fn ticket(&self, slug: &str) -> PathBuf {
        self.tickets.join(format!("{slug}.md"))
    }
}

/// Write `group`'s view of the snapshot: its record, its gathering and what onefollowup last
/// wrote, each holding only what the gathering read of the group's boards.
fn write_view(
    snapshotted: &Snapshotted,
    boards: &crate::boards::Boards,
    group: &BoardGroup,
) -> Result<(), Error> {
    let directory = group_view(&snapshotted.directory, group);
    let ours = |item: &str| boards.item_group(item) == *group;
    let mut snapshot = snapshotted.snapshot.clone();
    snapshot
        .boards
        .retain(|board| boards.board_group(board) == *group);
    snapshot.board = snapshot.boards.first().cloned().unwrap_or_default();
    snapshot
        .starts
        .retain(|board, _| boards.board_group(board) == *group);
    snapshot.items.retain(|item| ours(&item.id));
    for chosen in snapshot.selection.values_mut() {
        chosen.retain(|one| ours(&one.issue));
    }
    snapshot.selection.retain(|_, chosen| !chosen.is_empty());
    snapshot
        .boundaries
        .retain(|batch, _| snapshot.selection.contains_key(batch));
    snapshot.left.retain(|left| ours(&left.issue));
    snapshot.unanswered.retain(|one| ours(&one.item));
    let mut gathering = snapshotted.gathering.clone();
    for listing in gathering
        .listings
        .values_mut()
        .chain(gathering.history.values_mut())
    {
        listing.comments.retain(|comment| ours(&comment.item));
        listing.tasks.retain(|task| ours(&task.item));
    }
    gathering
        .listings
        .retain(|board, _| boards.board_group(board) == *group);
    gathering
        .history
        .retain(|board, _| boards.board_group(board) == *group);
    gathering.takeovers.retain(|task| ours(&task.item));
    gathering.last_written.retain(|written| ours(&written.item));
    gathering.relations.retain(|held| ours(&held.item));
    for held in &mut gathering.relations {
        held.children.retain(|child| ours(child));
        held.links.retain(|link| ours(&link.other));
        if held.parent.as_deref().is_some_and(|parent| !ours(parent)) {
            held.parent = None;
        }
    }
    gathering.related.retain(|read| ours(&read.item.id));
    work::write_text(&directory.join(SNAPSHOT_RECORD), &snapshot.render())?;
    work::write_text(&directory.join(GATHERING_RECORD), &gathering.render())?;
    for written in &gathering.last_written {
        work::write_text(
            &directory.join(last_written_file(&written.item)),
            &last_written_text(written),
        )?;
    }
    Ok(())
}

/// The body of the authored ticket file `text`, after its front matter.
fn authored_body(text: &str) -> Option<String> {
    crate::verify::ticket::front_matter(text).map(|(_, body)| body.to_owned())
}

/// A ticket file holding `written`: its title, its record under `key`, and its content —
/// `authored`, the body of the ticket this checkout authored for it, where it holds one, so the
/// answering agent edits the ticket's own shape rather than the board's rendering of it — the
/// record as the board's fields read it at the gathering (`board`): the host its Host field
/// names, and `batch`, which its Owning runs field names last, among its owning runs. So the
/// batch a person's field edit made the owner may change the ticket, and the record it writes
/// is the one the fields show.
fn ticket_text(
    key: &str,
    written: &crate::formats::gathering::LastWritten,
    authored: Option<&str>,
    batch: &str,
    board: Option<&crate::formats::snapshot::SnapshotItem>,
) -> String {
    let mut record = written.record.clone();
    if let Value::Object(map) = &mut record {
        if let Some(host) = board.and_then(|item| item.host.as_ref()) {
            map.insert(
                crate::comments::ownership::HOST.to_owned(),
                Value::from(host.clone()),
            );
        }
        let runs = map
            .entry(crate::comments::ownership::OWNING_RUNS)
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Value::Array(runs) = runs
            && !runs.iter().any(|run| run.as_str() == Some(batch))
        {
            runs.push(Value::from(batch));
        }
    }
    let mut metadata = Map::new();
    metadata.insert(key.to_owned(), record);
    format!(
        "---\ntitle: {}\nmetadata: {}\n---\n{}\n",
        serde_json::to_string(&written.title).unwrap_or_default(),
        Value::Object(metadata),
        authored.unwrap_or(&written.content).trim_end()
    )
}

/// A comment both snapshots selected, if any.
fn shared<'a>(one: &'a Snapshotted, other: &Snapshotted) -> Option<&'a Chosen> {
    one.snapshot.selection.values().flatten().find(|chosen| {
        other
            .snapshot
            .selection
            .values()
            .flatten()
            .any(|theirs| theirs.issue == chosen.issue && theirs.comment == chosen.comment)
    })
}

/// `text` verbatim inside a fence longer than any backtick run it holds.
fn fenced(text: &str) -> String {
    let longest = text
        .split(|one| one != '`')
        .map(str::len)
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}text\n{}\n{fence}", text.trim_end())
}

/// The batch's feedback file: its boundary and snapshot anchors, then the task template
/// rendered in feedback mode.
fn render(
    pass: &Pass<'_>,
    batch: &crate::verify::context::Batch<'_>,
    snapshotted: &Snapshotted,
    view: &View,
    chosen: &[Chosen],
    feedback: &std::path::Path,
) -> Result<String, Error> {
    let namespace = &pass.config.namespace;
    let mut comments = Vec::new();
    for one in chosen {
        let (listed, written) = snapshotted.quoted(one)?;
        let url = listed
            .url
            .clone()
            .unwrap_or_else(|| format!("{} (comment {})", one.issue, one.comment));
        let marker = |verdict| {
            CommentMarker {
                batch: batch.batch.clone(),
                root_cause: written.ticket.clone(),
                reply: Some(ReplyTo {
                    answers: one.comment.clone(),
                    verdict: Some(verdict),
                }),
                groom: None,
                evidence: None,
            }
            .render(namespace)
        };
        comments.push(json!({
            "issue": one.issue,
            "comment": one.comment,
            "url": url,
            "author": listed.author.clone().unwrap_or_else(|| "an author the destination does not name".to_owned()),
            "version": one.last_changed,
            "body": fenced(&listed.body),
            "anchor": QuotedAnchor { issue: one.issue.clone(), comment: one.comment.clone() }.render(namespace),
            "issue_line": IssueLine {
                issue: one.issue.clone(),
                snapshot_id: last_written_file(&one.issue),
                version: written.version.clone(),
            }.render(),
            "last_written": view.directory.join(last_written_file(&one.issue)),
            "ticket": view.ticket(&written.ticket),
            "item_version": written.version,
            "reply_opening": reply_opening(&batch.batch, &url, listed.author.as_deref()),
            "reply_confirms": reply_shape(pass, batch, &one.issue, written, &url, listed.author.as_deref(), &one.comment, Verdict::Confirms)?,
            "reply_does_not_confirm": reply_shape(pass, batch, &one.issue, written, &url, listed.author.as_deref(), &one.comment, Verdict::DoesNotConfirm)?,
            "marker_confirms": marker(Verdict::Confirms),
            "marker_does_not_confirm": marker(Verdict::DoesNotConfirm),
        }));
    }
    let stem = feedback
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let responses = feedback.with_file_name(format!("{stem}.responses.json"));
    let example = chosen.first().map_or_else(
        || json!({"comment": "<comment id>", "issue": "<issue>"}),
        |one| json!({"comment": one.comment, "issue": one.issue}),
    );
    let response_example = serde_json::to_string_pretty(&json!({
        "schema": 3,
        "run": batch.batch,
        "feedback": format!("{stem}.md"),
        "responses": [{
            "comment": example["comment"],
            "issue": example["issue"],
            "action": "<what you did about the comment, in your words>",
            "reply": "<the reply's id>",
            "reply_url": "<the reply's URL, or null>",
            "reply_fallback": null,
            "verdict": "confirms",
        }],
    }))
    .unwrap_or_default();
    let fields: Map<String, Value> = pass
        .config
        .fields
        .iter()
        .map(|(name, field)| (name.clone(), json!({"description": field.description})))
        .collect();
    let default_kind = batch
        .kind(&pass.config.default_kind)
        .ok_or_else(|| Error::Refused("the default kind is not configured".to_owned()))?;
    let example_ticket = template::render_value(
        &batch.ticket_template(Some(default_kind)),
        Common {
            config: pass.config,
            kind: default_kind,
            batch: &batch.batch,
            destination: &batch.destination_of(default_kind),
        }
        .example(),
    )?;
    let check = format!(
        "onefollowup comments check --feedback {}",
        feedback.display()
    );
    let task = template::render(
        &batch.task_template(),
        &json!({
            "mode": "feedback",
            "batch": batch.batch,
            "destination": pass.config.destination,
            "namespace": namespace,
            "statuses": pass.config.statuses,
            "rubric": pass.config.rubric,
            "estimate": pass.config.estimate,
            "fields": fields,
            "ticket_template": example_ticket,
            "tickets": view.tickets,
            "feedback": feedback,
            "responses": responses,
            "check": check,
            "snapshot": view.directory,
            "boundary": "none",
            "comments": comments,
            "response_example": response_example,
        }),
    )?;
    Ok(format!(
        "{}\n{}\n\n{}",
        FeedbackBoundary(None).render(namespace),
        FeedbackSnapshot(view.directory.display().to_string()).render(namespace),
        task
    ))
}

/// The visible part of the reply this batch posts to one quoted comment with `verdict`, its
/// response left as the placeholder the answering agent replaces: `comment_templates.reply`
/// rendered.
#[allow(
    clippy::too_many_arguments,
    reason = "each part of the reply a template is given"
)]
fn reply_shape(
    pass: &Pass<'_>,
    batch: &crate::verify::context::Batch<'_>,
    issue: &str,
    written: &crate::formats::gathering::LastWritten,
    url: &str,
    author: Option<&str>,
    answers: &str,
    verdict: Verdict,
) -> Result<String, Error> {
    let kind_name = written
        .record
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or(&pass.config.default_kind);
    let kind = batch
        .kind(kind_name)
        .or_else(|| batch.kind(&pass.config.default_kind))
        .ok_or_else(|| Error::Refused(format!("the kind `{kind_name}` is not configured")))?;
    let destination = issue
        .split_once(':')
        .map_or(pass.config.destination.as_str(), |(source, _)| source);
    render::visible(
        &Common {
            config: pass.config,
            kind,
            batch: &batch.batch,
            destination,
        },
        &batch.reply_template(),
        &json!({
            "batch": batch.batch,
            "root_cause": written.ticket,
            "answers": answers,
            "verdict": verdict.as_str(),
            "url": url,
            "author": author,
            "response": "<your reply, in your words>",
        }),
    )
    .map_err(Error::Refused)
}
