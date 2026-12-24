//! What the shipped verifying task tells the agent to write and to run: its example of the
//! answers file is one `check` reads, under the shipped policy and one renaming its kinds and
//! dispositions, and every verb it names is one this binary implements.

use std::collections::BTreeSet;

use regex::Regex;
use serde_json::{Value, json};

use crate::world::{Ticket, World, filed_body, filed_item};

const BATCH: &str = "nightly-2026-12-24";
const SLUG: &str = "layout-save-reads-size-twice";

const SHIPPED: &str = "host_label: build-host-1\n";

/// A policy sharing no kind or disposition name with the shipped one, whose first kind files
/// nothing and whose defaults leave out the first disposition that files no ticket.
const RENAMED: &str = "host_label: build-host-1
dispositions:
  - {name: parked, description: Nobody looks at it now., requires: [reason]}
  - {name: raised, description: Raised as a ticket., requires: [ticket]}
  - {name: mended, description: A change addressed it., requires: [change]}
default_dispositions: [raised, mended]
default_kind: defect
kinds:
  - {name: question, description: Something to ask., dispositions: [mended]}
  - {name: defect, description: Something broken.}
";

/// A world whose batch holds two drafts, the first with a duplicate candidate; and the drafts.
fn prepared(config: &str) -> (World, [String; 2], String) {
    let mut world = World::new(&["followups"], config);
    world.item(
        "followups",
        "older",
        &filed_item(
            "widgets: a layout save drops the palette",
            "nightly-2026-12-01",
            "layout-save-drops-palette",
            &json!({}),
            "medium",
        ),
        &filed_body("A layout save keeps the palette, in `src/layout.rs`."),
    );
    let drafts = [
        ("a layout save loses the window size", "src/layout.rs"),
        ("the export dialog drops titles", "src/export.rs"),
    ]
    .map(|(title, path)| world.draft(BATCH, title, &[path], "Seen on a nightly run.\n"));
    let printed = world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let task = std::fs::read_to_string(printed["task_template"].as_str().expect("a path"))
        .expect("the task");
    (world, drafts, task)
}

/// The JSON example the task shows under "The answers".
fn example(task: &str) -> Value {
    let (_, section) = task.split_once("\n## The answers\n").expect("the section");
    let (_, fenced) = section.split_once("\n```json\n").expect("an example");
    let (text, _) = fenced.split_once("\n```\n").expect("its end");
    serde_json::from_str(text).unwrap_or_else(|error| panic!("{error}: {text}"))
}

/// The example written as the batch's answers with only its ids replaced is sound, and shows
/// the answers `expected` as `(kind, disposition)`.
fn example_is_read(config: &str, expected: [(&str, &str); 2]) {
    let (mut world, drafts, task) = prepared(config);
    let mut shown = example(&task);
    let shows: Vec<(&str, &str)> = shown["dispositions"]
        .as_array()
        .expect("answers")
        .iter()
        .map(|one| {
            (
                one["kind"].as_str().expect("a kind"),
                one["disposition"].as_str().expect("a disposition"),
            )
        })
        .collect();
    assert_eq!(shows, expected);

    let path = world.work().join(format!("dispositions/{BATCH}.json"));
    let skeleton: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("prepare wrote it"))
            .expect("JSON");
    for kept in ["schema", "run"] {
        assert_eq!(
            shown[kept], skeleton[kept],
            "`{kept}` is as prepare wrote it"
        );
    }

    let mut ticket = Ticket::new(SLUG, "a layout save reads the size twice", &[&drafts[0]]);
    if expected[0].0 != "root-cause" {
        ticket.extra = vec![("kind".to_owned(), json!(expected[0].0))];
    }
    world.ticket(BATCH, &ticket);
    world.ok("agent", &["ticket", "copy", "--batch", BATCH, SLUG], "");
    let candidates = world.candidates(BATCH, &drafts[0]);
    assert_eq!(candidates.len(), 1, "{candidates:?}");
    for (at, draft) in drafts.iter().enumerate() {
        assert_eq!(shown["drafts"][at], shown["dispositions"][at]["draft"]);
        shown["drafts"][at] = json!(draft);
        shown["dispositions"][at]["draft"] = json!(draft);
    }
    shown["dispositions"][0]["root_causes"][0] = json!(SLUG);
    shown["dispositions"][0]["dismissed"][0]["item"] = candidates[0]["item"].clone();
    std::fs::write(&path, shown.to_string()).expect("written");
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");

    // The field an agent guesses without the example is refused, so the check above means
    // the example's own names are the ones read.
    let entry = shown["dispositions"][0].as_object_mut().expect("an answer");
    let draft = entry.remove("draft").expect("a draft");
    entry.insert("id".to_owned(), draft);
    std::fs::write(&path, shown.to_string()).expect("written");
    let refused = world.fails(1, &["check", "--batch", BATCH], "");
    assert!(refused.contains("unknown field `id`"), "{refused}");
}

#[test]
fn the_tasks_answers_example_is_read_under_the_shipped_policy() {
    example_is_read(
        SHIPPED,
        [("root-cause", "filed"), ("root-cause", "not-reproducible")],
    );
}

#[test]
fn the_tasks_answers_example_is_read_under_a_policy_renaming_its_kinds_and_dispositions() {
    example_is_read(RENAMED, [("defect", "raised"), ("question", "mended")]);
}

/// Arguments each verb the task names parses; a verb the task newly names is added here.
fn arguments(verb: &str) -> &'static [&'static str] {
    const NOWHERE: &str = "nightly-unprepared";
    match verb {
        "check" | "publish" | "settle" => &["--batch", NOWHERE],
        "kinds" | "statuses" => &[],
        "ticket copy" | "ticket validate" => &["--batch", NOWHERE, "a-ticket"],
        "ticket board-status" | "ticket re-estimate" => &["--batch", NOWHERE, "followups:older"],
        "ticket comment" => &[
            "--batch",
            NOWHERE,
            "--item",
            "followups:older",
            "--root-cause",
            "a-cause",
        ],
        "ticket relate" => &[
            "--batch",
            NOWHERE,
            "--relation",
            "of-error",
            "--from",
            "a",
            "--to",
            "followups:older",
        ],
        "ticket search" => &["--batch", NOWHERE, "--ticket", "a-ticket", "layout"],
        _ => panic!("the task names `onefollowup {verb}`: give it arguments it parses here"),
    }
}

#[test]
fn every_verb_the_task_names_is_implemented() {
    let (world, _, task) = prepared(SHIPPED);
    let named = Regex::new(r"`onefollowup\s+((?:ticket|comments|groom|config)\s+[a-z-]+|[a-z-]+)")
        .expect("valid");
    let verbs: BTreeSet<String> = named
        .captures_iter(&task)
        .map(|found| found[1].split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    assert!(
        verbs.contains("check") && verbs.contains("ticket copy"),
        "{verbs:?}"
    );
    for verb in &verbs {
        let args: Vec<&str> = verb
            .split(' ')
            .chain(arguments(verb).iter().copied())
            .collect();
        let ran = world.run(&args, "Seen again.\n");
        let stderr = String::from_utf8_lossy(&ran.stderr);
        assert!(
            !stderr.contains("not implemented") && !stderr.contains("Usage:"),
            "{verb}: {stderr}"
        );
    }
}
