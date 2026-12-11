//! `comments answer`: the comment pass in one verb — gather exactly as `comments gather`, plan
//! the launches exactly as `comments launches`, run `comments.launch_command` once per launch,
//! and settle exactly as `comments settle` every batch whose command exited 0.
//!
//! Each step is the verb it names, so its state is the snapshot those verbs keep in this
//! host's working files and nothing is held between them in the host. A batch whose command
//! fails does not stop the others, and is not settled: each of its comments is named
//! unanswered, and the watermark holds at the earliest of them. The verb fails while any
//! comment the pass listed is unanswered, naming each.
//!
//! `--dry-run` gathers and prints the selection, the exclusions and the comments the pass
//! would leave unanswered, and writes no file at all.

use serde_json::json;

use crate::api::{
    AnsweredLaunch, AnsweredPass, COMMENTS_SCHEMA_VERSION, CommentsAnswerArgs, CommentsAnswered,
    CommentsGatherArgs, CommentsLaunchesArgs, CommentsSettleArgs, Launch, SCHEMA_VERSION,
};
use crate::comments::{gather, settle};
use crate::config::{LAUNCH_PLACEHOLDERS, Settings};
use crate::error::Error;
use crate::verify::command;

/// Answer people's comments in one pass.
///
/// # Errors
///
/// No `comments.launch_command`, refused before anything is gathered; what gather, launches
/// or settle refuses with; or [`Error::Unsettled`] carrying the pass's answer when a batch's
/// command did not exit 0 or any comment the pass listed is unanswered.
#[allow(
    clippy::too_many_lines,
    reason = "one pass: gather, launch each batch, settle, and name what stays unanswered"
)]
pub fn run(settings: &Settings, args: CommentsAnswerArgs) -> Result<CommentsAnswered, Error> {
    let Some(argv) = settings.config().comments.launch_command.clone() else {
        return Err(Error::Refused(format!(
            "`comments.launch_command` is not configured: set it to the argv that answers one batch's feedback ({} are replaced in it); nothing was gathered",
            LAUNCH_PLACEHOLDERS.map(|one| format!("`{one}`")).join(", ")
        )));
    };
    let gathering = CommentsGatherArgs {
        batch: None,
        item: None,
        since: args.since.clone(),
        dry_run: args.dry_run,
    };
    if args.dry_run {
        return Ok(CommentsAnswered::DryRun(gather::gather(
            settings, &gathering, false,
        )?));
    }
    let gathered = crate::api::comments_gather(settings, gathering)?;
    let snapshot = gathered.snapshot.clone().ok_or_else(|| {
        Error::Failed("the gathering named no snapshot, so nothing was launched".to_owned())
    })?;
    let planned = crate::api::comments_launches(
        settings,
        CommentsLaunchesArgs {
            snapshot: snapshot.clone(),
        },
    )?;

    let mut launches = Vec::new();
    let mut failures: Vec<settle::NotSettled> = Vec::new();
    for launch in &planned.launches {
        let outcome = match launched(settings, &argv, launch, &planned.snapshot) {
            Ok(ran) => {
                if ran.exit != 0 {
                    let said = ran
                        .stderr
                        .lines()
                        .rev()
                        .find(|line| !line.trim().is_empty())
                        .map(|line| format!(": {}", line.trim()))
                        .unwrap_or_default();
                    failures.push((
                        launch.batch.clone(),
                        launch.feedback.clone(),
                        format!(
                            "batch `{}`'s answering command failed (exit {}{said}), so nothing of it was settled",
                            launch.batch, ran.exit
                        ),
                    ));
                }
                AnsweredLaunch {
                    batch: launch.batch.clone(),
                    feedback: launch.feedback.clone(),
                    exit: Some(ran.exit),
                    error: None,
                }
            }
            Err(error) => {
                failures.push((
                    launch.batch.clone(),
                    launch.feedback.clone(),
                    format!(
                        "batch `{}`'s answering command could not run ({error}), so nothing of it was settled",
                        launch.batch
                    ),
                ));
                AnsweredLaunch {
                    batch: launch.batch.clone(),
                    feedback: launch.feedback.clone(),
                    exit: None,
                    error: Some(error),
                }
            }
        };
        launches.push(outcome);
    }
    let mut failed: Vec<String> = Vec::new();
    for (batch, _, _) in &failures {
        if !failed.contains(batch) {
            failed.push(batch.clone());
        }
    }

    let mut settled = settle::settle(
        settings,
        CommentsSettleArgs {
            snapshot,
            launched: Vec::new(),
        },
        &failures,
    )?;
    let mut store_operations = gathered.store_operations;
    store_operations.append(&mut settled.store_operations);
    let governed = gathered.governed.and(std::mem::take(&mut settled.governed));
    let unanswered = settled.unanswered.clone();
    let answer = CommentsAnswered::Pass(AnsweredPass {
        schema_version: COMMENTS_SCHEMA_VERSION,
        snapshot: planned.snapshot.clone(),
        launches,
        failed: failed.clone(),
        settled: Some(settled),
        unanswered: unanswered.clone(),
        store_operations,
        governed,
    });
    if failed.is_empty() && unanswered.is_empty() {
        return Ok(answer);
    }
    let mut message = Vec::new();
    for (_, _, why) in &failures {
        message.push(why.clone());
    }
    for one in &unanswered {
        message.push(format!(
            "unanswered: comment {} on {} ({}), last changed {}: {}",
            one.comment,
            one.item,
            one.url.as_deref().unwrap_or("no URL"),
            one.last_changed,
            one.reason
        ));
    }
    message.push(format!(
        "the watermark holds at the earliest unanswered comment, so the next `onefollowup comments answer` lists each again; the snapshot is {}",
        planned.snapshot.display()
    ));
    Err(Error::Unsettled {
        message: message.join("\n"),
        answer: Box::new(answer),
    })
}

/// Run `argv` for one launch, its placeholders replaced and the launch on its stdin: what it
/// did, or why it could not run.
fn launched(
    settings: &Settings,
    argv: &[String],
    launch: &Launch,
    snapshot: &std::path::Path,
) -> Result<command::Ran, String> {
    let batch = launch.batch.clone();
    let feedback = launch.feedback.display().to_string();
    // A launch by board group reads its group's view of the snapshot, and nothing of another.
    let snapshot = launch
        .snapshot
        .as_deref()
        .unwrap_or(snapshot)
        .display()
        .to_string();
    let values = [batch.as_str(), feedback.as_str(), snapshot.as_str()];
    let given: Vec<String> = argv
        .iter()
        .map(|one| {
            LAUNCH_PLACEHOLDERS
                .iter()
                .zip(values)
                .fold(one.clone(), |held, (placeholder, value)| {
                    held.replace(placeholder, value)
                })
        })
        .collect();
    let document = json!({
        "schema_version": SCHEMA_VERSION,
        "batch": batch,
        "feedback": feedback,
        "snapshot": snapshot,
    });
    command::run(
        &given,
        &document.to_string(),
        settings.working_directory(),
        settings.environment(),
    )
}
