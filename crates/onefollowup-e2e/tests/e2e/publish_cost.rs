//! The workload `publish-seconds-per-batch` and `publish-graphql-points-per-batch` measure: one
//! `onefollowup publish` of the batch this host's slow follow-up run of 2026-11-28 filed — 1 new
//! ticket copied, 2 evidence comments (one on a ticket grooming expired, which it reopens, one on
//! an open ticket a day from expiry under `groom.expire_after_days: 30`, which the post-comment
//! status read finds still open), 2 re-estimates — to a GitHub Projects board at the
//! `followups` board's shape (2,138 issues, 465 open), the built binary over the loopback
//! GitHub (`loopback_github`, filing), its token answered from two interleaved 5,000-point
//! windows that other work spends at 14.3 points a minute: the answering one at 5,000 left
//! resetting 3,600 s after the publish starts, the other at 4,800 resetting 1,800 s after it.
//!
//! The governor runs at the host's settings — a 20% floor, `peak_window_seconds: 3600`, the
//! shipped seeds — over a host state built from the readings of the recorded run's shape
//! (`recorded_burn`), replayed through the governor itself: the readings 0.14.1's burn, adding
//! both windows' falls, read as a 104.9-a-minute peak and held that run for 3,015 of its 3,103
//! seconds. Prepare, the agent's staging and check run first, over the same loopback, untimed.
//!
//! An ordinary batch, the workload of `publish-seconds-typical-batch`, is a third: 1 new ticket, 2
//! evidence comments on open tickets and their 2 re-estimates, with quota to spare, on the same
//! board with 900 of its issues naming this host. Its figure uses none of that run's 88 s: each
//! request is charged the median seconds this host recorded for its operation
//! (`fixtures/real-board/publish-operations.json`), by the word onetaskgraph itself recorded the
//! request under, and one of an operation the table lacks fails the journey, naming it.
//!
//! A second case starts from a host whose other work really spent heavily in one window: there
//! the governor holds the batch for the reserve, and it still completes. It is the library's
//! `publish`, in process over local-md, on a doubled clock — the one seam a test has into the
//! governor — so the hold costs no real minutes.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use onefollowup::api::BatchArgs;
use onefollowup::config::{GovernorSettings, Inputs, resolve};
use onefollowup::governor::{self, Clock, Governor, Kind, Parts, Pending, Reading, Readings};
use serde_json::{Value, json};

use crate::duplicate_boards::record;
use crate::loopback_boards::{Board, BoardIssue, Filed};
use crate::loopback_github::{Charged, LoopbackGitHub, Shared};
use crate::recorded_burn::RecordedBurn;
use crate::telemetry;
use crate::world::{Ticket, World, answer, filed_body, filed_item};

const BATCH: &str = "nightly-2026-11-28";

/// The budgets this journey measures.
pub const SECONDS_BUDGET: &str = "publish-seconds-per-batch";
pub const POINTS_BUDGET: &str = "publish-graphql-points-per-batch";

/// The recorded run's publish outside its five holds: 3,103 s in all, 3,015 s of them held,
/// about 88 s for its five operations' writes (manager ruling a0), charged here across the
/// journey's write requests evenly; a loopback answering in milliseconds cannot take them.
const WRITE_SECONDS: f64 = 88.0;

/// The host's governor settings, as its configuration states them.
const HOST_CONFIG: &str = "host_label: build-host-1\ngovernor:\n  floor_percent: 20\n  peak_window_seconds: 3600\ngroom:\n  expire_after_days: 30\n";

/// A clock that moves only when waited on, a wait passing at once.
struct Doubled(Mutex<DateTime<Utc>>);

impl Clock for Doubled {
    fn now(&self) -> DateTime<Utc> {
        *self.0.lock().expect("the clock")
    }

    fn sleep(&self, duration: Duration) -> Pending<'_, ()> {
        *self.0.lock().expect("the clock") += chrono::Duration::from_std(duration).expect("a wait");
        Box::pin(async {})
    }
}

/// GitHub's rate-limit state as a script of the doubled clock, counting its reads.
struct Script<F> {
    clock: Arc<Doubled>,
    turn: Mutex<u64>,
    script: F,
}

impl<F: Fn(DateTime<Utc>, u64) -> Vec<Reading> + Send + Sync> Readings for Script<F> {
    fn read<'a>(&'a self, _: &'a str) -> Pending<'a, Result<Vec<Reading>, String>> {
        let turn = {
            let mut turn = self.turn.lock().expect("the turn");
            *turn += 1;
            *turn
        };
        let readings = (self.script)(self.clock.now(), turn);
        Box::pin(async move { Ok(readings) })
    }
}

/// A full core window, an hour from its reset: core untouched.
fn core(at: DateTime<Utc>) -> Reading {
    Reading {
        resource: "core".to_owned(),
        limit: 5000,
        remaining: 5000,
        resets_at: at + chrono::Duration::hours(1),
    }
}

/// Build the host's governor state in `state_dir` for the sources of backend kind `backend`, as
/// a process of the host refreshing every 30 s from `from` to `to` measured it: each reading
/// `script` answers taken in by the governor itself, never an interval written by hand.
fn replay(
    state_dir: &Path,
    backend: &str,
    (from, to): (DateTime<Utc>, DateTime<Utc>),
    script: impl Fn(DateTime<Utc>, u64) -> Vec<Reading> + Send + Sync + 'static,
) {
    let clock = Arc::new(Doubled(Mutex::new(from)));
    let settings = GovernorSettings {
        state_dir: Some(state_dir.to_path_buf()),
        peak_window_seconds: 3600,
        ..onefollowup::config::defaults("").governor
    };
    let readings = Arc::new(Script {
        clock: Arc::clone(&clock),
        turn: Mutex::new(0),
        script,
    });
    let governor = Governor::new(settings, clock.clone(), readings, Arc::new(|_: &str| {}));
    governor.set_backends(BTreeMap::from([(
        "followups".to_owned(),
        backend.to_owned(),
    )]));
    let sources = ["followups".to_owned()];
    while clock.now() < to {
        ready(governor.admit_call(&sources, Kind::Read));
        governor.end_call();
        ready(clock.sleep(Duration::from_secs(30)));
    }
}

/// Run `future`, which on the doubled clock and scripted readings never waits on anything, to
/// its end.
fn ready<F: std::future::Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    match future.as_mut().poll(&mut context) {
        std::task::Poll::Ready(answer) => answer,
        std::task::Poll::Pending => panic!("a governor on a doubled clock waited on something"),
    }
}

/// The recorded run's readings, ending two hours before `now` so every window they name has
/// reset: the busy hour's peak is in the host's last day of history, none of its windows live.
fn recorded_history(state_dir: &Path, backend: &str, now: DateTime<Utc>) {
    let end = now - chrono::Duration::hours(2);
    let burn = RecordedBurn {
        start: (end - chrono::Duration::hours(crate::recorded_burn::HOURS)).timestamp(),
    };
    replay(
        state_dir,
        backend,
        (
            DateTime::from_timestamp(burn.start, 0).expect("an instant"),
            end,
        ),
        move |at, turn| vec![burn.reading(at, turn), core(at)],
    );
}

/// An earlier ticket the batch's evidence goes to: its issue id, title, repository origin and
/// root cause.
struct Target {
    id: String,
    title: String,
    origin: String,
    root_cause: String,
}

/// The budget the ordinary batch measures.
pub const TYPICAL_BUDGET: &str = "publish-seconds-typical-batch";

/// The issues of the ordinary batch's board whose Host field names this host.
const HOSTED: usize = 900;

/// The ordinary batch's board: [`filing_board`]'s shape, [`HOSTED`] of its issues naming this
/// host, and its two targets both open, the evidence on each two days old.
fn ordinary_board() -> (Board, Vec<Target>, Filed) {
    let (mut board, mut targets, filed) = filing_board();
    for issue in &mut board.issues {
        issue.texts.retain(|(name, _)| name != "Host");
    }
    // The second target is the next open issue, in place of the expired one.
    targets.truncate(1);
    let second = board
        .issues
        .iter()
        .position(|issue| {
            issue.open && issue.id != targets[0].id && !issue.id.starts_with("I_project_")
        })
        .expect("a second open issue");
    targets.push(Target {
        id: board.issues[second].id.clone(),
        title: board.issues[second].title.clone(),
        origin: format!("github.com/{}", board.issues[second].repository),
        root_cause: "earlier-cause-1".to_owned(),
    });
    let recent =
        (Utc::now() - chrono::Duration::days(2)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let mut hosted = 0;
    for issue in &mut board.issues {
        if let Some(target) = targets.iter().find(|target| target.id == issue.id) {
            let metadata = json!({
                "orchestrator.follow-up":
                    record(&target.origin, &target.root_cause, "nightly-2026-10-01"),
                "orchestrator.evidence": {"schema_version": 1, "latest_evidence_at": recent},
            });
            *issue = BoardIssue::clone(issue)
                .with_body(format!(
                    "{}\n\n<!-- onetaskgraph.metadata\n{metadata}\n-->",
                    filed_body(&issue.title)
                ))
                .with_text("Host", "build-host-1")
                .with_text("Owning runs", "nightly-2026-10-01");
            hosted += 1;
        }
    }
    for issue in &mut board.issues {
        if targets.iter().any(|target| target.id == issue.id) || issue.id.starts_with("I_project_")
        {
            continue;
        }
        let host = if hosted < HOSTED {
            hosted += 1;
            "build-host-1"
        } else {
            "build-host-2"
        };
        *issue = BoardIssue::clone(issue).with_text("Host", host);
    }
    (board, targets, filed)
}

/// What this host recorded of each operation a publish sends: how many, and their median
/// seconds.
static OPERATIONS: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("fixtures/real-board/publish-operations.json"))
        .expect("the recorded operations are JSON")
});

/// The operation one request-log record names — onetaskgraph's own word for a GraphQL request,
/// a REST read's method and route — and the median seconds this host recorded for it, or why
/// it cannot be charged.
fn charge(record: &Value) -> Result<(String, f64), String> {
    let operation = match record["operation"].as_str() {
        Some(word) => word.to_owned(),
        None => format!(
            "{} {}",
            record["method"].as_str().unwrap_or_default(),
            record["route"].as_str().unwrap_or_default()
        ),
    };
    OPERATIONS["operations"][&operation]["seconds"]
        .as_f64()
        .filter(|seconds| *seconds > 0.0)
        .map(|seconds| (operation.clone(), seconds))
        .ok_or_else(|| {
            format!(
                "no recorded seconds for the operation `{operation}`; take it from the host's request log and add it to fixtures/real-board/publish-operations.json"
            )
        })
}

/// The public board at the followups board's shape, two of its open issues the tickets the
/// batch's evidence goes to — each filed by an earlier batch, estimating `medium` from one
/// occurrence: the first open, its evidence record 29 days and an hour old, a day from expiry;
/// the second closed by grooming's expiry, not planned at the Cancelled option with an expiry
/// record — answered with the board, those targets and what the board holds.
///
/// Its Host and Owning runs fields project each ticket record as the followups board's do: the
/// targets name this host and their filing batch, and of the rest one in ten names this host
/// and the others one of two hosts beside it.
///
/// Beside them the board holds the batch's project issue, its origin field naming the drafts
/// project: a task copy files a new ticket under its project's counterpart on the board and
/// creates none (onetaskgraph's `CopyScope::Tasks`).
fn filing_board() -> (Board, Vec<Target>, Filed) {
    let mut board = crate::real_workload::public_board();
    for (index, issue) in board.issues.iter_mut().enumerate() {
        let host = match index % 10 {
            0 => "build-host-1",
            odd if odd % 2 == 1 => "build-host-2",
            _ => "build-host-3",
        };
        *issue = BoardIssue::clone(issue).with_text("Host", host);
    }
    let mut targets = Vec::new();
    // The first open issue, then the first closed one: the board keeps its shape.
    let chosen = [
        board.issues.iter().position(|issue| issue.open),
        board.issues.iter().position(|issue| !issue.open),
    ];
    for at in chosen
        .into_iter()
        .map(|at| at.expect("an open and a closed issue"))
    {
        let issue = &mut board.issues[at];
        let root_cause = format!("earlier-cause-{}", targets.len());
        let origin = format!("github.com/{}", issue.repository);
        let expired = !targets.is_empty();
        let mut metadata = json!({
            "orchestrator.follow-up": record(&origin, &root_cause, "nightly-2026-10-01"),
        });
        if expired {
            metadata["orchestrator.expiry"] = json!({
                "schema_version": 1,
                "expired_at": "2026-11-27T09:00:00Z",
                "latest_evidence_at": "2026-10-01T11:30:00Z",
                "by": "groom-20261127T090000000Z",
                "reopened_at": null,
            });
        } else {
            let near = Utc::now() - chrono::Duration::days(29) - chrono::Duration::hours(1);
            metadata["orchestrator.evidence"] = json!({
                "schema_version": 1,
                "latest_evidence_at": near.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            });
        }
        let body = format!(
            "{}\n\n<!-- onetaskgraph.metadata\n{metadata}\n-->",
            filed_body(&issue.title)
        );
        *issue = BoardIssue::clone(issue)
            .with_body(body)
            .with_text("Host", "build-host-1")
            .with_text("Owning runs", "nightly-2026-10-01");
        if expired {
            issue.state_reason = Some("NOT_PLANNED".to_owned());
            "Cancelled".clone_into(&mut issue.status);
        }
        targets.push(Target {
            id: issue.id.clone(),
            title: issue.title.clone(),
            origin,
            root_cause,
        });
    }
    let project = format!("I_project_{BATCH}");
    let marked = json!({"onetaskgraph.item_kind": "project"});
    board.issues.insert(
        0,
        BoardIssue::new(
            project.clone(),
            board.issues.len() as u64 + 1,
            BATCH.to_owned(),
            format!("\n\n<!-- onetaskgraph.metadata\n{marked}\n-->"),
            board.issues[0].repository.clone(),
            true,
            None,
            "Backlog",
        ),
    );
    let filed = Filed::holding(&[(project, format!("drafts:{BATCH}"))]);
    (board, targets, filed)
}

/// A world whose store holds the local-md `drafts` and the loopback board `followups`, written
/// with `priority_mapping` (the board's `Priority` field), its Host and Owning runs fields
/// projecting each ticket record's host and owning runs, and the source's own pacing off (its
/// setting for a loopback), with the governor's host state under a state home of its own.
fn filing_world(github: &LoopbackGitHub, board: &Board) -> (World, tempfile::TempDir) {
    let world = World::new(&[], HOST_CONFIG);
    std::fs::write(
        world.root.join("onetaskgraph.yaml"),
        format!(
            "sources:
  drafts:
    plugin: local-md
    config:
      root: drafts-root
  followups:
    plugin: github-projects
    config:
      owner: {owner}
      project_number: {number}
      endpoint: {endpoint}
      token_env: LOOPBACK_TOKEN
      repository: {repository}
      priority_mapping: {{}}
      metadata_fields:
        - {{field: Host, key: orchestrator.follow-up, path: [host]}}
        - {{field: Owning runs, key: orchestrator.follow-up, path: [owning_runs]}}
      pacing:
        min_mutation_interval_ms: 0
",
            owner = board.owner,
            number = board.number,
            repository = board.issues[0].repository,
            endpoint = github.endpoint()
        ),
    )
    .expect("the store");
    let state = tempfile::tempdir().expect("a state home");
    let mut world = world;
    world.variables.extend([
        // A loopback board's token: it reaches nothing but this test's server.
        ("LOOPBACK_TOKEN".to_owned(), "loopback".to_owned()),
        (
            "XDG_STATE_HOME".to_owned(),
            state.path().display().to_string(),
        ),
        // A test driving the real GitHub plugin at a fake host (AGENTS.md).
        (
            "DBUS_SESSION_BUS_ADDRESS".to_owned(),
            "disabled:".to_owned(),
        ),
    ]);
    (world, state)
}

/// Stage the recorded batch's shape: a new ticket for the first draft, copied; for each of the
/// others an evidence comment on the earlier ticket it recurs as, and its re-estimate. Prepared
/// and checked: what `publish` then sends.
fn stage(world: &mut World, targets: &[Target]) {
    let fresh = world.draft_in(
        BATCH,
        &targets[0].origin,
        "the export queue stalls once the retry budget runs out",
        &["src/queue.rs"],
        "Seen.\n",
    );
    let recurring: Vec<String> = targets
        .iter()
        .map(|Target { title, origin, .. }| {
            world.draft_in(BATCH, origin, title, &["src/a.rs"], "Seen again.\n")
        })
        .collect();
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let slug = "export-queue-stalls";
    let mut ticket = Ticket::new(
        slug,
        "the export queue stalls once the retry budget runs out",
        &[&fresh],
    );
    ticket.repository = targets[0].origin.clone();
    world.ticket(BATCH, &ticket);
    let validated = world.ok("agent", &["ticket", "validate", "--batch", BATCH, slug], "");
    assert_eq!(validated["sound"], true, "{validated}");
    world.ok("agent", &["ticket", "copy", "--batch", BATCH, slug], "");
    let mut answers = vec![answer(&fresh, "root-cause", "filed", &[slug], "Verified.")];
    for (Target { id, root_cause, .. }, draft) in targets.iter().zip(&recurring) {
        let item = format!("followups:{id}");
        world.ok(
            "agent",
            &[
                "ticket",
                "comment",
                "--batch",
                BATCH,
                "--item",
                &item,
                "--root-cause",
                root_cause,
            ],
            "Seen again at the basis.\n",
        );
        world.ok(
            "agent",
            &["ticket", "re-estimate", "--batch", BATCH, &item],
            "",
        );
        answers.push(answer(
            draft,
            "root-cause",
            "filed",
            &[root_cause],
            "Evidence on the item.",
        ));
    }
    world.answer(BATCH, &answers);
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
}

/// Publish's progress lines on `stderr`: each phase's finished requests and points, in order,
/// every line held to carry its phase's start and duration (`progress_lines`).
fn finished(stderr: &str) -> Vec<(String, u64, u64)> {
    crate::progress_lines::phases("publish", stderr)
        .into_iter()
        .map(|phase| (phase.name, phase.requests, phase.points))
        .collect()
}

/// The operation a request publish sent belongs to, given the GraphQL document it sent before:
/// an issue read straight after an update-many's write reads back what it wrote, and one
/// before it reads the versions the write is held to.
fn operation_of(charged: &Charged, after: Option<&str>) -> &'static str {
    match charged.document.as_str() {
        "ORIGIN_LOOKUP"
        | "CREATION_CONTEXT"
        | "CREATE_ISSUE"
        | "CREATED_BOARD_ITEMS"
        | "WRITE_FIELD_VALUES" => "copy",
        "ADD_COMMENTS" => "comment",
        "ISSUE" | "ISSUE_DETAILS" if after == Some("ADD_COMMENTS") => "post-comment read",
        // The targets' Host fields, read by their ids right after the new ticket's copy.
        "ISSUE_DETAILS" if after == Some("WRITE_FIELD_VALUES") => "ownership read",
        "ISSUE_DETAILS" if after == Some("WRITE_TASKS") => "read-back",
        // The expired target's reopen rides its re-estimate's entry of the one update-many.
        "WRITE_TASKS" | "ISSUE_DETAILS" => "re-estimate and reopen",
        "rate_limit" => "quota reads",
        _ => "other",
    }
}

/// Others' burn of GraphQL as the host state at `path` holds it: the mean over its whole
/// history, and the most other work spent of one window — a window lives at most an hour, so
/// its whole spend over 60 is its peak a minute over a 3,600-s span.
fn others_burn(path: &Path) -> String {
    let state: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap_or_default())
        .unwrap_or(Value::Null);
    let history = state["resources"]["graphql"]["history"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let instant = |value: &Value| {
        value
            .as_str()
            .and_then(|text| DateTime::parse_from_rfc3339(text).ok())
            .map(|at| at.timestamp())
    };
    let mut windows: BTreeMap<String, f64> = BTreeMap::new();
    let (mut first, mut last, mut total) = (i64::MAX, i64::MIN, 0.0);
    for interval in &history {
        let spend = interval["spend"].as_f64().unwrap_or(0.0);
        *windows
            .entry(interval["window"].as_str().unwrap_or_default().to_owned())
            .or_default() += spend;
        total += spend;
        first = first.min(instant(&interval["from"]).unwrap_or(first));
        last = last.max(instant(&interval["to"]).unwrap_or(last));
    }
    let busiest = windows.values().copied().fold(0.0, f64::max);
    let mean = if last > first {
        total / (last - first) as f64 * 60.0
    } else {
        0.0
    };
    format!(
        "{mean:.1}/min mean across both windows over {} intervals, the busiest one window {busiest:.0} points, {:.1}/min peak",
        history.len(),
        busiest / 60.0
    )
}

/// The governor's hold lines on `stderr`.
fn holds(stderr: &str) -> Vec<&str> {
    stderr
        .lines()
        .filter(|line| line.starts_with("onefollowup: holding"))
        .collect()
}

/// One built `publish` of the recorded batch on the full allowance, as it ran: what the loopback
/// charged before it, the token's windows around it, its measured elapsed, its standard error
/// and its result, beside the host state it governed from.
struct Published {
    github: LoopbackGitHub,
    _state: tempfile::TempDir,
    state_dir: std::path::PathBuf,
    before: usize,
    windows_before: Vec<crate::loopback_github::Window>,
    windows_after: Vec<crate::loopback_github::Window>,
    elapsed: f64,
    stderr: String,
    published: Value,
}

/// Stage the recorded batch over the filing loopback, its host state built from the recorded
/// run's readings, then run the built `publish` from the instant the token is as the recorded
/// publish found it, timed from spawn to exit.
fn publish_on_full_allowance() -> Published {
    let (board, targets, filed) = filing_board();
    // The followups board's 2,138 issues, 465 open, and the batch's project issue.
    assert_eq!(
        (
            board.issues.len(),
            board.issues.iter().filter(|one| one.open).count()
        ),
        (
            crate::real_workload::PUBLIC_TICKETS + 1,
            crate::real_workload::PUBLIC_OPEN + 1
        )
    );
    let github = LoopbackGitHub::filing(
        &Shared {
            windows: vec![(5000, 0), (4800, 0)],
            others_per_minute: 14.3,
        },
        vec![board.clone()],
        filed,
    );
    let (mut world, state) = filing_world(&github, &board);
    let state_dir = state.path().join("onefollowup/governor");
    recorded_history(&state_dir, "github-projects", Utc::now());
    stage(&mut world, &targets);

    let start = Utc::now().timestamp();
    github.share(&Shared {
        windows: vec![(5000, start + 3600), (4800, start + 1800)],
        others_per_minute: 14.3,
    });
    let before = github.charged().len();
    let windows_before = github.windows();
    let mut command =
        crate::isolated::command(crate::isolated::binary(), &world.root, world.environment());
    command.args(["publish", "--batch", BATCH]);
    let started = Instant::now();
    let output = command.output().expect("the binary runs");
    let elapsed = started.elapsed().as_secs_f64();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "publish: {stderr}");
    let published: Value = serde_json::from_slice(&output.stdout).expect("JSON");
    let windows_after = github.windows();
    Published {
        github,
        _state: state,
        state_dir,
        before,
        windows_before,
        windows_after,
        elapsed,
        stderr,
        published,
    }
}

#[test]
fn a_publish_of_the_recorded_batch_on_a_full_allowance_writes_all_five_operations_without_a_hold_counting_its_own_requests_and_points()
 {
    let Published {
        github,
        state_dir,
        before,
        windows_before,
        windows_after,
        elapsed,
        stderr,
        published,
        ..
    } = publish_on_full_allowance();

    // All five operations written, the expired target reopened beside its re-estimate, and no
    // governor wait.
    let outcomes: Vec<(String, String)> = published["outcomes"]
        .as_array()
        .expect("outcomes")
        .iter()
        .map(|one| {
            (
                one["op"].as_str().unwrap_or_default().to_owned(),
                one["outcome"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    assert_eq!(outcomes.len(), 6, "{published}");
    assert_eq!(
        outcomes
            .iter()
            .filter(|(_, outcome)| ["created", "written"].contains(&outcome.as_str()))
            .count(),
        6,
        "every operation written: {published}"
    );
    assert!(
        outcomes.contains(&("reopen".to_owned(), "written".to_owned())),
        "the expired target is reopened: {published}"
    );
    assert_eq!(
        published["governor"],
        json!({"waits": []}),
        "no governor hold on a full allowance: {stderr}"
    );
    assert!(holds(&stderr).is_empty(), "{stderr}");

    // Publish's own requests and points, as its progress lines count them, are what the
    // loopback charged its requests: each GraphQL request at the cost its response reported,
    // else its hint, and a rate-limit read at none.
    let charged: Vec<Charged> = github.charged()[before..].to_vec();
    let said = finished(&stderr);
    assert!(!said.is_empty(), "publish named its phases: {stderr}");
    let (said_requests, said_points) = said
        .iter()
        .fold((0, 0), |(requests, points), (_, one, two)| {
            (requests + one, points + two)
        });
    let points: u64 = charged.iter().map(|one| one.points).sum();
    assert_eq!(
        said_requests,
        charged.len() as u64,
        "every request publish sent is in one of its phases: {stderr}"
    );
    assert_eq!(
        said_points, points,
        "the points publish's progress lines count are what the loopback charged its GraphQL requests: {stderr}"
    );
    let mut by_operation: BTreeMap<&str, (u64, u64, f64)> = BTreeMap::new();
    let writes = charged
        .iter()
        .filter(|one| crate::loopback_boards::writes(&one.document))
        .count();
    assert!(writes > 0, "publish wrote: {charged:?}");
    let mut after = None;
    for one in &charged {
        let held = by_operation.entry(operation_of(one, after)).or_default();
        if one.document != "rate_limit" {
            after = Some(one.document.as_str());
        }
        held.0 += 1;
        held.1 += one.points;
        held.2 += if crate::loopback_boards::writes(&one.document) {
            WRITE_SECONDS / writes as f64
        } else {
            one.seconds
        };
    }
    assert_eq!(by_operation.get("other"), None, "{by_operation:?}");
    let charged_seconds: f64 = by_operation.values().map(|(_, _, seconds)| seconds).sum();
    let seconds = (elapsed + charged_seconds).ceil() as usize;

    let falls: Vec<String> = windows_before
        .iter()
        .zip(&windows_after)
        .map(|(before, after)| format!("{}", before.remaining.saturating_sub(after.remaining)))
        .collect();
    let operations = by_operation
        .iter()
        .map(|(operation, (requests, points, seconds))| {
            format!("{operation}: {requests} requests, {points} points, {seconds:.1} s")
        })
        .collect::<Vec<_>>()
        .join("; ");
    let attributed = others_burn(&state_dir.join("github-projects.json"));
    let held = holds(&stderr);
    let held = if held.is_empty() {
        "none".to_owned()
    } else {
        held.join(" | ")
    };
    telemetry::record(
        SECONDS_BUDGET,
        seconds,
        &format!(
            "{seconds} s, rounded up: the publish process's measured elapsed {elapsed:.1} s plus its {} requests at their charged seconds ({charged_seconds:.1} s: reads at the recorded real request's seconds, the recorded run's {WRITE_SECONDS} s of writes spread over its {writes} write requests); governor holds: {held}; others' burn the governor attributed, from the host state: {attributed}; requests, points and seconds by operation: {operations}; two interleaved windows, 5,000 and 4,800 of 5,000 points left, resetting 3,600 s and 1,800 s after the start, other work spending 14.3 points a minute",
            charged.len(),
        ),
    );
    telemetry::record(
        POINTS_BUDGET,
        points as usize,
        &format!(
            "{points} GraphQL points publish spent of its own, counted from its progress lines (each request's reported cost, else its hint) and equal to what the loopback charged: writes at GitHub's published mutation cost, reads at the recorded real request's; points and requests by operation: {operations}; each window's fall beside it: {} (other work's spend included)",
            falls.join(" and ")
        ),
    );
}

#[test]
fn an_ordinary_publish_writes_all_five_operations_lists_no_board_and_is_charged_each_requests_recorded_seconds()
 {
    let (board, targets, filed) = ordinary_board();
    let hosted = board
        .issues
        .iter()
        .filter(|issue| {
            issue
                .texts
                .contains(&("Host".to_owned(), "build-host-1".to_owned()))
        })
        .count();
    assert_eq!(
        (board.issues.len(), hosted),
        (crate::real_workload::PUBLIC_TICKETS + 1, HOSTED),
        "the followups board's 2,138 issues and the batch's project issue"
    );
    let start = Utc::now().timestamp();
    let github = LoopbackGitHub::filing(
        &Shared {
            windows: vec![(5000, start + 3600), (4800, start + 1800)],
            others_per_minute: 14.3,
        },
        vec![board.clone()],
        filed,
    );
    let (mut world, _state) = filing_world(&github, &board);
    stage(&mut world, &targets);

    let log = tempfile::tempdir().expect("a request log");
    let before = github.charged().len();
    let mut command =
        crate::isolated::command(crate::isolated::binary(), &world.root, world.environment());
    command
        .env("ONEVCS_USAGE_DIR", log.path())
        .args(["publish", "--batch", BATCH]);
    let started = Instant::now();
    let output = command.output().expect("the binary runs");
    let elapsed = started.elapsed().as_secs_f64();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "publish: {stderr}");
    let published: Value = serde_json::from_slice(&output.stdout).expect("JSON");

    // All five operations written, and nothing waited for quota.
    let mut outcomes: Vec<(&str, &str)> = published["outcomes"]
        .as_array()
        .expect("outcomes")
        .iter()
        .map(|one| {
            (
                one["op"].as_str().unwrap_or_default(),
                one["outcome"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    outcomes.sort_unstable();
    assert_eq!(
        outcomes,
        [
            ("comment", "written"),
            ("comment", "written"),
            ("copy", "created"),
            ("re-estimate", "written"),
            ("re-estimate", "written"),
        ],
        "{published}"
    );
    assert_eq!(published["governor"], json!({"waits": []}), "{stderr}");

    // Every request it sent is in its log once, and none of them lists the board.
    let charged: Vec<Charged> = github.charged()[before..].to_vec();
    let documents: Vec<&str> = charged.iter().map(|one| one.document.as_str()).collect();
    assert!(
        !documents
            .iter()
            .any(|document| ["FIELD_ITEMS", "OPEN_ITEMS", "BOARD"].contains(document)),
        "publish checks the tickets it writes, and lists no board: {documents:?}"
    );
    let logged = crate::usage_records::records(log.path());
    assert_eq!(
        logged.len(),
        charged.len(),
        "each request is logged once: {documents:?}"
    );
    let phases = crate::progress_lines::phases("publish", &stderr);
    assert_eq!(
        phases.iter().map(|phase| phase.requests).sum::<u64>(),
        charged.len() as u64,
        "every request is in a phase: {stderr}"
    );

    let mut by_operation: BTreeMap<String, (u64, f64)> = BTreeMap::new();
    for record in &logged {
        let (operation, seconds) = charge(record).unwrap_or_else(|why| panic!("{why}"));
        let held = by_operation.entry(operation).or_default();
        held.0 += 1;
        held.1 += seconds;
    }
    let requests_seconds: f64 = by_operation.values().map(|(_, seconds)| seconds).sum();
    let seconds = elapsed + requests_seconds;
    telemetry::record(
        TYPICAL_BUDGET,
        seconds.ceil() as usize,
        &format!(
            "{seconds:.1} s, rounded up: the publish process's measured elapsed {elapsed:.1} s, no governor hold in it, plus its {} requests, each at the median seconds this host recorded for its operation ({requests_seconds:.1} s); requests and seconds by operation: {}; 1 new ticket, 2 evidence comments and 2 re-estimates on a board of 2,138 issues, {HOSTED} of them naming this host",
            logged.len(),
            by_operation
                .iter()
                .map(|(operation, (requests, seconds))| {
                    format!("{operation}: {requests} requests, {seconds:.2} s")
                })
                .collect::<Vec<_>>()
                .join("; "),
        ),
    );
}

#[test]
fn a_request_of_an_operation_with_no_recorded_seconds_is_refused_by_its_name() {
    let refused = charge(&json!({"kind": "graphql", "operation": "reading the board"}))
        .expect_err("the table holds no such operation");
    assert!(refused.contains("`reading the board`"), "{refused}");
    let refused =
        charge(&json!({"kind": "rest", "method": "GET", "route": "/repos/{owner}/{repo}"}))
            .expect_err("nor such a route");
    assert!(refused.contains("`GET /repos/{owner}/{repo}`"), "{refused}");
    for (operation, recorded) in OPERATIONS["operations"].as_object().expect("the table") {
        assert!(
            recorded["seconds"]
                .as_f64()
                .is_some_and(|seconds| seconds > 0.0)
                && recorded["requests"]
                    .as_u64()
                    .is_some_and(|requests| requests > 0),
            "{operation} is charged what was recorded: {recorded}"
        );
    }
}

/// The world's verbs' settings, resolved as the binary resolves them there.
fn settings(world: &World) -> onefollowup::Settings {
    resolve(&Inputs {
        config_file: None,
        set: Vec::new(),
        destination: None,
        drafts_source: None,
        store: None,
        environment: world.environment(),
        working_directory: world.root.clone(),
        hostname: None,
    })
    .expect("the world's configuration resolves")
}

#[test]
fn after_others_really_spent_heavily_in_one_window_the_batch_holds_for_the_reserve_and_completes() {
    // The recorded batch's shape over local-md: two earlier tickets the evidence goes to.
    let mut world = World::new(&["followups"], HOST_CONFIG);
    let state = tempfile::tempdir().expect("a state home");
    world.variables.push((
        "XDG_STATE_HOME".to_owned(),
        state.path().display().to_string(),
    ));
    let mut targets = Vec::new();
    for at in 0..2 {
        let (id, root_cause) = (format!("earlier-{at}"), format!("earlier-cause-{at}"));
        let title = format!("widgets: the {root_cause} drops unicode");
        world.item(
            "followups",
            &id,
            &filed_item(
                &title,
                "nightly-2026-10-01",
                &root_cause,
                &json!({}),
                "medium",
            ),
            &filed_body(&format!("The {root_cause} drops unicode.")),
        );
        targets.push(Target {
            id,
            title,
            origin: "github.com/example/widgets".to_owned(),
            root_cause,
        });
    }
    stage(&mut world, &targets);

    // Other work took 75 points a minute of one GraphQL window through its whole hour, the hour
    // before this publish: 4,425 by its last reading. The publish then finds the next window
    // full and an hour from its reset, whose 4,000 above the floor that burn's reserve exceeds.
    let start = DateTime::from_timestamp(1_795_305_600, 0).expect("an instant");
    let heavy = start - chrono::Duration::hours(1);
    let state_dir = state.path().join("onefollowup/governor");
    replay(&state_dir, "local-md", (heavy, start), move |at, _| {
        let spent = (at - heavy).num_seconds().max(0) as u64 * 75 / 60;
        vec![
            Reading {
                resource: "graphql".to_owned(),
                limit: 5000,
                remaining: 5000 - spent.min(5000),
                resets_at: start,
            },
            core(at),
        ]
    });
    let clock = Arc::new(Doubled(Mutex::new(start)));
    let notices = Arc::new(Mutex::new(Vec::<String>::new()));
    let told = Arc::clone(&notices);
    let parts = Parts {
        clock: clock.clone(),
        readings: Some(Arc::new(Script {
            clock: Arc::clone(&clock),
            turn: Mutex::new(0),
            script: move |at: DateTime<Utc>, _| {
                vec![
                    Reading {
                        resource: "graphql".to_owned(),
                        limit: 5000,
                        remaining: 5000,
                        resets_at: start + chrono::Duration::hours(1),
                    },
                    core(at),
                ]
            },
        })),
        notices: Arc::new(move |line: &str| {
            told.lock().expect("the notices").push(line.to_owned())
        }),
    };
    let settings = settings(&world);
    let published = governor::with_parts(parts, || {
        onefollowup::api::publish(
            &settings,
            BatchArgs {
                batch: BATCH.to_owned(),
            },
        )
    })
    .expect("the publish completes");

    let published = serde_json::to_value(&published).expect("JSON");
    let outcomes = published["outcomes"].as_array().expect("outcomes");
    assert_eq!(outcomes.len(), 5, "{published}");
    assert!(
        outcomes.iter().all(
            |one| ["created", "written"].contains(&one["outcome"].as_str().unwrap_or_default())
        ),
        "the batch completed: {published}"
    );
    let waits = published["governor"]["waits"].as_array().expect("waits");
    assert!(
        waits
            .iter()
            .any(|wait| wait["reason"] == "reserve" && wait["resource"] == "graphql"),
        "held for the reserve: {published}"
    );
    let notices = notices.lock().expect("the notices").clone();
    let held = notices
        .iter()
        .find(|line| line.starts_with("onefollowup: holding requests to followups on graphql"))
        .unwrap_or_else(|| panic!("a hold line: {notices:?}"));
    assert!(
        held.contains("remaining 5000 of 5000, floor 1000"),
        "{held}"
    );
    let peak: f64 = held
        .split("/min mean, ")
        .nth(1)
        .and_then(|rest| rest.split("/min peak").next())
        .and_then(|figure| figure.parse().ok())
        .unwrap_or_else(|| panic!("a peak in {held}"));
    assert!(
        (peak - 75.0).abs() < 2.0,
        "the heavy window's own burn is the peak: {held}"
    );
}
