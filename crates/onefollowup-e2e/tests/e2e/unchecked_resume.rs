//! A publish killed before its copy landed, its ticket then edited with no `check` since: the
//! retry resumes the copy, and sends nothing of the edit no passing check held.
//!
//! The killed publish is the library's `publish` in this process, GitHub's rate-limit state
//! doubled under the floor so the quota governor waits before its first record write, and
//! killed by its clock at that wait (as `governed_publish` does): its publish record is saved
//! and nothing reaches the store. Every other step is the built binary over local-md.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use onefollowup::api::BatchArgs;
use onefollowup::governor::{self, Parts, Pending, Reading, Readings};

use crate::governed_publish::{Killed, KilledAtFirstWait, settings, start};
use crate::journey::record;
use crate::world::{Ticket, World, answer};

const BATCH: &str = "nightly-2026-11-27";
const SLUG: &str = "layout-save-reads-size-twice";
const TITLE: &str = "a layout save reads the window size twice";
/// What the checked ticket says, and the edit nobody checked.
const CHECKED: &str = "Read the window size once per save.";
const UNCHECKED: &str = "Read the window size once per save. An edit no check held.";

/// Local-md's record writes under the floor (1000, floor 200, 150 left): the first waits.
struct UnderTheFloor;

impl Readings for UnderTheFloor {
    fn read<'a>(&'a self, _: &'a str) -> Pending<'a, Result<Vec<Reading>, String>> {
        let window = |resource: &str, remaining| Reading {
            resource: resource.to_owned(),
            limit: if resource == "local" { 1000 } else { 5000 },
            remaining,
            resets_at: start() + chrono::Duration::hours(1),
        };
        let readings = vec![
            window("local", 150),
            window("graphql", 5000),
            window("core", 5000),
        ];
        Box::pin(async move { Ok(readings) })
    }
}

/// The ticket file of the batch's one ticket.
fn ticket_file(world: &World) -> std::path::PathBuf {
    world
        .work()
        .join(format!("tasks/{BATCH}/tickets/{SLUG}.md"))
}

/// The batch's one ticket on the destination, if it landed.
fn filed(world: &World) -> Vec<String> {
    world
        .filed("followups")
        .into_iter()
        .filter(|(_, text)| record(text)["root_cause"] == SLUG)
        .map(|(_, text)| text)
        .collect()
}

/// A batch whose one ticket's copy is checked, then a publish of it killed before the copy
/// landed, then the ticket edited with no check since.
fn killed_then_edited() -> World {
    let mut world = World::new(&["followups"], "host_label: build-host-1\n");
    let draft = world.draft(BATCH, TITLE, &["src/layout.rs"], "Seen.\n");
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    world.ticket(BATCH, &Ticket::new(SLUG, TITLE, &[&draft]));
    world.ok("agent", &["ticket", "copy", "--batch", BATCH, SLUG], "");
    world.answer(
        BATCH,
        &[answer(&draft, "root-cause", "filed", &[SLUG], "Verified.")],
    );
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    assert!(
        std::fs::read_to_string(ticket_file(&world))
            .expect("the ticket")
            .contains(CHECKED)
    );

    let settings = settings(&world);
    let parts = Parts {
        clock: Arc::new(KilledAtFirstWait),
        readings: Some(Arc::new(UnderTheFloor)),
        notices: Arc::new(|_: &str| {}),
    };
    let killed = governor::with_parts(parts, || {
        std::panic::catch_unwind(AssertUnwindSafe(|| {
            onefollowup::api::publish(
                &settings,
                BatchArgs {
                    batch: BATCH.to_owned(),
                },
            )
        }))
    });
    let Err(payload) = killed else {
        panic!("the publish ran to its end: the gate never waited")
    };
    assert!(payload.is::<Killed>(), "killed at the gate's wait");
    assert!(filed(&world).is_empty(), "the copy never landed");
    assert!(world.receipts(BATCH).is_empty());

    let path = ticket_file(&world);
    let text = std::fs::read_to_string(&path).expect("the ticket");
    std::fs::write(&path, text.replacen(CHECKED, UNCHECKED, 1)).expect("edited");
    world
}

#[test]
fn a_resumed_copy_whose_ticket_changed_since_its_check_sends_none_of_the_change() {
    let mut world = killed_then_edited();

    // The retry, no check since the edit: the copy is withheld, naming what to do.
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(published["resumed"], 1, "{published}");
    assert_eq!(
        published["outcomes"][0]["outcome"], "unchecked",
        "{published}"
    );
    let why = published["outcomes"][0]["error"]
        .as_str()
        .unwrap_or_default();
    assert!(
        why.contains(&format!("onefollowup ticket copy --batch {BATCH} {SLUG}")),
        "{why}"
    );
    assert!(filed(&world).is_empty(), "nothing of the edit was sent");
    for (_, text) in world.items("followups") {
        assert!(
            !text.contains(UNCHECKED),
            "unchecked content landed: {text}"
        );
    }

    // Staged again and checked, the edit is held by a passing check, and it lands once.
    world.ok("agent", &["ticket", "copy", "--batch", BATCH, SLUG], "");
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(
        published["outcomes"][0]["outcome"], "created",
        "{published}"
    );
    let landed = filed(&world);
    assert_eq!(landed.len(), 1, "filed once");
    assert!(
        landed[0].contains(UNCHECKED),
        "the checked edit: {}",
        landed[0]
    );
}

#[test]
fn a_resumed_copy_whose_ticket_is_unchanged_since_its_check_is_sent() {
    // The same kill, the edit then taken back: the ticket reads as its check held it.
    let mut world = killed_then_edited();
    let path = ticket_file(&world);
    let text = std::fs::read_to_string(&path).expect("the ticket");
    std::fs::write(&path, text.replacen(UNCHECKED, CHECKED, 1)).expect("restored");

    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(published["resumed"], 1, "{published}");
    assert_eq!(
        published["outcomes"][0]["outcome"], "created",
        "{published}"
    );
    assert_eq!(filed(&world).len(), 1, "filed once");
    let settled = world.ok("settle", &["settle", "--batch", BATCH], "");
    assert!(settled.get("needs_attention").is_none(), "{settled}");
}
