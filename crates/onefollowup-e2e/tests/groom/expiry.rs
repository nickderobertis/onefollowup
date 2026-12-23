//! Grooming's expiry under `groom.expire_after_days`, run by either suite's runner: which filed
//! tickets a pass closes for having no recent evidence — wherever their evidence sits against
//! the comment window — which it leaves open, and that deciding it reads nothing a pass with the
//! key unset would not; the evidence record every verified ticket's write carries; and the
//! expiry record a written batch marks reopened on a ticket a person reopened.
//!
//! local-md reports no creation time for a task, so a ticket's filing is its follow-up record's
//! `verified_at`, the other fact latest evidence is reckoned from.

use std::collections::BTreeMap;

use onefollowup::formats::groom::{GroomRecord, record_key};
use onefollowup::store::TaskChange;
use serde_json::{Value, json};

use super::world::{NAMESPACE, Runner, World, filed_record, keep};

const REPOSITORY: &str = "github.com/example/widgets";
const PATH: &str = "src/save.rs";
/// The batch whose evidence comments the tickets carry.
const FILED_BY: &str = "nightly-2026-09-01";

fn expiry_key() -> String {
    format!("{NAMESPACE}.expiry")
}

fn evidence_key() -> String {
    format!("{NAMESPACE}.evidence")
}

/// `days` days ago, RFC 3339 to the second.
fn days(days: i64) -> String {
    super::world::ago(days * 86_400)
}

/// An evidence comment's body: onefollowup's marker naming the ticket's root cause, last.
fn evidence(id: &str) -> String {
    format!(
        "Seen again on the nightly run.\n\n<!-- {NAMESPACE}:follow-up-comment run=\"{FILED_BY}\" root_cause=\"{id}\" -->"
    )
}

/// An evidence record of `at`.
fn evidence_record(at: &str) -> Value {
    json!({"schema_version": 1, "latest_evidence_at": at})
}

/// What one ticket of a journey holds.
#[derive(Clone)]
struct Filed {
    id: &'static str,
    status: &'static str,
    /// Whether it holds the follow-up record onefollowup files a ticket with.
    filed: bool,
    /// Its follow-up record's `verified_at`: when it was filed.
    filed_at: String,
    /// Its `groom` record's `verified_at`, current against the repository, or `None`.
    groomed_at: Option<String>,
    /// A `groom` record this does not read, in its place.
    unreadable_groom: bool,
    /// Its evidence record's time, or `None`.
    evidence_at: Option<String>,
    /// Its evidence comments' times.
    comments: Vec<String>,
    /// Its expiry record, or `None`.
    expiry: Option<Value>,
}

impl Filed {
    fn new(id: &'static str) -> Self {
        Self {
            id,
            status: "backlog",
            filed: true,
            filed_at: days(80),
            groomed_at: Some(days(1)),
            unreadable_groom: false,
            evidence_at: Some(days(40)),
            comments: Vec::new(),
            expiry: None,
        }
    }
}

/// Write `tickets` to `world`'s destination, each with its records and evidence comments.
fn place(world: &World, commit: &str, tickets: &[Filed]) {
    for one in tickets {
        let mut record = filed_record(FILED_BY, one.id, REPOSITORY, "build-host-1");
        record["verified_at"] = json!(one.filed_at);
        world.board_ticket(
            "followups",
            one.id,
            &format!("widgets: the save of {} loses the window size", one.id),
            one.status,
            &[REPOSITORY],
            &format!("`{PATH}` reads the window size twice ({}).", one.id),
            one.filed.then_some(&record),
        );
        let mut metadata: BTreeMap<String, Value> = BTreeMap::new();
        if let Some(at) = &one.groomed_at {
            let groomed: GroomRecord = world.groomed(one.id, at, REPOSITORY, commit, &[PATH], &[]);
            metadata.insert(record_key(NAMESPACE), groomed.to_value());
        }
        if one.unreadable_groom {
            metadata.insert(record_key(NAMESPACE), json!({"schema_version": 9}));
        }
        if let Some(at) = &one.evidence_at {
            metadata.insert(evidence_key(), evidence_record(at));
        }
        if let Some(expiry) = &one.expiry {
            metadata.insert(expiry_key(), expiry.clone());
        }
        if !metadata.is_empty() {
            world
                .store()
                .update_task(
                    &World::qualified(one.id),
                    &TaskChange {
                        metadata,
                        ..TaskChange::default()
                    },
                )
                .expect("the records are written");
        }
        for (at, when) in one.comments.iter().enumerate() {
            world.comment(
                one.id,
                &format!("c-{}-{at}", one.id),
                when,
                when,
                &evidence(one.id),
            );
        }
    }
}

/// A world of one repository and `tickets`, configured by `config`; answers it and the commit.
fn world_of(config: &str, tickets: &[Filed]) -> (World, String) {
    let world = World::new();
    let commit = world.repository(REPOSITORY, &[(PATH, "fn save() {}\n")]);
    std::fs::write(world.root.join("onefollowup.yaml"), config).expect("the configuration");
    place(&world, &commit, tickets);
    (world, commit)
}

const KEYED: &str = "groom: {expire_after_days: 30}\n";

/// The metadata `id` holds at `key` now.
fn held(world: &World, id: &str, key: &str) -> Option<Value> {
    world
        .read(id)
        .item
        .expect("the ticket is there")
        .metadata
        .get(key)
        .cloned()
}

/// `printed`'s destination store operations as `(op, source, items)`.
fn operations(printed: &Value) -> Vec<(String, String, u64)> {
    printed["store_operations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|one| one["destination"] == true)
        .map(|one| {
            (
                one["op"].as_str().unwrap_or_default().to_owned(),
                one["source"].as_str().unwrap_or_default().to_owned(),
                one["items"].as_u64().unwrap_or_default(),
            )
        })
        .collect()
}

/// `printed`'s destination store operations as `(op, source)`.
fn calls(printed: &Value) -> Vec<(String, String)> {
    operations(printed)
        .into_iter()
        .map(|(op, source, _)| (op, source))
        .collect()
}

/// The report `published` names.
fn report(published: &Value) -> Value {
    serde_json::from_str(
        &std::fs::read_to_string(published["report_json"].as_str().expect("a path"))
            .expect("report.json"),
    )
    .expect("JSON")
}

/// The outcome `report` gives `id`.
fn outcome_of(report: &Value, id: &str) -> Value {
    report["outcomes"]
        .as_array()
        .expect("outcomes")
        .iter()
        .find(|one| one["ticket"] == World::qualified(id))
        .cloned()
        .unwrap_or(Value::Null)
}

/// Prepare, play every shard's agent with `keep`, and check: answers the batch and the
/// prepared document.
fn prepared_and_checked(world: &World, runner: &dyn Runner) -> (String, Value) {
    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    world.verdicts(&batch, |id| keep(id, &[PATH]));
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    (batch, prepared)
}

/// The journey's tickets, by what each tests.
fn tickets() -> Vec<Filed> {
    vec![
        // Selected (no groom record) and decided from its whole comment list.
        Filed {
            groomed_at: None,
            evidence_at: Some(days(31)),
            comments: vec![days(31)],
            ..Filed::new("evidence-31-days")
        },
        // Covered by the window: decided from its evidence record.
        Filed::new("verified-yesterday"),
        Filed {
            groomed_at: None,
            comments: vec![days(5)],
            ..Filed::new("evidence-5-days")
        },
        Filed {
            filed_at: days(10),
            ..Filed::new("filed-10-days")
        },
        Filed {
            status: "todo",
            ..Filed::new("stale-todo")
        },
        Filed {
            status: "in-progress",
            ..Filed::new("stale-in-progress")
        },
        Filed {
            filed: false,
            ..Filed::new("stale-unfiled")
        },
        Filed {
            groomed_at: None,
            evidence_at: None,
            comments: vec![days(50)],
            ..Filed::new("stale-no-evidence-record")
        },
        Filed {
            expiry: Some(json!({
                "schema_version": 1,
                "expired_at": days(20),
                "latest_evidence_at": days(60),
                "by": "groom-20261203T000000000Z",
                "reopened_at": days(10),
            })),
            ..Filed::new("reopened-10-days")
        },
        Filed::new("late-evidence"),
    ]
}

pub fn a_keyed_pass_expires_exactly_the_tickets_without_recent_evidence(runner: &dyn Runner) {
    let placed = tickets();
    let (world, _) = world_of(KEYED, &placed);
    let before: BTreeMap<String, usize> = placed
        .iter()
        .map(|one| (one.id.to_owned(), world.comments(one.id).len()))
        .collect();

    let (batch, prepared) = prepared_and_checked(&world, runner);
    assert_eq!(prepared["expiring"], 5, "{prepared:#}");
    let sharded: Vec<String> = prepared["shards"]
        .as_array()
        .expect("shards")
        .iter()
        .map(|shard| shard["shard"].as_str().expect("a shard").to_owned())
        .collect();
    assert_eq!(sharded.len(), 1, "{prepared:#}");
    let record = world.batch_record(&batch);
    let mut asked: Vec<&str> = record["shards"][0]["tickets"]
        .as_array()
        .expect("tickets")
        .iter()
        .map(|one| one.as_str().expect("an id"))
        .collect();
    asked.sort_unstable();
    assert_eq!(
        asked,
        [
            "followups:evidence-5-days",
            "followups:stale-no-evidence-record"
        ],
        "an expiring ticket goes to no agent"
    );
    let plan: Value = serde_json::from_str(
        &std::fs::read_to_string(world.batch(&batch).join("plan.json")).expect("plan.json"),
    )
    .expect("JSON");
    let mut left: Vec<(String, String)> = plan["plan"]["kept"]
        .as_array()
        .expect("kept")
        .iter()
        .filter(|one| one["verdict"] == "expired")
        .map(|one| {
            (
                one["ticket"].as_str().expect("an id").to_owned(),
                one["left_for_person"].as_str().expect("why").to_owned(),
            )
        })
        .collect();
    left.sort();
    assert_eq!(left.len(), 2, "{plan:#}");
    assert_eq!(left[0].0, "followups:stale-in-progress");
    assert!(left[0].1.contains("claimed"), "{left:?}");
    assert_eq!(left[1].0, "followups:stale-todo");
    assert!(left[1].1.contains("accepted role's status"), "{left:?}");

    // Evidence lands on one between prepare and publish: its close is held to the listed version.
    world.comment(
        "late-evidence",
        "c-late",
        &days(0),
        &days(0),
        &evidence("late-evidence"),
    );
    let published = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    assert_eq!(published["mismatched"], json!([]), "{published:#}");
    let report = report(&published);

    for id in ["evidence-31-days", "verified-yesterday"] {
        assert_eq!(world.status(id), "cancelled", "{id} is expired");
        let expiry = held(&world, id, &expiry_key()).expect("an expiry record");
        assert_eq!(expiry["by"], batch.as_str(), "{id}: {expiry}");
        assert_eq!(expiry["reopened_at"], Value::Null, "{id}: {expiry}");
        assert_eq!(expiry["schema_version"], 1, "{id}: {expiry}");
        assert_eq!(
            world.comments(id).len(),
            before[id],
            "{id}: an expiry posts no comment"
        );
        assert_eq!(outcome_of(&report, id)["outcome"], "closed", "{id}");
        assert_eq!(outcome_of(&report, id)["action"], "expire", "{id}");
    }
    assert_eq!(
        held(&world, "evidence-31-days", &expiry_key()).expect("expiry")["latest_evidence_at"],
        placed[0].comments[0].as_str(),
        "the expiry records the newest evidence it was decided from"
    );
    for one in placed.iter().skip(2) {
        assert_ne!(world.status(one.id), "cancelled", "{} stays open", one.id);
        let expiry = held(&world, one.id, &expiry_key());
        assert_eq!(
            expiry, one.expiry,
            "{}: no expiry record is written",
            one.id
        );
    }
    let late = outcome_of(&report, "late-evidence");
    assert_eq!(late["outcome"], "left-for-person", "{late}");
    assert!(
        late["reason"]
            .as_str()
            .is_some_and(|why| why.contains("changed after prepare listed it")),
        "{late}"
    );
    for id in ["stale-todo", "stale-in-progress"] {
        assert_eq!(
            outcome_of(&report, id)["outcome"],
            "left-for-person",
            "{id}"
        );
    }
    // Each verified ticket's record carries its newest evidence.
    for (id, at) in [
        ("evidence-5-days", &placed[2].comments[0]),
        ("stale-no-evidence-record", &placed[7].comments[0]),
    ] {
        assert_eq!(
            held(&world, id, &evidence_key()),
            Some(evidence_record(at)),
            "{id}"
        );
    }
}

pub fn a_batch_of_only_expiries_is_written_checked_and_published_once(runner: &dyn Runner) {
    let (world, _) = world_of(KEYED, &[Filed::new("stale"), Filed::new("current-one")]);
    // One holds recent evidence, so only the other expires.
    world
        .store()
        .update_task(
            &World::qualified("current-one"),
            &TaskChange {
                metadata: BTreeMap::from([(evidence_key(), evidence_record(&days(2)))]),
                ..TaskChange::default()
            },
        )
        .expect("written");
    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    assert_eq!(prepared["shards"], json!([]), "{prepared:#}");
    assert_eq!(prepared["expiring"], 1, "{prepared:#}");
    assert_eq!(prepared["selected"], 0, "{prepared:#}");
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    assert!(
        world.batch(&batch).join("batch.json").is_file(),
        "a batch of only expiries is written"
    );
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    assert_eq!(
        checked["plan"]["expired"][0]["ticket"],
        World::qualified("stale")
    );
    let markdown = std::fs::read_to_string(world.batch(&batch).join("plan.md")).expect("plan.md");
    assert!(
        markdown.contains("## Expire: no recent evidence"),
        "{markdown}"
    );
    let published = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    assert_eq!(published["mismatched"], json!([]), "{published:#}");
    assert_eq!(world.status("stale"), "cancelled");
    assert_eq!(world.status("current-one"), "backlog");
    let again = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    assert!(
        calls(&again)
            .iter()
            .all(|(op, _)| !["update-many", "comment-add-many"].contains(&op.as_str())),
        "a publish re-run sends nothing: {again:#}"
    );
}

/// An expiry whose close landed and whose answer was lost — its receipt pending, nothing
/// found — is confirmed by the re-run's status read: the ticket stands cancelled holding this
/// batch's expiry record, so nothing is written to it again.
pub fn an_expiry_whose_answer_was_lost_is_confirmed_by_the_rerun(runner: &dyn Runner) {
    let (world, _) = world_of(KEYED, &[Filed::new("stale")]);
    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    assert_eq!(prepared["expiring"], 1, "{prepared:#}");
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    let published = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    assert_eq!(published["mismatched"], json!([]), "{published:#}");
    assert_eq!(world.status("stale"), "cancelled");
    let written = held(&world, "stale", &expiry_key()).expect("an expiry record");
    assert_eq!(written["by"], json!(batch), "{written:#}");

    let path = world.batch(&batch).join("receipts.json");
    let mut receipts: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("receipts")).expect("JSON");
    let mut lost = 0;
    for ticket in receipts["tickets"].as_array_mut().expect("tickets") {
        if ticket["ticket"] == World::qualified("stale") {
            assert_eq!(ticket["outcome"], "closed", "{ticket:#}");
            ticket["outcome"] = json!("pending");
            ticket["found"] = Value::Null;
            lost += 1;
        }
    }
    assert_eq!(lost, 1, "{receipts:#}");
    std::fs::write(&path, receipts.to_string()).expect("the answer lost");

    let rerun = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    assert_eq!(rerun["mismatched"], json!([]), "{rerun:#}");
    assert!(
        calls(&rerun).iter().all(|(op, _)| op != "update-many"),
        "the landed expiry is not written again: {rerun:#}"
    );
    assert_eq!(world.status("stale"), "cancelled");
    assert_eq!(
        held(&world, "stale", &expiry_key()),
        Some(written),
        "the expiry record is the one the first publish wrote"
    );
    let receipted: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("receipts")).expect("JSON");
    let ticket = receipted["tickets"]
        .as_array()
        .expect("tickets")
        .iter()
        .find(|one| one["ticket"] == World::qualified("stale"))
        .expect("its receipt");
    assert_eq!(ticket["outcome"], "closed", "{ticket:#}");
}

/// `id`'s entry in the plan list `list`.
fn planned<'a>(plan: &'a Value, list: &str, id: &str) -> &'a Value {
    plan[list]
        .as_array()
        .expect("a list")
        .iter()
        .find(|one| one["ticket"] == World::qualified(id))
        .unwrap_or_else(|| panic!("{id} is in `{list}`: {plan:#}"))
}

pub fn an_expiry_breaking_protection_is_refused_by_check_and_left_by_publish(runner: &dyn Runner) {
    let (world, _) = world_of(
        KEYED,
        &[
            Filed::new("stale-a"),
            Filed::new("stale-b"),
            Filed {
                status: "todo",
                ..Filed::new("stale-todo")
            },
            Filed {
                status: "in-progress",
                ..Filed::new("stale-in-progress")
            },
            Filed {
                evidence_at: Some(days(2)),
                ..Filed::new("current-one")
            },
        ],
    );
    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    assert_eq!(prepared["expiring"], 4, "{prepared:#}");
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    let path = world.batch(&batch).join("plan.json");
    let saved = std::fs::read_to_string(&path).expect("plan.json");
    let checked_plan: Value = serde_json::from_str(&saved).expect("JSON");

    // A plan expiring what prepare left for a person, or what it never found expiring.
    let expiring = |id: &str, as_id: &str| {
        let mut plan = checked_plan.clone();
        let mut entry = planned(&checked_plan["plan"], "kept", id).clone();
        entry["ticket"] = json!(World::qualified(as_id));
        entry["left_for_person"] = Value::Null;
        plan["plan"]["expired"]
            .as_array_mut()
            .expect("expired")
            .push(entry);
        serde_json::to_string_pretty(&plan).expect("JSON")
    };
    for (case, id, as_id, rule) in [
        (
            "a plan expiring a Todo ticket",
            "stale-todo",
            "stale-todo",
            "todo-close-below-bar",
        ),
        (
            "a plan expiring a claimed ticket",
            "stale-in-progress",
            "stale-in-progress",
            "claimed-closed",
        ),
        (
            "a plan expiring a ticket the batch never found expiring",
            "stale-todo",
            "current-one",
            "plan-record",
        ),
    ] {
        let plan = expiring(id, as_id);
        std::fs::write(&path, &plan).expect("the plan edited");
        let printed = world.json(runner, 2, &["groom", "check", "--batch", &batch]);
        assert!(
            printed["problems"]
                .as_array()
                .expect("problems")
                .iter()
                .any(|one| one["rule"] == rule
                    && one["ticket"] == World::qualified(as_id)
                    && one["detail"]
                        .as_str()
                        .is_some_and(|why| why.contains("expires"))),
            "{case}: check names `{rule}`: {printed:#}"
        );
        assert_eq!(
            std::fs::read_to_string(&path).expect("plan.json"),
            plan,
            "{case}: nothing is written over the plan"
        );
        std::fs::write(&path, &saved).expect("the plan corrected");
    }
    let rechecked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(rechecked["problems"], json!([]), "{rechecked:#}");

    // Moved to Todo and to a claimed status after check: publish's status read leaves both.
    world.move_to("stale-a", "todo");
    world.move_to("stale-b", "in-progress");
    let published = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    let report = report(&published);
    for (id, status, why) in [
        ("stale-a", "todo", "which grooming never expires"),
        ("stale-b", "in-progress", "claimed"),
    ] {
        assert_eq!(world.status(id), status, "{id} stays where it was moved");
        assert_eq!(
            held(&world, id, &expiry_key()),
            None,
            "{id}: no expiry record"
        );
        let outcome = outcome_of(&report, id);
        assert_eq!(outcome["outcome"], "left-for-person", "{id}: {outcome}");
        assert!(
            outcome["reason"]
                .as_str()
                .is_some_and(|reason| reason.contains(why)),
            "{id}: {outcome}"
        );
    }
}

/// `tickets` with every evidence and expiry record removed: a board holding no evidence
/// record, as grooming found every board before expiry.
fn without_records(tickets: &[Filed]) -> Vec<Filed> {
    tickets
        .iter()
        .cloned()
        .map(|one| Filed {
            evidence_at: None,
            expiry: None,
            ..one
        })
        .collect()
}

/// The parts of a prepared document no clock or path moves.
fn steady(prepared: &Value) -> Value {
    json!({
        "keys": prepared.as_object().expect("an object").keys().collect::<Vec<_>>(),
        "selected": prepared["selected"],
        "unchanged": prepared["unchanged"],
        "protected": prepared["protected"],
        "sources": prepared["sources"],
        "shards": prepared["shards"].as_array().expect("shards").iter().map(|one| one["tickets"].clone()).collect::<Vec<_>>(),
        "operations": operations(prepared),
    })
}

pub fn unset_nothing_expires_and_a_rewritten_groom_record_rewrites_its_evidence_record(
    runner: &dyn Runner,
) {
    let mut placed = tickets();
    placed.push(Filed {
        expiry: Some(json!({
            "schema_version": 1,
            "expired_at": days(20),
            "latest_evidence_at": days(60),
            "by": "plan-store-sweep",
            "reopened_at": null,
        })),
        ..Filed::new("person-reopened")
    });
    // Reopened by a person and selected, so the batch writes its groom record: the mark rides
    // that same entry.
    placed.push(Filed {
        groomed_at: None,
        comments: vec![days(3)],
        expiry: Some(json!({
            "schema_version": 1,
            "expired_at": days(20),
            "latest_evidence_at": days(60),
            "by": "plan-store-sweep",
            "reopened_at": null,
        })),
        ..Filed::new("person-reopened-verified")
    });
    let (world, _) = world_of("{}\n", &placed);
    let (bare, _) = world_of("{}\n", &without_records(&placed));

    let (batch, prepared) = prepared_and_checked(&world, runner);
    let (bare_batch, bare_prepared) = prepared_and_checked(&bare, runner);
    assert_eq!(
        steady(&prepared),
        steady(&bare_prepared),
        "unset, prepare answers and reads exactly what it does on a board holding no evidence record"
    );
    assert!(prepared.get("expiring").is_none(), "{prepared:#}");
    let published = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    let bare_published = bare.json(runner, 0, &["groom", "publish", "--batch", &bare_batch]);
    assert_eq!(
        calls(&published),
        calls(&bare_published),
        "marking a reopen rides the update-many publish sends anyway"
    );
    assert_eq!(
        calls(&published)
            .iter()
            .filter(|(op, _)| op == "update-many")
            .count(),
        1
    );

    for one in &placed {
        assert_ne!(world.status(one.id), "cancelled", "{} stays open", one.id);
        if !one.id.starts_with("person-reopened") {
            assert_eq!(
                held(&world, one.id, &expiry_key()),
                one.expiry,
                "{}: no expiry record is written",
                one.id
            );
        }
    }
    // A ticket holding an evidence record has it rewritten beside its groom record; one holding
    // none gains none.
    assert_eq!(
        held(&world, "evidence-5-days", &evidence_key()),
        Some(evidence_record(&placed[2].comments[0]))
    );
    assert_eq!(
        held(&world, "evidence-31-days", &evidence_key()),
        Some(evidence_record(&placed[0].comments[0]))
    );
    assert_eq!(
        held(&world, "stale-no-evidence-record", &evidence_key()),
        None
    );
    for one in without_records(&placed) {
        assert_eq!(held(&bare, one.id, &evidence_key()), None, "{}", one.id);
    }
    // The person's reopen is marked, at the batch's verification time.
    let marked = held(&world, "person-reopened", &expiry_key()).expect("the expiry record");
    assert_eq!(
        marked["reopened_at"],
        world.groom_record("evidence-5-days").expect("a record")["verified_at"],
        "{marked}"
    );
    assert_eq!(marked["by"], "plan-store-sweep", "{marked}");
    let verified =
        held(&world, "person-reopened-verified", &expiry_key()).expect("the expiry record");
    assert_eq!(verified["reopened_at"], marked["reopened_at"], "{verified}");
    // Published again, nothing is marked twice.
    let resent = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    assert!(
        calls(&resent).iter().all(|(op, _)| op != "update-many"),
        "a publish re-run writes nothing: {resent:#}"
    );

    // A keyed pass now: the rewritten evidence record keeps `evidence-5-days` open.
    std::fs::write(world.root.join("onefollowup.yaml"), KEYED).expect("the configuration");
    let again = world.json(runner, 0, &["groom", "prepare"]);
    let batch = again["batch"].as_str().expect("a batch").to_owned();
    if again["shards"] != json!([]) {
        world.verdicts(&batch, |id| keep(id, &[PATH]));
    }
    if again["shards"] != json!([]) || again["expiring"].as_u64().unwrap_or(0) > 0 {
        world.json(runner, 0, &["groom", "check", "--batch", &batch]);
        world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    }
    assert_eq!(world.status("evidence-5-days"), "backlog");
    assert_eq!(world.status("person-reopened"), "backlog");
}

/// A reopen mark whose ticket a person changed after prepare listed it is answered
/// version-moved and kept: the person's change stands, the record still names no reopen, and
/// the board's other writes land.
pub fn a_reopen_mark_on_a_ticket_changed_since_it_was_listed_is_kept(runner: &dyn Runner) {
    let placed = [
        Filed {
            expiry: Some(json!({
                "schema_version": 1,
                "expired_at": days(20),
                "latest_evidence_at": days(60),
                "by": "plan-store-sweep",
                "reopened_at": null,
            })),
            ..Filed::new("person-reopened")
        },
        // Selected, so the batch sends its board an update-many the mark rides.
        Filed {
            groomed_at: None,
            comments: vec![days(3)],
            ..Filed::new("selected")
        },
    ];
    let (world, _) = world_of("{}\n", &placed);
    let (batch, _) = prepared_and_checked(&world, runner);
    world
        .store()
        .update_task(
            &World::qualified("person-reopened"),
            &TaskChange {
                status: Some("todo".to_owned()),
                ..TaskChange::default()
            },
        )
        .expect("a person moves it");
    let published = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    assert_eq!(
        calls(&published)
            .iter()
            .filter(|(op, _)| op == "update-many")
            .count(),
        1,
        "{published:#}"
    );
    assert_eq!(
        world.status("person-reopened"),
        "todo",
        "the person's change stands"
    );
    let held_expiry = held(&world, "person-reopened", &expiry_key()).expect("the expiry record");
    assert_eq!(held_expiry["reopened_at"], Value::Null, "{held_expiry}");
    assert!(
        world.groom_record("selected").is_some(),
        "the board's other write lands"
    );
}

/// The tickets the window's floor leaves uncovered: each `groom` record and evidence record 90
/// days old under `max_age_days: 30`, or a `groom` record this does not read.
fn uncovered() -> Vec<Filed> {
    vec![
        Filed {
            groomed_at: Some(days(90)),
            evidence_at: Some(days(90)),
            comments: vec![days(40)],
            ..Filed::new("evidence-40-days")
        },
        Filed {
            groomed_at: Some(days(90)),
            evidence_at: Some(days(90)),
            comments: vec![days(70)],
            ..Filed::new("evidence-70-days")
        },
        Filed {
            groomed_at: None,
            unreadable_groom: true,
            evidence_at: Some(days(80)),
            comments: vec![days(80)],
            ..Filed::new("unreadable-groom")
        },
    ]
}

const UNCOVERED: &str = "groom: {expire_after_days: 60, max_age_days: 30}\n";

pub fn an_uncovered_ticket_is_decided_from_its_whole_comment_list_at_no_further_request(
    runner: &dyn Runner,
) {
    let placed = uncovered();
    let (world, _) = world_of(UNCOVERED, &placed);
    let (unset, _) = world_of("groom: {max_age_days: 30}\n", &placed);

    let dry = world.json(runner, 0, &["groom", "prepare", "--dry-run"]);
    assert_eq!(
        dry.get("expiring"),
        None,
        "a dry run plans neither: {dry:#}"
    );
    let unread: Vec<&str> = dry["expiry_unread"]
        .as_array()
        .expect("named for the written pass")
        .iter()
        .map(|one| one.as_str().expect("an id"))
        .collect();
    for id in ["evidence-70-days", "unreadable-groom"] {
        assert!(unread.contains(&World::qualified(id).as_str()), "{dry:#}");
    }

    let (batch, prepared) = prepared_and_checked(&world, runner);
    let (unset_batch, unset_prepared) = prepared_and_checked(&unset, runner);
    assert_eq!(prepared["expiring"], 2, "{prepared:#}");
    assert_eq!(
        operations(&prepared),
        operations(&unset_prepared),
        "the written pass decides them from the batched read an unset pass makes, and nothing more"
    );
    let published = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    let unset_published = unset.json(runner, 0, &["groom", "publish", "--batch", &unset_batch]);
    // Publish's status read decides an expiry's protection; its close rides the update-many.
    let mut expected = calls(&unset_published);
    expected.insert(0, ("read".to_owned(), "followups".to_owned()));
    assert_eq!(calls(&published), expected);

    assert_eq!(world.status("evidence-40-days"), "backlog");
    assert_eq!(
        held(&world, "evidence-40-days", &evidence_key()),
        Some(evidence_record(&placed[0].comments[0])),
        "verified, its evidence record advanced to its comment"
    );
    assert!(
        world.groom_record("evidence-40-days").expect("a record")["batch"] == batch.as_str(),
        "it was verified"
    );
    for (id, at) in [
        ("evidence-70-days", &placed[1].comments[0]),
        ("unreadable-groom", &placed[2].comments[0]),
    ] {
        assert_eq!(world.status(id), "cancelled", "{id}");
        let expiry = held(&world, id, &expiry_key()).expect("an expiry record");
        assert_eq!(expiry["latest_evidence_at"], at.as_str(), "{id}: {expiry}");
        assert_eq!(expiry["by"], batch.as_str());
    }
}
