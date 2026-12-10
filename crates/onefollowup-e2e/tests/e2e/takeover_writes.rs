//! Every write path held to the board's ownership fields, through onetaskgraph's real GitHub
//! Projects source at the loopback GitHub: publish's bound copy, a re-estimate, and a comment
//! pass's settle.
//!
//! A ticket a person reassigned to this host while its record names another host, a person's
//! comment on it still unanswered, is under takeover: each of the three is withheld into
//! `pending.json`, "awaiting the takeover", and the record keeps the other host; a later
//! batch's evidence comment on it is no such write, and lands meanwhile. The next
//! ordinary pass lists it as taken over and answers the comment; once a verified reply does,
//! the record carries the Host field's host and the Owning runs field's lines, and the withheld
//! publish writes go out on the next `publish` and land. Where the takeover's comment is an
//! older one behind the watermark and its batch's launch fails on the first pass, it is named
//! unanswered, the three writes still wait, and the next ordinary pass, with no `--since`,
//! considers it again and answers it before the takeover ends.
//!
//! A ticket of this host whose Owning runs field a person edited carries the field's lines into
//! its record on each of the three paths, and the field keeps the person's text: none of them
//! writes it.

use serde_json::{Value, json};

use crate::answering::pending;
use crate::comment_boards::{
    CONFIG, FIX, OTHER_HOST, THIS_HOST, ago, board, commented, mark, pass, selected, ticket, world,
};
use crate::loopback_comments::{Item, Ledger, body, lines};
use crate::loopback_github::LoopbackGitHub;
use crate::world::{Ticket, World, answer};

/// The batch that files the ticket, and re-copies it on its re-dispatch.
const P: &str = "nightly-2026-11-20";
/// A later batch whose draft recurs as the ticket: an evidence comment and a re-estimate.
const Q: &str = "nightly-2026-11-22";
/// Batches a person adds to the ticket's Owning runs field.
const B: &str = "nightly-2026-11-05";
const C: &str = "nightly-2026-11-06";

const SLUG: &str = "layout-save-reads-size-twice";
const TITLE: &str = "a layout save reads one window size";
/// The ticket `P` files: the board's second issue, after `P`'s project issue.
const ISSUE: &str = "I_2";
const ITEM: &str = "followups:I_2";
/// What `P`'s re-dispatch adds to the ticket's evidence.
const AGAIN: &str = "Seen again on the next run.";

/// `P`'s project issue on the board, its origin field naming the drafts project: a copy files
/// `P`'s ticket under it, as onetaskgraph's `CopyScope::Tasks` does.
fn project() -> Item {
    let mut project = ticket(1, "unused", THIS_HOST, &[P], ago(900));
    project.title = P.to_owned();
    project.body = format!(
        "\n\n<!-- onetaskgraph.metadata\n{}\n-->",
        json!({"onetaskgraph.item_kind": "project"})
    );
    project.host = None;
    project.runs = None;
    project.origin = Some(format!("drafts:{P}"));
    project
}

/// A world whose batch `P` filed its ticket on the loopback board as `I_2`, published and
/// settled; the watermark two hours back. Answers the board, the world, its state home, and
/// `P`'s draft.
fn filed() -> (LoopbackGitHub, World, tempfile::TempDir, String) {
    let github = LoopbackGitHub::commenting(board(vec![project()]));
    let (mut world, state) = world(&github, CONFIG);
    mark(&world, ago(120));
    let draft = world.draft(P, TITLE, &["src/layout.rs"], "Lost.\n");
    world.ok("prepare", &["prepare", "--batch", P], "");
    world.ticket(P, &Ticket::new(SLUG, TITLE, &[&draft]));
    world.ok("agent", &["ticket", "copy", "--batch", P, SLUG], "");
    world.answer(
        P,
        &[answer(&draft, "root-cause", "filed", &[SLUG], "Verified.")],
    );
    let checked = world.ok("check", &["check", "--batch", P], "");
    assert_eq!(checked["sound"], true, "{checked}");
    let published = world.ok("publish", &["publish", "--batch", P], "");
    assert_eq!(
        published["outcomes"],
        json!([{"index": 0, "op": "copy", "item": ITEM, "outcome": "created"}]),
        "{published}"
    );
    world.ok("settle", &["settle", "--batch", P], "");
    let ledger = github.ledger();
    let filed = ledger.item(ISSUE);
    assert_eq!(filed.host.as_deref(), Some(THIS_HOST));
    assert_eq!(filed.runs.as_deref(), Some(P));
    (github, world, state, draft)
}

/// `P` re-dispatched: its ticket's evidence grown, re-copied to its bound item, checked.
fn recopied(world: &mut World, draft: &str) {
    world.ok("prepare", &["prepare", "--batch", P, "--unanswered"], "");
    let mut again = Ticket::new(SLUG, TITLE, &[draft]);
    again.evidence.push_str(&format!(" {AGAIN}"));
    world.ticket(P, &again);
    world.ok("agent", &["ticket", "copy", "--batch", P, SLUG], "");
    let checked = world.ok("check", &["check", "--batch", P], "");
    assert_eq!(checked["sound"], true, "{checked}");
}

/// `Q`'s draft recurring as the ticket: its evidence comment and its re-estimate, checked.
fn recurred(world: &mut World) {
    let draft = world.draft(Q, TITLE, &["src/layout.rs"], "Seen again.\n");
    world.ok("prepare", &["prepare", "--batch", Q], "");
    world.ok(
        "agent",
        &[
            "ticket",
            "comment",
            "--batch",
            Q,
            "--item",
            ITEM,
            "--root-cause",
            SLUG,
        ],
        "Host build-host-1: the layout save read one window size again.\n",
    );
    world.ok("agent", &["ticket", "re-estimate", "--batch", Q, ITEM], "");
    world.answer(
        Q,
        &[answer(
            &draft,
            "root-cause",
            "filed",
            &[SLUG],
            "Evidence on the item.",
        )],
    );
    let checked = world.ok("check", &["check", "--batch", Q], "");
    assert_eq!(checked["sound"], true, "{checked}");
}

/// The host the ticket's record names.
fn record_host(ledger: &Ledger) -> String {
    ledger.item(ISSUE).record()["host"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// The batches the ticket's record names as its owners.
fn record_runs(ledger: &Ledger) -> Value {
    ledger.item(ISSUE).record()["owning_runs"].clone()
}

/// The board writes to the ticket after the first `from`, comments aside, by what they wrote.
fn written_since(ledger: &Ledger, from: usize) -> Vec<String> {
    ledger.writes[from..]
        .iter()
        .filter(|write| write.issue == ISSUE && write.what != "comment")
        .map(|write| write.what.clone())
        .collect()
}

/// Each outcome `printed` records for the ticket's item, by its op.
fn outcomes(printed: &Value) -> Vec<(String, String)> {
    printed["outcomes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|one| one["item"] == ITEM)
        .map(|one| {
            (
                one["op"].as_str().unwrap_or_default().to_owned(),
                one["outcome"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

/// The `pending.json` entries naming the ticket's item for `batch`.
fn withheld(world: &World, batch: &str) -> Vec<Value> {
    pending(world)
        .into_iter()
        // `pending.json` spells the batch `run`.
        .filter(|entry| entry["item"] == ITEM && entry["run"] == batch)
        .collect()
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one takeover, from its start to its end"
)]
fn every_write_to_a_ticket_under_takeover_waits_until_its_comments_are_answered() {
    let (github, mut world, _state, draft) = filed();
    let earlier = github.edit_ledger(|ledger| {
        commented(
            ledger.item_mut(ISSUE),
            "alice",
            ago(60),
            "Does every layout lose its size?",
        )
    });

    // An earlier pass's agent changes the ticket. Before its settle, the ticket is taken over:
    // build-host-2 had taken it (its record names that host), a person reassigns its Host field
    // here and comments on it.
    let mut unanswered = String::new();
    let (gathered, settled, _) = pass(&mut world, &github, &[ITEM.to_owned()], |github| {
        github.edit_ledger(|ledger| {
            let item = ledger.item_mut(ISSUE);
            let mut record = item.record();
            record["host"] = json!(OTHER_HOST);
            item.body = body(item.visible(), &record);
            unanswered = commented(item, "bob", ago(1), "Is this still happening after 2.4?");
        });
    });
    assert_eq!(selected(&gathered, P), [earlier.as_str()], "{gathered}");
    let from = github.ledger().writes.len();
    assert_eq!(settled["settled"][0]["writes"], 0, "{settled}");
    let entries = withheld(&world, P);
    assert!(
        entries.iter().any(|entry| entry["error"]
            .as_str()
            .is_some_and(|error| error.contains("is awaiting the takeover"))),
        "the earlier snapshot's settle withholds its change: {entries:?} {settled}"
    );

    // P's re-dispatch re-copies the ticket to its bound item; Q re-estimates it.
    recopied(&mut world, &draft);
    let copied = world.ok("publish", &["publish", "--batch", P], "");
    assert_eq!(
        outcomes(&copied),
        [("copy".to_owned(), "awaiting-takeover".to_owned())],
        "{copied}"
    );
    recurred(&mut world);
    let estimated = world.ok("publish", &["publish", "--batch", Q], "");
    assert!(
        outcomes(&estimated).contains(&("re-estimate".to_owned(), "awaiting-takeover".to_owned())),
        "{estimated}"
    );
    // Q's evidence comment is no write the takeover waits for: it lands now.
    assert!(
        outcomes(&estimated).contains(&("comment".to_owned(), "written".to_owned())),
        "{estimated}"
    );
    for batch in [P, Q] {
        let entries = withheld(&world, batch);
        assert!(
            entries.iter().any(|entry| entry["error"]
                .as_str()
                .is_some_and(|error| error.contains("is awaiting the takeover"))),
            "{batch}'s write is named in pending.json: {:?}",
            pending(&world)
        );
    }
    let ledger = github.ledger();
    assert_eq!(
        record_host(&ledger),
        OTHER_HOST,
        "the record keeps its host"
    );
    assert_eq!(
        written_since(&ledger, from),
        Vec::<String>::new(),
        "nothing is written to a ticket under takeover"
    );
    assert!(!ledger.item(ISSUE).visible().contains(AGAIN));

    // The next ordinary pass lists it as taken over and answers the person's comment.
    let (gathered, settled, _) = pass(&mut world, &github, &[], |_| {});
    assert_eq!(gathered["takeovers"], json!([ITEM]), "{gathered}");
    assert!(
        selected(&gathered, P).contains(&unanswered),
        "the comment the takeover waits on is answered: {gathered}"
    );
    assert!(
        settled["settled"][0]["verified"].as_u64() >= Some(1),
        "{settled}"
    );
    let ledger = github.ledger();
    assert_eq!(
        record_host(&ledger),
        THIS_HOST,
        "the record carries the Host field's host"
    );
    assert_eq!(
        record_runs(&ledger),
        json!([P]),
        "and the Owning runs field's lines"
    );

    // The withheld publish writes go out on the next publish, and land. `Q`'s first: its
    // re-estimate carries the content its prepare read, and the loopback's items all changed
    // within GitHub's minute, so no version holds a write to them as one would hours into a
    // real takeover.
    for batch in [Q, P] {
        let published = world.ok("publish", &["publish", "--batch", batch], "");
        assert!(
            outcomes(&published)
                .iter()
                .all(|(_, outcome)| outcome != "awaiting-takeover"),
            "{published}"
        );
        world.ok("settle", &["settle", "--batch", batch], "");
        let still: Vec<Value> = withheld(&world, batch)
            .into_iter()
            .filter(|entry| {
                entry["error"]
                    .as_str()
                    .is_some_and(|error| error.contains("awaiting"))
            })
            .collect();
        assert_eq!(
            still,
            Vec::<Value>::new(),
            "{batch}: nothing awaits the takeover"
        );
    }
    let ledger = github.ledger();
    assert!(
        ledger.item(ISSUE).visible().contains(AGAIN),
        "the re-copy landed"
    );
    assert_eq!(
        ledger
            .item(ISSUE)
            .comments
            .iter()
            .filter(|comment| comment.body.contains("read one window size again"))
            .count(),
        1,
        "Q's evidence comment landed once"
    );
    assert_eq!(record_host(&ledger), THIS_HOST);
}

/// The gathering's, launches' and dispatches' half of a comment pass, its settle left for
/// later: answers the snapshot.
fn answered_unsettled(world: &mut World, github: &LoopbackGitHub, changes: &[String]) -> String {
    let gathered = world.ok("gather", &["comments", "gather"], "");
    let snapshot = gathered["snapshot"]
        .as_str()
        .expect("a snapshot")
        .to_owned();
    let launched = crate::answering::launches(&world.ok(
        "launches",
        &["comments", "launches", "--snapshot", &snapshot],
        "",
    ));
    for (batch, feedback) in &launched {
        crate::comment_boards::dispatch(github, batch, feedback, "confirms", changes);
        world.ok(
            "check",
            &[
                "comments",
                "check",
                "--feedback",
                &feedback.display().to_string(),
            ],
            "",
        );
    }
    snapshot
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one takeover, from the failed launch to the withheld writes landing"
)]
fn a_takeover_whose_older_comment_a_failed_launch_left_unanswered_holds_every_write_until_it_is_answered()
 {
    let (github, mut world, _state, draft) = filed();
    // An earlier snapshot answers a person's comment and changes the ticket; its settle waits.
    let earlier = github.edit_ledger(|ledger| {
        commented(
            ledger.item_mut(ISSUE),
            "alice",
            ago(60),
            "Does every layout lose its size?",
        )
    });
    let snapshot = answered_unsettled(&mut world, &github, &[ITEM.to_owned()]);

    // build-host-2 had taken the ticket (its record names that host); a person reassigns its
    // Host field here. A comment of theirs from before this host's watermark is on it.
    let older = github.edit_ledger(|ledger| {
        let item = ledger.item_mut(ISSUE);
        let mut record = item.record();
        record["host"] = json!(OTHER_HOST);
        item.body = body(item.visible(), &record);
        commented(item, "bob", ago(200), "Is this still happening after 2.4?")
    });
    let from = github.ledger().writes.len();

    // The first pass lists the ticket as taken over and selects the older comment for `P`,
    // whose answering command fails: the comment is named unanswered and the takeover stands.
    world.script(
        "answer-fails",
        "echo \"the answering dispatch of $1 failed\" >&2; exit 3",
    );
    std::fs::write(
        world.root.join("onefollowup.yaml"),
        format!("{CONFIG}comments:\n  launch_command: [answer-fails, '{{batch}}']\n"),
    )
    .expect("the configuration");
    let (printed, refused) = world.fails_printing(1, &["comments", "answer"], "");
    assert_eq!(printed["failed"], json!([P]), "{printed}");
    let named: Vec<(String, String)> = printed["unanswered"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|one| {
            (
                one["comment"].as_str().unwrap_or_default().to_owned(),
                one["reason"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    assert!(
        named
            .iter()
            .any(|(id, reason)| id == &older && reason.contains("answering command failed")),
        "the older comment is named unanswered: {printed}"
    );
    assert!(
        refused.contains(&format!("unanswered: comment {older}")),
        "{refused}"
    );
    assert_eq!(record_host(&github.ledger()), OTHER_HOST);
    std::fs::write(world.root.join("onefollowup.yaml"), CONFIG).expect("the configuration");

    // Before the next pass, three writes to the ticket: the earlier snapshot's settle, `P`'s
    // re-copy and `Q`'s re-estimate. Each waits for the takeover.
    let settled = world.ok(
        "settle",
        &["comments", "settle", "--snapshot", &snapshot],
        "",
    );
    assert_eq!(settled["settled"][0]["writes"], 0, "{settled}");
    assert!(
        withheld(&world, P).iter().any(|entry| entry["error"]
            .as_str()
            .is_some_and(|error| error.contains("is awaiting the takeover"))),
        "the earlier snapshot's settle withholds its change: {:?} {settled}",
        pending(&world)
    );
    recopied(&mut world, &draft);
    let copied = world.ok("publish", &["publish", "--batch", P], "");
    assert_eq!(
        outcomes(&copied),
        [("copy".to_owned(), "awaiting-takeover".to_owned())],
        "{copied}"
    );
    recurred(&mut world);
    let estimated = world.ok("publish", &["publish", "--batch", Q], "");
    assert!(
        outcomes(&estimated).contains(&("re-estimate".to_owned(), "awaiting-takeover".to_owned())),
        "{estimated}"
    );
    // Q's evidence comment is no write the takeover waits for: it lands now.
    assert!(
        outcomes(&estimated).contains(&("comment".to_owned(), "written".to_owned())),
        "{estimated}"
    );
    for batch in [P, Q] {
        assert!(
            withheld(&world, batch).iter().any(|entry| entry["error"]
                .as_str()
                .is_some_and(|error| error.contains("is awaiting the takeover"))),
            "{batch}'s write is named in pending.json: {:?}",
            pending(&world)
        );
    }
    let ledger = github.ledger();
    assert_eq!(
        record_host(&ledger),
        OTHER_HOST,
        "the record keeps its host"
    );
    assert_eq!(
        written_since(&ledger, from),
        Vec::<String>::new(),
        "nothing is written to a ticket under takeover"
    );

    // The next ordinary pass, with no `--since`, still considers the older comment and answers
    // it; once its reply is verified the record carries the board's fields.
    let (gathered, settled, _) = pass(&mut world, &github, &[], |_| {});
    assert_eq!(gathered["takeovers"], json!([ITEM]), "{gathered}");
    assert!(
        selected(&gathered, P).contains(&older),
        "the older comment is considered again: {gathered}"
    );
    assert!(
        !selected(&gathered, P).contains(&earlier),
        "the earlier snapshot's answer stands: {gathered}"
    );
    assert_eq!(
        settled["unanswered"].as_array().map_or(0, Vec::len),
        0,
        "{settled}"
    );
    let ledger = github.ledger();
    assert_eq!(
        crate::comment_boards::replies(&ledger, ISSUE, &older),
        1,
        "answered once"
    );
    assert_eq!(record_host(&ledger), THIS_HOST);
    assert_eq!(record_runs(&ledger), json!([P]));

    // The withheld publish writes are sent by their own paths, and land.
    for batch in [Q, P] {
        let published = world.ok("publish", &["publish", "--batch", batch], "");
        assert!(
            outcomes(&published)
                .iter()
                .all(|(_, outcome)| outcome != "awaiting-takeover"),
            "{published}"
        );
        world.ok("settle", &["settle", "--batch", batch], "");
    }
    let still: Vec<Value> = pending(&world)
        .into_iter()
        .filter(|entry| {
            entry["error"]
                .as_str()
                .is_some_and(|error| error.contains("awaiting"))
        })
        .collect();
    assert_eq!(still, Vec::<Value>::new(), "nothing awaits the takeover");
    let ledger = github.ledger();
    assert!(
        ledger.item(ISSUE).visible().contains(AGAIN),
        "the re-copy landed"
    );
    assert_eq!(
        ledger
            .item(ISSUE)
            .comments
            .iter()
            .filter(|comment| comment.body.contains("read one window size again"))
            .count(),
        1,
        "Q's evidence comment landed once"
    );
    assert_eq!(record_host(&ledger), THIS_HOST);
}

#[test]
fn each_write_path_carries_a_persons_owning_runs_edit_and_keeps_their_text() {
    let (github, mut world, _state, draft) = filed();
    // Each step a person adds one batch to the field; the write that follows carries it.
    let edit = |github: &LoopbackGitHub, runs: &[&str]| -> String {
        let text = lines(&runs.iter().map(|run| (*run).to_owned()).collect::<Vec<_>>());
        github.edit_ledger(|ledger| ledger.item_mut(ISSUE).runs = Some(text.clone()));
        text
    };

    // Publish's bound copy.
    let text = edit(&github, &[P, B]);
    let from = github.ledger().writes.len();
    recopied(&mut world, &draft);
    let copied = world.ok("publish", &["publish", "--batch", P], "");
    assert_eq!(
        outcomes(&copied),
        [("copy".to_owned(), "updated".to_owned())],
        "{copied}"
    );
    world.ok("settle", &["settle", "--batch", P], "");
    let ledger = github.ledger();
    assert_eq!(
        record_runs(&ledger),
        json!([P, B]),
        "the bound copy carries it"
    );
    assert_eq!(ledger.item(ISSUE).runs.as_deref(), Some(text.as_str()));
    assert!(
        !written_since(&ledger, from).contains(&"Owning runs".to_owned()),
        "{:?}",
        written_since(&ledger, from)
    );

    // A re-estimate.
    let text = edit(&github, &[P, B, C]);
    let from = github.ledger().writes.len();
    recurred(&mut world);
    let estimated = world.ok("publish", &["publish", "--batch", Q], "");
    assert!(
        outcomes(&estimated).contains(&("re-estimate".to_owned(), "written".to_owned())),
        "{estimated}"
    );
    world.ok("settle", &["settle", "--batch", Q], "");
    let ledger = github.ledger();
    assert_eq!(
        record_runs(&ledger),
        json!([P, B, C]),
        "the re-estimate carries it"
    );
    assert_eq!(ledger.item(ISSUE).runs.as_deref(), Some(text.as_str()));
    assert!(
        !written_since(&ledger, from).contains(&"Owning runs".to_owned()),
        "{:?}",
        written_since(&ledger, from)
    );

    // A comment pass's settle. The batch the person added last, `C`, owns the ticket: this
    // checkout holds no ticket of `C`'s, so its answering agent edits the ticket `P` authored,
    // and the board shows it rendered once.
    let text = edit(&github, &[P, B, C]);
    let collapsed = github
        .ledger()
        .item(ISSUE)
        .visible()
        .matches("<details>")
        .count();
    let comment = github.edit_ledger(|ledger| {
        commented(
            ledger.item_mut(ISSUE),
            "alice",
            ago(1),
            "Does every layout lose its size?",
        )
    });
    let from = github.ledger().writes.len();
    let (gathered, settled, _) = pass(&mut world, &github, &[ITEM.to_owned()], |_| {});
    assert_eq!(selected(&gathered, C), [comment.as_str()], "{gathered}");
    assert_eq!(settled["settled"][0]["verified"], 1, "{settled}");
    let ledger = github.ledger();
    assert!(
        ledger
            .item(ISSUE)
            .visible()
            .contains("once per save, before the indicator shows"),
        "the settle wrote the change: {settled}"
    );
    assert_eq!(
        ledger.item(ISSUE).visible().matches("<details>").count(),
        collapsed,
        "the ticket is rendered once, never its rendering again"
    );
    assert_eq!(
        record_runs(&ledger),
        json!([P, B, C]),
        "the settle carries it"
    );
    assert_eq!(ledger.item(ISSUE).runs.as_deref(), Some(text.as_str()));
    assert!(
        !written_since(&ledger, from).contains(&"Owning runs".to_owned()),
        "{:?}",
        written_since(&ledger, from)
    );
}

/// The ticket `P` filed, answered from another checkout of this host: one holding no batch's
/// receipts, state or authored ticket, its watermark two hours back. The person adds `B` to
/// the ticket's Owning runs field, last, and comments; `B` owns it. Answers that checkout and
/// its state home, the comment, and how many collapsed blocks the board's rendering shows.
fn answered_elsewhere(github: &LoopbackGitHub) -> (World, tempfile::TempDir, String, usize) {
    let (clone, state) = world(github, CONFIG);
    mark(&clone, ago(120));
    let comment = github.edit_ledger(|ledger| {
        let item = ledger.item_mut(ISSUE);
        item.runs = Some(lines(&[P.to_owned(), B.to_owned()]));
        commented(item, "alice", ago(1), "Does every layout lose its size?")
    });
    let rendered = github.ledger().item(ISSUE).visible().to_owned();
    let collapsed = rendered.matches("<details>").count();
    assert!(
        collapsed > 0 && rendered.contains(FIX),
        "the board shows the ticket as the renderer wrote it: {rendered}"
    );
    (clone, state, comment, collapsed)
}

#[test]
fn a_batch_added_to_the_owning_runs_field_answers_from_the_listed_rendering_and_settles_it_rendered_once()
 {
    let (github, _filer, _filer_state, _) = filed();
    let (mut clone, _state, comment, collapsed) = answered_elsewhere(&github);
    let from = github.ledger().writes.len();

    let (gathered, settled, _) = pass(&mut clone, &github, &[ITEM.to_owned()], |_| {});
    assert_eq!(selected(&gathered, B), [comment.as_str()], "{gathered}");
    assert_eq!(settled["settled"][0]["verified"], 1, "{settled}");
    assert_eq!(settled["settled"][0]["writes"], 1, "{settled}");
    let ledger = github.ledger();
    let visible = ledger.item(ISSUE).visible();
    assert!(
        visible.contains("once per save, before the indicator shows") && !visible.contains(FIX),
        "the settle wrote B's change: {visible}"
    );
    assert_eq!(
        visible.matches("<details>").count(),
        collapsed,
        "the ticket is rendered once, never its rendering again: {visible}"
    );
    assert_eq!(
        record_runs(&ledger),
        json!([P, B]),
        "the settle carries the field"
    );
    assert_eq!(record_host(&ledger), THIS_HOST);
    assert!(
        !written_since(&ledger, from).contains(&"Owning runs".to_owned()),
        "{:?}",
        written_since(&ledger, from)
    );
    assert_eq!(pending(&clone), Vec::<Value>::new(), "nothing waits");
}

#[test]
fn a_person_editing_the_listed_rendering_before_the_settle_keeps_their_edit_and_withholds_the_change()
 {
    let (github, _filer, _filer_state, _) = filed();
    let (mut clone, _state, comment, _) = answered_elsewhere(&github);
    const EDIT: &str = "A person's note, added after the gathering.";

    let (gathered, settled, _) = pass(&mut clone, &github, &[ITEM.to_owned()], |github| {
        github.edit_ledger(|ledger| {
            let item = ledger.item_mut(ISSUE);
            let visible = format!("{}\n\n{EDIT}", item.visible());
            item.body = body(&visible, &item.record());
        });
    });
    assert_eq!(selected(&gathered, B), [comment.as_str()], "{gathered}");
    assert_eq!(settled["settled"][0]["writes"], 0, "{settled}");
    let visible = github.ledger().item(ISSUE).visible().to_owned();
    assert!(
        visible.contains(EDIT) && visible.contains(FIX),
        "the person's edit stands: {visible}"
    );
    assert!(
        withheld(&clone, B).iter().any(|entry| entry["error"]
            .as_str()
            .is_some_and(|error| error.contains("differs from what onefollowup last wrote"))),
        "the change is withheld against the listed baseline: {:?}",
        pending(&clone)
    );
}
