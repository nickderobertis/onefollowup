//! Shared boards: every listed board but the top-level destination is one people keep work and
//! workflow states of their own on. Grooming acts there only on the tickets holding the
//! follow-up record onefollowup files with — a ticket without it is never selected, snapshotted,
//! named as a duplicate, closed or commented on, and is counted `not_filed` — and a filed ticket
//! at a status no role maps (`unknown`, a team's own Blocked) is claimed: judged, never closed or
//! folded, left for a person. On the destination a fixed ticket at such a status is still closed.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::across_boards::{filed, sources};
use super::world::{DESTINATION, Runner, World, verdict_on};

const WIDGETS: &str = "github.com/example/widgets";
const LEDGER: &str = "github.com/example/ledger";

/// The shared boards' tickets no grooming may touch, and the filed ones at an unmapped status.
const UNFILED: [&str; 2] = ["routed:r-unfiled", "accepted:a-unfiled"];
const BLOCKED: [&str; 2] = ["routed:r-blocked", "accepted:a-blocked"];

/// Every ticket file of the world's boards, by qualified id.
fn files(world: &World) -> BTreeMap<String, String> {
    UNFILED
        .iter()
        .chain(&BLOCKED)
        .map(|item| ((*item).to_owned(), world.item_text(item)))
        .collect()
}

/// Every rule a refused check named, as `(rule, ticket)`.
fn refused_rules(printed: &Value) -> Vec<(String, String)> {
    printed["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .map(|problem| {
            (
                problem["rule"].as_str().expect("a rule").to_owned(),
                problem["ticket"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

#[allow(
    clippy::too_many_lines,
    reason = "two shared boards and the destination prepared, refused, checked and published"
)]
pub fn shared_boards_groom_only_filed_tickets_and_leave_unmapped_statuses_to_people(
    runner: &dyn Runner,
) {
    let world = World::new();
    world.boards(
        "    routes:\n      - repositories: [\"github.com/example/ledger\"]\n        to: routed\n",
        "  routed:\n    plugin: local-md\n    config:\n      root: routed-root\n  accepted:\n    plugin: local-md\n    config:\n      root: accepted-root\n",
        "host_label: groom-host\nticket_sources: [accepted]\n",
    );
    world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
    world.repository(LEDGER, &[("src/close.rs", "close\n")]);
    let widgets_fix = world.commit(WIDGETS, &[("src/a.rs", "a fixed\n")], "fix a");
    let ledger_fix = world.commit(
        LEDGER,
        &[("src/close.rs", "close fixed\n")],
        "fix the close",
    );
    // On the destination, every open ticket is groomed, a status no role maps included.
    world.ticket(
        "d-blocked",
        "widgets: the save loses the window size",
        "blocked",
        &[WIDGETS],
        "The save loses the size.",
    );
    for (board, repository) in [("routed", LEDGER), ("accepted", WIDGETS)] {
        let prefix = &board[..1];
        filed(
            &world,
            &format!("{board}:{prefix}-filed"),
            "backlog",
            repository,
            &format!("the-{board}-cause"),
            "Filed by a follow-up batch.",
        );
        filed(
            &world,
            &format!("{board}:{prefix}-blocked"),
            "blocked",
            repository,
            &format!("the-{board}-blocked-cause"),
            "Filed by a follow-up batch, and blocked by its team.",
        );
        world.board_ticket(
            board,
            &format!("{prefix}-unfiled"),
            "widgets: a team's own work item",
            "backlog",
            &[repository],
            "A person's own work, which no follow-up batch filed.",
            None,
        );
    }
    let before = files(&world);

    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    assert_eq!(
        sources(&prepared),
        [
            (DESTINATION.to_owned(), 1, 0, 1),
            ("routed".to_owned(), 3, 1, 2),
            ("accepted".to_owned(), 3, 1, 2),
        ],
        "{prepared:#}"
    );
    assert_eq!(
        prepared["protected"], 2,
        "both shared blocked tickets are claimed"
    );
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    let selected = world.selected(&batch);
    let snapshot = std::fs::read_to_string(world.batch(&batch).join("snapshot.json"))
        .expect("one group's snapshot");
    for unfiled in UNFILED {
        assert!(
            !selected.contains(&unfiled.to_owned()),
            "{unfiled} is selected"
        );
        assert!(!snapshot.contains(unfiled), "{unfiled} is in the snapshot");
    }
    assert!(!snapshot.contains("A person's own work"), "{snapshot}");
    let protection = &world.batch_record(&batch)["open"];
    for blocked in BLOCKED {
        assert_eq!(protection[blocked], "claimed", "{blocked}: {protection}");
    }
    assert_eq!(protection["followups:d-blocked"], "unprotected");

    // A duplicate named among the unfiled tickets is refused, as no open ticket of the snapshot.
    let (widgets_fix, ledger_fix) = (widgets_fix.as_str(), ledger_fix.as_str());
    let verdicts = |unfiled_duplicate: bool| {
        move |item: &str| match item {
            "followups:d-blocked" | "accepted:a-blocked" => {
                verdict_on(item, "fixed", Some(widgets_fix), &["src/a.rs"], None)
            }
            "routed:r-blocked" => {
                verdict_on(item, "obsolete", Some(ledger_fix), &["src/close.rs"], None)
            }
            "routed:r-filed" if unfiled_duplicate => verdict_on(
                item,
                "keep",
                None,
                &["src/close.rs"],
                Some("routed:r-unfiled"),
            ),
            "routed:r-filed" => {
                verdict_on(item, "fixed", Some(ledger_fix), &["src/close.rs"], None)
            }
            _ => verdict_on(item, "keep", None, &["src/a.rs"], None),
        }
    };
    world.verdicts_on(&batch, verdicts(true));
    let refused = world.json(runner, 2, &["groom", "check", "--batch", &batch]);
    assert!(
        refused_rules(&refused).contains(&(
            "duplicate-of-unknown".to_owned(),
            "routed:r-filed".to_owned()
        )),
        "{refused:#}"
    );

    // The blocked tickets' closing verdicts are judged and left for a person.
    world.verdicts_on(&batch, verdicts(false));
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    let plan = &checked["plan"];
    let closed: Vec<&str> = plan["fixed"]
        .as_array()
        .expect("fixed")
        .iter()
        .map(|entry| entry["ticket"].as_str().expect("a ticket"))
        .collect();
    assert_eq!(
        closed,
        ["followups:d-blocked", "routed:r-filed"],
        "{plan:#}"
    );
    let left: BTreeMap<&str, &str> = plan["kept"]
        .as_array()
        .expect("kept")
        .iter()
        .filter_map(|entry| {
            Some((
                entry["ticket"].as_str()?,
                entry["left_for_person"].as_str()?,
            ))
        })
        .collect();
    for blocked in BLOCKED {
        assert!(
            left.get(blocked).is_some_and(|why| why.contains("claimed")),
            "{blocked} is left for a person as claimed: {plan:#}"
        );
    }

    // A plan closing a blocked ticket, or folding it, is refused as claimed work.
    let plan_path = world.batch(&batch).join("plan.json");
    let held: Value =
        serde_json::from_str(&std::fs::read_to_string(&plan_path).expect("plan.json"))
            .expect("JSON");
    let entry = |ticket: &str| {
        plan["kept"]
            .as_array()
            .expect("kept")
            .iter()
            .find(|entry| entry["ticket"] == ticket)
            .cloned()
            .expect("kept")
    };
    let mut closing = held.clone();
    let mut accepted_close = entry("accepted:a-blocked");
    accepted_close["left_for_person"] = Value::Null;
    closing["plan"]["fixed"]
        .as_array_mut()
        .expect("fixed")
        .push(accepted_close);
    let mut routed_fold = entry("routed:r-blocked");
    routed_fold["left_for_person"] = Value::Null;
    routed_fold["duplicate_of"] = json!("routed:r-filed");
    closing["plan"]["duplicates"] = json!([routed_fold]);
    std::fs::write(&plan_path, closing.to_string()).expect("a person's plan");
    let refused = world.json(runner, 2, &["groom", "check", "--batch", &batch]);
    let rules = refused_rules(&refused);
    assert!(
        rules.contains(&("claimed-closed".to_owned(), "accepted:a-blocked".to_owned()))
            && rules.contains(&("claimed-folded".to_owned(), "routed:r-blocked".to_owned())),
        "{refused:#}"
    );
    std::fs::remove_file(&plan_path).expect("removed");
    world.json(runner, 0, &["groom", "check", "--batch", &batch]);

    let published = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    assert_eq!(published["mismatched"], json!([]), "{published:#}");
    assert_eq!(
        world.status_of("followups:d-blocked"),
        "done",
        "the destination's fixed ticket at an unmapped status is closed as before"
    );
    assert_eq!(world.status_of("routed:r-filed"), "done");
    assert_eq!(
        files(&world),
        before,
        "publish changed and commented on no unfiled or blocked ticket"
    );
    for blocked in BLOCKED {
        assert!(world.comments_of(blocked).is_empty(), "{blocked}");
        assert!(world.groom_record_of(blocked).is_none(), "{blocked}");
    }
}
