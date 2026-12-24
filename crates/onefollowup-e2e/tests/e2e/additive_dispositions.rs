//! The additive-dispositions journey: an input filed under one root cause in a first pass gains
//! a second in a later one. An answer that keeps the carried disposition, kind and root cause
//! and adds the new one is accepted and published; one naming another disposition, dropping
//! the carried root cause or changing the kind is refused as a second disposition, and
//! nothing is published or carried for it.

use serde_json::{Value, json};

use crate::world::{Ticket, World, answer};

const BATCH: &str = "nightly-2026-11-21";

/// A host of two kinds, under the shipped dispositions.
const CONFIG: &str = "host_label: build-host-1
kinds:
  - {name: root-cause, description: One root cause.}
  - {name: regression, description: A behaviour that used to hold.}
";

const FIRST: &str = "layout-save-reads-size-twice";
const SECOND: &str = "layout-restore-ignores-scale";

/// The batch's carried dispositions.
fn carried(world: &World) -> Vec<Value> {
    let path = world
        .work()
        .join(format!("dispositions/{BATCH}.carried.json"));
    let carried: Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("carried")).expect("JSON");
    carried["dispositions"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// Answer `draft` as given, run `check`, and require it to refuse the answer as a second
/// disposition, `publish` to refuse, and nothing to reach the destination.
fn refused(world: &mut World, draft: &str, entry: &Value) {
    let before = world.items("followups");
    world.answer(BATCH, std::slice::from_ref(entry));
    let (checked, _) = world.fails_printing(1, &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], false, "{entry}: {checked}");
    assert!(
        checked["problems"]
            .as_array()
            .expect("problems")
            .iter()
            .any(|one| {
                one["subject"] == draft
                    && one["message"] == "the input carries 2 dispositions; give it exactly one"
            }),
        "{entry}: {checked}"
    );
    world.fails(2, &["publish", "--batch", BATCH], "");
    assert_eq!(
        world.items("followups"),
        before,
        "{entry}: nothing published"
    );
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one journey over three passes, end to end"
)]
fn a_filed_input_gains_a_root_cause_and_its_settled_answer_is_never_replaced() {
    let mut world = World::new(&["followups"], CONFIG);
    let draft = world.draft(
        BATCH,
        "a layout save loses the layout",
        &["src/layout.rs"],
        "Saving while resizing loses the layout.\n",
    );

    // The first pass files the input under one root cause.
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let first = Ticket::new(FIRST, "a layout save reads one window size", &[&draft]);
    world.ticket(BATCH, &first);
    world.ok("agent", &["ticket", "copy", "--batch", BATCH, FIRST], "");
    world.answer(
        BATCH,
        &[answer(&draft, "root-cause", "filed", &[FIRST], "Verified.")],
    );
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    world.ok("publish", &["publish", "--batch", BATCH], "");
    world.ok("settle", &["settle", "--batch", BATCH], "");
    assert_eq!(world.filed("followups").len(), 1);

    // The second pass finds a second root cause of the same input.
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let held = carried(&world);
    assert_eq!(held.len(), 1, "{held:?}");
    let second = Ticket::new(SECOND, "a layout restore ignores the scale", &[&draft]);
    world.ticket(BATCH, &second);
    world.ok("agent", &["ticket", "copy", "--batch", BATCH, SECOND], "");

    // Every answer but an addition is a second disposition.
    refused(
        &mut world,
        &draft,
        &answer(
            &draft,
            "root-cause",
            "not-reproducible",
            &[],
            "It no longer holds.",
        ),
    );
    refused(
        &mut world,
        &draft,
        &answer(&draft, "root-cause", "filed", &[SECOND], "Verified."),
    );
    refused(
        &mut world,
        &draft,
        &answer(&draft, "regression", "filed", &[FIRST, SECOND], "Verified."),
    );
    assert_eq!(
        carried(&world),
        held,
        "the carried answer keeps its kind and its one root cause"
    );
    assert_eq!(held[0]["kind"], "root-cause");
    assert_eq!(held[0]["root_causes"], json!([FIRST]));

    // The addition: the carried answer, and the new root cause.
    world.answer(
        BATCH,
        &[answer(
            &draft,
            "root-cause",
            "filed",
            &[FIRST, SECOND],
            "Verified.",
        )],
    );
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    let created: Vec<&Value> = published["outcomes"]
        .as_array()
        .expect("outcomes")
        .iter()
        .filter(|one| one["op"] == "copy" && one["outcome"] == "created")
        .collect();
    assert_eq!(created.len(), 1, "the new root cause is filed: {published}");
    world.ok("settle", &["settle", "--batch", BATCH], "");
    assert_eq!(world.filed("followups").len(), 2);

    // The next pass carries the addition in the answer's place.
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let held = carried(&world);
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0]["disposition"], "filed");
    assert_eq!(held[0]["kind"], "root-cause");
    assert_eq!(held[0]["root_causes"], json!([FIRST, SECOND]));
}
