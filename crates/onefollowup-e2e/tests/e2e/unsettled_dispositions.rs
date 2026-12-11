//! The unsettled-dispositions journey: a batch answered over two passes, an input left open
//! under a disposition that does not settle until its root cause is ready. The first pass
//! checks and publishes without carrying that answer, and `settle` keeps the batch open naming
//! the input; the second pass asks for it again, files it, and settles.

use serde_json::{Value, json};

use crate::journey::{hooks, inputs};
use crate::world::{Ticket, World, answer};

const BATCH: &str = "nightly-2026-11-20";

/// A host whose catalogue holds `awaiting-fix`, which does not settle, with both hooks.
const CONFIG: &str = "host_label: build-host-1
hooks:
  batch_preparing: [inputs-hook]
  batch_settled: [settled-hook]
dispositions:
  - {name: filed, description: Filed., requires: [ticket]}
  - {name: not-reproducible, description: It does not hold., requires: [reason]}
  - name: awaiting-fix
    description: Its root cause is still being measured.
    requires: [reason]
    settles: false
";

/// The batch's carried dispositions, empty when none are carried yet.
fn carried(world: &World) -> Vec<Value> {
    let path = world
        .work()
        .join(format!("dispositions/{BATCH}.carried.json"));
    std::fs::read_to_string(path).map_or_else(
        |_| Vec::new(),
        |text| {
            let carried: Value = serde_json::from_str(&text).expect("JSON");
            carried["dispositions"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        },
    )
}

/// The drafts the batch's answers file answers.
fn answered(world: &World) -> Vec<String> {
    let path = world.work().join(format!("dispositions/{BATCH}.json"));
    let written: Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("prepare wrote it"))
            .expect("JSON");
    written["dispositions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| entry["draft"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one journey over two passes, end to end"
)]
fn an_input_left_unsettled_keeps_the_batch_open_until_a_later_pass_files_it() {
    let mut world = World::new(&["followups"], CONFIG);
    hooks(&world);
    inputs(&world, &json!([]));
    let ready = world.draft(
        BATCH,
        "a layout save reads one window size",
        &["src/layout.rs"],
        "Saving while resizing loses the layout.\n",
    );
    let open = world.draft(
        BATCH,
        "the gate is slow",
        &["src/gate.rs"],
        "The gate took 40 minutes.\n",
    );

    // The first pass: one input filed, the other left open while its cause is measured.
    let prepared = world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let task_path = prepared["task_template"]
        .as_str()
        .expect("a path")
        .to_owned();
    let task = std::fs::read_to_string(&task_path).expect("the task");
    assert!(
        task.contains("**`awaiting-fix` does not settle an input.**"),
        "the task names the disposition that does not settle"
    );
    let layout = Ticket::new(
        "layout-save-reads-size-twice",
        "a layout save reads one window size",
        &[&ready],
    );
    world.ticket(BATCH, &layout);
    world.ok(
        "agent",
        &["ticket", "copy", "--batch", BATCH, &layout.slug],
        "",
    );
    world.answer(
        BATCH,
        &[
            answer(
                &ready,
                "root-cause",
                "filed",
                &["layout-save-reads-size-twice"],
                "Verified.",
            ),
            answer(
                &open,
                "root-cause",
                "awaiting-fix",
                &[],
                "The fix is still being measured.",
            ),
        ],
    );
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(
        world.filed("followups").len(),
        1,
        "the filed input's ticket"
    );
    assert!(
        carried(&world).iter().all(|entry| entry["draft"] != open),
        "an answer that does not settle is never carried"
    );

    let (settled, stderr) = world.fails_printing(1, &["settle", "--batch", BATCH], "");
    assert_eq!(settled["unsettled"], json!([open]), "{settled}");
    assert_eq!(settled["needs_attention"], true, "{settled}");
    assert_eq!(settled["hook"], Value::Null, "{settled}");
    assert_eq!(settled["retired"], json!([]), "{settled}");
    assert!(stderr.contains(&open), "{stderr}");
    assert!(stderr.contains("the batch stays open"), "{stderr}");
    assert!(
        !world.root.join("settled.log").exists(),
        "no `batch_settled` hook ran"
    );
    assert!(
        std::path::Path::new(&task_path).exists(),
        "no working file was retired"
    );

    // The second pass asks for the open input again, with no carried answer.
    let prepared = world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let task = std::fs::read_to_string(prepared["task_template"].as_str().expect("a path"))
        .expect("the task");
    assert!(task.contains(&open), "the task lists the open input");
    let carried_drafts: Vec<Value> = carried(&world)
        .iter()
        .map(|entry| entry["draft"].clone())
        .collect();
    assert_eq!(
        carried_drafts,
        [json!(ready)],
        "only the settled answer is carried"
    );
    assert_eq!(
        answered(&world),
        [ready.as_str()],
        "the answers file no longer answers the open input"
    );

    let gate = Ticket::new("gate-runs-serially", "the gate is slow", &[&open]);
    world.ticket(BATCH, &gate);
    world.ok(
        "agent",
        &["ticket", "copy", "--batch", BATCH, &gate.slug],
        "",
    );
    world.answer(
        BATCH,
        &[answer(
            &open,
            "root-cause",
            "filed",
            &["gate-runs-serially"],
            "Measured: the fix holds.",
        )],
    );
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(world.filed("followups").len(), 2, "both inputs' tickets");
    let settled = world.ok("settle", &["settle", "--batch", BATCH], "");
    assert!(settled.get("unsettled").is_none(), "{settled}");
    assert_eq!(settled["hook"]["exit"], 0, "{settled}");
    assert!(
        world.root.join("settled.log").exists(),
        "the `batch_settled` hook ran once the batch settled"
    );
}
