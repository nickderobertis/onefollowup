//! The workload `prepare-seconds-typical-batch` measures (`budgets.yaml`): one `onefollowup
//! prepare` of 13 drafts, each searching its title, up to 5 terms and up to 2 file names, routed
//! to the public GitHub board of 2,138 issues and a Linear team of 400 tickets (`real_workload`),
//! the store's cache on, with quota to spare.
//!
//! The figure is the built process's elapsed from spawn to exit plus its remote requests, each
//! at the recorded seconds of its kind — GitHub's from `recorded`, Linear's from
//! `loopback_linear` — those sent side by side counted once. Which were is observed, never
//! assumed: each loopback holds an answer for a [`PACE`]th of its charged seconds, so requests
//! overlap here as they would at the real boards, and the figure is the longest chain of
//! requests each received after the one before it was answered ([`longest_chain`]). A prepare
//! that searched its boards in turn would be charged the sum.
//!
//! Boards on one allowance take turns, so the gain is not theirs: the same batch over two
//! GitHub boards on one token is measured beside the figure, and reported unjudged.

use std::collections::BTreeMap;
use std::time::Instant;

use serde_json::Value;

use crate::loopback_boards::Board;
use crate::loopback_github::{LoopbackGitHub, Pricing, Shared};
use crate::loopback_linear::{Asked, LoopbackLinear};
use crate::prepare_cost::loopback_world;
use crate::progress_lines;
use crate::real_workload;
use crate::telemetry;
use crate::world::World;

/// The budget this journey measures.
const BUDGET: &str = "prepare-seconds-typical-batch";
const BATCH: &str = "nightly-2026-12-31";
/// The batch's drafts routed to the public GitHub board, and to the private one: of the 13, as
/// many public ones as send GitHub the 13 search requests this host's median batch did.
const PUBLIC: usize = 4;
const PRIVATE: usize = 9;
/// How many times as fast as the recorded seconds the loopbacks answer.
const PACE: f64 = 40.0;

/// One remote request as its loopback answered it.
struct Sent {
    board: &'static str,
    phase: &'static str,
    seconds: f64,
    began: Instant,
    ended: Instant,
}

/// The seconds of the longest chain of `sent`, each request of it received after the one
/// before it was answered: what they take end to end, those side by side counted once.
fn longest_chain(sent: &[Sent]) -> f64 {
    let mut order: Vec<&Sent> = sent.iter().collect();
    order.sort_by_key(|one| one.began);
    let mut finished: Vec<(Instant, f64)> = Vec::new();
    for one in order {
        let before = finished
            .iter()
            .filter(|(ended, _)| *ended <= one.began)
            .map(|(_, at)| *at)
            .fold(0.0, f64::max);
        finished.push((one.ended, before + one.seconds));
    }
    finished.iter().map(|(_, at)| *at).fold(0.0, f64::max)
}

/// What the GitHub loopback answered since its first `from` requests: on `board` for the board
/// whose project a search names, and the phase each belongs to.
fn github_sent(github: &LoopbackGitHub, boards: &[(&'static str, String)]) -> Vec<Sent> {
    let mut board = boards[0].0;
    github
        .charged()
        .iter()
        .map(|one| {
            // A search names its project; a read of its hits follows it, by issue ids.
            let text =
                one.searches.first().cloned().unwrap_or_else(|| {
                    one.variables["id0"].as_str().unwrap_or_default().to_owned()
                });
            if let Some((named, _)) = boards.iter().find(|(_, owner)| {
                text.contains(&format!("{owner}/")) || text.contains(&format!("I_{owner}_"))
            }) {
                board = named;
            }
            let phase = match one.document.as_str() {
                "rate_limit" => "quota reads",
                "ISSUE_DETAILS" if one.variables["comments"] == true => "kept-hit detail read",
                "SEARCH_BATCH" | "ISSUE_DETAILS" | "ISSUE" => "duplicate find",
                other => panic!("prepare sent GitHub a {other}"),
            };
            Sent {
                board,
                phase,
                seconds: one.seconds,
                began: one.began,
                ended: one.ended,
            }
        })
        .collect()
}

/// What of `elapsed` is the process's own: the loopbacks held a [`PACE`]th of `chain` inside it,
/// which the requests' own seconds already count.
fn own(elapsed: f64, chain: f64) -> f64 {
    (elapsed - chain / PACE).max(0.0)
}

/// Run `prepare` over `world`: its elapsed seconds, its stderr and what it printed.
fn timed(world: &World) -> (f64, String, Value) {
    let mut command =
        crate::isolated::command(crate::isolated::binary(), &world.root, world.environment());
    command.args(["prepare", "--batch", BATCH]);
    let started = Instant::now();
    let output = command.output().expect("the binary runs");
    let elapsed = started.elapsed().as_secs_f64();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "prepare: {stderr}");
    let printed = serde_json::from_slice(&output.stdout).expect("JSON");
    (elapsed, stderr, printed)
}

/// A token with quota to spare, which other work spends at 14.3 points a minute.
fn to_spare() -> Shared {
    let now = chrono::Utc::now().timestamp();
    Shared {
        windows: vec![(5000, now + 3600), (4800, now + 1800)],
        others_per_minute: 14.3,
    }
}

/// `sent` by phase and board: each one's requests and seconds.
fn by_phase(sent: &[Sent]) -> String {
    let mut held: BTreeMap<(&str, &str), (usize, f64)> = BTreeMap::new();
    for one in sent {
        let entry = held.entry((one.phase, one.board)).or_default();
        entry.0 += 1;
        entry.1 += one.seconds;
    }
    held.iter()
        .map(|((phase, board), (requests, seconds))| {
            format!("{phase} on {board}: {requests} requests, {seconds:.1} s")
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// The 13 drafts as `prepare` planned them: each searched its title, at most 5 terms and at
/// most 2 file names, and nothing waited for quota.
fn ordinary(printed: &Value, drafts: &[(String, bool)]) -> usize {
    assert_eq!(drafts.len(), 13);
    let mut searches = 0;
    for (id, _) in drafts {
        let queries = printed["duplicate_searches"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|search| search["input"] == id.as_str())
            .and_then(|search| search["queries"].as_array())
            .unwrap_or_else(|| panic!("{id}'s searches"));
        let of = |kind: &str| queries.iter().filter(|one| one["kind"] == kind).count();
        assert!(
            of("title") == 1 && (1..=5).contains(&of("term")) && of("file") <= 2,
            "{id}: {queries:?}"
        );
        searches += queries.len();
    }
    assert_eq!(
        printed["governor"]["waits"],
        serde_json::json!([]),
        "quota to spare"
    );
    searches
}

#[test]
fn an_ordinary_prepare_over_a_github_board_and_a_linear_team_records_its_seconds() {
    let (public, private): (Board, Board) = (
        real_workload::public_board(),
        real_workload::private_board(),
    );
    assert_eq!((public.issues.len(), private.issues.len()), (2138, 400));
    let github = LoopbackGitHub::sharing(
        &to_spare(),
        vec![public.clone()],
        Pricing::RecordedOrDearest,
    );
    let linear = LoopbackLinear::serving(private.clone());
    let (mut world, _state) = crate::side_by_side::mixed_world(&github, &linear);
    let drafts = real_workload::record_ordinary(&mut world, BATCH, PUBLIC, PRIVATE);
    github.pace(1.0 / PACE);
    linear.pace(1.0 / PACE);
    let (elapsed, stderr, printed) = timed(&world);
    let searches = ordinary(&printed, &drafts);

    assert!(
        linear
            .received()
            .iter()
            .any(|one| one.asked == Asked::Search && one.aliases > 1),
        "with the store's cache on, one request carries many searches of the team"
    );
    let mut sent = github_sent(
        &github,
        &[("GitHub", crate::prepare_cost::PUBLIC_OWNER.to_owned())],
    );
    sent.extend(linear.received().iter().map(|one| Sent {
        board: "Linear",
        phase: match one.asked {
            Asked::Search => "duplicate find",
            Asked::Detail => "kept-hit detail read",
        },
        seconds: one.seconds,
        began: one.began,
        ended: one.ended,
    }));
    assert!(
        sent.iter().all(|one| one.seconds > 0.0),
        "every request takes its board's time"
    );
    for (board, phase) in [
        ("GitHub", "duplicate find"),
        ("GitHub", "kept-hit detail read"),
        ("Linear", "duplicate find"),
        ("Linear", "kept-hit detail read"),
    ] {
        assert!(
            sent.iter()
                .any(|one| one.board == board && one.phase == phase),
            "{board} is asked for the {phase}"
        );
    }
    let said = progress_lines::phases("prepare", &stderr);
    assert_eq!(
        said.iter().map(|phase| phase.requests).sum::<u64>(),
        sent.len() as u64,
        "every request is in a phase: {stderr}"
    );
    let (chain, all) = (
        longest_chain(&sent),
        sent.iter().map(|one| one.seconds).sum::<f64>(),
    );
    assert!(
        chain < all,
        "the boards overlapped: {chain:.1} of {all:.1} s"
    );
    let own_seconds = own(elapsed, chain);
    let seconds = own_seconds + chain;
    telemetry::record(
        BUDGET,
        seconds.ceil() as usize,
        &format!(
            "{seconds:.1} s, rounded up: the process's measured elapsed {own_seconds:.1} s (less the {PACE:.0}th of its requests' seconds the loopbacks held inside it) plus {chain:.1} s of its {} requests, those sent side by side counted once ({all:.1} s one after another); by phase and board: {}; {PUBLIC} drafts routed to a public GitHub board of 2,138 issues and {PRIVATE} to a Linear team of 400 tickets, {searches} searches; GitHub's seconds as recorded for each request's binding, a Linear request's alone as measured on this host and a batched one's {:.0} s from onetaskgraph-linear's documentation rather than measured",
            sent.len(),
            by_phase(&sent),
            crate::loopback_linear::seconds_of(2),
        ),
    );

    // The same batch where both boards are GitHub's, on one token: they take turns.
    let github = LoopbackGitHub::sharing(
        &to_spare(),
        vec![public, private],
        Pricing::RecordedOrDearest,
    );
    let (mut world, _state) = loopback_world(&github);
    let drafts = real_workload::record_ordinary(&mut world, BATCH, PUBLIC, PRIVATE);
    github.pace(1.0 / PACE);
    let (elapsed, _, printed) = timed(&world);
    ordinary(&printed, &drafts);
    let sent = github_sent(
        &github,
        &[
            (
                "the public board",
                crate::prepare_cost::PUBLIC_OWNER.to_owned(),
            ),
            (
                "the private board",
                crate::prepare_cost::PRIVATE_OWNER.to_owned(),
            ),
        ],
    );
    let (chain, all) = (
        longest_chain(&sent),
        sent.iter().map(|one| one.seconds).sum::<f64>(),
    );
    assert!(
        (chain - all).abs() < 1e-6,
        "two boards on one token never have two requests in flight: {chain:.1} of {all:.1} s"
    );
    telemetry::record_breakdown(
        BUDGET,
        "two-github-boards-on-one-token",
        &format!(
            "{:.1} s for the same 13 drafts over two GitHub boards on one token, which take turns, so nothing of theirs is side by side: the process's {:.1} s plus its {} requests' {all:.1} s one after another; by phase and board: {}",
            own(elapsed, all) + all,
            own(elapsed, all),
            sent.len(),
            by_phase(&sent),
        ),
    );
}
