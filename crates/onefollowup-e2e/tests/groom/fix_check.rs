//! A kind's fix check: `groom prepare` runs a kind's `fix_check` command once per selected
//! ticket of the kind, and records its answer in `fix-checks.jsonl`, which every later step of
//! the pass reads instead of running it again. A ticket answered `fixed` is closed by onefollowup
//! itself, under every protection a close has, and shown to no agent; one answered `not_fixed`
//! or `cannot_tell` is judged by its shard's agent, who may neither close it as fixed nor find
//! it obsolete over a `not_fixed`. A command that fails, or prints another document, answers
//! `cannot_tell`. A dry run lists the checks a real prepare runs and runs none.

use serde_json::{Value, json};

use super::across_boards::{FILED_BY, HOST};
use super::world::{Runner, World, filed_body, filed_record, shell_path, verdict_on};

/// The repository every ticket here is about.
pub const WIDGETS: &str = "github.com/example/widgets";

/// Two kinds: the default `root-cause`, judged by an agent alone, and `flaky`, which the host's
/// `fix-check` decides.
pub const KINDS: &str = "kinds:\n  - {name: root-cause, description: one root cause}\n  - {name: flaky, description: a test that fails some runs, fix_check: {command: [fix-check]}}\n";

/// The fix check as a shell script `fix-check`: it appends each invocation's stdin as one line
/// of `fix-calls.jsonl`, then exits 4 when `fix-answers/<ticket>.exit` exists, else prints
/// `fix-answers/<ticket>`, else answers `cannot_tell` — `<ticket>` the qualified id, its `:` a
/// `_`.
pub fn fix_check_script(world: &World) {
    let root = shell_path(&world.root);
    world.script(
        "fix-check",
        &format!(
            r#"input=$(cat)
printf '%s\n' "$input" >> "{root}/fix-calls.jsonl"
ticket=$(printf '%s' "$input" | sed -n 's/.*"ticket":"\([^"]*\)".*/\1/p' | tr ':' '_')
if [ -f "{root}/fix-answers/$ticket.exit" ]; then echo "the suite could not start" >&2; exit 4; fi
if [ -f "{root}/fix-answers/$ticket" ]; then cat "{root}/fix-answers/$ticket"; exit 0; fi
echo '{{"schema_version": 1, "outcome": "cannot_tell", "evidence": "no answer was set"}}'"#
        ),
    );
    std::fs::create_dir_all(world.root.join("fix-answers")).expect("answers");
}

/// The file the fix check answers `item` from.
fn answer_path(world: &World, item: &str) -> std::path::PathBuf {
    world.root.join("fix-answers").join(item.replace(':', "_"))
}

/// Make the fix check answer `outcome` with `evidence` for `item`.
pub fn answer_fix(world: &World, item: &str, outcome: &str, evidence: &str) {
    answer_text(
        world,
        item,
        &json!({"schema_version": 1, "outcome": outcome, "evidence": evidence}).to_string(),
    );
}

/// Make the fix check print `text` for `item`.
pub fn answer_text(world: &World, item: &str, text: &str) {
    std::fs::write(answer_path(world, item), text).expect("an answer");
}

/// Make the fix check exit non-zero for `item`.
pub fn answer_exit(world: &World, item: &str) {
    let path = answer_path(world, item);
    std::fs::write(path.with_extension("exit"), "").expect("an exit");
}

/// The fix check's stdin of every invocation so far, in order.
pub fn fix_calls(world: &World) -> Vec<Value> {
    std::fs::read_to_string(world.root.join("fix-calls.jsonl"))
        .map(|text| {
            text.lines()
                .map(|line| serde_json::from_str(line).expect("a JSON stdin"))
                .collect()
        })
        .unwrap_or_default()
}

/// File `item` of `kind` at `status` about `repository`, its title and body naming `text`.
pub fn file_kind(
    world: &World,
    item: &str,
    kind: &str,
    status: &str,
    repository: &str,
    text: &str,
) {
    let (board, id) = item.split_once(':').expect("a qualified id");
    let mut record = filed_record(FILED_BY, text, repository, HOST);
    record["kind"] = json!(kind);
    world.board_ticket(
        board,
        id,
        &format!("widgets: {text}"),
        status,
        &[repository],
        &filed_body(&format!("The {text}."), "Seen once."),
        Some(&record),
    );
}

/// Every rule a refused check named, as `(rule, ticket)`.
pub fn refused_rules(printed: &Value) -> Vec<(String, String)> {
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

/// Every shard's tickets of `batch`.
pub fn sharded(world: &World, batch: &str) -> Vec<String> {
    world.batch_record(batch)["shards"]
        .as_array()
        .expect("shards")
        .iter()
        .flat_map(|shard| {
            shard["tickets"]
                .as_array()
                .expect("tickets")
                .iter()
                .map(|one| one.as_str().expect("an id").to_owned())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Every shard's task and snapshot text of `batch`, by shard source: `(source, task, snapshot)`.
pub fn tasks(world: &World, batch: &str) -> Vec<(String, String, String)> {
    world.batch_record(batch)["shards"]
        .as_array()
        .expect("shards")
        .iter()
        .map(|shard| {
            let read = |key: &str| {
                std::fs::read_to_string(shard[key].as_str().expect("a path")).expect("readable")
            };
            (
                shard["source"].as_str().expect("a source").to_owned(),
                read("task"),
                read("snapshot"),
            )
        })
        .collect()
}

/// The part of `task` about `item`: from its heading to the next ticket's.
pub fn entry_of<'a>(task: &'a str, item: &str) -> &'a str {
    let heading = format!("### {item}:");
    let start = task
        .find(&heading)
        .unwrap_or_else(|| panic!("the task names {item}: {task}"));
    let rest = &task[start..];
    let end = rest[1..].find("\n### ").map_or(rest.len(), |at| at + 1);
    &rest[..end]
}

/// The fix-check records `batch` holds.
pub fn recorded(world: &World, batch: &str) -> Vec<Value> {
    std::fs::read_to_string(world.batch(batch).join("fix-checks.jsonl"))
        .expect("fix-checks.jsonl")
        .lines()
        .map(|line| serde_json::from_str(line).expect("a record"))
        .collect()
}

/// The `plan.md` of `batch`.
pub fn plan_md(world: &World, batch: &str) -> String {
    std::fs::read_to_string(world.batch(batch).join("plan.md")).expect("plan.md")
}

/// The open flaky tickets of [`a_kinds_fix_check_runs_once_and_decides_what_it_can`], each
/// with what its fix check does.
const FLAKY: [&str; 5] = [
    "followups:f-fixed",
    "followups:f-not",
    "followups:f-cannot",
    "followups:f-exit",
    "followups:f-wrong",
];

/// The unique evidence token of `item`'s fix check: found nowhere but where it belongs.
fn token(item: &str) -> String {
    format!("zqev{}", item.trim_start_matches("followups:f-"))
}

/// A world of one `root-cause` ticket and the five [`FLAKY`] tickets, the fix check answering
/// `fixed`, `not_fixed` and `cannot_tell`, exiting 4, and printing another document; answers the
/// world and its default branch's commit.
fn flaky_world() -> (World, String) {
    let world = World::new();
    std::fs::write(
        world.root.join("onefollowup.yaml"),
        format!("host_label: {HOST}\n{KINDS}"),
    )
    .expect("the configuration");
    world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
    let head = world.commit(WIDGETS, &[("src/a.rs", "a fixed\n")], "fix the flake");
    fix_check_script(&world);
    file_kind(
        &world,
        "followups:r-plain",
        "root-cause",
        "backlog",
        WIDGETS,
        "the save drops the size",
    );
    for item in FLAKY {
        file_kind(
            &world,
            item,
            "flaky",
            "backlog",
            WIDGETS,
            &format!("{item} flakes"),
        );
    }
    answer_fix(
        &world,
        FLAKY[0],
        "fixed",
        &format!("200 of 200 runs passed {}", token(FLAKY[0])),
    );
    answer_fix(
        &world,
        FLAKY[1],
        "not_fixed",
        &format!("3 of 200 runs failed {}", token(FLAKY[1])),
    );
    answer_fix(
        &world,
        FLAKY[2],
        "cannot_tell",
        &format!("the suite skipped it {}", token(FLAKY[2])),
    );
    answer_exit(&world, FLAKY[3]);
    answer_text(
        &world,
        FLAKY[4],
        "{\"schema_version\": 1, \"verdict\": \"pass\"}",
    );
    (world, head)
}

/// A `keep` verdict on `item`, high confidence.
fn kept(item: &str) -> Value {
    verdict_on(item, "keep", None, &["src/a.rs"], None)
}

/// A dry run lists the five flaky tickets' checks and runs none; prepare runs each exactly once,
/// with its stdin, and records five answers, a failing command and another document `cannot_tell`;
/// the `fixed` ticket is in no shard, task or snapshot, the others' tasks show only their own
/// outcome and evidence; check refuses a fix check's outcome or evidence on a verdict line as
/// `unknown-key`, `fixed` and `regressed` as `fix-check-decides` and `obsolete` over `not_fixed` as
/// `fix-check-not-fixed`; check run again, a shard verified again and publish run twice run no
/// check again; publish closes the `fixed` ticket alone, its comment carrying the check's evidence
/// and commit, and leaves the rest open.
#[allow(
    clippy::too_many_lines,
    reason = "one pass dry-run, prepared, refused four ways, checked, re-verified and published twice"
)]
pub fn a_kinds_fix_check_runs_once_and_decides_what_it_can(runner: &dyn Runner) {
    let (world, head) = flaky_world();

    // A dry run lists every check a real prepare runs, and runs none.
    let dry = world.json(runner, 0, &["groom", "prepare", "--dry-run"]);
    let mut in_order = FLAKY;
    in_order.sort_unstable();
    let listed: Vec<Value> = in_order
        .iter()
        .map(|item| json!({"ticket": item, "kind": "flaky", "repository": WIDGETS}))
        .collect();
    assert_eq!(dry["fix_checks"], json!(listed), "{dry:#}");
    assert!(fix_calls(&world).is_empty(), "a dry run runs no fix check");
    assert!(
        !world.root.join(".onefollowup/groom").exists()
            || std::fs::read_dir(world.root.join(".onefollowup/groom"))
                .expect("readable")
                .all(|entry| !entry
                    .expect("an entry")
                    .path()
                    .join("fix-checks.jsonl")
                    .exists()),
        "a dry run records nothing"
    );

    // Prepare runs each exactly once, with its stdin, and lists what it ran as the dry run did.
    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    assert_eq!(prepared["fix_checks"], dry["fix_checks"], "{prepared:#}");
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    let calls = fix_calls(&world);
    assert_eq!(calls.len(), FLAKY.len(), "{calls:#?}");
    for (call, item) in calls.iter().zip(in_order) {
        let clone = call["clone"].as_str().expect("a clone").to_owned();
        assert!(
            std::path::Path::new(&clone).exists(),
            "the clone it names is there: {clone}"
        );
        assert_eq!(
            call,
            &json!({"schema_version": 1, "batch": batch, "ticket": item, "kind": "flaky",
                    "repository": WIDGETS, "commit": head, "clone": clone}),
        );
    }
    let records = recorded(&world, &batch);
    assert_eq!(records.len(), FLAKY.len());
    let outcome = |item: &str| {
        records
            .iter()
            .find(|one| one["ticket"] == item)
            .cloned()
            .unwrap_or_else(|| panic!("{item} recorded"))
    };
    for (item, expected) in [
        (FLAKY[0], "fixed"),
        (FLAKY[1], "not_fixed"),
        (FLAKY[2], "cannot_tell"),
        (FLAKY[3], "cannot_tell"),
        (FLAKY[4], "cannot_tell"),
    ] {
        let record = outcome(item);
        assert_eq!(record["outcome"], expected, "{record:#}");
        assert_eq!(record["commit"], head.as_str());
        assert_eq!(record["repository"], WIDGETS);
        assert_eq!(record["schema_version"], 1);
    }
    assert!(
        outcome(FLAKY[3])["evidence"]
            .as_str()
            .expect("evidence")
            .contains("exited 4"),
        "{:#}",
        outcome(FLAKY[3])
    );
    assert!(
        outcome(FLAKY[4])["evidence"]
            .as_str()
            .expect("evidence")
            .contains("printed a document"),
        "{:#}",
        outcome(FLAKY[4])
    );

    // The fixed ticket is asked of no agent; the others' tasks show their own answer alone.
    let shards = sharded(&world, &batch);
    assert!(!shards.contains(&FLAKY[0].to_owned()), "{shards:?}");
    for item in &FLAKY[1..] {
        assert!(shards.contains(&(*item).to_owned()), "{item}: {shards:?}");
    }
    for (_, task, snapshot) in tasks(&world, &batch) {
        assert!(
            !task.contains("f-fixed") && !snapshot.contains("f-fixed"),
            "{task}\n{snapshot}"
        );
        for item in FLAKY {
            assert!(
                !snapshot.contains(&token(item)),
                "the snapshot holds {item}'s evidence"
            );
        }
        for (item, said) in [(FLAKY[1], "not_fixed"), (FLAKY[2], "cannot_tell")] {
            let entry = entry_of(&task, item);
            assert!(
                entry.contains(said) && entry.contains(&token(item)),
                "{entry}"
            );
            for other in FLAKY.iter().filter(|other| **other != item) {
                assert!(
                    !entry.contains(&token(other)),
                    "{item}'s entry holds {other}'s evidence"
                );
            }
        }
        assert!(!entry_of(&task, "followups:r-plain").contains("fix check"));
    }

    // Check refuses an agent's fix-check keys and any verdict the check decides.
    let refuse = |verdict: &dyn Fn(&str) -> Value, expected: &[(&str, &str)]| {
        world.verdicts_on(&batch, verdict);
        let refused = world.json(runner, 2, &["groom", "check", "--batch", &batch]);
        let rules = refused_rules(&refused);
        for (rule, ticket) in expected {
            assert!(
                rules.contains(&((*rule).to_owned(), (*ticket).to_owned())),
                "{rule} on {ticket}: {refused:#}"
            );
        }
        assert_eq!(rules.len(), expected.len(), "{refused:#}");
    };
    refuse(
        &|item| {
            let mut line = kept(item);
            if item == FLAKY[1] {
                line["outcome"] = json!("fixed");
            } else if item == FLAKY[2] {
                line["fix_check"] = json!({"outcome": "fixed", "evidence": "it passed"});
            }
            line
        },
        &[("unknown-key", FLAKY[1]), ("unknown-key", FLAKY[2])],
    );
    refuse(
        &|item| {
            let mut line = kept(item);
            if item == FLAKY[1] {
                line = verdict_on(item, "fixed", Some(&head), &["src/a.rs"], None);
            } else if item == FLAKY[2] {
                line = verdict_on(item, "regressed", Some(&head), &["src/a.rs"], None);
            }
            line
        },
        &[
            ("fix-check-decides", FLAKY[1]),
            ("fix-check-decides", FLAKY[2]),
        ],
    );
    refuse(
        &|item| {
            if item == FLAKY[1] {
                verdict_on(item, "obsolete", Some(&head), &["src/a.rs"], None)
            } else {
                kept(item)
            }
        },
        &[("fix-check-not-fixed", FLAKY[1])],
    );
    // An `obsolete` over a `cannot_tell` is the agent's to give.
    world.verdicts_on(&batch, |item| {
        if item == FLAKY[2] {
            verdict_on(item, "obsolete", Some(&head), &["src/a.rs"], None)
        } else {
            kept(item)
        }
    });
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");

    // The shard verified again, check run twice: the plan closes the fixed ticket on its check.
    world.verdicts_on(&batch, kept);
    for _ in 0..2 {
        let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
        assert_eq!(checked["problems"], json!([]), "{checked:#}");
        let fixed = checked["plan"]["fixed"].as_array().expect("fixed");
        assert_eq!(fixed.len(), 1, "{checked:#}");
        assert_eq!(fixed[0]["ticket"], FLAKY[0]);
        assert_eq!(fixed[0]["fix_check"], true);
        assert_eq!(fixed[0]["deciding_commit"], head.as_str());
    }
    let plan = plan_md(&world, &batch);
    assert!(
        plan.contains(&token(FLAKY[0])) && plan.contains(&head),
        "{plan}"
    );

    // Publish, twice: the fixed ticket alone closes, its comment carrying the check's answer.
    for _ in 0..2 {
        world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    }
    assert_eq!(
        fix_calls(&world).len(),
        FLAKY.len(),
        "no step ran a fix check again"
    );
    assert_eq!(world.status_of(FLAKY[0]), "done");
    let comments = world.comments_of(FLAKY[0]);
    assert_eq!(comments.len(), 1, "{comments:#?}");
    assert!(
        comments[0].contains(&token(FLAKY[0])) && comments[0].contains(&head),
        "{}",
        comments[0]
    );
    for item in FLAKY[1..].iter().chain(&["followups:r-plain"]) {
        assert_eq!(world.status_of(item), "backlog", "{item} stays open");
        assert!(
            world.comments_of(item).is_empty(),
            "{item} is not commented on"
        );
    }
}

/// Every flaky ticket answered `fixed`: the claimed one, the one at the `accepted` role's status
/// and the one at a status no role maps on a shared board are left open, uncommented and listed
/// for a person in check's plan, `plan.md` and publish's report; the unprotected one is closed.
#[allow(
    clippy::too_many_lines,
    reason = "four protections staged, checked, read in plan.md and published"
)]
pub fn a_fix_checks_fixed_leaves_protected_tickets_to_a_person(runner: &dyn Runner) {
    let world = World::new();
    world.boards(
        "",
        "  accepted:\n    plugin: local-md\n    config:\n      root: accepted-root\n",
        &format!("host_label: {HOST}\nticket_sources: [accepted]\n{KINDS}"),
    );
    world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
    fix_check_script(&world);
    let protected = [
        ("followups:p-claimed", "in-progress"),
        ("followups:p-todo", "todo"),
        ("accepted:p-blocked", "blocked"),
    ];
    for (item, status) in protected.iter().chain(&[("followups:p-free", "backlog")]) {
        file_kind(
            &world,
            item,
            "flaky",
            status,
            WIDGETS,
            &format!("{item} flakes"),
        );
        answer_fix(
            &world,
            item,
            "fixed",
            &format!("200 of 200 runs passed for {item}"),
        );
    }
    let before: Vec<String> = protected
        .iter()
        .map(|(item, _)| world.item_text(item))
        .collect();

    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    assert_eq!(
        prepared["shards"],
        json!([]),
        "no agent is asked: {prepared:#}"
    );
    assert_eq!(fix_calls(&world).len(), 4);
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    let fixed: Vec<&str> = checked["plan"]["fixed"]
        .as_array()
        .expect("fixed")
        .iter()
        .map(|one| one["ticket"].as_str().expect("an id"))
        .collect();
    assert_eq!(fixed, ["followups:p-free"], "{checked:#}");
    let left: Vec<&str> = checked["plan"]["kept"]
        .as_array()
        .expect("kept")
        .iter()
        .filter(|one| one["left_for_person"].is_string())
        .map(|one| one["ticket"].as_str().expect("an id"))
        .collect();
    assert_eq!(
        left.len(),
        3,
        "each protected ticket is left for a person: {checked:#}"
    );
    let plan = plan_md(&world, &batch);
    let left_section = plan
        .split("## Left for a person")
        .nth(1)
        .and_then(|rest| rest.split("\n## ").next())
        .unwrap_or_else(|| panic!("plan.md lists who is left for a person: {plan}"));
    for (item, _) in &protected {
        assert!(left_section.contains(item), "{item}: {plan}");
        assert!(left.contains(item), "{item}: {left:?}");
    }

    let published = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    let report: Value = serde_json::from_str(
        &std::fs::read_to_string(published["report_json"].as_str().expect("a path"))
            .expect("report.json"),
    )
    .expect("JSON");
    let reported: Vec<&str> = report["left_for_person"]
        .as_array()
        .expect("left_for_person")
        .iter()
        .map(|one| one["ticket"].as_str().expect("an id"))
        .collect();
    for (item, _) in &protected {
        assert!(reported.contains(item), "{item}: {report:#}");
    }
    assert_eq!(world.status_of("followups:p-free"), "done");
    assert_eq!(world.comments_of("followups:p-free").len(), 1);
    for ((item, _), text) in protected.iter().zip(&before) {
        assert_eq!(&world.item_text(item), text, "{item} is left byte for byte");
    }
}
