//! Grooming by kind: a duplicate joins two tickets of one kind — under a kind whose duplicates are
//! `same` fields, only two whose listed fields are each set and equal — and a ticket names the
//! ticket causing it, and the relation, in `caused_by`. Check refuses every cause the schema
//! forbids; publish writes each edge in the verify loop's one `task parent set-many` and one
//! `task link add-many`, receipting an edge already held `exists`, and closes and folds neither
//! end for it. With no relation configured, prepare reads no edges and publish writes none.

use onefollowup::store::EdgeWrite;
use serde_json::{Value, json};

use super::across_boards::operations;
use super::board_groups;
use super::fix_check::{file_kind, refused_rules};
use super::world::{Runner, World, verdict_on};

const WIDGETS: &str = "github.com/example/widgets";
const VAULT_A: &str = "github.com/example/vaulta";

/// The declared field, and four kinds: `root-cause` and `incident` judged by the agent, and
/// `symptom` and `signal` duplicates when their `component` is equal.
const KINDS: &str = "fields:\n  component: {description: the component it shows in}\nkinds:\n  - {name: root-cause, description: one root cause}\n  - {name: incident, description: an outage, priority: {fixed: high}}\n  - {name: symptom, description: one place a root cause shows, duplicates: {same: [component]}}\n  - {name: signal, description: a measured signal, duplicates: {same: [component]}}\n";

/// Three relations from `symptom`: `causes` into `root-cause` held as a parent, many-to-one;
/// `explains` into `incident` held as a link; and the derived `shows` into `signal`.
const RELATIONS: &str = "relations:\n  - {name: causes, from: symptom, to: root-cause, cardinality: many-to-one, decided_by: agent, store: parent}\n  - {name: explains, from: symptom, to: incident, cardinality: many-to-many, decided_by: agent, store: link}\n  - {name: shows, from: symptom, to: signal, cardinality: many-to-one, decided_by: {match: [component]}, store: link}\n";

/// File `item` of `kind` about `repository`, its `component` field `component` when given.
fn filed(world: &World, item: &str, kind: &str, repository: &str, component: Option<&str>) {
    file_kind(
        world,
        item,
        kind,
        "backlog",
        repository,
        &format!("{item} misbehaves"),
    );
    if let Some(component) = component {
        let (board, id) = item.split_once(':').expect("a qualified id");
        let path = world.board_path(board, id);
        let text = std::fs::read_to_string(&path).expect("the ticket");
        let marker = format!("\"kind\":\"{kind}\"");
        assert!(text.contains(&marker), "{text}");
        std::fs::write(
            &path,
            text.replacen(
                &marker,
                &format!("{marker},\"fields\":{{\"component\":\"{component}\"}}"),
                1,
            ),
        )
        .expect("the field is recorded");
    }
}

/// Hold the edge `from` → `to` already, as an earlier batch's publish left it.
fn hold_parent(world: &World, from: &str, to: &str) {
    let answered = world
        .store()
        .set_parents(&[EdgeWrite {
            from: from.to_owned(),
            to: to.to_owned(),
            link_type: "causes".to_owned(),
        }])
        .expect("the edge lands");
    assert_eq!(answered[0].outcome, "written", "{answered:?}");
}

/// A `keep` verdict on `item`, naming `duplicate_of` and `caused_by` when given.
fn judged(item: &str, duplicate_of: Option<&str>, caused_by: Option<(&str, &str)>) -> Value {
    let mut line = verdict_on(item, "keep", None, &["src/a.rs"], duplicate_of);
    if let Some((ticket, relation)) = caused_by {
        line["caused_by"] = json!({"ticket": ticket, "relation": relation});
    }
    line
}

/// The verdicts the passing check holds: two folds within a kind, and three edges.
fn passing(item: &str) -> Value {
    match item {
        "followups:s-2" => judged(item, Some("followups:s-1"), None),
        "followups:rc-c" => judged(item, Some("followups:rc-b"), None),
        "followups:s-5" | "followups:s-7" => judged(item, None, Some(("followups:rc-a", "causes"))),
        "followups:s-6" => judged(item, None, Some(("followups:inc", "explains"))),
        _ => judged(item, None, None),
    }
}

/// Every refusal of a duplicate or cause, each on its own ticket, then the passing verdicts:
/// publish folds a `same` kind's matching duplicate and an agent-judged kind's, writes a parent
/// and a link edge in one call each, receipts the edge already held `exists`, and leaves every
/// end of an edge open.
#[allow(
    clippy::too_many_lines,
    reason = "four boards' kinds staged, refused eight ways, checked, published and read back"
)]
pub fn kinds_hold_duplicates_and_causes_and_publish_writes_each_edge_once(runner: &dyn Runner) {
    let world = board_groups::world(&format!("{KINDS}{RELATIONS}"));
    world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
    world.repository(VAULT_A, &[("src/a.rs", "a\n")]);
    for (item, kind, component) in [
        ("followups:rc-a", "root-cause", None),
        ("followups:rc-b", "root-cause", None),
        ("followups:rc-c", "root-cause", None),
        ("followups:inc", "incident", None),
        ("followups:sig", "signal", Some("save")),
        ("followups:s-1", "symptom", Some("save")),
        ("followups:s-2", "symptom", Some(" Save ")),
        ("followups:s-3", "symptom", Some("load")),
        ("followups:s-4", "symptom", None),
        ("followups:s-5", "symptom", Some("five")),
        ("followups:s-6", "symptom", Some("six")),
        ("followups:s-7", "symptom", Some("seven")),
        ("followups:s-8", "symptom", Some("eight")),
        ("followups:s-9", "symptom", Some("nine")),
        ("followups:s-10", "symptom", Some("ten")),
        ("followups:s-11", "symptom", Some("save")),
        ("followups:s-12", "symptom", Some("twelve")),
        ("followups:s-13", "symptom", Some("thirteen")),
        ("followups:s-14", "symptom", Some("save")),
        ("accepted:a-rc", "root-cause", None),
    ] {
        filed(&world, item, kind, WIDGETS, component);
    }
    filed(&world, "vault-a:va-rc", "root-cause", VAULT_A, None);
    hold_parent(&world, "followups:s-7", "followups:rc-a");
    hold_parent(&world, "followups:s-8", "followups:rc-b");

    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    let refusing = |item: &str| match item {
        "followups:s-3" | "followups:s-4" => judged(item, Some("followups:s-1"), None),
        "followups:s-9" => judged(item, Some("followups:rc-a"), None),
        "followups:s-8" => judged(item, None, Some(("followups:rc-a", "causes"))),
        "followups:s-10" => judged(item, None, Some(("followups:rc-a", "explains"))),
        "followups:s-11" => judged(item, None, Some(("followups:sig", "shows"))),
        "followups:s-12" => judged(item, None, Some(("accepted:a-rc", "causes"))),
        "followups:s-13" => judged(item, None, Some(("vault-a:va-rc", "causes"))),
        "followups:s-14" => judged(
            item,
            Some("followups:s-1"),
            Some(("followups:rc-a", "causes")),
        ),
        _ => passing(item),
    };
    world.verdicts_on(&batch, refusing);
    let refused = world.json(runner, 2, &["groom", "check", "--batch", &batch]);
    let mut rules = refused_rules(&refused);
    rules.sort();
    let mut expected: Vec<(String, String)> = [
        ("cause-across-groups", "followups:s-13"),
        ("cause-across-sources", "followups:s-12"),
        ("cause-already-set", "followups:s-8"),
        ("cause-and-duplicate", "followups:s-14"),
        ("cause-derived", "followups:s-11"),
        ("cause-relation", "followups:s-10"),
        ("duplicate-cross-kind", "followups:s-9"),
        ("duplicate-fields-differ", "followups:s-3"),
        ("duplicate-fields-differ", "followups:s-4"),
    ]
    .iter()
    .map(|(rule, ticket)| ((*rule).to_owned(), (*ticket).to_owned()))
    .collect();
    expected.sort();
    assert_eq!(rules, expected, "{refused:#}");

    world.verdicts_on(&batch, passing);
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    assert_eq!(
        checked["plan"]["edges"],
        json!([
            {"ticket": "followups:s-5", "cause": "followups:rc-a", "relation": "causes", "store": "parent"},
            {"ticket": "followups:s-6", "cause": "followups:inc", "relation": "explains", "store": "link"},
            {"ticket": "followups:s-7", "cause": "followups:rc-a", "relation": "causes", "store": "parent"},
        ]),
        "{checked:#}"
    );

    let published = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    let ops = operations(&published);
    for op in ["parent-set-many", "link-add-many"] {
        assert_eq!(
            ops.iter().filter(|(one, _)| one == op).count(),
            1,
            "one {op}: {ops:?}"
        );
    }
    let receipts: Value = serde_json::from_str(
        &std::fs::read_to_string(world.batch(&batch).join("receipts.json")).expect("receipts"),
    )
    .expect("JSON");
    let actions: Vec<(String, String)> = receipts["edges"]
        .as_array()
        .expect("edges")
        .iter()
        .map(|one| {
            (
                one["edge"]["ticket"].as_str().expect("a ticket").to_owned(),
                one["outcome"]["action"]
                    .as_str()
                    .expect("an action")
                    .to_owned(),
            )
        })
        .collect();
    assert_eq!(
        actions,
        [
            ("followups:s-5".to_owned(), "written".to_owned()),
            ("followups:s-6".to_owned(), "written".to_owned()),
            ("followups:s-7".to_owned(), "exists".to_owned()),
        ],
        "{receipts:#}"
    );
    let held = world
        .store()
        .relations(&["followups:s-5".to_owned(), "followups:s-6".to_owned()])
        .expect("the edges read");
    assert_eq!(held[0].parent.as_deref(), Some("followups:rc-a"));
    assert!(
        held[1].links.iter().any(|link| link.outgoing
            && link.link_type == "explains"
            && link.other == "followups:inc"),
        "{held:?}"
    );

    // Each fold within a kind closed one ticket; no edge closed or folded either end.
    let closed: Vec<&str> = ["followups:s-1", "followups:s-2"]
        .into_iter()
        .filter(|item| world.status_of(item) == "cancelled")
        .collect();
    assert_eq!(
        closed.len(),
        1,
        "one of the matching symptoms folds: {closed:?}"
    );
    let closed: Vec<&str> = ["followups:rc-b", "followups:rc-c"]
        .into_iter()
        .filter(|item| world.status_of(item) == "cancelled")
        .collect();
    assert_eq!(
        closed.len(),
        1,
        "one of the judged causes folds: {closed:?}"
    );
    for item in [
        "followups:s-5",
        "followups:s-6",
        "followups:s-7",
        "followups:rc-a",
        "followups:inc",
    ] {
        assert_eq!(world.status_of(item), "backlog", "{item} stays open");
        assert!(
            world.comments_of(item).is_empty(),
            "{item} is not commented on"
        );
    }

    // Published again, every edge is already receipted: nothing is written.
    let again = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    let ops = operations(&again);
    assert!(
        !ops.iter()
            .any(|(op, _)| op == "parent-set-many" || op == "link-add-many"),
        "{ops:?}"
    );
}

/// Kinds and no relation: prepare reads no edges, and publish writes none.
pub fn without_a_relation_grooming_reads_and_writes_no_edges(runner: &dyn Runner) {
    let world = World::new();
    std::fs::write(
        world.root.join("onefollowup.yaml"),
        format!("host_label: groom-host\n{KINDS}"),
    )
    .expect("the configuration");
    world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
    for (item, component) in [("followups:s-1", "save"), ("followups:s-2", "save")] {
        filed(&world, item, "symptom", WIDGETS, Some(component));
    }
    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    world.verdicts_on(&batch, |item| {
        judged(
            item,
            (item == "followups:s-2").then_some("followups:s-1"),
            None,
        )
    });
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    let published = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    for printed in [&prepared, &published] {
        let ops = operations(printed);
        assert!(
            !ops.iter().any(|(op, _)| {
                op == "relations" || op == "parent-set-many" || op == "link-add-many"
            }),
            "{ops:?}"
        );
    }
    assert_eq!(world.status_of("followups:s-2"), "cancelled");
}
