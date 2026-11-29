//! A batch an earlier release (0.13.x–0.15.1) left settled with writes never sent, recovered by
//! the ordinary `snapshot`, `prepare`, `check`, `publish` and `settle`.
//!
//! The fixture is the shape those releases left a stopped publish in: batch state schema 1
//! with one publish marked settled — its copies, comments and re-estimates and the copies'
//! digests — no receipts file, the outbox, `task.md` and `existing-tickets.json` retired, the
//! ticket files kept, and `pending.json` holding an `unknown` entry for each write that
//! release's settle could not find. It is built from a publish really stopped part way
//! (`interrupted_publish`): one copy and one re-estimate landed and are on the destination,
//! the other re-estimate and both comments never left; one landed copy is then removed from
//! the destination, so a copy is missing too, and a person edits the other, so it reads
//! otherwise than its recorded digest.

use serde_json::{Value, json};

use crate::interrupted_publish::{
    BATCH, EXISTING, NEW, estimate, evidence, filed_tickets, sent, staged, stopped,
};
use crate::journey::record;
use crate::world::World;

/// The copy a person edited since it landed, and the one missing from the destination.
const EDITED: usize = 0;
const MISSING: usize = 1;

/// The batch state.
fn state(world: &World) -> Value {
    serde_json::from_str(
        &std::fs::read_to_string(world.work().join(format!("state/{BATCH}.json")))
            .expect("the batch state"),
    )
    .expect("JSON")
}

/// The destination item the new ticket `slug` was filed as.
fn card_of(world: &World, slug: &str) -> String {
    world
        .filed("followups")
        .into_iter()
        .find(|(_, text)| record(text)["root_cause"] == slug)
        .map(|(id, _)| id)
        .unwrap_or_else(|| panic!("{slug} is on the destination"))
}

/// The `unknown` entries `pending.json` holds for the batch.
fn unknown(world: &World) -> Vec<Value> {
    std::fs::read_to_string(world.work().join("feedback/pending.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|pending| pending["entries"].as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter(|entry| entry["run"] == BATCH && entry["state"] == "unknown")
        .collect()
}

/// Leave the stopped batch as an earlier release's settle left it, a person editing one landed
/// copy afterwards. Answers the edited copy's card and its text.
fn retired_by_an_earlier_release(world: &World) -> (String, String) {
    let mut state = state(world);
    let publish = state["publishes"][0].clone();
    let writes = publish["writes"].as_array().expect("its writes").clone();
    let ticket_of = |slug: &str| format!("drafts:{BATCH}/tickets/{slug}");
    let receipts = world
        .work()
        .join(format!("receipts/{BATCH}.jsonl"))
        .display()
        .to_string();
    // What that release's settle could not find: the edited copy (its digest no longer
    // matched), the missing copy, the unsent re-estimate and both comments.
    let mut entries = Vec::new();
    for write in &writes {
        let (item, kind, intended) = match write["op"].as_str().unwrap_or_default() {
            "copy" => {
                let ticket = write["ticket"].as_str().unwrap_or_default();
                let slug = ticket.rsplit('/').next().unwrap_or_default();
                (
                    state["tickets"][slug].clone(),
                    "ticket-copy",
                    json!({"ticket": ticket, "destination": write["destination"]}),
                )
            }
            "comment" => (
                write["item"].clone(),
                "comment",
                json!({"root_cause": write["root_cause"], "body": write["body"]}),
            ),
            "re-estimate" if write["item"] == format!("followups:{}", EXISTING[1].0) => (
                write["item"].clone(),
                "priority",
                json!({"priority_estimate": write["priority_estimate"]}),
            ),
            _ => continue,
        };
        entries.push(json!({
            "snapshot": receipts,
            "run": BATCH,
            "item": item,
            "write": kind,
            "state": "unknown",
            "snapshot_version": null,
            "seen_version": null,
            "intended": intended,
            "parts": [],
            "error": "the store's answer was not recorded, and reading the item back did not find the write",
            "recorded_at": "2026-11-24T09:30:00Z",
        }));
    }
    assert_eq!(entries.len(), 5, "{writes:?}");
    assert_eq!(
        writes
            .iter()
            .filter(|write| write["op"] == "copy")
            .map(|write| write["ticket"].clone())
            .collect::<Vec<_>>(),
        NEW.iter()
            .map(|(slug, _)| json!(ticket_of(slug)))
            .collect::<Vec<_>>()
    );
    std::fs::create_dir_all(world.work().join("feedback")).expect("feedback");
    std::fs::write(
        world.work().join("feedback/pending.json"),
        serde_json::to_string_pretty(&json!({"schema": 1, "entries": entries})).expect("JSON"),
    )
    .expect("pending.json");
    state["publishes"][0]["settled"] = json!(true);
    state["checked"] = json!([]);
    std::fs::write(
        world.work().join(format!("state/{BATCH}.json")),
        serde_json::to_string_pretty(&state).expect("JSON"),
    )
    .expect("the batch state");
    for retired in [
        format!("outbox/{BATCH}.json"),
        format!("tasks/{BATCH}/task.md"),
        format!("tasks/{BATCH}/existing-tickets.json"),
    ] {
        std::fs::remove_file(world.work().join(retired)).expect("retired");
    }
    assert!(
        !world
            .work()
            .join(format!("receipts/{BATCH}.jsonl"))
            .exists()
    );

    // The missing copy as one never sent: no card at the destination, and its drafts-source
    // item, which the publish wrote before copying, records no counterpart there.
    let missing = card_of(world, NEW[MISSING].0);
    std::fs::remove_file(
        world
            .root
            .join(format!("followups-root/tasks/{missing}.md")),
    )
    .expect("the missing copy is gone");
    let drafted = world.root.join(format!(
        "drafts-root/tasks/{}.md",
        state["tickets"][NEW[MISSING].0]
            .as_str()
            .and_then(|item| item.split_once(':'))
            .map(|(_, id)| id)
            .expect("its drafts-source item")
    ));
    let text = std::fs::read_to_string(&drafted).expect("the drafts-source item");
    let uncopied: String = text
        .lines()
        .filter(|line| {
            !line.starts_with("  \"onetaskgraph.copies\"")
                && !line.starts_with("  \"onetaskgraph.copy_locations\"")
        })
        .map(|line| format!("{line}\n"))
        .collect();
    assert_ne!(uncopied, text, "it recorded its copy: {text}");
    std::fs::write(&drafted, uncopied).expect("written");
    let edited = card_of(world, NEW[EDITED].0);
    world.edit_item(
        "followups",
        &edited,
        "a layout save reads the window size twice",
        "a layout save reads the window size twice, as a person reworded it",
    );
    let text = world.read_item("followups", &edited);
    (edited, text)
}

/// `snapshot` and `prepare` carry on the batch's open pass: the inputs it holds, and no
/// `batch_preparing` hook run to snapshot it afresh.
fn continued(world: &mut World) {
    let hooked = std::fs::read_to_string(world.root.join("preparing.log")).unwrap_or_default();
    let snapshotted = world.ok("snapshot", &["snapshot", "--batch", BATCH], "");
    assert_eq!(snapshotted["empty"], false, "{snapshotted}");
    assert_eq!(snapshotted["drafts"], 4, "{snapshotted}");
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    assert_eq!(
        std::fs::read_to_string(world.root.join("preparing.log")).unwrap_or_default(),
        hooked,
        "a continuing pass runs no batch_preparing hook"
    );
    let state = state(world);
    assert_eq!(
        state["publishes"].as_array().map(Vec::len),
        Some(1),
        "the earlier publish is kept: {state}"
    );
    assert!(
        world
            .work()
            .join(format!("tasks/{BATCH}/task.md"))
            .is_file()
    );
}

/// The writes the stopped publish never landed, as `(op, item)`; the missing copy's item is
/// the one the resend creates.
fn never_landed(published: &Value) -> Vec<(String, String)> {
    let mut sent: Vec<(String, String)> = sent(published)
        .into_iter()
        .map(|(op, item, _)| (op, item))
        .collect();
    sent.sort();
    sent
}

/// The destination after the recovery: each ticket once, the edited copy as the person left
/// it, each comment once and each re-estimate holding its estimate.
fn recovered(world: &World, edited: &(String, String)) {
    let mut every: Vec<String> = NEW.iter().map(|(slug, _)| (*slug).to_owned()).collect();
    every.sort();
    assert_eq!(
        filed_tickets(world),
        every,
        "each ticket filed exactly once"
    );
    assert_eq!(
        card_of(world, NEW[EDITED].0),
        edited.0,
        "no second item for it"
    );
    assert_eq!(
        world.read_item("followups", &edited.0),
        edited.1,
        "the person's edit stands"
    );
    for (id, _, _) in EXISTING {
        assert_eq!(estimate(world, id), "medium", "{id} holds its estimate");
    }
}

fn settled_clean(world: &mut World) {
    let settled = world.ok("settle", &["settle", "--batch", BATCH], "");
    assert!(settled.get("needs_attention").is_none(), "{settled}");
    assert!(settled.get("unresolved").is_none(), "{settled}");
    assert!(settled.get("pending").is_none(), "{settled}");
    assert!(world.root.join("settled.log").is_file(), "the hook ran");
    assert_eq!(
        unknown(world),
        Vec::<Value>::new(),
        "the resolved entries are gone"
    );
    let state = state(world);
    assert!(
        state["publishes"]
            .as_array()
            .expect("publishes")
            .iter()
            .all(|publish| publish["settled"] == true),
        "{state}"
    );
}

#[test]
fn a_batch_an_earlier_release_settled_with_writes_unsent_is_recovered_on_an_empty_outbox() {
    let mut world = staged();
    stopped(&world);
    let edited = retired_by_an_earlier_release(&world);
    assert!(!world.root.join("settled.log").exists());

    continued(&mut world);
    // The verification carried, the agent stages nothing.
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(published["resumed"], 4, "{published}");
    let missing = card_of(&world, NEW[MISSING].0);
    let mut expected = vec![
        ("comment".to_owned(), format!("followups:{}", EXISTING[0].0)),
        ("comment".to_owned(), format!("followups:{}", EXISTING[1].0)),
        ("copy".to_owned(), format!("followups:{missing}")),
        (
            "re-estimate".to_owned(),
            format!("followups:{}", EXISTING[1].0),
        ),
    ];
    expected.sort();
    assert_eq!(never_landed(&published), expected, "{published}");
    recovered(&world, &edited);
    for (id, _, _) in EXISTING {
        assert_eq!(
            evidence(&world, id),
            1,
            "{id}'s comment is posted exactly once"
        );
    }
    settled_clean(&mut world);
}

#[test]
fn a_recovered_batch_sends_the_union_of_its_unsent_writes_and_the_checked_outbox_once() {
    let mut world = staged();
    stopped(&world);
    let edited = retired_by_an_earlier_release(&world);

    continued(&mut world);
    // The agent stages again the comment the stopped publish never sent, and one new comment
    // no publish holds.
    let (again, root_cause, _) = EXISTING[1];
    for (item, cause, body) in [
        (again, root_cause, "Host build-host-1: seen again.\n"),
        (
            EXISTING[0].0,
            EXISTING[0].1,
            "Host build-host-1: seen a third time.\n",
        ),
    ] {
        world.ok(
            "agent",
            &[
                "ticket",
                "comment",
                "--batch",
                BATCH,
                "--item",
                &format!("followups:{item}"),
                "--root-cause",
                cause,
            ],
            body,
        );
    }
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    // The outbox's two writes, then the three unsent writes it does not already hold.
    assert_eq!(published["resumed"], 3, "{published}");
    let missing = card_of(&world, NEW[MISSING].0);
    let mut expected = vec![
        ("comment".to_owned(), format!("followups:{}", EXISTING[0].0)),
        ("comment".to_owned(), format!("followups:{}", EXISTING[0].0)),
        ("comment".to_owned(), format!("followups:{}", EXISTING[1].0)),
        ("copy".to_owned(), format!("followups:{missing}")),
        (
            "re-estimate".to_owned(),
            format!("followups:{}", EXISTING[1].0),
        ),
    ];
    expected.sort();
    assert_eq!(never_landed(&published), expected, "{published}");
    recovered(&world, &edited);
    assert_eq!(
        evidence(&world, EXISTING[1].0),
        1,
        "the comment in both sets is posted once"
    );
    let first = crate::journey::comments(&world.read_item("followups", EXISTING[0].0));
    assert_eq!(evidence(&world, EXISTING[0].0), 2, "{first}");
    assert_eq!(first.matches("seen again.").count(), 1, "{first}");
    assert_eq!(first.matches("seen a third time.").count(), 1, "{first}");
    settled_clean(&mut world);
}

#[test]
fn a_recovered_copy_whose_ticket_changed_since_it_was_first_sent_sends_none_of_the_change() {
    let mut world = staged();
    stopped(&world);
    retired_by_an_earlier_release(&world);
    continued(&mut world);
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");

    // That release's record holds no check digest: what it sent the copy as is its digest,
    // which an edit to the ticket since, unchecked, no longer renders to.
    let (slug, _) = NEW[MISSING];
    let path = world
        .work()
        .join(format!("tasks/{BATCH}/tickets/{slug}.md"));
    let text = std::fs::read_to_string(&path).expect("the ticket");
    let edit = "An edit no check held.";
    std::fs::write(
        &path,
        text.replacen(
            "Read the window size once per save.",
            &format!("Read the window size once per save. {edit}"),
            1,
        ),
    )
    .expect("edited");

    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    let copies: Vec<&str> = published["outcomes"]
        .as_array()
        .expect("outcomes")
        .iter()
        .filter(|one| one["op"] == "copy")
        .map(|one| one["outcome"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(copies, ["unchecked"], "{published}");
    assert_eq!(
        filed_tickets(&world),
        [NEW[EDITED].0],
        "the copy was not sent"
    );
    for (_, text) in world.items("followups") {
        assert!(!text.contains(edit), "unchecked content landed: {text}");
    }
    for (id, _, _) in EXISTING {
        assert_eq!(evidence(&world, id), 1, "{id}'s comment is still resumed");
    }
}
