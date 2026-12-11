//! Re-checking a cause: an open ticket of a relation's `to` kind whose every related ticket has
//! closed — at least one since its `groom` record — is selected `symptoms-closed` the next pass,
//! whatever the relation's `rollup`, and is closed only on a verdict that says so; once a pass
//! has weighed those symptoms it is not selected for them again. Without a relation, prepare
//! reads no relations at all. Its task names only the symptoms on its own board group's boards,
//! counting the rest.

use onefollowup::store::EdgeWrite;
use serde_json::{Value, json};

use super::across_boards::{FILED_BY, HOST, operations};
use super::world::{Runner, World, filed_body, filed_record, verdict_on};

const WIDGETS: &str = "github.com/example/widgets";

/// Three kinds — the default `root-cause`, its `symptom`, and the fixed-priority `incident` —
/// and two relations from `symptom`: `causes` into `root-cause` held as a parent, rolling up
/// its maximum, and `explains` into `incident` held as a link, rolling up nothing.
const KINDS: &str = "kinds:\n  - {name: root-cause, description: one root cause}\n  - {name: symptom, description: one place a root cause shows}\n  - {name: incident, description: an outage, priority: {fixed: high}}\n";
const RELATIONS: &str = "relations:\n  - {name: causes, from: symptom, to: root-cause, cardinality: many-to-one, decided_by: agent, store: parent, rollup: max}\n  - {name: explains, from: symptom, to: incident, cardinality: many-to-many, decided_by: agent, store: link}\n";

/// File `item` of `kind` at `status`, its title and body naming `text`.
fn file(world: &World, item: &str, kind: &str, status: &str, text: &str) {
    let (board, id) = item.split_once(':').expect("a qualified id");
    let mut record = filed_record(FILED_BY, text, WIDGETS, HOST);
    record["kind"] = json!(kind);
    world.board_ticket(
        board,
        id,
        &format!("widgets: {text}"),
        status,
        &[WIDGETS],
        &filed_body(&format!("The {text}."), "Seen once."),
        Some(&record),
    );
}

/// Relate `symptom` to `cause` by `relation`'s store: a parent for `causes`, a link otherwise.
fn relate(world: &World, symptom: &str, cause: &str, relation: &str) {
    let edge = EdgeWrite {
        from: symptom.to_owned(),
        to: cause.to_owned(),
        link_type: relation.to_owned(),
    };
    let answered = if relation == "causes" {
        world.store().set_parents(&[edge])
    } else {
        world.store().add_links(&[edge])
    }
    .expect("the edge lands");
    assert_eq!(answered[0].outcome, "written", "{answered:?}");
}

/// The selected tickets of `batch` with their reasons, by id.
fn reasons(world: &World, batch: &str) -> Vec<(String, Vec<String>)> {
    world.batch_record(batch)["selected"]
        .as_array()
        .expect("selected")
        .iter()
        .map(|one| {
            (
                one["ticket"].as_str().expect("an id").to_owned(),
                one["reasons"]
                    .as_array()
                    .expect("reasons")
                    .iter()
                    .map(|reason| reason.as_str().expect("a reason").to_owned())
                    .collect(),
            )
        })
        .collect()
}

/// The task of the shard of `batch` holding `ticket`.
fn task_of(world: &World, batch: &str, ticket: &str) -> (String, String) {
    let record = world.batch_record(batch);
    let shard = record["shards"]
        .as_array()
        .expect("shards")
        .iter()
        .find(|shard| {
            shard["tickets"]
                .as_array()
                .expect("tickets")
                .contains(&json!(ticket))
        })
        .unwrap_or_else(|| panic!("a shard holds {ticket}: {record:#}"))
        .clone();
    let task = std::fs::read_to_string(shard["task"].as_str().expect("a task")).expect("task");
    let snapshot =
        std::fs::read_to_string(shard["snapshot"].as_str().expect("a snapshot")).expect("snap");
    (task, snapshot)
}

/// A keep verdict on `item`, or a fixed one at `fix` for a symptom.
fn judged(item: &str, fix: &str) -> Value {
    if item.contains(":s-") {
        verdict_on(item, "fixed", Some(fix), &["src/a.rs"], None)
    } else {
        verdict_on(item, "keep", None, &["src/a.rs"], None)
    }
}

/// One pass closes both symptoms of a parent-held cause (rolling up its maximum) and of a
/// link-held, fixed-priority incident (rolling up nothing), leaving both causes open; the next
/// pass selects exactly the two causes, `symptoms-closed`, their tasks naming the symptoms; a
/// `keep` verdict checked and published leaves them open; and the pass after selects nothing,
/// those symptoms already weighed.
#[allow(
    clippy::too_many_lines,
    reason = "three passes over one world, each asserted"
)]
pub fn a_cause_whose_symptoms_all_closed_is_rechecked_and_never_closed_for_it(runner: &dyn Runner) {
    let world = World::new();
    std::fs::write(
        world.root.join("onefollowup.yaml"),
        format!("host_label: {HOST}\n{KINDS}{RELATIONS}"),
    )
    .expect("the configuration");
    world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
    let fix = world.commit(WIDGETS, &[("src/a.rs", "a fixed\n")], "fix the save");
    file(
        &world,
        "followups:cause",
        "root-cause",
        "backlog",
        "save drops the size",
    );
    file(
        &world,
        "followups:incident",
        "incident",
        "backlog",
        "export outage",
    );
    for (symptom, cause, relation) in [
        ("followups:s-one", "followups:cause", "causes"),
        ("followups:s-two", "followups:cause", "causes"),
        ("followups:s-three", "followups:incident", "explains"),
        ("followups:s-four", "followups:incident", "explains"),
    ] {
        file(
            &world,
            symptom,
            "symptom",
            "backlog",
            &format!("{symptom} misbehaves"),
        );
        relate(&world, symptom, cause, relation);
    }

    // The first pass: every ticket is new; the symptoms are fixed, the causes kept.
    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    let ops = operations(&prepared);
    assert_eq!(
        ops.iter().filter(|(op, _)| op == "relations").count(),
        2,
        "one relations read of the open causes, and one of the selected symptoms' edges, the relations being an agent's to decide: {ops:?}"
    );
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    assert!(
        reasons(&world, &batch)
            .iter()
            .all(|(_, why)| !why.iter().any(|one| one.starts_with("symptoms-closed"))),
        "no symptom is closed yet"
    );
    world.verdicts_on(&batch, |item| judged(item, &fix));
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    for symptom in ["s-one", "s-two", "s-three", "s-four"] {
        assert_eq!(world.status_of(&format!("followups:{symptom}")), "done");
    }
    for cause in ["followups:cause", "followups:incident"] {
        assert_eq!(world.status_of(cause), "backlog", "{cause} stays open");
    }

    // The second pass selects exactly the two causes, each for its closed symptoms.
    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    let selected = reasons(&world, &batch);
    assert_eq!(
        selected
            .iter()
            .map(|(id, _)| id.as_str())
            .collect::<Vec<_>>(),
        ["followups:cause", "followups:incident"],
        "{selected:#?}"
    );
    for (cause, relation, symptoms) in [
        ("followups:cause", "causes", ["s-one", "s-two"]),
        ("followups:incident", "explains", ["s-three", "s-four"]),
    ] {
        let why = &selected
            .iter()
            .find(|(id, _)| id == cause)
            .expect("selected")
            .1;
        assert_eq!(why.len(), 1, "{cause}: {why:?}");
        assert!(
            why[0].starts_with("symptoms-closed: ") && why[0].contains(&format!("`{relation}`")),
            "{cause}: {why:?}"
        );
        let (task, _) = task_of(&world, &batch, cause);
        assert!(task.contains("symptoms-closed"), "{task}");
        for symptom in symptoms {
            assert!(
                task.contains(&format!("widgets: followups:{symptom} misbehaves")),
                "{cause}'s task names {symptom}: {task}"
            );
        }
        assert!(!task.contains("more on boards outside"), "{task}");
    }

    // Kept, checked and published: neither cause is closed for its symptoms alone.
    world.verdicts_on(&batch, |item| judged(item, &fix));
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    assert_eq!(checked["plan"]["fixed"], json!([]), "{checked:#}");
    assert_eq!(checked["plan"]["obsolete"], json!([]), "{checked:#}");
    let published = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    assert_eq!(published["mismatched"], json!([]), "{published:#}");
    for cause in ["followups:cause", "followups:incident"] {
        assert_eq!(world.status_of(cause), "backlog", "{cause} stays open");
    }

    // The symptoms are weighed: the next pass selects nothing.
    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    assert_eq!(prepared["shards"], json!([]), "{prepared:#}");
    assert_eq!(prepared["selected"], 0);
}

/// With kinds but no relation configured, prepare makes no relations read: the store calls are
/// those of a pass without the feature.
pub fn without_a_relation_prepare_reads_no_relations(runner: &dyn Runner) {
    let world = World::new();
    std::fs::write(
        world.root.join("onefollowup.yaml"),
        format!("host_label: {HOST}\n{KINDS}"),
    )
    .expect("the configuration");
    world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
    file(
        &world,
        "followups:cause",
        "root-cause",
        "backlog",
        "save drops the size",
    );
    file(
        &world,
        "followups:s-one",
        "symptom",
        "done",
        "a closed symptom",
    );
    let prepared = world.json(runner, 0, &["groom", "prepare", "--dry-run"]);
    let ops: Vec<String> = operations(&prepared)
        .into_iter()
        .map(|(op, _)| op)
        .collect();
    assert_eq!(ops, ["list", "comments-since"], "{prepared:#}");
    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    let ops: Vec<String> = operations(&prepared)
        .into_iter()
        .map(|(op, _)| op)
        .collect();
    assert_eq!(ops, ["list", "comments-since", "read"], "{prepared:#}");
    let batch = prepared["batch"].as_str().expect("a batch");
    assert_eq!(
        reasons(&world, batch),
        [(
            "followups:cause".to_owned(),
            vec!["it holds no groom record".to_owned()]
        )]
    );
}

/// With a shared destination and `accepted`, and the private `vault-a` and `vault-b`, a cause on
/// the destination and one on `vault-a`, each related to a closed symptom on every board: the
/// shared cause's task and snapshot hold no private board's symptom text and count the two
/// hidden; `vault-a`'s hold no other board's and count the three hidden.
pub fn a_rechecked_causes_task_names_only_its_own_groups_symptoms(runner: &dyn Runner) {
    let world = super::board_groups::world(&format!("{KINDS}{RELATIONS}"));
    world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
    let causes = ["followups:cause", "vault-a:cause"];
    for cause in causes {
        file(&world, cause, "incident", "backlog", "the export outage");
    }
    for board in super::board_groups::BOARDS.map(|(board, _)| board) {
        let token = super::board_groups::token(board);
        for cause in causes {
            let symptom = format!("{board}:s-{}", cause.split_once(':').expect("qualified").0);
            file(
                &world,
                &symptom,
                "symptom",
                "done",
                &format!("{token} symptom"),
            );
            relate(&world, &symptom, cause, "explains");
        }
    }

    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    for (cause, hidden) in [("followups:cause", 2), ("vault-a:cause", 3)] {
        let why = reasons(&world, &batch)
            .into_iter()
            .find(|(id, _)| id == cause)
            .expect("the cause is selected")
            .1;
        assert!(
            why.iter().any(|one| one.starts_with("symptoms-closed: ")),
            "{cause}: {why:?}"
        );
        let board = cause.split_once(':').expect("qualified").0;
        let (task, snapshot) = task_of(&world, &batch, cause);
        let foreign = super::board_groups::foreign(board);
        super::board_groups::holds_none(&task, &foreign, &format!("{cause}'s task"));
        super::board_groups::holds_none(&snapshot, &foreign, &format!("{cause}'s snapshot"));
        for own in super::board_groups::allowed(board) {
            let token = super::board_groups::token(own);
            assert!(
                task.contains(&format!("{token} symptom")),
                "{cause}'s task names {own}'s symptom: {task}"
            );
        }
        assert!(
            task.contains(&format!(
                "{hidden} more on boards outside this shard's board group"
            )),
            "{cause}'s task counts the hidden symptoms: {task}"
        );
    }
}
