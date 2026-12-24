//! Reopening: a closed ticket the selection hook names becomes a reopen candidate. One grooming
//! closed is reopened at the `proposal` role's status — on an agent's high-confidence `regressed`
//! whose deciding commit is on the default branch, or, for a kind with a fix check, on its
//! `not_fixed` without asking an agent — unless a person acted on it since: commented, edited a
//! comment, or moved its status, before prepare or between check and publish. One a person
//! closed is reopened only under `groom.reopen_ungroomed`, and without a hook nothing is.

use std::collections::BTreeMap;

use onefollowup::formats::groom::{GroomRecord, GroomVerdict, content_digest, record_key};
use onefollowup::store::TaskChange;
use serde_json::{Value, json};

use super::across_boards::{FILED_BY, HOST};
use super::fix_check::{
    KINDS, WIDGETS, answer_fix, file_kind, fix_calls, fix_check_script, plan_md, refused_rules,
    sharded,
};
use super::selection_hook::{HOOKED, answer, hook};
use super::world::{
    NAMESPACE, Runner, World, ago, filed_body, filed_record, grooming_marker, verdict_on,
};

/// The batch that closed every groomed ticket here.
pub const GROOMED_BY: &str = "groom-20261101T000000000Z";
/// Why the hook names every candidate.
const NIGHTLY: &str = "the nightly run failed on it again";

/// Write `item`'s `groom` record, as grooming batch [`GROOMED_BY`] closed it with `verdict`
/// against `commit` an hour ago, through the store.
pub fn groom_closed(world: &World, item: &str, verdict: GroomVerdict, commit: &str) {
    let found = world.read_item(item).item.expect("the ticket is there");
    let record = GroomRecord {
        schema_version: 1,
        batch: GROOMED_BY.to_owned(),
        verified_at: ago(3600),
        verdict,
        repository: WIDGETS.to_owned(),
        commit: commit.to_owned(),
        evidence_paths: vec!["src/a.rs".to_owned()],
        content_digest: content_digest(&found.title, &found.content),
        overlap_comments: Vec::new(),
    };
    world
        .store()
        .update_task(
            item,
            &TaskChange {
                metadata: BTreeMap::from([(record_key(NAMESPACE), record.to_value())]),
                ..TaskChange::default()
            },
        )
        .expect("the record is written");
}

/// Make the hook name each of `items` for every board group, with `reason`.
pub fn name_all(world: &World, items: &[&str], reason: &str) {
    answer(
        world,
        "default",
        &json!({
            "schema_version": 1,
            "selected": items.iter().map(|item| json!({"ticket": item, "reason": reason})).collect::<Vec<_>>(),
        }),
    );
}

/// The candidates an agent judges: no fix check decides them.
const AGENT: [&str; 9] = [
    "followups:c-reg",
    "followups:c-keep",
    "followups:c-person",
    "followups:c-commented",
    "followups:c-edited",
    "followups:c-moved",
    "followups:c-late-comment",
    "followups:c-late-edit",
    "followups:c-late-move",
];
/// The candidates of the fix-check kind.
const CHECKED: [&str; 9] = [
    "followups:f-not",
    "followups:f-cannot",
    "followups:f-fixed",
    "followups:f-person",
    "followups:f-commented",
    "followups:f-edited",
    "followups:f-moved",
    "followups:f-late-comment",
    "followups:f-late-edit",
];
/// The fix-check candidate a person moves between check and publish.
const F_LATE_MOVE: &str = "followups:f-late-move";

/// The ids of `list`'s entries.
fn ids(list: &Value) -> Vec<String> {
    let mut ids: Vec<String> = list
        .as_array()
        .expect("a list")
        .iter()
        .map(|one| one["ticket"].as_str().expect("an id").to_owned())
        .collect();
    ids.sort();
    ids
}

/// Whether `item` holds a grooming comment of `batch`.
fn commented_by(world: &World, item: &str, batch: &str) -> bool {
    world
        .comments_of(item)
        .iter()
        .any(|body| body.contains(&format!("run=\"{batch}\"")))
}

/// The agents' candidates and the fix-check kind's, each protection twice: an agent's
/// `regressed` and a fix check's `not_fixed` reopen a ticket grooming closed, with a comment
/// and a `regressed` record; `keep`, `cannot_tell` and `fixed` leave one closed with nothing
/// posted; check refuses `regressed` on an open ticket and on one a person closed; a person's
/// comment, edit of a comment made before grooming closed it, or status move before prepare, or a
/// comment, an edited comment or a status move between check and publish, leaves the ticket
/// closed and unchanged, listed `reopen-person-acted`.
#[allow(
    clippy::too_many_lines,
    reason = "nineteen candidates staged, refused, checked, acted on by a person and published"
)]
pub fn regressed_tickets_grooming_closed_are_reopened_unless_a_person_acted(runner: &dyn Runner) {
    let world = World::new();
    std::fs::write(
        world.root.join("onefollowup.yaml"),
        format!("host_label: groom-host\n{KINDS}{HOOKED}"),
    )
    .expect("the configuration");
    world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
    let fix = world.commit(WIDGETS, &[("src/a.rs", "a fixed\n")], "fix it");
    let broke = world.commit(WIDGETS, &[("src/a.rs", "a broken\n")], "break it again");
    hook(&world);
    fix_check_script(&world);
    world.ticket(
        "o-open",
        "widgets: an open ticket",
        "backlog",
        &[WIDGETS],
        "Open.",
    );
    let all: Vec<&str> = AGENT
        .iter()
        .chain(&CHECKED)
        .copied()
        .chain([F_LATE_MOVE])
        .collect();
    for item in &all {
        let id = item.trim_start_matches("followups:");
        let status = if id.ends_with("-moved") {
            "cancelled"
        } else {
            "done"
        };
        if id.starts_with("f-") {
            file_kind(
                &world,
                item,
                "flaky",
                status,
                WIDGETS,
                &format!("{id} flakes"),
            );
            let (outcome, said) = match id {
                "f-cannot" => ("cannot_tell", "the suite skipped it"),
                "f-fixed" => ("fixed", "200 of 200 runs passed"),
                _ => ("not_fixed", "3 of 200 runs failed"),
            };
            answer_fix(&world, item, outcome, &format!("{said} zqev{id}"));
        } else {
            world.ticket(
                id,
                &format!("widgets: {id} broke"),
                status,
                &[WIDGETS],
                "Closed.",
            );
        }
        if !id.ends_with("-person") {
            groom_closed(&world, item, GroomVerdict::Fixed, &fix);
        }
        if id.ends_with("-commented") {
            world.comment_on(
                item,
                "20261211T000000Z-1",
                &ago(60),
                "It still fails for me.",
            );
        }
        if id.ends_with("-edited") {
            // Made before grooming closed it, which `verified_at` (an hour ago) saw; edited since.
            world.comment(
                id,
                "20261001T000000Z-1",
                "2026-10-01T00:00:00Z",
                "2026-10-01T00:00:00Z",
                "Seen on 2.3.",
            );
            world.edit_comment(
                id,
                "20261001T000000Z-1",
                "Seen on 2.3, and on 2.4 after the fix.",
            );
        }
        if id.ends_with("-late-edit") {
            world.comment(
                id,
                "20261001T000000Z-1",
                "2026-10-01T00:00:00Z",
                "2026-10-01T00:00:00Z",
                "Seen on 2.3.",
            );
        }
    }
    name_all(&world, &all, NIGHTLY);

    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    assert_eq!(prepared["candidates"], all.len(), "{prepared:#}");
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    assert_eq!(
        fix_calls(&world).len(),
        CHECKED.len() + 1,
        "each fix-check candidate is checked once"
    );
    let mut shards = sharded(&world, &batch);
    shards.sort();
    let mut judged: Vec<String> = AGENT.iter().map(|one| (*one).to_owned()).collect();
    judged.push("followups:o-open".to_owned());
    judged.sort();
    assert_eq!(
        shards, judged,
        "a fix check's candidates are asked of no agent"
    );

    // Check refuses `regressed` on an open ticket and on one a person closed.
    let regressed = |item: &str| verdict_on(item, "regressed", Some(&broke), &["src/a.rs"], None);
    let keep = |item: &str| verdict_on(item, "keep", None, &["src/a.rs"], None);
    world.verdicts_on(&batch, |item| {
        if item == "followups:c-keep" {
            keep(item)
        } else {
            regressed(item)
        }
    });
    let refused = world.json(runner, 2, &["groom", "check", "--batch", &batch]);
    let mut rules = refused_rules(&refused);
    rules.sort();
    assert_eq!(
        rules,
        [
            (
                "reopen-not-candidate".to_owned(),
                "followups:o-open".to_owned()
            ),
            (
                "reopen-not-groomed".to_owned(),
                "followups:c-person".to_owned()
            ),
        ],
        "{refused:#}"
    );

    let verdict = |item: &str| match item {
        "followups:c-keep" | "followups:c-person" | "followups:o-open" => keep(item),
        _ => regressed(item),
    };
    world.verdicts_on(&batch, verdict);
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    let plan = &checked["plan"];
    assert_eq!(
        ids(&plan["reopened"]),
        [
            "followups:c-late-comment",
            "followups:c-late-edit",
            "followups:c-late-move",
            "followups:c-reg",
            "followups:f-late-comment",
            "followups:f-late-edit",
            "followups:f-late-move",
            "followups:f-not",
        ],
        "{plan:#}"
    );
    let left: BTreeMap<String, String> = plan["kept"]
        .as_array()
        .expect("kept")
        .iter()
        .filter_map(|one| {
            Some((
                one["ticket"].as_str()?.to_owned(),
                one["left_for_person"].as_str()?.to_owned(),
            ))
        })
        .collect();
    for item in [
        "followups:c-commented",
        "followups:c-edited",
        "followups:c-moved",
        "followups:f-commented",
        "followups:f-edited",
        "followups:f-moved",
    ] {
        assert!(
            left.get(item)
                .is_some_and(|why| why.starts_with("reopen-person-acted")),
            "{item}: {left:#?}"
        );
    }
    assert!(
        left.get("followups:f-person")
            .is_some_and(|why| why.starts_with("reopen-not-groomed")),
        "{left:#?}"
    );
    let reopen_section = plan_md(&world, &batch);
    let reopen_section = reopen_section
        .split("## Reopen as regressed")
        .nth(1)
        .and_then(|rest| rest.split("\n## ").next())
        .expect("plan.md lists its reopens");
    assert!(reopen_section.contains("followups:c-reg") && reopen_section.contains(&broke));
    assert!(
        reopen_section.contains("followups:f-not") && reopen_section.contains("zqevf-not"),
        "{reopen_section}"
    );

    // A person acts on three of each between check and publish.
    for id in ["c-late-comment", "f-late-comment"] {
        world.comment(
            id,
            "20261211T000001Z-1",
            &ago(5),
            &ago(5),
            "Still broken here.",
        );
    }
    for id in ["c-late-edit", "f-late-edit"] {
        world.edit_comment(id, "20261001T000000Z-1", "Seen on 2.3, and again on 2.4.");
    }
    for id in ["c-late-move", "f-late-move"] {
        world.move_to(id, "in-progress");
    }
    let unchanged: Vec<(&str, String)> = all
        .iter()
        .filter(|item| !["followups:c-reg", "followups:f-not"].contains(item))
        .map(|item| (*item, world.item_text(item)))
        .collect();

    let published = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    assert_eq!(
        fix_calls(&world).len(),
        CHECKED.len() + 1,
        "publish runs no fix check"
    );
    for item in ["followups:c-reg", "followups:f-not"] {
        assert_eq!(
            world.status_of(item),
            "backlog",
            "{item} is reopened at the proposal status"
        );
        assert_eq!(
            world.groom_record_of(item).expect("a record")["verdict"],
            "regressed"
        );
        let comments = world.comments_of(item);
        assert_eq!(comments.len(), 1, "{comments:#?}");
        assert!(
            comments[0].contains(&grooming_marker(&batch, "regressed")),
            "{}",
            comments[0]
        );
        assert!(comments[0].contains(GROOMED_BY), "{}", comments[0]);
    }
    let reg = &world.comments_of("followups:c-reg")[0];
    assert!(reg.contains(&broke), "{reg}");
    let not = &world.comments_of("followups:f-not")[0];
    assert!(not.contains("zqevf-not") && not.contains(&broke), "{not}");
    for (item, text) in &unchanged {
        assert_eq!(&world.item_text(item), text, "{item} is left as it was");
        assert!(!commented_by(&world, item, &batch), "{item}");
    }
    let report: Value = serde_json::from_str(
        &std::fs::read_to_string(published["report_json"].as_str().expect("a path"))
            .expect("report.json"),
    )
    .expect("JSON");
    let reported: BTreeMap<String, String> = report["left_for_person"]
        .as_array()
        .expect("left_for_person")
        .iter()
        .map(|one| {
            (
                one["ticket"].as_str().expect("an id").to_owned(),
                one["reason"].as_str().expect("a reason").to_owned(),
            )
        })
        .collect();
    for item in [
        "followups:c-commented",
        "followups:c-edited",
        "followups:c-moved",
        "followups:c-late-comment",
        "followups:c-late-edit",
        "followups:c-late-move",
        "followups:f-commented",
        "followups:f-edited",
        "followups:f-moved",
        "followups:f-late-comment",
        "followups:f-late-edit",
        F_LATE_MOVE,
    ] {
        assert!(
            reported
                .get(item)
                .is_some_and(|why| why.contains("reopen-person-acted")),
            "{item}: {reported:#?}"
        );
    }
}

/// Under `groom.reopen_ungroomed`, a ticket a person closed is reopened — on a fix check's
/// `not_fixed` or an agent's `regressed`, whatever they said before prepare read it — while a
/// comment or status move of theirs between check and publish still leaves it to them. Without
/// it, the same batch reopens nothing. A ticket whose store item names no repository is checked
/// in the one its follow-up record names.
pub fn a_ticket_grooming_did_not_close_is_reopened_only_when_configured(runner: &dyn Runner) {
    const CHECKED: [&str; 5] = [
        "followups:f-unnamed",
        "followups:f-commented",
        "followups:f-regressed",
        "followups:f-late-comment",
        "followups:f-late-move",
    ];
    const JUDGED: &str = "followups:c-person";
    for allowed in [false, true] {
        let world = World::new();
        let setting = if allowed {
            "  reopen_ungroomed: true\n"
        } else {
            ""
        };
        std::fs::write(
            world.root.join("onefollowup.yaml"),
            format!("host_label: groom-host\n{KINDS}{HOOKED}{setting}"),
        )
        .expect("the configuration");
        world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
        let broke = world.commit(WIDGETS, &[("src/a.rs", "a broken\n")], "break it");
        hook(&world);
        fix_check_script(&world);
        for item in CHECKED {
            let id = item.trim_start_matches("followups:");
            if id == "f-unnamed" {
                let mut record = filed_record(FILED_BY, "it flakes", WIDGETS, HOST);
                record["kind"] = json!("flaky");
                let body = filed_body("It flakes.", "Seen once.");
                world.board_ticket(
                    "followups",
                    id,
                    "it flakes",
                    "done",
                    &[],
                    &body,
                    Some(&record),
                );
            } else {
                file_kind(
                    &world,
                    item,
                    "flaky",
                    "done",
                    WIDGETS,
                    &format!("{id} flakes"),
                );
            }
            answer_fix(&world, item, "not_fixed", "3 of 200 runs failed");
        }
        groom_closed(
            &world,
            "followups:f-regressed",
            GroomVerdict::Regressed,
            &broke,
        );
        world.comment_on(
            "followups:f-commented",
            "20261211T000000Z-1",
            &ago(60),
            "Fixed, closing.",
        );
        world.ticket(
            "c-person",
            "widgets: it broke",
            "done",
            &[WIDGETS],
            "Closed.",
        );
        let all: Vec<&str> = CHECKED.iter().copied().chain([JUDGED]).collect();
        name_all(&world, &all, NIGHTLY);

        let prepared = world.json(runner, 0, &["groom", "prepare"]);
        let batch = prepared["batch"].as_str().expect("a batch").to_owned();
        assert_eq!(fix_calls(&world).len(), CHECKED.len(), "each is checked");
        world.verdicts_on(&batch, |item| {
            if allowed {
                verdict_on(item, "regressed", Some(&broke), &["src/a.rs"], None)
            } else {
                verdict_on(item, "keep", None, &["src/a.rs"], None)
            }
        });
        let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
        let mut expected: Vec<String> = if allowed {
            all.iter().map(|one| (*one).to_owned()).collect()
        } else {
            Vec::new()
        };
        expected.sort();
        let reopened = checked["plan"].get("reopened").map_or_else(Vec::new, ids);
        assert_eq!(reopened, expected, "{checked:#}");

        world.comment(
            "f-late-comment",
            "20261211T000001Z-1",
            &ago(-5),
            &ago(-5),
            "It is meant to do that.",
        );
        world.move_to("f-late-move", "in-progress");
        let published = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
        for item in [
            "followups:f-unnamed",
            "followups:f-commented",
            "followups:f-regressed",
            JUDGED,
        ] {
            let status = if allowed { "backlog" } else { "done" };
            assert_eq!(world.status_of(item), status, "{item}, allowed: {allowed}");
            let posted = world
                .comments_of(item)
                .into_iter()
                .find(|body| body.contains(&grooming_marker(&batch, "regressed")));
            assert_eq!(posted.is_some(), allowed, "{item}");
            assert!(
                posted.is_none_or(|body| !body.contains("closed it as")),
                "{item}: its comment claims grooming closed it"
            );
        }
        assert_eq!(world.status_of("followups:f-late-comment"), "done");
        assert_eq!(world.status_of("followups:f-late-move"), "in-progress");
        let report = std::fs::read_to_string(published["report_json"].as_str().expect("a path"))
            .expect("report.json");
        let why = if allowed {
            "reopen-person-acted"
        } else {
            "reopen-not-groomed"
        };
        let report: Value = serde_json::from_str(&report).expect("JSON");
        for item in ["followups:f-late-comment", "followups:f-late-move"] {
            assert!(
                report["left_for_person"]
                    .as_array()
                    .expect("left_for_person")
                    .iter()
                    .any(|one| one["ticket"] == *item
                        && one["reason"]
                            .as_str()
                            .is_some_and(|text| text.contains(why))),
                "{item}: {report:#}"
            );
        }
    }
}

/// A shared board's closed ticket without the follow-up record, named by the hook, refuses the
/// pass with no batch written.
pub fn a_shared_boards_closed_ticket_without_its_record_refuses_the_pass(runner: &dyn Runner) {
    let world = World::new();
    world.boards(
        "",
        "  accepted:\n    plugin: local-md\n    config:\n      root: accepted-root\n",
        &format!("host_label: groom-host\nticket_sources: [accepted]\n{HOOKED}"),
    );
    world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
    hook(&world);
    world.ticket(
        "o-open",
        "widgets: an open ticket",
        "backlog",
        &[WIDGETS],
        "Open.",
    );
    world.board_ticket(
        "accepted",
        "a-closed",
        "widgets: a team's own closed work",
        "done",
        &[WIDGETS],
        "Closed by its team.",
        None,
    );
    name_all(&world, &["accepted:a-closed"], NIGHTLY);
    let ran = runner.run(&world, &["groom", "prepare"]);
    assert_eq!(ran.code, 2, "{}{}", ran.stderr, ran.stdout);
    assert!(
        ran.stderr.contains("accepted:a-closed") && ran.stderr.contains("select-hook"),
        "{}",
        ran.stderr
    );
    assert!(
        !world.root.join(".onefollowup/groom").exists()
            || std::fs::read_dir(world.root.join(".onefollowup/groom"))
                .expect("readable")
                .all(|entry| {
                    !entry
                        .expect("an entry")
                        .file_name()
                        .to_string_lossy()
                        .starts_with("groom-")
                }),
        "no batch is written"
    );
}

/// Without a selection hook, a closed ticket grooming closed is never selected, and stays closed.
pub fn without_a_hook_nothing_is_reopened(runner: &dyn Runner) {
    let world = World::new();
    world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
    let fix = world.commit(WIDGETS, &[("src/a.rs", "a fixed\n")], "fix it");
    world.ticket(
        "o-open",
        "widgets: an open ticket",
        "backlog",
        &[WIDGETS],
        "Open.",
    );
    world.ticket("c-reg", "widgets: it broke", "done", &[WIDGETS], "Closed.");
    groom_closed(&world, "followups:c-reg", GroomVerdict::Fixed, &fix);
    let before = world.item_text("followups:c-reg");
    let batch = world
        .checked(runner, |id| {
            verdict_on(&World::qualified(id), "keep", None, &["src/a.rs"], None)
        })
        .expect("the open ticket is selected");
    assert_eq!(world.selected(&batch), ["followups:o-open"]);
    world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    assert_eq!(world.item_text("followups:c-reg"), before);
}

const VAULT_A: &str = "github.com/example/vaulta";
const VAULT_B: &str = "github.com/example/vaultb";

/// Each `- ` entry of `plan` (with its indented lines) holding `text`.
fn plan_entries_holding(plan: &str, text: &str) -> Vec<String> {
    let mut entries: Vec<String> = Vec::new();
    for line in plan.lines() {
        if line.starts_with("- ") || entries.is_empty() || !line.starts_with("  ") {
            entries.push(String::new());
        }
        let last = entries.last_mut().expect("an entry");
        last.push_str(line);
        last.push('\n');
    }
    entries
        .into_iter()
        .filter(|one| one.contains(text))
        .collect()
}

/// One non-private board and two private ones: a fix check's evidence on a ticket it closed, one
/// it reopened, one it answered `not_fixed` and one `cannot_tell`, and a private ticket's new
/// evidence, each appear on their own ticket, in their own task entry and in their own `plan.md`
/// entry alone — in no snapshot, other task, other entry or other ticket — and the hook's reason
/// for a private board's closed ticket reaches only its own shard's task.
#[allow(
    clippy::too_many_lines,
    reason = "three boards' tickets staged, one pass published, then every file searched"
)]
pub fn fix_check_evidence_and_hook_reasons_stay_on_their_own_ticket(runner: &dyn Runner) {
    let world = super::board_groups::world(&format!("{KINDS}{HOOKED}"));
    let mut heads = BTreeMap::new();
    for repository in [WIDGETS, VAULT_A, VAULT_B] {
        world.repository(repository, &[("src/a.rs", "a\n")]);
        heads.insert(
            repository,
            world.commit(repository, &[("src/a.rs", "b\n")], "change"),
        );
    }
    hook(&world);
    fix_check_script(&world);
    // (item, kind, status, repository, fix check's outcome)
    let tickets: [(&str, &str, &str, &str, Option<&str>); 7] = [
        ("followups:f-open", "root-cause", "backlog", WIDGETS, None),
        ("vault-a:va-fix", "flaky", "backlog", VAULT_A, Some("fixed")),
        (
            "vault-a:va-reo",
            "flaky",
            "done",
            VAULT_A,
            Some("not_fixed"),
        ),
        (
            "vault-a:va-not",
            "flaky",
            "backlog",
            VAULT_A,
            Some("not_fixed"),
        ),
        (
            "vault-b:vb-cannot",
            "flaky",
            "backlog",
            VAULT_B,
            Some("cannot_tell"),
        ),
        ("vault-b:vb-keep", "root-cause", "backlog", VAULT_B, None),
        ("vault-b:vb-reg", "root-cause", "done", VAULT_B, None),
    ];
    let token = |item: &str| format!("zqp{}", item.split_once(':').expect("qualified").1);
    for (item, kind, status, repository, outcome) in tickets {
        file_kind(
            &world,
            item,
            kind,
            status,
            repository,
            &format!("{item} misbehaves"),
        );
        if let Some(outcome) = outcome {
            answer_fix(
                &world,
                item,
                outcome,
                &format!("the check said {}", token(item)),
            );
        }
        if status == "done" {
            groom_closed(&world, item, GroomVerdict::Fixed, &heads[repository]);
        }
    }
    for (board, item) in [("vault-a", "vault-a:va-reo"), ("vault-b", "vault-b:vb-reg")] {
        answer(
            &world,
            board,
            &json!({"schema_version": 1, "selected": [{"ticket": item, "reason": format!("the nightly named {}-hook", token(item))}]}),
        );
    }

    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    world.verdicts_on(&batch, |item| {
        let mut line = verdict_on(item, "keep", None, &["src/a.rs"], None);
        if item == "vault-b:vb-keep" {
            line["new_evidence"] = json!(format!("it failed again: {}", token(item)));
        }
        line
    });
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    let tasks = super::fix_check::tasks(&world, &batch);
    let plan = plan_md(&world, &batch);
    world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    assert_eq!(world.status_of("vault-a:va-fix"), "done");
    assert_eq!(world.status_of("vault-a:va-reo"), "backlog");

    // Each fix check's evidence, and the new evidence, stay on their own ticket.
    for (item, in_task, in_plan) in [
        ("vault-a:va-fix", false, true),
        ("vault-a:va-reo", false, true),
        ("vault-a:va-not", true, false),
        ("vault-b:vb-cannot", true, false),
        ("vault-b:vb-keep", false, true),
    ] {
        let secret = token(item);
        let mut shown = false;
        for (source, task, snapshot) in &tasks {
            assert!(
                !snapshot.contains(&secret),
                "{source}'s snapshot holds {item}'s evidence"
            );
            let own =
                item.starts_with(&format!("{source}:")) && task.contains(&format!("### {item}:"));
            let rest = if own {
                task.replace(super::fix_check::entry_of(task, item), "")
            } else {
                task.clone()
            };
            assert!(
                !rest.contains(&secret),
                "{source}'s task holds {item}'s evidence elsewhere"
            );
            shown |= own && task.contains(&secret);
        }
        assert_eq!(shown, in_task, "{item}'s own task entry shows its answer");
        let entries = plan_entries_holding(&plan, &secret);
        assert!(
            entries.iter().all(|one| one.contains(item)),
            "{item}: {entries:#?}"
        );
        if in_plan {
            assert!(
                !entries.is_empty(),
                "{item}'s plan.md entry shows it: {plan}"
            );
        }
        for (other, ..) in tickets.iter().filter(|(other, ..)| *other != item) {
            assert!(
                !world.item_text(other).contains(&secret),
                "{other} holds {item}'s evidence"
            );
        }
    }
    for item in ["vault-a:va-fix", "vault-a:va-reo", "vault-b:vb-keep"] {
        let comments = world.comments_of(item);
        assert_eq!(comments.len(), 1, "{item}: {comments:#?}");
        assert!(comments[0].contains(&token(item)), "{}", comments[0]);
    }

    // The hook's reason for a private board's closed ticket reaches its own shard's task alone.
    let reason = format!("{}-hook", token("vault-b:vb-reg"));
    for (source, task, snapshot) in &tasks {
        assert!(!snapshot.contains(&reason), "{source}'s snapshot");
        assert_eq!(
            task.contains(&reason),
            source == "vault-b",
            "{source}'s task"
        );
    }
    for (other, ..) in tickets
        .iter()
        .filter(|(other, ..)| *other != "vault-b:vb-reg")
    {
        assert!(!world.item_text(other).contains(&reason), "{other}");
    }
}
