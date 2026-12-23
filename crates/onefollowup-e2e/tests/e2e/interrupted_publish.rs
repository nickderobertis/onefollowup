//! `publish` stopped part way through its writes, then the batch carried on in fresh processes.
//!
//! The stop is a real one: the journey holds one existing item's local-md lock — the lock every
//! version-held write of it waits for — so publish lands the batch's new tickets and the first
//! item's re-estimate, then blocks on the second's; the journey kills the process there, after
//! those writes landed and before any answer is receipted or any comment sent. What landed is
//! on the destination and in no receipt; what did not is recorded only in the batch state.

use std::fs::File;
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::journey::{HOOKED, comments, hooks, inputs, record};
use crate::world::{Ticket, World, answer, filed_body, filed_item};

pub const BATCH: &str = "nightly-2026-11-24";
/// The existing items the batch comments on and re-estimates, in the order it stages them.
pub const EXISTING: [(&str, &str, &str); 2] = [
    (
        "export-older",
        "export-dialog-drops-unicode",
        "the export dialog drops unicode titles",
    ),
    (
        "print-older",
        "print-preview-crops-margins",
        "the print preview crops its margins",
    ),
];
/// The batch's new tickets.
pub const NEW: [(&str, &str); 2] = [
    (
        "layout-save-reads-size-twice",
        "a layout save reads the window size twice",
    ),
    (
        "theme-resets-after-update",
        "the theme resets after an update",
    ),
];

/// A world whose batch stages a copy of each new ticket, then an evidence comment on and a
/// re-estimate of each existing item, and is checked; `settled.log` records each run of its
/// `batch_settled` hook.
pub fn staged() -> World {
    let mut world = World::new(&["followups"], HOOKED);
    hooks(&world);
    inputs(&world, &json!([]));
    for (id, root_cause, title) in EXISTING {
        // Each record's estimate is stale, so its re-estimate writes a different one.
        world.item(
            "followups",
            id,
            &filed_item(
                &format!("widgets: {title}"),
                "nightly-2026-10-01",
                root_cause,
                &json!({"priority_estimate": "low"}),
                "medium",
            ),
            &filed_body(&format!("{title}.")),
        );
    }
    let fresh: Vec<String> = NEW
        .iter()
        .map(|(_, title)| world.draft(BATCH, title, &["src/a.rs"], "Seen.\n"))
        .collect();
    let recurring: Vec<String> = EXISTING
        .iter()
        .map(|(_, _, title)| world.draft(BATCH, title, &["src/b.rs"], "Seen again.\n"))
        .collect();
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let mut answers = Vec::new();
    for ((slug, title), draft) in NEW.iter().zip(&fresh) {
        world.ticket(BATCH, &Ticket::new(slug, title, &[draft]));
        world.ok("agent", &["ticket", "copy", "--batch", BATCH, slug], "");
        answers.push(answer(draft, "root-cause", "filed", &[slug], "Verified."));
    }
    for ((id, root_cause, _), draft) in EXISTING.iter().zip(&recurring) {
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
            "Host build-host-1: seen again.\n",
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
            "Evidence.",
        ));
    }
    world.answer(BATCH, &answers);
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    world
}

/// The estimate the existing item `id`'s record holds.
pub fn estimate(world: &World, id: &str) -> String {
    record(&world.read_item("followups", id))["priority_estimate"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// How many of this batch's evidence comments the existing item `id` holds.
pub fn evidence(world: &World, id: &str) -> usize {
    comments(&world.read_item("followups", id))
        .matches(&format!("follow-up-comment run=\"{BATCH}\""))
        .count()
}

/// The root cause of each new ticket on the destination, sorted.
pub fn filed_tickets(world: &World) -> Vec<String> {
    let mut causes: Vec<String> = world
        .filed("followups")
        .iter()
        .filter(|(id, _)| !EXISTING.iter().any(|(existing, _, _)| existing == id))
        .map(|(_, text)| {
            record(text)["root_cause"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    causes.sort();
    causes
}

/// Start `publish`, let it land the new tickets and the first item's re-estimate while the
/// second item's lock is held, and kill it (started here, by its own handle) there.
pub fn stopped(world: &World) {
    let (first, second) = (EXISTING[0].0, EXISTING[1].0);
    let path = world
        .root
        .join(format!("followups-root/tasks/{second}.md.lock"));
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .expect("the lock file opens");
    lock.lock().expect("the lock is taken");
    let mut publish =
        crate::isolated::command(crate::isolated::binary(), &world.root, world.environment())
            .args(["publish", "--batch", BATCH])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("publish starts");
    let deadline = Instant::now() + Duration::from_secs(50);
    while estimate(world, first) != "medium" {
        assert!(
            Instant::now() < deadline,
            "{first} was never re-estimated: {}",
            world.read_item("followups", first)
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    publish.kill().expect("publish is stopped");
    publish.wait().expect("publish ended");
    drop(lock);

    let mut every: Vec<String> = NEW.iter().map(|(slug, _)| (*slug).to_owned()).collect();
    every.sort();
    assert_eq!(filed_tickets(world), every, "the new tickets landed");
    assert_eq!(
        estimate(world, second),
        "low",
        "{second}'s re-estimate did not"
    );
    for (id, _, _) in EXISTING {
        assert_eq!(evidence(world, id), 0, "{id}: no comment was sent");
    }
    assert!(world.receipts(BATCH).is_empty(), "no answer was receipted");
}

/// What `published` sent, as `(op, item, outcome)`.
pub fn sent(published: &Value) -> Vec<(String, String, String)> {
    published["outcomes"]
        .as_array()
        .expect("outcomes")
        .iter()
        .map(|one| {
            (
                one["op"].as_str().unwrap_or_default().to_owned(),
                one["item"].as_str().unwrap_or_default().to_owned(),
                one["outcome"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

/// The batch's destination as a whole publish leaves it: each new ticket once, each comment
/// once, each re-estimate holding its estimate.
fn whole(world: &World) {
    let mut every: Vec<String> = NEW.iter().map(|(slug, _)| (*slug).to_owned()).collect();
    every.sort();
    assert_eq!(
        filed_tickets(world),
        every,
        "each new ticket filed exactly once"
    );
    for (id, _, _) in EXISTING {
        assert_eq!(
            evidence(world, id),
            1,
            "{id}'s comment is posted exactly once"
        );
        assert_eq!(estimate(world, id), "medium", "{id} holds its estimate");
    }
}

#[test]
fn a_publish_stopped_after_some_writes_landed_is_resumed_by_the_next_and_sends_only_the_rest() {
    let mut world = staged();
    stopped(&world);

    // A fresh process publishes: the earlier publish's writes are read back, and only the
    // three that had not landed are sent — no check is needed, a passing one held them all.
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(published["resumed"], 3, "{published}");
    let mut outcomes = sent(&published);
    outcomes.sort();
    assert_eq!(
        outcomes,
        [
            (
                "comment".to_owned(),
                "followups:export-older".to_owned(),
                "written".to_owned()
            ),
            (
                "comment".to_owned(),
                "followups:print-older".to_owned(),
                "written".to_owned()
            ),
            (
                "re-estimate".to_owned(),
                "followups:print-older".to_owned(),
                "written".to_owned()
            ),
        ],
        "{published}"
    );
    whole(&world);

    let settled = world.ok("settle", &["settle", "--batch", BATCH], "");
    assert!(settled.get("needs_attention").is_none(), "{settled}");
    assert!(settled.get("pending").is_none(), "{settled}");
    assert!(settled.get("unresolved").is_none(), "{settled}");
    assert!(
        !world.work().join("feedback/pending.json").exists(),
        "nothing is pending"
    );
    assert!(world.root.join("settled.log").is_file(), "the hook ran");
    whole(&world);
}

#[test]
fn settle_refuses_to_close_out_a_batch_while_its_writes_are_unsent_and_a_publish_then_finishes_it()
{
    let mut world = staged();
    stopped(&world);

    let (settled, stderr) = world.fails_printing(1, &["settle", "--batch", BATCH], "");
    assert_eq!(settled["needs_attention"], true, "{settled}");
    let unresolved: Vec<(String, String)> = settled["unresolved"]
        .as_array()
        .expect("each unresolved write")
        .iter()
        .map(|one| {
            (
                one["write"].as_str().unwrap_or_default().to_owned(),
                one["standing"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    let named = [
        "the comment on followups:export-older",
        "the re-estimate of followups:print-older",
        "the comment on followups:print-older",
    ];
    assert_eq!(unresolved.len(), named.len(), "{settled}");
    for what in named {
        assert!(
            unresolved
                .iter()
                .any(|(write, standing)| write.ends_with(what) && standing == "unsent"),
            "{what}: {settled}"
        );
        assert!(
            stderr.contains(&format!("{what} (unsent)")),
            "{what}: {stderr}"
        );
    }
    assert!(
        stderr.contains(&format!("onefollowup publish --batch {BATCH}")),
        "{stderr}"
    );
    assert!(!world.root.join("settled.log").exists(), "no hook ran");
    for kept in [
        format!("outbox/{BATCH}.json"),
        format!("tasks/{BATCH}/task.md"),
        format!("tasks/{BATCH}/existing-tickets.json"),
    ] {
        assert!(world.work().join(&kept).is_file(), "{kept} was retired");
    }
    assert!(
        !world.work().join("feedback/pending.json").exists(),
        "nothing marks an unsent write resolved"
    );
    let state: Value = serde_json::from_str(
        &std::fs::read_to_string(world.work().join(format!("state/{BATCH}.json")))
            .expect("the batch state"),
    )
    .expect("JSON");
    assert_eq!(
        state["publishes"][0]["settled"], false,
        "the publish stays open"
    );

    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(published["resumed"], 3, "{published}");
    let settled = world.ok("settle", &["settle", "--batch", BATCH], "");
    assert!(settled.get("needs_attention").is_none(), "{settled}");
    assert!(world.root.join("settled.log").is_file(), "the hook ran");
    whole(&world);
}

/// Publish the staged batch whole; when `unconfirmed`, take each copy receipt's version
/// confirmation away, keeping the saved ticket identity it names; then move each new ticket's
/// live saved identity in the batch state to another drafts-source item, and settle. Answers
/// the settle's document.
fn settled_after_a_resave(unconfirmed: bool) -> Value {
    let mut world = staged();
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    whole(&world);
    let created: Vec<Value> = world
        .receipts(BATCH)
        .into_iter()
        .filter(|receipt| receipt["command"] == "copy" && receipt["outcome"]["action"] == "created")
        .collect();
    assert_eq!(created.len(), NEW.len(), "{published}");
    for receipt in &created {
        assert!(
            receipt["outcome"]["result"]["version"].is_string(),
            "the copy's answer confirms its version: {receipt}"
        );
    }

    let journal = world.work().join(format!("receipts/{BATCH}.jsonl"));
    if unconfirmed {
        let lines: Vec<String> = world
            .receipts(BATCH)
            .into_iter()
            .map(|mut receipt| {
                if receipt["command"] == "copy" {
                    receipt["outcome"]["result"]["version"] = Value::Null;
                }
                serde_json::to_string(&receipt).expect("JSON")
            })
            .collect();
        std::fs::write(&journal, lines.join("\n") + "\n").expect("the journal is written");
    }
    let receipts = std::fs::read_to_string(&journal).expect("the journal");

    // After the original copy receipts were written, each slug's live saved identity in the
    // batch state moves to another drafts-source item.
    let path = world.work().join(format!("state/{BATCH}.json"));
    let mut state: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("the batch state"))
            .expect("JSON");
    for (slug, _) in NEW {
        let saved = state["tickets"][slug]
            .as_str()
            .expect("the slug's saved identity")
            .to_owned();
        assert!(
            created
                .iter()
                .any(|receipt| receipt["ticket"] == saved.as_str()),
            "{slug}: its receipt names {saved}"
        );
        state["tickets"][slug] = Value::from(format!("{saved}-resaved"));
    }
    std::fs::write(&path, serde_json::to_string_pretty(&state).expect("JSON"))
        .expect("the batch state is written");

    let settled = world.ok("settle", &["settle", "--batch", BATCH], "");
    assert!(settled.get("needs_attention").is_none(), "{settled}");
    assert!(settled.get("unresolved").is_none(), "{settled}");
    assert!(settled.get("pending").is_none(), "{settled}");
    assert!(world.root.join("settled.log").is_file(), "the hook ran");
    assert_eq!(
        std::fs::read_to_string(&journal).expect("the journal"),
        receipts,
        "nothing was published again"
    );
    whole(&world);
    settled
}

#[test]
fn a_delivered_copy_settles_after_its_slugs_saved_identity_changed_since_its_receipt() {
    let settled = settled_after_a_resave(false);
    assert_eq!(
        settled["read_back"], 0,
        "each receipt confirmed its copy: {settled}"
    );
}

#[test]
fn a_delivered_copy_its_receipt_left_unconfirmed_is_read_back_after_its_saved_identity_changed() {
    let settled = settled_after_a_resave(true);
    assert_eq!(
        settled["read_back"], 2,
        "both copies were read back: {settled}"
    );
    assert_eq!(
        settled["confirmed"], 2,
        "the read-back found both copies delivered: {settled}"
    );
}
