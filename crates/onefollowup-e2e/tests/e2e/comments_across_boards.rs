//! The comment pass across boards, driving the built binary: a destination routing one
//! repository's tickets to a board of their own, and a board named in `ticket_sources` a person
//! moved a ticket to. Every comment-pass verb takes an item of any listed board, `comments
//! answer` answers and settles a person's comment on a routed ticket and on the moved one, a
//! ticket of the routed board no follow-up record marks is never gathered, and a
//! `ticket_sources` naming a source the store does not declare is refused at load.
//!
//! Over two loopback GitHub boards, the same pass records into the budget telemetry the GitHub
//! points the routed board — the one board beyond the first — adds, which the report gives in
//! `comment-pass-graphql-points`' detail, unjudged.

use serde_json::{Value, json};

use crate::answering::{account, launches, quoted, response};
use crate::comment_boards::{
    CONFIG, NUMBER, OWNER, THIS_HOST, ago, board, commented, mark, post, replies as replied,
    ticket, world as github_world,
};
use crate::comment_budgets::PASS;
use crate::groom::across_boards::{FILED_BY, HOST, LAUNCH, answering_agent, filed};
use crate::groom::world::{Runner as _, World};
use crate::grooming::Binary;
use crate::loopback_comments::Ledger;
use crate::loopback_github::LoopbackGitHub;
use crate::telemetry;

const WIDGETS: &str = "github.com/example/widgets";
const LEDGER: &str = "github.com/example/ledger";

/// The world: `LEDGER`'s tickets routed to `routed`, `accepted` named in `ticket_sources`, the
/// answering agent [`answering_agent`] launched per batch.
fn world() -> World {
    let world = World::new();
    world.boards(
        "    routes:\n      - repositories: [\"github.com/example/ledger\"]\n        to: routed\n",
        "  routed:\n    plugin: local-md\n    config:\n      root: routed-root\n  accepted:\n    plugin: local-md\n    config:\n      root: accepted-root\n",
        &format!("host_label: {HOST}\nticket_sources: [accepted]\n{LAUNCH}"),
    );
    answering_agent(&world, None);
    world
}

/// The comments a gathering selected, as `(item, comment)`.
fn selected(gathered: &Value) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = gathered["selection"]
        .as_object()
        .expect("a selection")
        .values()
        .flat_map(|comments| comments.as_array().expect("comments").iter())
        .map(|one| {
            (
                one["item"].as_str().expect("an item").to_owned(),
                one["comment"].as_str().expect("a comment").to_owned(),
            )
        })
        .collect();
    all.sort();
    all
}

/// How many of the item `item`'s comments are a reply onefollowup's marker closes.
fn replies(world: &World, item: &str) -> usize {
    world
        .comments_of(item)
        .into_iter()
        .filter(|body| body.contains("kind=\"reply\""))
        .count()
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one item's pass verb by verb, then a whole pass over three boards"
)]
fn the_comment_pass_answers_routed_and_moved_tickets_on_their_own_boards() {
    let world = world();
    for (item, repository, cause) in [
        ("routed:r-filed", LEDGER, "the-close-double-counts"),
        ("accepted:a-moved", WIDGETS, "the-export-drops-unicode"),
        ("followups:d-filed", WIDGETS, "the-toolbar-flickers"),
    ] {
        filed(
            &world,
            item,
            "backlog",
            repository,
            cause,
            "A ticket a follow-up batch filed.",
        );
    }
    world.board_ticket(
        "routed",
        "r-person",
        "ledger: a person's own ticket",
        "backlog",
        &[LEDGER],
        "Filed by hand; no follow-up record.",
        None,
    );

    // One routed item's pass, verb by verb.
    world.comment_on(
        "routed:r-filed",
        "20261101T100000Z-1",
        "2026-11-01T10:00:00Z",
        "Does the close still double-count?",
    );
    let gathered = world.json(
        &Binary,
        0,
        &["comments", "gather", "--item", "routed:r-filed"],
    );
    assert_eq!(
        selected(&gathered),
        [("routed:r-filed".to_owned(), "20261101T100000Z-1".to_owned())],
        "{gathered:#}"
    );
    let snapshot = gathered["snapshot"]
        .as_str()
        .expect("a snapshot")
        .to_owned();
    let launches = world.json(
        &Binary,
        0,
        &["comments", "launches", "--snapshot", &snapshot],
    );
    let launch = &launches["launches"][0];
    assert_eq!(launch["batch"], FILED_BY, "{launches:#}");
    let feedback = launch["feedback"]
        .as_str()
        .expect("a feedback file")
        .to_owned();
    // Through `sh`, as the binary starts a `#!` script: Windows runs no script by itself.
    let script = crate::groom::world::shell_path(&world.root.join("bin/answer-batch"));
    let ran = crate::isolated::command("sh", &world.root, world.environment())
        .args([
            script.as_str(),
            FILED_BY,
            feedback.as_str(),
            snapshot.as_str(),
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .expect("the answering agent runs");
    assert!(ran.status.success(), "{ran:?}");
    let checked = world.json(&Binary, 0, &["comments", "check", "--feedback", &feedback]);
    assert_eq!(checked["sound"], true, "{checked:#}");
    let settled = world.json(&Binary, 0, &["comments", "settle", "--snapshot", &snapshot]);
    assert_eq!(settled["settled"][0]["verified"], 1, "{settled:#}");
    assert_eq!(replies(&world, "routed:r-filed"), 1);

    // An item of no listed board is refused, naming the boards listed.
    let refused = Binary.run(&world, &["comments", "gather", "--item", "drafts:x"]);
    assert_ne!(refused.code, 0, "{refused:?}");
    assert!(
        refused.stderr.contains("nor any board it lists")
            && refused.stderr.contains("routed")
            && refused.stderr.contains("accepted"),
        "{}",
        refused.stderr
    );

    // A whole pass over the three boards: the routed and the moved ticket's comments answered
    // and settled, the person's own ticket never gathered.
    for (item, comment) in [
        ("routed:r-filed", "20261102T100000Z-1"),
        ("accepted:a-moved", "20261102T101000Z-1"),
        ("routed:r-person", "20261102T102000Z-1"),
    ] {
        world.comment_on(
            item,
            comment,
            "2026-11-02T10:00:00Z",
            "Is this still happening on 2.3?",
        );
    }
    let dry = world.json(&Binary, 0, &["comments", "gather", "--dry-run"]);
    let listed = selected(&dry);
    assert!(
        listed.contains(&("routed:r-filed".to_owned(), "20261102T100000Z-1".to_owned()))
            && listed.contains(&(
                "accepted:a-moved".to_owned(),
                "20261102T101000Z-1".to_owned()
            )),
        "{dry:#}"
    );
    assert!(
        listed.iter().all(|(item, _)| item != "routed:r-person"),
        "a ticket no follow-up record marks is not gathered: {dry:#}"
    );
    let answered = world.json(&Binary, 0, &["comments", "answer"]);
    assert_eq!(
        answered["failed"].as_array().map_or(0, Vec::len),
        0,
        "{answered:#}"
    );
    let settled = answered["settled"]["settled"].as_array().expect("settled");
    assert_eq!(settled.len(), 1, "one batch owns both: {answered:#}");
    assert!(
        settled[0]["verified"].as_u64().expect("verified") >= 2,
        "{answered:#}"
    );
    assert_eq!(replies(&world, "routed:r-filed"), 2);
    assert_eq!(replies(&world, "accepted:a-moved"), 1);
    assert_eq!(replies(&world, "routed:r-person"), 0);
    let again = world.json(&Binary, 0, &["comments", "gather", "--dry-run"]);
    assert_eq!(again["selected"], json!({}), "{again:#}");

    // A `ticket_sources` naming a source the store does not declare is refused at load.
    std::fs::write(
        world.root.join("onefollowup.yaml"),
        format!("host_label: {HOST}\nticket_sources: [accepted, nowhere]\n{LAUNCH}"),
    )
    .expect("the configuration");
    let refused = Binary.run(&world, &["comments", "gather", "--dry-run"]);
    assert_ne!(refused.code, 0, "{refused:?}");
    assert!(
        refused.stderr.contains("ticket_sources") && refused.stderr.contains("nowhere"),
        "{}",
        refused.stderr
    );
}

/// The routed board's project number and issues repository on its own loopback.
const ROUTED_NUMBER: u64 = 8;
const ROUTED_ISSUES: &str = "example/ledger";

/// The batch owning both boards' tickets in the measured pass.
const OWNER_BATCH: &str = "nightly-2026-11-03";

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "two loopback boards, one pass over both, then what the second one charged"
)]
fn each_board_beyond_the_first_records_the_graphql_points_it_adds() {
    let mut first = ticket(
        1,
        "the-save-loses-size",
        THIS_HOST,
        &[OWNER_BATCH],
        ago(2000),
    );
    let on_first = commented(&mut first, "person-1", ago(30), "Is this still seen?");
    let destination = LoopbackGitHub::commenting(board(vec![first]));
    let mut second = ticket(
        1,
        "the-close-double-counts",
        THIS_HOST,
        &[OWNER_BATCH],
        ago(2000),
    );
    let on_second = commented(&mut second, "person-2", ago(30), "Is this still seen?");
    let mut ledger = Ledger::new(OWNER, ROUTED_NUMBER, ROUTED_ISSUES);
    ledger.items = vec![second];
    let routed = LoopbackGitHub::commenting(ledger);
    let (mut world, _state) = github_world(&destination, CONFIG);
    let store = world.root.join("onetaskgraph.yaml");
    let declared = std::fs::read_to_string(&store).expect("the store");
    let followups = format!("    config:\n      owner: {OWNER}\n      project_number: {NUMBER}\n");
    assert!(declared.contains(&followups), "{declared}");
    let declared = declared.replacen(
        &followups,
        &format!(
            "    routes:\n      - repositories: [\"github.com/{ROUTED_ISSUES}\"]\n        to: routed\n{followups}"
        ),
        1,
    );
    std::fs::write(
        &store,
        format!(
            "{declared}  routed:
    plugin: github-projects
    config:
      owner: {OWNER}
      project_number: {ROUTED_NUMBER}
      endpoint: {endpoint}
      token_env: LOOPBACK_TOKEN
      repository: {ROUTED_ISSUES}
      priority_mapping: {{}}
      metadata_fields:
        - {{field: Host, key: orchestrator.follow-up, path: [host]}}
        - {{field: Owning runs, key: orchestrator.follow-up, path: [owning_runs]}}
      pacing:
        min_mutation_interval_ms: 0
",
            endpoint = routed.endpoint()
        ),
    )
    .expect("the store");
    mark(&world, ago(120));
    let spelled = ago(120).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    std::fs::write(
        world.work().join("feedback/.watermark-routed.json"),
        json!({"schema": 1, "board": "routed", "since": spelled, "queried_at": spelled})
            .to_string(),
    )
    .expect("the routed board's watermark");

    let gathered = world.ok("gather", &["comments", "gather"], "");
    let gathering = routed.charged().len();
    assert_eq!(
        gathered["selected"],
        json!({OWNER_BATCH: 2}),
        "one comment on each board: {gathered}"
    );
    let snapshot = gathered["snapshot"]
        .as_str()
        .expect("a snapshot")
        .to_owned();
    for (batch, feedback) in launches(&world.ok(
        "launches",
        &["comments", "launches", "--snapshot", &snapshot],
        "",
    )) {
        let mut responses = Vec::new();
        for one in quoted(&feedback) {
            let (on, issue) = one.issue.split_once(':').expect("a qualified id");
            let github = if on == "routed" {
                &routed
            } else {
                &destination
            };
            let reply = post(
                github,
                issue,
                &format!(
                    "{}\n\nThe ticket stands as written.\n\n{}",
                    one.opening, one.does_not_confirm
                ),
            );
            responses.push(response(&one, &reply, "does-not-confirm", "Read it."));
        }
        account(&feedback, &batch, &responses);
    }
    let answering = routed.charged().len();
    let settled = world.ok(
        "settle",
        &["comments", "settle", "--snapshot", &snapshot],
        "",
    );
    let verified: u64 = settled["settled"]
        .as_array()
        .expect("settled")
        .iter()
        .map(|launch| launch["verified"].as_u64().unwrap_or_default())
        .sum();
    assert_eq!(verified, 2, "{settled}");
    assert_eq!(replied(&destination.ledger(), "I_1", &on_first), 1);
    assert_eq!(replied(&routed.ledger(), "I_1", &on_second), 1);

    // What the routed board charged the pass, its answering agent's reply left out.
    let charged = routed.charged();
    let points = |from: usize, to: usize| -> (usize, u64) {
        let requests: Vec<_> = charged[from..to]
            .iter()
            .filter(|one| one.document != "rate_limit")
            .collect();
        (requests.len(), requests.iter().map(|one| one.points).sum())
    };
    let (gather_requests, gather_points) = points(0, gathering);
    let (settle_requests, settle_points) = points(answering, charged.len());
    assert!(gather_points > 0, "the routed board is listed and read");
    telemetry::record_breakdown(
        PASS,
        "comments-across-boards",
        &format!(
            "GitHub points the one board beyond the first adds to a pass answering one comment on \
             each of two boards: {} in all — gathering {gather_points} over {gather_requests} \
             requests, settling {settle_points} over {settle_requests}",
            gather_points + settle_points
        ),
    );
}
