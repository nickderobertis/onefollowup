//! `prepare` over two boards. On different allowances — a GitHub Projects board and a Linear
//! team, each at its own loopback, the store's cache on — it searches them side by side and
//! reads their kept hits side by side, each board sent its own requests in order, and whichever
//! board answers first it finds the same duplicates, reads the same details and writes the same
//! batch state, task and result as one that searched them in turn. On one allowance — two
//! GitHub boards on one token — they take turns, never two requests in flight. A board that
//! fails is named, nothing is prepared, and the next `prepare` goes through.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use crate::duplicate_boards::{REPOSITORIES, origin};
use crate::loopback_boards::Board;
use crate::loopback_github::{Faults, LoopbackGitHub, Pricing, Quota};
use crate::loopback_linear::{Asked, LoopbackLinear, TEAM};
use crate::prepare_cost::{
    PRIVATE_REPOSITORIES, PUBLIC_OWNER, PUBLIC_WORDS, generated, loopback_world, private_board,
    private_origin, public_board,
};
use crate::progress_lines;
use crate::world::World;

const BATCH: &str = "nightly-2026-12-30";

/// How long a board holds an answer for the other before giving the wait up as lost, and every
/// wait after it: a prepare that searched in turn fails its journey rather than hangs it.
const PATIENCE: Duration = Duration::from_secs(20);

/// The public board of these journeys, and the private one: small, each carrying the words the
/// generated drafts search.
fn boards() -> (Board, Board) {
    let words: Vec<(&str, usize)> = PUBLIC_WORDS
        .iter()
        .map(|(word, many)| (*word, many * 300 / 2000))
        .collect();
    (
        public_board(300, 90, &words),
        private_board(120, 40, PUBLIC_WORDS),
    )
}

/// A loopback GitHub serving `boards` from a whole window.
fn github(boards: Vec<Board>) -> LoopbackGitHub {
    LoopbackGitHub::serving(
        Quota {
            remaining: 5000,
            reset: chrono::Utc::now().timestamp() + 3600,
            charge: 0,
        },
        boards,
        Pricing::Published,
    )
}

/// A world whose `followups` destination is the public board at `github`, routing every
/// `example-private` repository's ticket to `private-followups`, the team at `linear`, both
/// with the store's cache on: `(world, state home)`.
pub fn mixed_world(github: &LoopbackGitHub, linear: &LoopbackLinear) -> (World, tempfile::TempDir) {
    let (mut world, state) = loopback_world(github);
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
      owner: {PUBLIC_OWNER}
      project_number: 7
      endpoint: {github}
      token_env: LOOPBACK_TOKEN
    cache:
      enabled: true
    routes:
      - repositories: [\"github.com/example-private/*\"]
        to: private-followups
  private-followups:
    plugin: linear
    config:
      team: {TEAM}
      endpoint: {linear}
      api_key_env: LOOPBACK_LINEAR_KEY
      status_mapping: {{backlog: Backlog, done: Done, cancelled: Cancelled}}
    cache:
      enabled: true
",
            github = github.endpoint(),
            linear = linear.endpoint(),
        ),
    )
    .expect("the store");
    // A loopback team's key: it reaches nothing but this test's server.
    world
        .variables
        .push(("LOOPBACK_LINEAR_KEY".to_owned(), "loopback".to_owned()));
    (world, state)
}

/// Record `public` drafts about the public repositories and `private` about the private ones.
fn record(world: &mut World, public: usize, private: usize) {
    for at in 0..public + private {
        let repository = if at < public {
            origin(REPOSITORIES[at % REPOSITORIES.len()])
        } else {
            private_origin(PRIVATE_REPOSITORIES[at % PRIVATE_REPOSITORIES.len()])
        };
        let (repository, title, paths, body) = generated(at, &repository);
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        world.draft_in(BATCH, &repository, &title, &paths, &body);
    }
}

/// Which step of a prepare a GitHub document is: its find's rounds, or its kept hits' detail
/// read, the one that asks for comments.
fn is_detail(document: &str, variables: &Value) -> bool {
    document == "ISSUE_DETAILS" && variables["comments"] == true
}

/// Two boards that each answer the first request of a step only once the other has received
/// its own.
#[derive(Default)]
struct Meeting {
    arrived: Mutex<[[bool; 2]; 2]>,
    changed: Condvar,
    missed: AtomicBool,
}

impl Meeting {
    /// Board `who` received a request of step `step`: wait for the other's.
    fn arrive(&self, step: usize, who: usize) {
        let mut arrived = self.arrived.lock().expect("the meeting");
        arrived[step][who] = true;
        self.changed.notify_all();
        if self.missed.load(Ordering::SeqCst) {
            return;
        }
        // llmlint: ignore[tests_hold_no_nonfunctional_thresholds] no speed is judged: the case passes at the event, the other board's request arriving, however long that takes within a bound far past any real arrival; the bound only keeps a `prepare` that asks the boards in turn, whose second request can never come, from hanging the case.
        let (arrived, waited) = self
            .changed
            .wait_timeout_while(arrived, PATIENCE, |arrived| !arrived[step][1 - who])
            .expect("the meeting");
        drop(arrived);
        if waited.timed_out() {
            self.missed.store(true, Ordering::SeqCst);
        }
    }
}

#[test]
fn boards_on_different_allowances_are_searched_and_read_side_by_side_each_in_order() {
    let (public, private) = boards();
    let (github, linear) = (github(vec![public]), LoopbackLinear::serving(private));
    let (mut world, _state) = mixed_world(&github, &linear);
    record(&mut world, 6, 3);
    let meeting = Arc::new(Meeting::default());
    let met = Arc::clone(&meeting);
    github.before_each(Arc::new(move |document, variables| {
        met.arrive(usize::from(is_detail(document, variables)), 0);
    }));
    let met = Arc::clone(&meeting);
    linear.before_each(Arc::new(move |asked, _| {
        met.arrive(usize::from(asked == Asked::Detail), 1);
    }));

    let output = world.run(&["prepare", "--batch", BATCH], "");
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "{stderr}");
    assert!(
        !meeting.missed.load(Ordering::SeqCst),
        "each board's search, and each board's detail read, was in flight with the other's: {stderr}"
    );
    assert_eq!(
        (github.flight.most(), linear.flight.most()),
        (1, 1),
        "one request at a time to each board"
    );
    // The phase lines tell it too: the two finds overlap, and the one detail read counts both
    // boards' requests.
    let said = progress_lines::phases("prepare", &stderr);
    let named = |name: &str| {
        said.iter()
            .find(|phase| phase.name == name)
            .unwrap_or_else(|| panic!("the phase {name}: {stderr}"))
    };
    let (one, other) = (
        named("duplicate find on followups"),
        named("duplicate find on private-followups"),
    );
    assert!(one.overlaps(other), "{stderr}");
    let searched = linear
        .received()
        .iter()
        .filter(|one| one.asked == Asked::Search)
        .count() as u64;
    assert_eq!(other.requests, searched, "{stderr}");
    let detailed = github
        .received()
        .iter()
        .filter(|one| {
            is_detail(
                &crate::loopback_boards::name_of(&one.document),
                &one.variables,
            )
        })
        .count()
        + linear.received().len()
        - searched as usize;
    assert_eq!(
        named("kept-hit detail read").requests,
        detailed as u64,
        "{stderr}"
    );
}

/// What one `prepare` left: its result but what its pacing read, the batch state, the task, and
/// each board's requests in the order it received them.
#[derive(Debug, PartialEq)]
struct Left {
    printed: Value,
    state: Value,
    task: String,
    github: Vec<(String, Value)>,
    linear: Vec<(String, Value)>,
}

/// Run `prepare` and answer what it left.
fn prepared(world: &mut World, github: &LoopbackGitHub, linear: &LoopbackLinear) -> Left {
    let (asked, queried) = (github.received().len(), linear.received().len());
    let mut printed = world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let task = std::fs::read_to_string(printed["task_template"].as_str().expect("the task"))
        .expect("the task");
    // How often the governor read its allowance is its clock's business, not the boards'.
    printed
        .as_object_mut()
        .expect("an object")
        .remove("quota_reads");
    let state = std::fs::read_to_string(world.work().join(format!("state/{BATCH}.json")))
        .expect("the batch state");
    Left {
        printed,
        state: serde_json::from_str(&state).expect("JSON"),
        task,
        github: github.received()[asked..]
            .iter()
            .map(|one| (one.document.clone(), one.variables.clone()))
            .collect(),
        linear: linear.received()[queried..]
            .iter()
            .map(|one| (one.document.clone(), one.variables.clone()))
            .collect(),
    }
}

#[test]
fn whichever_board_answers_first_the_result_is_that_of_searching_them_in_turn() {
    let (public, private) = boards();
    let (github, linear) = (github(vec![public]), LoopbackLinear::serving(private));
    let (mut world, _state) = mixed_world(&github, &linear);
    record(&mut world, 6, 3);
    // How many requests each board's find and detail read take, and a batch every later pass
    // continues.
    prepared(&mut world, &github, &linear);
    let finds = github
        .received()
        .iter()
        .take_while(|one| {
            !is_detail(
                &crate::loopback_boards::name_of(&one.document),
                &one.variables,
            )
        })
        .count();
    let all = github.received().len();
    let searches = linear
        .received()
        .iter()
        .filter(|one| one.asked == Asked::Search)
        .count();
    let both = linear.received().len();
    assert!(
        finds > 1 && all > finds && searches > 0 && both > searches,
        "each board is searched, then read: {finds} of {all}, {searches} of {both}"
    );
    let late = Arc::new(AtomicBool::new(false));
    let waits = |flight: &Arc<crate::loopback_wire::Flight>, wanted: usize| {
        let (flight, late) = (Arc::clone(flight), Arc::clone(&late));
        let wanted = flight.landed() + wanted;
        move || {
            if !late.load(Ordering::SeqCst) && !flight.wait_for(wanted, PATIENCE) {
                late.store(true, Ordering::SeqCst);
            }
        }
    };

    // In turn: the team answers a step only once the board has answered the whole of it.
    github.before_each(Arc::new(|_, _| {}));
    let (searched, read) = (waits(&github.flight, finds), waits(&github.flight, all));
    linear.before_each(Arc::new(move |asked, _| match asked {
        Asked::Search => searched(),
        Asked::Detail => read(),
    }));
    let in_turn = prepared(&mut world, &github, &linear);

    // The other way round: the board answers a step only once the team has.
    linear.before_each(Arc::new(|_, _| {}));
    let (searched, read) = (waits(&linear.flight, searches), waits(&linear.flight, both));
    github.before_each(Arc::new(move |document, variables| {
        if is_detail(document, variables) {
            read();
        } else {
            searched();
        }
    }));
    let reversed = prepared(&mut world, &github, &linear);

    // And each as it comes.
    github.before_each(Arc::new(|_, _| {}));
    let free = prepared(&mut world, &github, &linear);
    assert!(
        !late.load(Ordering::SeqCst),
        "each order was the one it is named for"
    );
    assert_eq!(reversed, in_turn, "the team first");
    assert_eq!(free, in_turn, "side by side");

    // Both boards are in it: candidates from each, and each board's comments read.
    let reads = in_turn.state["reads"].as_array().expect("the reads");
    for board in ["followups:", "private-followups:"] {
        assert!(
            in_turn.printed["duplicate_searches"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|search| search["candidates"].as_array().into_iter().flatten())
                .any(|one| one["item"].as_str().is_some_and(|id| id.starts_with(board))),
            "a candidate on {board}"
        );
        assert!(
            reads.iter().any(|read| {
                read["item"]["id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with(board))
                    && read["comments"].is_array()
            }),
            "a commented read on {board}"
        );
    }
    assert!(
        reads
            .iter()
            .any(|read| read["comments"][0]["author"] == json!("alice")),
        "a comment the team holds"
    );
}

#[test]
fn two_boards_on_one_allowance_take_turns_with_never_two_requests_in_flight() {
    let (public, private) = boards();
    let github = github(vec![public, private]);
    let (mut world, _state) = loopback_world(&github);
    record(&mut world, 6, 3);
    // Each answer is held long enough for another request to arrive beside it.
    github.before_each(Arc::new(|_, _| {
        std::thread::sleep(Duration::from_millis(15));
    }));
    let output = world.run(&["prepare", "--batch", BATCH], "");
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "{stderr}");
    assert_eq!(
        github.flight.most(),
        1,
        "two metered requests were in flight on one token"
    );
    let said = progress_lines::phases("prepare", &stderr);
    let finds: Vec<_> = said
        .iter()
        .filter(|phase| phase.name.starts_with("duplicate find on "))
        .collect();
    assert_eq!(finds.len(), 2, "{stderr}");
    assert!(
        finds[0].requests > 0 && finds[1].requests > 0 && !finds[0].overlaps(finds[1]),
        "one board's find ends before the other's begins: {stderr}"
    );
}

#[test]
fn a_board_that_fails_is_named_and_the_next_prepare_goes_through() {
    let (public, private) = boards();
    let (github, linear) = (github(vec![public]), LoopbackLinear::serving(private));
    let (mut world, _state) = mixed_world(&github, &linear);
    record(&mut world, 2, 2);
    let nothing_prepared = |world: &World| {
        assert!(
            !world.work().join(format!("state/{BATCH}.json")).exists(),
            "a prepare that could not look for duplicates leaves no batch to check"
        );
    };

    for (step, asked) in [("a search", Asked::Search), ("a read", Asked::Detail)] {
        linear.refuse(Some(asked));
        let refused = world.fails(1, &["prepare", "--batch", BATCH], "");
        assert!(
            refused.contains(&format!("the store refused {step} on private-followups: ")),
            "{refused}"
        );
        assert!(
            !refused.contains(&format!("the store refused {step} on followups")),
            "{refused}"
        );
        // The board beside it was still asked its own, and its phase still says what it took.
        progress_lines::phases("prepare", &refused);
        nothing_prepared(&world);
    }
    linear.refuse(None);

    github.set_faults(Faults {
        refuse_reads: true,
        ..Faults::default()
    });
    let refused = world.fails(1, &["prepare", "--batch", BATCH], "");
    assert!(
        refused.contains("the store refused a search on followups: "),
        "{refused}"
    );
    nothing_prepared(&world);

    github.set_faults(Faults::default());
    let prepared = world.ok("prepare", &["prepare", "--batch", BATCH], "");
    assert_eq!(prepared["drafts"], 4, "{prepared}");
}
