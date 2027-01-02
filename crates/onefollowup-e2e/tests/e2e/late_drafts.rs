//! Drafts recorded for a batch whose pass a withheld write keeps open, through onetaskgraph's
//! real GitHub Projects source at the loopback GitHub.
//!
//! Batch `Q` files a ticket of its own and re-estimates one the board holds for another host:
//! the re-estimate is withheld, so the pass stays open however often it is verified and settled.
//! A draft recorded afterwards is still read, asked about alone and filed, with nothing an
//! earlier pass sent repeated, and the re-estimate goes out once the ticket returns.

use serde_json::{Value, json};

use crate::comment_boards::THIS_HOST;
use crate::evidence_hosts::{
    Hold, ISSUE, ITEM, Q, SLUG, filed, marked, outcomes, project, withheld,
};
use crate::loopback_comments::Item;
use crate::loopback_github::LoopbackGitHub;
use crate::snapshot::{HOOKED, hook, hook_runs};
use crate::world::{Ticket, World, answer};

/// The root cause `Q`'s first pass files, and the one its late draft does.
const FIRST: &str = "export-drops-the-last-row";
const LATE: &str = "search-ignores-accents";

fn state(world: &World) -> Value {
    serde_json::from_str(
        &std::fs::read_to_string(world.work().join(format!("state/{Q}.json")))
            .expect("the batch's state"),
    )
    .expect("JSON")
}

/// The batch's answers file.
fn answers(world: &World) -> Vec<Value> {
    let held: Value = serde_json::from_str(
        &std::fs::read_to_string(world.work().join(format!("dispositions/{Q}.json")))
            .expect("prepare wrote it"),
    )
    .expect("JSON");
    held["dispositions"].as_array().expect("answers").clone()
}

/// Write `Q`'s ticket `slug` on `draft` and stage its copy.
fn stage(world: &mut World, slug: &str, title: &str, draft: &str) {
    world.ticket(Q, &Ticket::new(slug, title, &[draft]));
    world.ok("agent", &["ticket", "copy", "--batch", Q, slug], "");
}

/// `check`, `publish` and `settle` `Q`; answers what `publish` printed.
fn sent(world: &mut World) -> Value {
    let checked = world.ok("check", &["check", "--batch", Q], "");
    assert_eq!(checked["sound"], true, "{checked}");
    let published = world.ok("publish", &["publish", "--batch", Q], "");
    world.ok("settle", &["settle", "--batch", Q], "");
    published
}

/// The board's issues whose record names `root_cause`.
fn filed_for(github: &LoopbackGitHub, root_cause: &str) -> Vec<Item> {
    github
        .ledger()
        .items
        .into_iter()
        .filter(|item| item.record()["root_cause"] == root_cause)
        .collect()
}

/// `Q`'s one withheld write: the re-estimate of the other host's ticket.
fn assert_re_estimate_withheld(world: &World) {
    let entries = withheld(world, Q);
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].0, "priority", "{entries:?}");
    assert!(entries[0].1.starts_with("reassigned-away: "), "{entries:?}");
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one batch, from its held pass to the withheld write landing"
)]
fn a_batch_held_open_by_another_hosts_ticket_reads_and_files_its_later_drafts() {
    let (github, mut world, _state, _) = filed();
    // A second occurrence raises the estimate, so the re-estimate changes the ticket.
    std::fs::write(
        world.root.join("onefollowup.yaml"),
        format!("{HOOKED}estimate:\n  raise_at: 2\n"),
    )
    .expect("the configuration");
    hook(
        &world,
        &json!([{"id": "budget-overrun-1", "source": "budget-overrun",
                 "summary": "the e2e budget overran", "detail": "Measured 74."}]),
    );
    Hold::ReassignedAway.apply(&github);
    github.edit_ledger(|ledger| ledger.items.push(project(90, Q)));

    // The first pass: a recurrence of the other host's ticket, a ticket of its own, and the
    // hook's input.
    let recurring = world.draft(
        Q,
        "a layout save reads one window size",
        &["src/layout.rs"],
        "Seen again.\n",
    );
    let own = world.draft(
        Q,
        "an export drops its last row",
        &["src/export.rs"],
        "Lost.\n",
    );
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
    stage(&mut world, FIRST, "an export drops its last row", &own);
    world.answer(
        Q,
        &[
            answer(&recurring, "root-cause", "filed", &[SLUG], "Evidence."),
            answer(&own, "root-cause", "filed", &[FIRST], "Verified."),
            answer("budget-overrun-1", "root-cause", "filed", &[FIRST], "Same."),
        ],
    );
    let first = sent(&mut world);
    assert_eq!(
        outcomes(&first),
        [
            ("comment".to_owned(), "written".to_owned()),
            ("re-estimate".to_owned(), "reassigned-away".to_owned()),
        ],
        "{first}"
    );
    // Verified and settled again with nothing new: the pass is still open.
    world.ok("prepare", &["prepare", "--batch", Q, "--unanswered"], "");
    sent(&mut world);
    assert_re_estimate_withheld(&world);
    assert_eq!(hook_runs(&world), 1);

    let saved = state(&world);
    let late = world.draft(
        Q,
        "a search ignores accents",
        &["src/search.rs"],
        "Missed.\n",
    );
    let before = github.ledger();
    let requests = github.received().len();

    let snapshotted = world.ok("snapshot", &["snapshot", "--batch", Q], "");
    assert_eq!(snapshotted["drafts"], 3, "{snapshotted}");
    assert_eq!(snapshotted["inputs"], 1, "{snapshotted}");
    let grown = state(&world);
    let inputs = grown["inputs"].as_array().expect("inputs");
    assert_eq!(
        inputs[..3],
        saved["inputs"].as_array().expect("inputs")[..],
        "the saved inputs keep their order and content: {grown}"
    );
    assert_eq!(inputs[3]["id"], late, "{grown}");
    for kept in ["publishes", "tickets", "merged"] {
        assert_eq!(grown[kept], saved[kept], "{kept} is kept");
    }
    let prepared = world.ok("prepare", &["prepare", "--batch", Q], "");
    assert_eq!(prepared["drafts"], 3, "{prepared}");
    assert_eq!(prepared["inputs"], 1, "{prepared}");
    assert_eq!(state(&world)["inputs"], grown["inputs"]);
    assert_eq!(hook_runs(&world), 1, "an open pass runs no hook");

    let unanswered = world.ok("prepare", &["prepare", "--batch", Q, "--unanswered"], "");
    assert_eq!(unanswered["drafts"], 1, "{unanswered}");
    assert_eq!(unanswered["inputs"], 0, "{unanswered}");
    let task =
        std::fs::read_to_string(world.work().join(format!("tasks/{Q}/task.md"))).expect("the task");
    assert!(task.contains(&late), "{task}");
    for answered in [&recurring, &own, "budget-overrun-1"] {
        assert!(!task.contains(answered), "{answered} is asked again");
    }

    let mut entries = answers(&world);
    stage(&mut world, LATE, "a search ignores accents", &late);
    entries.push(answer(&late, "root-cause", "filed", &[LATE], "Verified."));
    world.answer(Q, &entries);
    let published = sent(&mut world);
    assert_eq!(
        outcomes(&published),
        [("re-estimate".to_owned(), "reassigned-away".to_owned())],
        "{published}"
    );
    let filed_late = filed_for(&github, LATE);
    assert_eq!(filed_late.len(), 1, "the late draft's ticket is filed");
    assert_eq!(filed_for(&github, FIRST).len(), 1);
    let ledger = github.ledger();
    assert!(
        ledger.writes[before.writes.len()..]
            .iter()
            .all(|write| write.issue == filed_late[0].id),
        "the late ticket alone is written: {:?}",
        &ledger.writes[before.writes.len()..]
    );
    assert!(
        !github.received()[requests..]
            .iter()
            .any(|request| request.document.contains("addComment")),
        "no comment is sent again"
    );
    assert_eq!(marked(&ledger, Q), 1);
    let (was, is) = (before.item(ISSUE), ledger.item(ISSUE));
    assert_eq!(
        (&is.title, &is.body, &is.status, &is.priority, &is.host),
        (&was.title, &was.body, &was.status, &was.priority, &was.host),
        "the other host's ticket is unchanged"
    );
    assert_re_estimate_withheld(&world);

    // The ticket returns to this host: the withheld re-estimate lands.
    github.edit_ledger(|ledger| ledger.item_mut(ISSUE).host = Some(THIS_HOST.to_owned()));
    let released = world.ok("publish", &["publish", "--batch", Q], "");
    assert_eq!(
        outcomes(&released),
        [("re-estimate".to_owned(), "written".to_owned())],
        "{released}"
    );
    let ledger = github.ledger();
    let item = ledger.item(ISSUE);
    assert_eq!(
        (was.priority.as_str(), item.priority.as_str()),
        ("Medium", "High"),
        "the ticket holds the re-estimate its second occurrence raises"
    );
    assert_eq!(item.record()["priority_estimate"], "high");
    world.ok("settle", &["settle", "--batch", Q], "");
    assert_eq!(withheld(&world, Q), Vec::<(String, String)>::new());
    let settled = state(&world);
    assert!(
        settled["publishes"]
            .as_array()
            .expect("publishes")
            .iter()
            .all(|publish| publish["settled"] == true),
        "no publish is left unsettled: {settled}"
    );
}
