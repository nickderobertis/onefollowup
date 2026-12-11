//! The comment pass across boards, driving the built binary: a destination routing one
//! repository's tickets to a board of their own, and a board named in `ticket_sources` a person
//! moved a ticket to. Every comment-pass verb takes an item of any listed board, `comments
//! answer` answers and settles a person's comment on a routed ticket and on the moved one, a
//! ticket of the routed board no follow-up record marks is never gathered, and a
//! `ticket_sources` naming a source the store does not declare is refused at load.

use serde_json::{Value, json};

use crate::groom::across_boards::{FILED_BY, HOST, LAUNCH, answering_agent, filed};
use crate::groom::world::{Runner as _, World};
use crate::grooming::Binary;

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
    let ran = crate::isolated::command(
        world.root.join("bin/answer-batch"),
        &world.root,
        world.environment(),
    )
    .args([FILED_BY, feedback.as_str(), snapshot.as_str()])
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
