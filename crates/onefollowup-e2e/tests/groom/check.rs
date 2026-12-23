//! `groom check` over one prepared batch whose verdicts exercise every rule: each refusal
//! named by rule and ticket at exit 2 with no plan written, and once corrected a plan that keeps
//! each cluster's survivor by the priority order, drops closing members from clusters, leaves
//! protected tickets' closing and duplicate verdicts for a person, and closes a
//! definitely-outdated Todo ticket, with the `plan.md` a person reads beside it, which a failing
//! check removes and publish keeps. A `plan.json` breaking the protection rules is refused and
//! kept as it is until it is put right.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use onefollowup::formats::groom::GroomVerdict;

use super::fix_check::{answer_fix, file_kind, fix_check_script, plan_md};
use super::reopen::{groom_closed, name_all};
use super::selection_hook::{HOOKED, hook};
use super::world::{Runner, World, keep, verdict_on};

const WIDGETS: &str = "github.com/example/widgets";
const GADGETS: &str = "github.com/example/gadgets";

/// The prepared batch, its repositories' commits, and every ticket's good verdict.
struct Batch {
    world: World,
    id: String,
    /// Each shard's verdicts path and its tickets.
    shards: Vec<(String, Vec<String>)>,
    first: String,
    fix: String,
    side: String,
    good: BTreeMap<String, Value>,
}

/// One refusal: what it is, the ticket and rule check names, the verdicts and the further lines.
type Case<'a> = (
    &'a str,
    &'a str,
    &'a str,
    BTreeMap<String, Value>,
    Vec<(&'a str, String)>,
);

fn t(id: &str) -> String {
    format!("followups:{id}")
}

/// A verdict record.
#[allow(
    clippy::too_many_arguments,
    reason = "one argument per member of the record it builds"
)]
fn verdict(
    ticket: &str,
    verdict: &str,
    confidence: &str,
    commit: Option<&str>,
    paths: &[&str],
    duplicate_of: Option<&str>,
    seam: Option<&str>,
) -> Value {
    json!({
        "schema_version": 2,
        "ticket": t(ticket),
        "verdict": verdict,
        "confidence": confidence,
        "evidence": format!("{ticket}: read what {} rests on at main", paths.join(", ")),
        "deciding_commit": commit,
        "evidence_paths": paths,
        "duplicate_of": duplicate_of.map(t),
        "root_cause": duplicate_of.map(|_| "the layout's save reads the window size twice"),
        "seam_repository": seam,
        "caused_by": null,
        "new_evidence": null,
    })
}

impl Batch {
    fn new(runner: &dyn Runner) -> Self {
        let world = World::new();
        let first = world.repository(WIDGETS, &[("src/a.rs", "a\n"), ("src/b.rs", "b\n")]);
        let fix = world.commit(WIDGETS, &[("src/a.rs", "a fixed\n")], "fix the save");
        let side = world.side_commit(WIDGETS, "side", &[("src/c.rs", "c\n")]);
        world.repository(GADGETS, &[("lib/x.rs", "x\n")]);
        let tickets: [(&str, &str, &str); 17] = [
            ("o1", "backlog", WIDGETS),
            ("o2", "backlog", WIDGETS),
            ("o3", "backlog", WIDGETS),
            ("o4", "backlog", WIDGETS),
            ("o5", "backlog", WIDGETS),
            ("o6", "backlog", WIDGETS),
            ("o7", "backlog", WIDGETS),
            ("o8", "backlog", WIDGETS),
            ("o9", "backlog", WIDGETS),
            ("g1", "backlog", GADGETS),
            ("q1", "queued", WIDGETS),
            ("q2", "queued", WIDGETS),
            ("p1", "in-progress", WIDGETS),
            ("t1", "todo", WIDGETS),
            ("t2", "todo", WIDGETS),
            ("t4", "todo", WIDGETS),
            ("u1", "backlog", WIDGETS),
        ];
        for (id, status, repository) in tickets {
            world.ticket(
                id,
                &format!("widgets: ticket {id}"),
                status,
                &[repository],
                &format!("The body of {id}."),
            );
        }
        let printed = world.json(runner, 0, &["groom", "prepare", "--shard-size", "9"]);
        let id = printed["batch"].as_str().expect("a batch").to_owned();
        let record = world.batch_record(&id);
        let shards: Vec<(String, Vec<String>)> = record["shards"]
            .as_array()
            .expect("shards")
            .iter()
            .map(|shard| {
                (
                    shard["verdicts"].as_str().expect("a path").to_owned(),
                    shard["tickets"]
                        .as_array()
                        .expect("tickets")
                        .iter()
                        .map(|one| one.as_str().expect("an id").to_owned())
                        .collect(),
                )
            })
            .collect();
        assert_eq!(shards.len(), 2);
        let (f, s) = (fix.as_str(), first.as_str());
        let good = [
            verdict("o1", "fixed", "high", Some(f), &["src/a.rs"], None, None),
            verdict("o2", "obsolete", "medium", Some(s), &[], None, None),
            verdict("o3", "keep", "high", None, &["src/b.rs"], Some("q1"), None),
            verdict("o4", "keep", "high", None, &["src/b.rs"], Some("q2"), None),
            verdict(
                "o5",
                "keep",
                "high",
                None,
                &["src/a.rs", "src/b.rs"],
                None,
                Some(GADGETS),
            ),
            verdict(
                "o6",
                "keep",
                "medium",
                None,
                &["src/a.rs"],
                Some("o7"),
                None,
            ),
            verdict(
                "o7",
                "keep",
                "high",
                None,
                &["src/a.rs", "src/b.rs"],
                None,
                None,
            ),
            verdict(
                "o8",
                "fixed",
                "high",
                Some(f),
                &["src/a.rs"],
                Some("o9"),
                None,
            ),
            verdict("o9", "keep", "high", None, &["src/a.rs"], None, None),
            verdict(
                "g1",
                "keep",
                "high",
                None,
                &["lib/x.rs"],
                Some("o5"),
                Some(GADGETS),
            ),
            verdict("q1", "fixed", "high", Some(f), &["src/a.rs"], None, None),
            verdict("q2", "keep", "high", None, &["src/b.rs"], Some("p1"), None),
            verdict("p1", "keep", "high", None, &["src/b.rs"], None, None),
            verdict("t1", "fixed", "high", Some(f), &["src/a.rs"], None, None),
            verdict(
                "t2",
                "obsolete",
                "medium",
                Some(f),
                &["src/a.rs"],
                None,
                None,
            ),
            verdict("t4", "keep", "high", None, &["src/b.rs"], Some("p1"), None),
            verdict("u1", "unresolved", "low", None, &[], None, None),
        ]
        .into_iter()
        .map(|one| (one["ticket"].as_str().expect("an id").to_owned(), one))
        .collect();
        Self {
            world,
            id,
            shards,
            first,
            fix,
            side,
            good,
        }
    }

    /// Write every shard's verdicts from `verdicts`, then each of `extra` as a further line.
    fn write(&self, verdicts: &BTreeMap<String, Value>, extra: &[(&str, String)]) {
        for (path, tickets) in &self.shards {
            let mut text = String::new();
            for ticket in tickets {
                if let Some(one) = verdicts.get(ticket) {
                    text.push_str(&one.to_string());
                    text.push('\n');
                }
                for (on, line) in extra {
                    if t(on) == *ticket {
                        text.push_str(line);
                        text.push('\n');
                    }
                }
            }
            std::fs::write(path, text).expect("verdicts written");
        }
    }

    fn check(&self, runner: &dyn Runner, code: i32) -> Value {
        self.world
            .json(runner, code, &["groom", "check", "--batch", &self.id])
    }

    fn plan_path(&self) -> std::path::PathBuf {
        self.world.batch(&self.id).join("plan.json")
    }

    fn markdown_path(&self) -> std::path::PathBuf {
        self.world.batch(&self.id).join("plan.md")
    }

    /// Each ticket the batch's snapshot holds, by id: how `plan.md` names it — by title and,
    /// where the store gives one, link — with its board.
    fn named(&self) -> BTreeMap<String, String> {
        let snapshot: Value = serde_json::from_str(
            &std::fs::read_to_string(self.world.batch(&self.id).join("snapshot.json"))
                .expect("the snapshot"),
        )
        .expect("JSON");
        snapshot["tickets"]
            .as_array()
            .expect("tickets")
            .iter()
            .map(|one| {
                let id = one["ticket"].as_str().expect("an id");
                let title = one["title"].as_str().expect("a title");
                let linked = one["url"]
                    .as_str()
                    .map_or_else(|| title.to_owned(), |url| format!("[{title}]({url})"));
                (
                    id.to_owned(),
                    format!("{linked} (`{id}`, board `followups`)"),
                )
            })
            .collect()
    }

    /// Check refuses at exit 2 naming `rule` for `ticket`, and writes no plan over what stands.
    fn refuses(&self, runner: &dyn Runner, ticket: &str, rule: &str, case: &str) {
        let before = std::fs::read_to_string(self.plan_path()).ok();
        let printed = self.check(runner, 2);
        let problems = printed["problems"].as_array().expect("problems");
        assert!(
            problems
                .iter()
                .any(|one| one["ticket"] == t(ticket) && one["rule"] == rule),
            "{case}: check names `{rule}` for {ticket}: {problems:#?}"
        );
        assert!(
            problems.iter().all(|one| one["detail"]
                .as_str()
                .is_some_and(|detail| !detail.is_empty())),
            "{case}: every problem says what is wrong"
        );
        assert_eq!(
            std::fs::read_to_string(self.plan_path()).ok(),
            before,
            "{case}: a refused check writes no plan"
        );
    }
}

fn ids(entries: &Value) -> Vec<String> {
    entries
        .as_array()
        .expect("a list")
        .iter()
        .map(|one| {
            one["ticket"]
                .as_str()
                .expect("an id")
                .trim_start_matches("followups:")
                .to_owned()
        })
        .collect()
}

fn entry<'a>(plan: &'a Value, list: &str, ticket: &str) -> &'a Value {
    plan[list]
        .as_array()
        .expect("a list")
        .iter()
        .find(|one| one["ticket"] == t(ticket))
        .unwrap_or_else(|| panic!("{ticket} is in `{list}`: {plan:#}"))
}

pub fn verdicts_are_held_to_the_rules_and_planned(runner: &dyn Runner) {
    let batch = Batch::new(runner);
    let good = &batch.good;
    let side = batch.side.as_str();
    let absent = "0123456789abcdef0123456789abcdef01234567";

    let cases: Vec<Case<'_>> = {
        let with = |ticket: &str, key: &str, value: Value| {
            let mut changed = good.clone();
            changed
                .get_mut(&t(ticket))
                .expect("a verdict")
                .as_object_mut()
                .expect("an object")
                .insert(key.to_owned(), value);
            changed
        };
        let without = |ticket: &str| {
            let mut changed = good.clone();
            changed.remove(&t(ticket));
            changed
        };
        vec![
            (
                "a fixed verdict off main",
                "o1",
                "commit-not-on-main",
                with("o1", "deciding_commit", json!(side)),
                vec![],
            ),
            (
                "an obsolete verdict off main",
                "o2",
                "commit-not-on-main",
                with("o2", "deciding_commit", json!(side)),
                vec![],
            ),
            (
                "a closing commit no clone holds",
                "o2",
                "commit-not-on-main",
                with("o2", "deciding_commit", json!(absent)),
                vec![],
            ),
            (
                "a low-confidence close",
                "o1",
                "low-confidence-close",
                with("o1", "confidence", json!("low")),
                vec![],
            ),
            (
                "a shard missing a verdict",
                "u1",
                "missing-verdict",
                without("u1"),
                vec![],
            ),
            (
                "two verdicts for one ticket",
                "o3",
                "duplicate-verdict",
                good.clone(),
                vec![("o3", good[&t("o3")].to_string())],
            ),
        ]
    };
    for (case, ticket, rule, verdicts, extra) in cases {
        batch.write(&verdicts, &extra);
        batch.refuses(runner, ticket, rule, case);
        assert!(!batch.plan_path().exists(), "{case}: no plan is written");
        assert!(
            !batch.markdown_path().exists(),
            "{case}: no plan.md is written"
        );
    }

    batch.write(good, &[]);
    let printed = batch.check(runner, 0);
    assert_eq!(printed["batch"], batch.id);
    assert_eq!(printed["problems"], json!([]));
    let plan = &printed["plan"];
    let written: Value = serde_json::from_str(
        &std::fs::read_to_string(batch.plan_path()).expect("a passing check writes the plan"),
    )
    .expect("JSON");
    assert_eq!(written["schema_version"], 3);
    assert_eq!(
        &written["plan"], plan,
        "plan.json holds the plan check answered"
    );

    assert_eq!(ids(&plan["fixed"]), ["o1", "o8", "t1"], "{plan:#}");
    assert_eq!(ids(&plan["obsolete"]), ["o2"]);
    let t1 = entry(plan, "fixed", "t1");
    assert_eq!(
        t1["status"], "todo",
        "a definitely-outdated Todo ticket is closed"
    );
    assert_eq!(t1["deciding_commit"], batch.fix);
    assert_eq!(t1["repository"], WIDGETS);
    assert_eq!(
        entry(plan, "obsolete", "o2")["deciding_commit"],
        batch.first
    );

    let duplicates: Vec<(String, String)> = plan["duplicates"]
        .as_array()
        .expect("duplicates")
        .iter()
        .map(|one| {
            (
                one["ticket"].as_str().expect("an id").to_owned(),
                one["duplicate_of"].as_str().expect("a survivor").to_owned(),
            )
        })
        .collect();
    assert_eq!(
        duplicates,
        [
            (t("o3"), t("q1")),
            (t("o4"), t("p1")),
            (t("o5"), t("g1")),
            (t("o6"), t("o7")),
        ],
        "each folded member names its cluster's survivor"
    );
    assert!(
        entry(plan, "duplicates", "o3")["root_cause"]
            .as_str()
            .is_some_and(|cause| !cause.is_empty())
    );
    let survivors: Vec<(String, Vec<String>, String)> = plan["survivors"]
        .as_array()
        .expect("survivors")
        .iter()
        .map(|one| {
            (
                one["ticket"].as_str().expect("an id").to_owned(),
                one["members"]
                    .as_array()
                    .expect("members")
                    .iter()
                    .map(|member| member.as_str().expect("an id").to_owned())
                    .collect(),
                one["chosen_by"].as_str().expect("a rule").to_owned(),
            )
        })
        .collect();
    let survivor = |ticket: &str| {
        survivors
            .iter()
            .find(|(one, _, _)| *one == t(ticket))
            .unwrap_or_else(|| panic!("{ticket} survives its cluster: {survivors:?}"))
            .clone()
    };
    assert_eq!(
        survivor("q1"),
        (t("q1"), vec![t("o3"), t("q1")], "claimed".to_owned()),
        "a claimed ticket survives, its closing verdict left for a person"
    );
    assert_eq!(
        survivor("p1"),
        (
            t("p1"),
            vec![t("o4"), t("p1"), t("q2"), t("t4")],
            "oldest".to_owned()
        ),
        "two claimed members tie on every rule before the last"
    );
    assert_eq!(
        survivor("g1"),
        (
            t("g1"),
            vec![t("g1"), t("o5")],
            "seam-repository".to_owned()
        ),
        "the member in the repository its members name as the seam's wins over more evidence"
    );
    assert_eq!(
        survivor("o7"),
        (t("o7"), vec![t("o6"), t("o7")], "most-evidence".to_owned())
    );
    assert_eq!(
        survivors.len(),
        4,
        "a cluster its closing member left is no cluster: {survivors:?}"
    );

    assert_eq!(
        ids(&plan["kept"]),
        ["g1", "o7", "o9", "p1", "q1", "q2", "t2", "t4", "u1"],
        "everything not closed or folded is kept"
    );
    for (ticket, why) in [
        ("q1", "never closes"),
        ("q2", "never folds"),
        ("t2", "closes only on a high-confidence verdict"),
        ("t4", "never folds as a duplicate"),
    ] {
        let kept = entry(plan, "kept", ticket);
        assert!(
            kept["left_for_person"]
                .as_str()
                .is_some_and(|reason| reason.contains(why)),
            "{ticket} is left for a person because it {why}: {kept:#}"
        );
        assert!(
            kept["evidence"]
                .as_str()
                .is_some_and(|text| !text.is_empty())
        );
    }
    assert_eq!(entry(plan, "kept", "q1")["verdict"], "fixed");
    for ticket in ["g1", "o7", "o9", "p1", "u1"] {
        assert_eq!(entry(plan, "kept", ticket)["left_for_person"], Value::Null);
    }
    assert_eq!(ids(&plan["unresolved"]), ["u1"]);

    readable_plan(runner, &batch);
}

/// The `plan.md` a passing check wrote beside `plan.json`: a count of each action, then each
/// close with its verdict, confidence, deciding commit and evidence, each fold with its survivor,
/// each ticket left for a person with why, each unresolved one, and each selected ticket's
/// reasons, every ticket by title, link and board. A failing check removes it; publish keeps it.
fn readable_plan(runner: &dyn Runner, batch: &Batch) {
    let text =
        std::fs::read_to_string(batch.markdown_path()).expect("a passing check writes plan.md");
    let named = batch.named();
    let name = |ticket: &str| named[&t(ticket)].clone();
    let section = |heading: &str| -> String {
        let start = text
            .find(&format!("## {heading}\n"))
            .unwrap_or_else(|| panic!("plan.md has `## {heading}`: {text}"));
        let rest = &text[start + heading.len() + 4..];
        rest[..rest.find("\n## ").unwrap_or(rest.len())].to_owned()
    };
    for (action, count) in [
        ("Close", 4),
        ("Fold into a survivor", 4),
        ("Left for a person", 4),
        ("Unresolved", 1),
        ("Kept", 5),
        ("Selected", 17),
    ] {
        assert!(
            text.contains(&format!("| {action} | {count} |")),
            "plan.md counts {count} {action}: {text}"
        );
    }
    let closes = section("Close");
    for (ticket, verdict, confidence, commit) in [
        ("o1", "fixed", "high", &batch.fix),
        ("o8", "fixed", "high", &batch.fix),
        ("t1", "fixed", "high", &batch.fix),
        ("o2", "obsolete", "medium", &batch.first),
    ] {
        assert!(
            closes.contains(&format!(
                "- {}: `{verdict}`, {confidence} confidence, decided by `{commit}` on `{WIDGETS}`.",
                name(ticket)
            )),
            "plan.md closes {ticket}: {closes}"
        );
        assert!(
            closes.contains(&format!("{ticket}: read what")),
            "{ticket}'s evidence: {closes}"
        );
    }
    let folds = section("Fold into a survivor");
    for (ticket, survivor) in [("o3", "q1"), ("o4", "p1"), ("o5", "g1"), ("o6", "o7")] {
        assert!(
            folds.contains(&format!("- {} into {}", name(ticket), name(survivor))),
            "plan.md folds {ticket} into {survivor}: {folds}"
        );
    }
    let left = section("Left for a person");
    for (ticket, why) in [
        ("q1", "never closes"),
        ("q2", "never folds"),
        ("t2", "closes only on a high-confidence verdict"),
        ("t4", "never folds as a duplicate"),
    ] {
        let line = left
            .lines()
            .find(|line| line.starts_with(&format!("- {}", name(ticket))))
            .unwrap_or_else(|| panic!("plan.md leaves {ticket} for a person: {left}"));
        assert!(
            line.contains(why),
            "{ticket} is left because it {why}: {line}"
        );
    }
    let unresolved = section("Unresolved");
    assert!(
        unresolved.contains(&format!("- {}: u1: read what", name("u1"))),
        "{unresolved}"
    );
    let reasons = section("Why each ticket was selected");
    for ticket in named.keys() {
        assert!(
            reasons.contains(&format!("- {}: it holds no groom record", named[ticket])),
            "plan.md gives {ticket}'s reasons: {reasons}"
        );
    }

    // Every member README.md documents reaches a configured `groom.plan_template`.
    every_plan_member_reaches_the_template(runner, batch);

    // A failing check removes it, a passing one writes it again, and publish keeps it.
    let mut broken = batch.good.clone();
    broken.remove(&t("u1"));
    batch.write(&broken, &[]);
    batch.check(runner, 2);
    assert!(
        !batch.markdown_path().exists(),
        "a failing check leaves no plan.md"
    );
    batch.write(&batch.good, &[]);
    batch.check(runner, 0);
    assert_eq!(
        std::fs::read_to_string(batch.markdown_path()).expect("plan.md again"),
        text
    );
    batch
        .world
        .json(runner, 0, &["groom", "publish", "--batch", &batch.id]);
    assert_eq!(
        std::fs::read_to_string(batch.markdown_path()).expect("publish keeps plan.md"),
        text
    );
    assert!(
        batch.plan_path().exists(),
        "publish keeps plan.json beside it"
    );
}

/// The `plan` members README.md's `plan.md` paragraph documents, each list entry's and the
/// counts' among them.
const PLAN_MEMBERS: [&str; 6] = [
    "batch",
    "destination",
    "counts",
    "closes",
    "folds",
    "selected",
];
const COUNTS: [&str; 10] = [
    "expire",
    "close",
    "fold",
    "left_for_person",
    "unresolved",
    "kept",
    "selected",
    "reopen",
    "link",
    "new_evidence",
];
const ENTRY_MEMBERS: [&str; 19] = [
    "ticket",
    "title",
    "url",
    "board",
    "verdict",
    "confidence",
    "evidence",
    "evidence_paths",
    "deciding_commit",
    "repository",
    "commit",
    "root_cause",
    "reason",
    "survivor",
    "reasons",
    "kind",
    "new_evidence",
    "decided_by_fix_check",
    "fix_check",
];

/// A `groom.plan_template` path printing `plan` as JSON renders every member README.md
/// documents, and README.md's `plan.md` paragraph names each.
fn every_plan_member_reaches_the_template(runner: &dyn Runner, batch: &Batch) {
    let world = &batch.world;
    std::fs::create_dir_all(world.root.join("vars")).expect("vars");
    std::fs::write(world.root.join("vars/plan.md.j2"), "{{ plan | tojson }}").expect("a template");
    std::fs::write(
        world.root.join("onefollowup.yaml"),
        "groom:\n  plan_template: vars/plan.md.j2\n",
    )
    .expect("the configuration");
    batch.check(runner, 0);
    let plan: Value =
        serde_json::from_str(&std::fs::read_to_string(batch.markdown_path()).expect("plan.md"))
            .expect("the template printed JSON");
    let readme = include_str!("../../../../README.md");
    let paragraph = &readme[readme.find("**`plan.md`.**").expect("documented")..];
    let paragraph = &paragraph[..paragraph.find("\n\n").expect("one paragraph")];
    let documented = |name: &str| {
        assert!(
            paragraph.contains(&format!("`{name}`")),
            "README.md documents `{name}`: {paragraph}"
        );
    };
    let lists = [
        "closes",
        "folds",
        "left_for_person",
        "unresolved",
        "reopens",
        "new_evidence",
        "expires",
    ];
    let mut top: Vec<&str> = PLAN_MEMBERS.to_vec();
    top.push("links");
    top.extend(lists);
    let mut held: Vec<&str> = plan
        .as_object()
        .expect("plan")
        .keys()
        .map(String::as_str)
        .collect();
    held.sort_unstable();
    top.sort_unstable();
    top.dedup();
    assert_eq!(held, top, "every member of `plan`");
    for name in PLAN_MEMBERS
        .iter()
        .chain(&lists)
        .chain(&COUNTS)
        .chain(&["links"])
    {
        documented(name);
    }
    for member in ["ticket", "cause", "relation", "store"] {
        documented(member);
    }
    for count in COUNTS {
        assert!(plan["counts"][count].is_u64(), "counts.{count}: {plan:#}");
    }
    for list in lists {
        for entry in plan[list].as_array().expect("a list") {
            for member in ENTRY_MEMBERS {
                assert!(
                    entry.get(member).is_some(),
                    "{list} entries hold `{member}`: {entry:#}"
                );
                documented(member);
            }
        }
    }
    let folded = &plan["folds"][0]["survivor"];
    for member in ["ticket", "title", "url", "board"] {
        assert!(folded.get(member).is_some(), "a survivor holds `{member}`");
    }
    for member in ["ticket", "title", "url", "board", "reasons"] {
        assert!(
            plan["selected"][0].get(member).is_some(),
            "selected holds `{member}`"
        );
    }
    std::fs::write(world.root.join("onefollowup.yaml"), "{}\n").expect("the configuration");
}

pub fn malformed_verdict_records_are_refused_by_rule(runner: &dyn Runner) {
    let batch = Batch::new(runner);
    let good = &batch.good;
    let with = |ticket: &str, key: &str, value: Option<Value>| {
        let mut changed = good.clone();
        let object = changed
            .get_mut(&t(ticket))
            .expect("a verdict")
            .as_object_mut()
            .expect("an object");
        match value {
            Some(value) => {
                object.insert(key.to_owned(), value);
            }
            None => {
                object.shift_remove(key);
            }
        }
        changed
    };
    let cases = [
        (
            "a fixed verdict with empty evidence",
            "o1",
            "evidence-required",
            with("o1", "evidence", Some(json!(""))),
        ),
        (
            "an obsolete verdict with empty evidence",
            "o2",
            "evidence-required",
            with("o2", "evidence", Some(json!("  "))),
        ),
        (
            "a record missing a field",
            "o9",
            "missing-field",
            with("o9", "confidence", None),
        ),
        (
            "an unknown verdict",
            "o9",
            "invalid-value",
            with("o9", "verdict", Some(json!("maybe"))),
        ),
        (
            "an unknown confidence",
            "o9",
            "invalid-value",
            with("o9", "confidence", Some(json!("certain"))),
        ),
        (
            "a deciding commit that is not 40 hex",
            "o1",
            "invalid-value",
            with("o1", "deciding_commit", Some(json!("abc123"))),
        ),
        (
            "a schema-1 line",
            "o9",
            "schema-version",
            with("o9", "schema_version", Some(json!(1))),
        ),
        (
            "an unknown key",
            "o9",
            "unknown-key",
            with("o9", "severity", Some(json!("high"))),
        ),
        (
            "a duplicate with no root cause",
            "o6",
            "root-cause-required",
            with("o6", "root_cause", Some(Value::Null)),
        ),
        (
            "a closing verdict without its commit",
            "o1",
            "deciding-commit",
            with("o1", "deciding_commit", Some(Value::Null)),
        ),
        (
            "a ticket that is not text",
            "o9",
            "missing-verdict",
            with("o9", "ticket", Some(json!(9))),
        ),
        (
            "evidence that is not text",
            "o9",
            "invalid-value",
            with("o9", "evidence", Some(json!(3))),
        ),
        (
            "an evidence path leaving the repository",
            "o9",
            "invalid-value",
            with("o9", "evidence_paths", Some(json!(["../secrets"]))),
        ),
        (
            "an empty duplicate",
            "o9",
            "invalid-value",
            with("o9", "duplicate_of", Some(json!(""))),
        ),
        (
            "a seam that is no repository",
            "o9",
            "invalid-value",
            with("o9", "seam_repository", Some(json!("widgets"))),
        ),
        (
            "a kept verdict naming a deciding commit",
            "o9",
            "deciding-commit",
            with("o9", "deciding_commit", Some(json!(batch.fix))),
        ),
        (
            "a duplicate of itself",
            "o6",
            "duplicate-of-self",
            with("o6", "duplicate_of", Some(json!(t("o6")))),
        ),
        (
            "a duplicate of a ticket nobody holds open",
            "o9",
            "duplicate-of-unknown",
            {
                let mut changed = with("o9", "duplicate_of", Some(json!("followups:nowhere")));
                changed
                    .get_mut(&t("o9"))
                    .and_then(Value::as_object_mut)
                    .expect("an object")
                    .insert("root_cause".to_owned(), json!("a cause"));
                changed
            },
        ),
    ];
    for (case, ticket, rule, verdicts) in cases {
        batch.write(&verdicts, &[]);
        batch.refuses(runner, ticket, rule, case);
        batch.write(good, &[]);
        let printed = batch.check(runner, 0);
        assert_eq!(
            printed["problems"],
            json!([]),
            "{case}: corrected, the check passes"
        );
    }

    // A schema-1 line is refused naming the format, the schema found and the schema read.
    batch.write(&with("o9", "schema_version", Some(json!(1))), &[]);
    let printed = batch.check(runner, 2);
    let refused = printed["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .find(|one| one["rule"] == "schema-version")
        .unwrap_or_else(|| panic!("a schema-version problem: {printed:#}"));
    assert!(
        refused["detail"]
            .as_str()
            .is_some_and(|detail| detail
                .ends_with(": the verdict record is schema 1, and this reads schema 2")),
        "{refused:#}"
    );

    batch.write(
        good,
        &[("o9", "not json".to_owned()), ("o9", "[1]".to_owned())],
    );
    let printed = batch.check(runner, 2);
    let rules: Vec<&str> = printed["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .map(|one| one["rule"].as_str().expect("a rule"))
        .collect();
    assert_eq!(
        rules,
        ["verdict-record", "verdict-record"],
        "a line that is no object names no ticket"
    );
    let mut stranger = good.clone();
    stranger.insert(t("zz"), {
        let mut one = good[&t("o9")].clone();
        one["ticket"] = json!(t("zz"));
        one
    });
    batch.write(&stranger, &[("o9", stranger[&t("zz")].to_string())]);
    batch.refuses(
        runner,
        "zz",
        "unknown-ticket",
        "a verdict for a ticket of no shard",
    );
}

pub fn a_plan_breaking_protection_is_refused_and_kept(runner: &dyn Runner) {
    let batch = Batch::new(runner);
    batch.write(&batch.good, &[]);
    let passed = batch.check(runner, 0);
    let saved = std::fs::read_to_string(batch.plan_path()).expect("the plan");
    let held: Value = serde_json::from_str(&saved).expect("JSON");
    let kept = |ticket: &str| entry(&held["plan"], "kept", ticket).clone();

    let edit = |change: &dyn Fn(&mut Value)| {
        let mut plan = held.clone();
        change(&mut plan["plan"]);
        serde_json::to_string_pretty(&plan).expect("JSON")
    };
    let push = |list: &'static str, entry: Value| {
        move |plan: &mut Value| {
            plan[list]
                .as_array_mut()
                .expect("a list")
                .push(entry.clone());
        }
    };
    let mut closing_q1 = kept("q1");
    closing_q1["left_for_person"] = Value::Null;
    let mut folding_p1 = kept("p1");
    folding_p1["duplicate_of"] = json!(t("q1"));
    let mut folding_t4 = kept("t4");
    folding_t4["duplicate_of"] = json!(t("p1"));
    folding_t4["left_for_person"] = Value::Null;
    let mut closing_t2 = kept("t2");
    closing_t2["left_for_person"] = Value::Null;
    let side = batch.side.clone();
    let cases: Vec<(&str, &str, &str, String)> = vec![
        (
            "a plan closing a Queued ticket",
            "q1",
            "claimed-closed",
            edit(&push("fixed", closing_q1)),
        ),
        (
            "a plan folding an In Progress ticket",
            "p1",
            "claimed-folded",
            edit(&push("duplicates", folding_p1)),
        ),
        (
            "a plan folding a Todo ticket",
            "t4",
            "todo-folded",
            edit(&push("duplicates", folding_t4)),
        ),
        (
            "a plan closing a Todo ticket on a medium verdict",
            "t2",
            "todo-close-below-bar",
            edit(&push("obsolete", closing_t2)),
        ),
        (
            "a plan closing a Todo ticket on a commit off main",
            "t1",
            "todo-close-below-bar",
            edit(&|plan: &mut Value| {
                let t1 = plan["fixed"]
                    .as_array_mut()
                    .expect("fixed")
                    .iter_mut()
                    .find(|one| one["ticket"] == t("t1"))
                    .expect("t1 is closed");
                t1["deciding_commit"] = json!(side);
            }),
        ),
    ];
    for (case, ticket, rule, plan) in cases {
        std::fs::write(batch.plan_path(), &plan).expect("the plan edited");
        batch.refuses(runner, ticket, rule, case);
        assert_eq!(
            std::fs::read_to_string(batch.plan_path()).expect("the plan"),
            plan,
            "{case}: nothing is written over the plan"
        );
        std::fs::write(batch.plan_path(), &saved).expect("the plan corrected");
        assert_eq!(
            batch.check(runner, 0),
            passed,
            "{case}: corrected, the check passes"
        );
    }

    let mut closing_o9 = kept("o9");
    closing_o9["verdict"] = json!("fixed");
    closing_o9["deciding_commit"] = json!(batch.side.clone());
    let mut low_o9 = closing_o9.clone();
    low_o9["confidence"] = json!("low");
    low_o9["deciding_commit"] = json!(batch.fix.clone());
    let mut stranger = kept("o9");
    stranger["ticket"] = json!(t("zz"));
    let more: Vec<(&str, Option<&str>, &str, String)> = vec![
        (
            "a plan closing on a commit off main",
            Some("o9"),
            "commit-not-on-main",
            edit(&push("fixed", closing_o9)),
        ),
        (
            "a plan closing on a low verdict",
            Some("o9"),
            "low-confidence-close",
            edit(&push("obsolete", low_o9)),
        ),
        (
            "a plan closing a ticket the batch never listed",
            Some("zz"),
            "plan-record",
            edit(&push("fixed", stranger.clone())),
        ),
        (
            "a plan folding a ticket the batch never listed",
            Some("zz"),
            "plan-record",
            edit(&push("duplicates", stranger)),
        ),
        ("another batch's plan", None, "plan-record", {
            let mut plan = held.clone();
            plan["batch"] = json!("groom-20260101T000000000Z");
            serde_json::to_string_pretty(&plan).expect("JSON")
        }),
    ];
    for (case, ticket, rule, plan) in more {
        std::fs::write(batch.plan_path(), &plan).expect("the plan edited");
        let printed = batch.check(runner, 2);
        assert!(
            printed["problems"]
                .as_array()
                .expect("problems")
                .iter()
                .any(|one| {
                    one["rule"] == rule
                        && one["ticket"] == ticket.map_or(Value::Null, |id| json!(t(id)))
                }),
            "{case}: check names `{rule}`: {printed:#}"
        );
        std::fs::write(batch.plan_path(), &saved).expect("the plan corrected");
        assert_eq!(
            batch.check(runner, 0),
            passed,
            "{case}: corrected, the check passes"
        );
    }

    std::fs::write(batch.plan_path(), "{\"schema_version\": 2}").expect("a stranger plan");
    let printed = batch.check(runner, 2);
    assert_eq!(printed["problems"][0]["rule"], "plan-record");
    assert_eq!(printed["problems"][0]["ticket"], Value::Null);
    std::fs::remove_file(batch.plan_path()).expect("removed");
    assert_eq!(
        batch.check(runner, 0),
        passed,
        "removed, the check writes its plan"
    );
    assert_eq!(
        std::fs::read_to_string(batch.plan_path()).expect("the plan"),
        saved
    );
}

pub fn a_batch_not_prepared_is_refused(runner: &dyn Runner) {
    let world = World::new();
    let ran = runner.run(
        &world,
        &["groom", "check", "--batch", "groom-20260101T000000000Z"],
    );
    assert_eq!(ran.code, 2, "{}", ran.stderr);
    assert!(
        ran.stderr
            .contains("no grooming batch groom-20260101T000000000Z was prepared"),
        "{}",
        ran.stderr
    );
    let ran = runner.run(&world, &["groom", "check", "--batch", "../elsewhere"]);
    assert_eq!(ran.code, 2, "{}", ran.stderr);
    assert!(
        ran.stderr.contains("is not a grooming batch id"),
        "{}",
        ran.stderr
    );

    // A prepared batch whose verdicts, or whose plan, cannot be read as a file fails naming it.
    world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
    world.ticket("w1", "widgets: w1", "backlog", &[WIDGETS], "The body.");
    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    let verdicts = world.batch_record(&batch)["shards"][0]["verdicts"]
        .as_str()
        .expect("a path")
        .to_owned();
    for unreadable in [
        std::path::PathBuf::from(&verdicts),
        world.batch(&batch).join("plan.json"),
    ] {
        std::fs::create_dir_all(&unreadable).expect("a directory where a file is read");
        let ran = runner.run(&world, &["groom", "check", "--batch", &batch]);
        assert_eq!(ran.code, 1, "{}", ran.stderr);
        assert!(
            ran.stderr.contains(&format!(
                "{}: could not be read",
                unreadable
                    .file_name()
                    .expect("a file name")
                    .to_string_lossy()
            )),
            "{}",
            ran.stderr
        );
        std::fs::remove_dir(&unreadable).expect("removed");
        world.verdicts(&batch, |id| keep(id, &["src/a.rs"]));
    }
}

pub fn an_unchanged_duplicate_target_wins_by_seam_repository(runner: &dyn Runner) {
    // `settled` holds a current record, so prepare leaves it unselected; `fresh` is new, the
    // only ticket selected, and names `settled` as its duplicate. Both members name the seam as
    // gadgets, where only `settled` is, so `settled` survives though it has no verdict here.
    let world = World::new();
    world.repository(WIDGETS, &[("src/a.rs", "a\n"), ("src/b.rs", "b\n")]);
    let gadgets = world.repository(GADGETS, &[("lib/x.rs", "x\n")]);
    world.ticket(
        "settled",
        "gadgets: the save reads the size twice",
        "backlog",
        &[GADGETS],
        "The save in lib/x.rs reads the window size twice.",
    );
    let record = world.groomed(
        "settled",
        &super::world::ago(600),
        GADGETS,
        &gadgets,
        &["lib/x.rs"],
        &[],
    );
    world.record("settled", &record.to_value());
    world.ticket(
        "fresh",
        "widgets: saving a layout is slow",
        "backlog",
        &[WIDGETS],
        "Saving a layout takes twice as long as it should.",
    );
    let printed = world.json(runner, 0, &["groom", "prepare"]);
    let id = printed["batch"].as_str().expect("a batch").to_owned();
    assert_eq!(
        world.selected(&id),
        [t("fresh")],
        "only the new ticket is selected"
    );
    let verdicts = world.batch_record(&id)["shards"][0]["verdicts"]
        .as_str()
        .expect("a path")
        .to_owned();
    let mut fresh = verdict(
        "fresh",
        "keep",
        "high",
        None,
        &["src/a.rs", "src/b.rs"],
        Some("settled"),
        Some(GADGETS),
    );
    fresh["seam_repository"] = json!(GADGETS);
    std::fs::write(&verdicts, format!("{fresh}\n")).expect("verdicts written");

    let printed = world.json(runner, 0, &["groom", "check", "--batch", &id]);
    let plan = &printed["plan"];
    assert_eq!(
        plan["survivors"],
        json!([{"ticket": t("settled"), "members": [t("fresh"), t("settled")], "chosen_by": "seam-repository"}]),
        "the unchanged ticket in the seam's repository survives: {plan:#}"
    );
    assert_eq!(
        entry(plan, "duplicates", "fresh")["duplicate_of"],
        t("settled")
    );
    assert_eq!(plan["kept"], json!([]));
}

pub fn ties_fall_to_the_todo_and_oldest_tiers(runner: &dyn Runner) {
    // Three clusters, each decided by a later tier of the survivor order, and each against the
    // survivor the agent's `duplicate_of` implies.
    // - `b1` and `t1`: neither is claimed; `t1` is Todo and `b1` is not, though `b1` is in the
    //   repository both name as the seam's and has more evidence, so `t1` survives by `todo`.
    // - `d1` and `d2`: both Backlog, neither in a seam's repository, each with one evidence path
    //   and evidence of one length, so they tie on every tier before the last. local-md reports
    //   no creation time for a task, so the last tier falls to the first by id: `d1` survives by
    //   `oldest`, though its own verdict names `d2` as the one it duplicates.
    // - `e1` and `e2`: tied as `d1` and `d2` are, but with creation times seeded into the
    //   batch's snapshot of open tickets, which is what check ranks age by. `e2` sorts after
    //   `e1` by id and is the older, so only the age comparison makes it the survivor.
    let world = World::new();
    world.repository(WIDGETS, &[("src/a.rs", "a\n"), ("src/b.rs", "b\n")]);
    world.repository(GADGETS, &[("lib/x.rs", "x\n"), ("lib/y.rs", "y\n")]);
    for (id, status, repository) in [
        ("b1", "backlog", GADGETS),
        ("t1", "todo", WIDGETS),
        ("d1", "backlog", WIDGETS),
        ("d2", "backlog", WIDGETS),
        ("e1", "backlog", WIDGETS),
        ("e2", "backlog", WIDGETS),
    ] {
        world.ticket(
            id,
            &format!("widgets: ticket {id}"),
            status,
            &[repository],
            &format!("The body of {id}."),
        );
    }
    let printed = world.json(runner, 0, &["groom", "prepare"]);
    let id = printed["batch"].as_str().expect("a batch").to_owned();
    let verdicts = world.batch_record(&id)["shards"][0]["verdicts"]
        .as_str()
        .expect("a path")
        .to_owned();
    // local-md reports no creation time, so seed one per `e` ticket where check reads it.
    let snapshot_path = world.batch(&id).join("snapshot.json");
    let mut snapshot: Value = serde_json::from_str(
        &std::fs::read_to_string(&snapshot_path).expect("prepare wrote the snapshot"),
    )
    .expect("JSON");
    let created = [
        (t("e1"), "2026-11-20T00:00:00Z"),
        (t("e2"), "2026-01-01T00:00:00Z"),
    ];
    for one in snapshot["tickets"].as_array_mut().expect("tickets") {
        assert_eq!(
            one["created_at"],
            Value::Null,
            "local-md gives no time: {one}"
        );
        if let Some((_, at)) = created.iter().find(|(ticket, _)| one["ticket"] == *ticket) {
            one["created_at"] = json!(at);
        }
    }
    std::fs::write(&snapshot_path, snapshot.to_string()).expect("snapshot seeded");
    let records = [
        verdict(
            "b1",
            "keep",
            "high",
            None,
            &["lib/x.rs", "lib/y.rs"],
            Some("t1"),
            Some(GADGETS),
        ),
        verdict(
            "t1",
            "keep",
            "high",
            None,
            &["src/a.rs"],
            None,
            Some(GADGETS),
        ),
        verdict("d1", "keep", "high", None, &["src/a.rs"], Some("d2"), None),
        verdict("d2", "keep", "high", None, &["src/b.rs"], None, None),
        verdict("e1", "keep", "high", None, &["src/a.rs"], None, None),
        verdict("e2", "keep", "high", None, &["src/b.rs"], Some("e1"), None),
    ];
    let text: String = records.iter().map(|one| format!("{one}\n")).collect();
    std::fs::write(&verdicts, text).expect("verdicts written");

    let printed = world.json(runner, 0, &["groom", "check", "--batch", &id]);
    assert_eq!(printed["problems"], json!([]), "{printed:#}");
    let plan = &printed["plan"];
    assert_eq!(
        plan["survivors"],
        json!([
            {"ticket": t("t1"), "members": [t("b1"), t("t1")], "chosen_by": "todo"},
            {"ticket": t("d1"), "members": [t("d1"), t("d2")], "chosen_by": "oldest"},
            {"ticket": t("e2"), "members": [t("e1"), t("e2")], "chosen_by": "oldest"},
        ]),
        "the Todo member outranks the seam and more evidence, and a tie on every earlier tier \
         falls to the oldest: {plan:#}"
    );
    assert_eq!(entry(plan, "duplicates", "b1")["duplicate_of"], t("t1"));
    assert_eq!(
        entry(plan, "duplicates", "d2")["duplicate_of"],
        t("d1"),
        "the survivor the agent implied is ignored"
    );
    assert_eq!(
        entry(plan, "duplicates", "e1")["duplicate_of"],
        t("e2"),
        "the newer member folds into the older, though it sorts first by id: {plan:#}"
    );
    assert_eq!(ids(&plan["kept"]), ["d1", "e2", "t1"]);
    for ticket in ["d1", "e2", "t1"] {
        assert_eq!(entry(plan, "kept", ticket)["left_for_person"], Value::Null);
    }
    assert_eq!(plan["fixed"], json!([]));
    assert_eq!(plan["obsolete"], json!([]));
}

/// The `- ` entry of `plan.md`'s section `section` naming `item`, with its indented lines.
fn plan_entry(plan: &str, section: &str, item: &str) -> String {
    let body = plan
        .split(&format!("## {section}\n"))
        .nth(1)
        .and_then(|rest| rest.split("\n## ").next())
        .unwrap_or_else(|| panic!("plan.md has a section {section}: {plan}"));
    let mut entries: Vec<String> = Vec::new();
    for line in body.lines() {
        if line.starts_with("- ") || entries.is_empty() {
            entries.push(String::new());
        }
        let last = entries.last_mut().expect("an entry");
        last.push_str(line);
        last.push('\n');
    }
    entries
        .into_iter()
        .find(|one| one.starts_with("- ") && one.contains(&format!("`{item}`")))
        .unwrap_or_else(|| panic!("{section} lists {item}: {plan}"))
}

/// A passing check's `plan.md` lists each reopen, cause link, new-evidence comment and close or
/// reopen a fix check decided, each ticket's fix-check outcome, evidence and commit in its own
/// entry alone.
#[allow(
    clippy::too_many_lines,
    reason = "six tickets staged, one pass checked, each plan.md entry read"
)]
pub fn a_passing_plan_md_lists_reopens_links_new_evidence_and_fix_checks(runner: &dyn Runner) {
    let world = World::new();
    std::fs::write(
        world.root.join("onefollowup.yaml"),
        format!(
            "host_label: groom-host\n{}  - {{name: symptom, description: one place a root cause shows}}\nrelations:\n  - {{name: causes, from: symptom, to: root-cause, cardinality: many-to-one, decided_by: agent, store: parent}}\n{HOOKED}",
            super::fix_check::KINDS
        ),
    )
    .expect("the configuration");
    world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
    let fix = world.commit(WIDGETS, &[("src/a.rs", "a fixed\n")], "fix it");
    let broke = world.commit(WIDGETS, &[("src/a.rs", "a broken\n")], "break it");
    hook(&world);
    fix_check_script(&world);
    for (item, kind, status) in [
        ("followups:rc", "root-cause", "backlog"),
        ("followups:s-1", "symptom", "backlog"),
        ("followups:n-keep", "root-cause", "backlog"),
        ("followups:c-reg", "root-cause", "done"),
        ("followups:f-fix", "flaky", "backlog"),
        ("followups:f-reo", "flaky", "done"),
    ] {
        file_kind(
            &world,
            item,
            kind,
            status,
            WIDGETS,
            &format!("{item} misbehaves"),
        );
        if status == "done" {
            groom_closed(&world, item, GroomVerdict::Fixed, &fix);
        }
    }
    answer_fix(
        &world,
        "followups:f-fix",
        "fixed",
        "200 of 200 runs passed zqfixed",
    );
    answer_fix(
        &world,
        "followups:f-reo",
        "not_fixed",
        "3 of 200 runs failed zqreopened",
    );
    name_all(
        &world,
        &["followups:c-reg", "followups:f-reo"],
        "the nightly failed",
    );

    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    world.verdicts_on(&batch, |item| {
        let mut line = verdict_on(item, "keep", None, &["src/a.rs"], None);
        match item {
            "followups:s-1" => {
                line["caused_by"] = json!({"ticket": "followups:rc", "relation": "causes"});
            }
            "followups:n-keep" => line["new_evidence"] = json!("run 4182 failed zqnew"),
            "followups:c-reg" => {
                line = verdict_on(item, "regressed", Some(&broke), &["src/a.rs"], None);
            }
            _ => {}
        }
        line
    });
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    let plan = plan_md(&world, &batch);

    let reopened = plan_entry(&plan, "Reopen as regressed", "followups:c-reg");
    assert!(reopened.contains(&broke), "{reopened}");
    let decided = plan_entry(&plan, "Reopen as regressed", "followups:f-reo");
    for said in ["`not_fixed`", "zqreopened", broke.as_str(), "decided it"] {
        assert!(decided.contains(said), "{said}: {decided}");
    }
    let closed = plan_entry(&plan, "Close", "followups:f-fix");
    for said in ["`fixed`", "zqfixed", broke.as_str(), "decided it"] {
        assert!(closed.contains(said), "{said}: {closed}");
    }
    let link = plan_entry(&plan, "Link to its cause", "followups:s-1");
    assert!(
        link.contains("`followups:rc`") && link.contains("`causes`"),
        "{link}"
    );
    let posted = plan_entry(&plan, "Post new evidence", "followups:n-keep");
    assert!(posted.contains("zqnew"), "{posted}");
    for (token, owner) in [
        ("zqfixed", "followups:f-fix"),
        ("zqreopened", "followups:f-reo"),
    ] {
        assert_eq!(
            plan.matches(token).count(),
            plan_entry(
                &plan,
                if owner.ends_with("fix") {
                    "Close"
                } else {
                    "Reopen as regressed"
                },
                owner
            )
            .matches(token)
            .count(),
            "{token} shows only in {owner}'s entry: {plan}"
        );
    }
    for (row, count) in [
        ("| Close | 1 |", 1),
        ("| Reopen as regressed | 2 |", 1),
        ("| Link to its cause | 1 |", 1),
        ("| Post new evidence | 1 |", 1),
    ] {
        assert_eq!(plan.matches(row).count(), count, "{row}: {plan}");
    }
}
