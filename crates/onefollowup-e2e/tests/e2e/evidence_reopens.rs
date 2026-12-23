//! An evidence comment reopening an expired ticket, through the built binary over local-md:
//! `publish` moves each target prepare read expired — closed at the `cancelled` role's status
//! with an expiry record naming no reopen, whoever wrote it — to the `proposal` role's status
//! and marks it reopened, in the `update-many` it sends before the comments, at no extra read;
//! leaves every other closed or open target as it is; never sends a reopen twice; and, after the
//! comments, reopens a target prepare read open that grooming expired meanwhile.

use std::collections::BTreeMap;
use std::fs::File;
use std::process::Stdio;
use std::time::{Duration, Instant};

use onefollowup::store::{HeldUpdate, Store, TaskChange};
use serde_json::{Value, json};

use crate::journey::{HOOKED, front, hooks, inputs};
use crate::world::{World, answer, filed_body, filed_item};

const BATCH: &str = "nightly-2026-12-20";
/// The grooming batch that expired a ticket.
const GROOMED: &str = "groom-20261201T000000000Z";

fn expiry(by: &str, reopened_at: Option<&str>) -> Value {
    json!({
        "schema_version": 1,
        "expired_at": "2026-12-01T00:00:00Z",
        "latest_evidence_at": "2026-10-20T00:00:00Z",
        "by": by,
        "reopened_at": reopened_at,
    })
}

/// `days` days ago, RFC 3339 to the second.
fn days_ago(days: f64) -> String {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a test's fraction of a day, in seconds"
    )]
    let seconds = (days * 86_400.0) as i64;
    (chrono::Utc::now() - chrono::Duration::seconds(seconds))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// One existing ticket a batch's evidence lands on.
#[derive(Clone)]
struct Target {
    id: &'static str,
    status: &'static str,
    /// Metadata beside its follow-up record, by key.
    metadata: Vec<(&'static str, Value)>,
    /// Whether it is a duplicate of `survivor`.
    duplicate: bool,
    /// Whether the batch re-estimates it too.
    re_estimate: bool,
    /// Whether a person commented on it after it was expired.
    person: bool,
}

impl Target {
    fn expired(id: &'static str) -> Self {
        Self {
            id,
            status: "cancelled",
            metadata: vec![("orchestrator.expiry", expiry(GROOMED, None))],
            duplicate: false,
            re_estimate: false,
            person: false,
        }
    }

    fn title(&self) -> String {
        format!("the {} dialog drops its unicode titles", self.id)
    }
}

fn store(world: &World) -> Store {
    Store::open(Some(&world.root), &world.root, &world.environment()).expect("the store opens")
}

/// A world holding `targets` on `followups` — and the survivor a duplicate is folded into —
/// configured by `config`, its batch staging an evidence comment on each, re-estimating those
/// that ask, prepared and checked.
fn staged(config: &str, targets: &[Target]) -> World {
    let mut world = World::new(&["followups"], HOOKED);
    std::fs::write(world.root.join("onefollowup.yaml"), config).expect("the configuration");
    hooks(&world);
    inputs(&world, &json!([]));
    world.item(
        "followups",
        "survivor",
        &filed_item(
            "widgets: the survivor",
            "nightly-2026-10-01",
            "survivor",
            &json!({}),
            "medium",
        ),
        &filed_body("The survivor."),
    );
    for target in targets {
        let mut front = filed_item(
            &format!("widgets: {}", target.title()),
            "nightly-2026-10-01",
            target.id,
            &json!({"priority_estimate": "low"}),
            "medium",
        )
        .replace("status: backlog", &format!("status: {}", target.status));
        for (key, value) in &target.metadata {
            front.push_str(&format!("\n  {key}: {value}"));
        }
        let mut body = filed_body(&format!("{}.", target.title()));
        if target.person {
            body.push_str("\n## Comments\n\n<!-- onetaskgraph:comment id=\"c-person\" author=\"person\" created_at=\"2026-12-10T00:00:00Z\" updated_at=\"2026-12-10T00:00:00Z\" -->\n### person — 2026-12-10T00:00:00Z\n\nStill seeing this.\n\n<!-- /onetaskgraph:comment -->\n");
        }
        world.item("followups", target.id, &front, &body);
        if target.duplicate {
            let answered = store(&world)
                .update_many(
                    "followups",
                    &[HeldUpdate {
                        item: format!("followups:{}", target.id),
                        duplicate_of: Some("followups:survivor".to_owned()),
                        ..HeldUpdate::default()
                    }],
                )
                .expect("the duplicate close");
            assert_eq!(answered[0].outcome, "written", "{answered:?}");
        }
    }
    let drafts: Vec<String> = targets
        .iter()
        .map(|target| world.draft(BATCH, &target.title(), &["src/b.rs"], "Seen again.\n"))
        .collect();
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let mut answers = Vec::new();
    for (target, draft) in targets.iter().zip(&drafts) {
        let item = format!("followups:{}", target.id);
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
                target.id,
            ],
            "Host build-host-1: seen again.\n",
        );
        if target.re_estimate {
            world.ok(
                "agent",
                &["ticket", "re-estimate", "--batch", BATCH, &item],
                "",
            );
        }
        answers.push(answer(
            draft,
            "root-cause",
            "filed",
            &[target.id],
            "Evidence.",
        ));
    }
    world.answer(BATCH, &answers);
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    world
}

/// The target `id` as its file holds it now: its front matter.
fn held(world: &World, id: &str) -> Value {
    front(&world.read_item("followups", id))
}

/// How many of the batch's evidence comments `id` holds.
fn evidence(world: &World, id: &str) -> usize {
    world
        .read_item("followups", id)
        .matches(&format!("follow-up-comment run=\"{BATCH}\""))
        .count()
}

/// The batch's `reopen` receipts, as `(item, action, error kind)`.
fn reopens(world: &World) -> Vec<(String, String, String)> {
    let mut found: Vec<(String, String, String)> = world
        .receipts(BATCH)
        .into_iter()
        .filter(|receipt| receipt["command"] == "reopen")
        .map(|receipt| {
            (
                receipt["card"].as_str().unwrap_or_default().to_owned(),
                receipt["outcome"]["action"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                receipt["outcome"]["error"]["kind"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            )
        })
        .collect();
    found.sort();
    found
}

/// `printed`'s destination store operations, as `(op, source)`.
fn calls(printed: &Value) -> Vec<(String, String)> {
    printed["store_operations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|one| one["destination"] == true)
        .map(|one| {
            (
                one["op"].as_str().unwrap_or_default().to_owned(),
                one["source"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

/// How many `op` calls `printed` made.
fn count(printed: &Value, op: &str) -> usize {
    calls(printed).iter().filter(|(one, _)| one == op).count()
}

/// The calls `printed` made that read.
fn reads(printed: &Value) -> Vec<(String, String)> {
    calls(printed)
        .into_iter()
        .filter(|(op, _)| !op.contains("update") && !op.contains("add") && op != "copy")
        .collect()
}

fn reopened(world: &World, id: &str) {
    let front = held(world, id);
    assert_eq!(
        front["status"], "backlog",
        "{id} is at the proposal status: {front}"
    );
    let record = &front["metadata"]["orchestrator.expiry"];
    assert!(
        record["reopened_at"].is_string(),
        "{id} is marked reopened: {front}"
    );
    assert_eq!(evidence(world, id), 1, "{id} holds the comment");
}

fn unchanged(world: &World, id: &str, status: &str, expiry: &Value) {
    let front = held(world, id);
    assert_eq!(front["status"], status, "{id} stays as it was: {front}");
    assert_eq!(
        &front["metadata"]["orchestrator.expiry"], expiry,
        "{id}'s expiry record is as it was"
    );
    assert_eq!(evidence(world, id), 1, "{id} holds the comment");
}

#[test]
fn evidence_reopens_exactly_the_expired_tickets_whoever_expired_them() {
    let targets = vec![
        Target::expired("expired"),
        Target {
            person: true,
            ..Target::expired("person-commented")
        },
        Target {
            metadata: vec![("orchestrator.expiry", expiry("plan-store-sweep", None))],
            ..Target::expired("other-writer")
        },
        Target {
            metadata: vec![(
                "orchestrator.expiry",
                expiry("groom-20261215T000000000Z", None),
            )],
            ..Target::expired("expired-again")
        },
        Target {
            metadata: vec![(
                "orchestrator.expiry",
                expiry(GROOMED, Some("2026-12-05T00:00:00Z")),
            )],
            ..Target::expired("reopened-then-closed")
        },
        Target {
            metadata: vec![(
                "orchestrator.groom",
                json!({"schema_version": 1, "batch": GROOMED, "verified_at": "2026-12-01T00:00:00Z", "verdict": "obsolete", "repository": "github.com/example/widgets", "commit": "0123456789abcdef0123456789abcdef01234567", "evidence_paths": [], "content_digest": "sha256:0", "overlap_comments": []}),
            )],
            ..Target::expired("groomed-obsolete")
        },
        Target {
            status: "done",
            ..Target::expired("done-with-expiry")
        },
        Target {
            duplicate: true,
            ..Target::expired("duplicate-with-expiry")
        },
        Target {
            metadata: Vec::new(),
            ..Target::expired("cancelled-no-record")
        },
        Target {
            metadata: vec![("orchestrator.expiry", json!({"schema_version": 7}))],
            ..Target::expired("unreadable-expiry")
        },
        Target {
            status: "backlog",
            ..Target::expired("open-with-expiry")
        },
    ];
    // The groomed-obsolete ticket holds no expiry record.
    let mut world = staged("host_label: build-host-1\n", &targets);
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");

    for id in [
        "expired",
        "person-commented",
        "other-writer",
        "expired-again",
    ] {
        reopened(&world, id);
    }
    assert_eq!(
        held(&world, "other-writer")["metadata"]["orchestrator.expiry"]["by"],
        "plan-store-sweep",
        "the writer's record is kept, marked reopened"
    );
    for target in &targets[4..] {
        let expiry = target
            .metadata
            .iter()
            .find(|(key, _)| *key == "orchestrator.expiry")
            .map_or(Value::Null, |(_, value)| value.clone());
        unchanged(&world, target.id, target.status, &expiry);
    }
    let mut expected: Vec<(String, String, String)> = [
        "expired",
        "person-commented",
        "other-writer",
        "expired-again",
    ]
    .iter()
    .map(|id| {
        (
            format!("followups:{id}"),
            "written".to_owned(),
            String::new(),
        )
    })
    .collect();
    expected.push((
        "followups:unreadable-expiry".to_owned(),
        "left".to_owned(),
        "expiry-record-unreadable".to_owned(),
    ));
    expected.sort();
    assert_eq!(reopens(&world), expected, "{published:#}");
    assert_eq!(
        count(&published, "update-many"),
        1,
        "the reopens ride one update-many: {published:#}"
    );

    // The same batch with no expired target reads exactly as much.
    let plain: Vec<Target> = targets
        .iter()
        .map(|target| Target {
            metadata: Vec::new(),
            duplicate: false,
            ..target.clone()
        })
        .collect();
    let mut twin = staged("host_label: build-host-1\n", &plain);
    let twin_published = twin.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(reads(&published), reads(&twin_published));
    // Published again, nothing is sent twice.
    let again = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(again["outcomes"], json!([]), "{again:#}");
}

/// Publish with the lock of `locked`'s file held, so the update-many lands each entry before
/// it, then blocks; kill it (started here, by its own handle) once `landed` holds.
fn stopped(world: &World, locked: &str, landed: impl Fn() -> bool) {
    let path = world
        .root
        .join(format!("followups-root/tasks/{locked}.md.lock"));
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
    while !landed() {
        assert!(Instant::now() < deadline, "the reopen never landed");
        std::thread::sleep(Duration::from_millis(25));
    }
    publish.kill().expect("publish is stopped");
    publish.wait().expect("publish ended");
    drop(lock);
}

#[test]
fn a_reopen_is_written_once_across_resume_and_settle() {
    // Its answer lost: the publish is stopped after the reopen landed, before any receipt.
    let targets = vec![
        Target::expired("expired"),
        Target {
            status: "backlog",
            metadata: Vec::new(),
            re_estimate: true,
            ..Target::expired("open")
        },
    ];
    let mut world = staged("host_label: build-host-1\n", &targets);
    stopped(&world, "open", || {
        held(&world, "expired")["status"] == "backlog"
    });
    assert!(world.receipts(BATCH).is_empty(), "no answer was receipted");
    let marked = held(&world, "expired")["metadata"]["orchestrator.expiry"]["reopened_at"].clone();
    let resumed = world.ok("publish", &["publish", "--batch", BATCH], "");
    world.ok("settle", &["settle", "--batch", BATCH], "");
    reopened(&world, "expired");
    assert_eq!(
        held(&world, "expired")["metadata"]["orchestrator.expiry"]["reopened_at"],
        marked,
        "the reopen was written once"
    );
    assert_eq!(
        reopens(&world),
        [(
            "followups:expired".to_owned(),
            "confirmed".to_owned(),
            String::new()
        )],
        "the read-back confirms its lost answer: {resumed:#}"
    );

    // Answered written, its comment's answer lost: only the comment is sent again.
    let mut world = staged("host_label: build-host-1\n", &targets[..1]);
    world.ok("publish", &["publish", "--batch", BATCH], "");
    reopened(&world, "expired");
    let marked = held(&world, "expired")["metadata"]["orchestrator.expiry"]["reopened_at"].clone();
    let journal = world.work().join(format!("receipts/{BATCH}.jsonl"));
    let kept: Vec<String> = std::fs::read_to_string(&journal)
        .expect("the journal")
        .lines()
        .filter(|line| {
            serde_json::from_str::<Value>(line).expect("a receipt")["command"] != "comment"
        })
        .map(str::to_owned)
        .collect();
    std::fs::write(&journal, kept.join("\n") + "\n").expect("the journal, its comment unanswered");
    let path = world.root.join("followups-root/tasks/expired.md");
    let text = std::fs::read_to_string(&path).expect("the ticket");
    let at = text.find("\n## Comments").expect("its comments");
    std::fs::write(&path, &text[..at]).expect("the comment, gone");
    let resumed = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(count(&resumed, "update-many"), 0, "{resumed:#}");
    world.ok("settle", &["settle", "--batch", BATCH], "");
    reopened(&world, "expired");
    assert_eq!(
        held(&world, "expired")["metadata"]["orchestrator.expiry"]["reopened_at"],
        marked
    );
    assert_eq!(
        reopens(&world),
        [(
            "followups:expired".to_owned(),
            "written".to_owned(),
            String::new()
        )]
    );
}

#[test]
fn a_changed_expired_ticket_stays_as_found_and_reopens_ride_one_update_many() {
    // A person reopened it by hand after prepare read it.
    let mut world = staged("host_label: build-host-1\n", &[Target::expired("moved")]);
    store(&world)
        .update_task(
            "followups:moved",
            &TaskChange {
                status: Some("todo".to_owned()),
                ..TaskChange::default()
            },
        )
        .expect("the person's move");
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    let front = held(&world, "moved");
    assert_eq!(front["status"], "todo", "{front}");
    assert_eq!(
        front["metadata"]["orchestrator.expiry"]["reopened_at"],
        Value::Null
    );
    assert_eq!(
        reopens(&world),
        [(
            "followups:moved".to_owned(),
            "left".to_owned(),
            "version-moved".to_owned()
        )],
        "{published:#}"
    );

    // Three reopens beside two re-estimates: one update-many.
    let mut targets: Vec<Target> = ["one", "two", "three"]
        .into_iter()
        .map(Target::expired)
        .collect();
    targets[0].re_estimate = true;
    for id in ["open-a", "open-b"] {
        targets.push(Target {
            status: "backlog",
            metadata: Vec::new(),
            re_estimate: true,
            ..Target::expired(id)
        });
    }
    let mut world = staged("host_label: build-host-1\n", &targets);
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(count(&published, "update-many"), 1, "{published:#}");
    for id in ["one", "two", "three"] {
        reopened(&world, id);
    }

    // Only evidence comments and one reopen: exactly one update-many.
    let mut world = staged(
        "host_label: build-host-1\n",
        &[
            Target::expired("alone"),
            Target {
                status: "backlog",
                metadata: Vec::new(),
                ..Target::expired("open")
            },
        ],
    );
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(count(&published, "update-many"), 1, "{published:#}");
    reopened(&world, "alone");
}

const KEYED: &str = "host_label: build-host-1\ngroom: {expire_after_days: 30}\n";

/// Expire `id` as grooming does: closed at `cancelled`, an expiry record by its batch.
fn expire(world: &World, id: &str) {
    close(
        world,
        id,
        "cancelled",
        expiry("groom-20261222T000000000Z", None),
    );
}

/// Close `id` at `status`, writing `record` as its expiry record.
fn close(world: &World, id: &str, status: &str, record: Value) {
    store(world)
        .update_task(
            &format!("followups:{id}"),
            &TaskChange {
                status: Some(status.to_owned()),
                metadata: BTreeMap::from([("orchestrator.expiry".to_owned(), record)]),
                ..TaskChange::default()
            },
        )
        .expect("closed");
}

fn near(id: &'static str, days: f64) -> Target {
    Target {
        status: "backlog",
        metadata: vec![(
            "orchestrator.evidence",
            json!({"schema_version": 1, "latest_evidence_at": days_ago(days)}),
        )],
        ..Target::expired(id)
    }
}

#[test]
fn a_target_grooming_expires_after_prepare_is_reopened_after_the_comments() {
    let mut world = staged(
        KEYED,
        &[
            near("near", 29.5),
            near("overdue", 40.0),
            near("unreadable", 35.0),
            near("fixed", 35.0),
        ],
    );
    expire(&world, "near");
    expire(&world, "overdue");
    // Closed meanwhile with an expiry record this does not read, and fixed meanwhile.
    let unreadable = json!({"schema_version": 9});
    close(&world, "unreadable", "cancelled", unreadable.clone());
    let fixed = expiry(GROOMED, None);
    close(&world, "fixed", "done", fixed.clone());
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    reopened(&world, "near");
    reopened(&world, "overdue");
    unchanged(&world, "unreadable", "cancelled", &unreadable);
    unchanged(&world, "fixed", "done", &fixed);
    assert_eq!(
        reopens(&world),
        [
            (
                "followups:near".to_owned(),
                "written".to_owned(),
                String::new()
            ),
            (
                "followups:overdue".to_owned(),
                "written".to_owned(),
                String::new()
            ),
            (
                "followups:unreadable".to_owned(),
                "left".to_owned(),
                "expiry-record-unreadable".to_owned()
            ),
        ],
        "the unreadable record is receipted with why; the fixed ticket is no reopen: {published:#}"
    );
    let read = calls(&published)
        .into_iter()
        .skip_while(|(op, _)| op != "comment-add-many")
        .collect::<Vec<_>>();
    assert_eq!(
        read,
        [
            ("comment-add-many".to_owned(), "followups".to_owned()),
            ("read".to_owned(), "followups".to_owned()),
            ("update-many".to_owned(), "followups".to_owned()),
        ],
        "one post-comment status read and one further update-many: {published:#}"
    );

    // Targets open with recent evidence, expired when prepare read them, or closed done with
    // old evidence: no such read.
    let targets = [
        near("recent", 5.0),
        Target::expired("expired"),
        Target {
            status: "done",
            ..near("done", 40.0)
        },
    ];
    let mut keyed = staged(KEYED, &targets);
    let mut unset = staged("host_label: build-host-1\n", &targets);
    let keyed_published = keyed.ok("publish", &["publish", "--batch", BATCH], "");
    let unset_published = unset.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(calls(&keyed_published), calls(&unset_published));
    reopened(&keyed, "expired");
    assert_eq!(
        held(&keyed, "done")["status"],
        "done",
        "a fixed ticket stays fixed"
    );
}

#[test]
fn a_reopen_its_store_answers_failed_for_its_item_is_receipted_and_not_sent_again() {
    // Removed after prepare read it: the store answers the reopen's entry with an error of its
    // own, not a refusal of the whole call, so that answer stands.
    let mut world = staged("host_label: build-host-1\n", &[Target::expired("removed")]);
    let path = world.root.join("followups-root/tasks/removed.md");
    let text = std::fs::read_to_string(&path).expect("the ticket");
    std::fs::remove_file(&path).expect("the ticket is removed");
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    let failed = [(
        "followups:removed".to_owned(),
        "failed".to_owned(),
        "error".to_owned(),
    )];
    assert_eq!(reopens(&world), failed, "{published:#}");

    // Put back, its comment's answer dropped: only the comment is sent again.
    std::fs::write(&path, text).expect("the ticket is back");
    let journal = world.work().join(format!("receipts/{BATCH}.jsonl"));
    let kept: Vec<String> = std::fs::read_to_string(&journal)
        .expect("the journal")
        .lines()
        .filter(|line| {
            serde_json::from_str::<Value>(line).expect("a receipt")["command"] != "comment"
        })
        .map(str::to_owned)
        .collect();
    std::fs::write(&journal, kept.join("\n") + "\n").expect("the journal, its comment unanswered");
    let again = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(count(&again, "update-many"), 0, "{again:#}");
    assert_eq!(
        evidence(&world, "removed"),
        1,
        "the comment landed: {again:#}"
    );
    assert_eq!(held(&world, "removed")["status"], "cancelled");
    assert_eq!(reopens(&world), failed, "the reopen is receipted once");
}
