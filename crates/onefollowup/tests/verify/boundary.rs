//! A batch mixing public and private work, held to the public boundary, each verb run in
//! process: a public destination `followups` whose route sends an invented private
//! repository's tickets to the private `vault`, under a `write_policy` whose commands — the
//! host's doubles — classify that repository private and refuse any write to a public source
//! naming one of the terms in `private-terms`, listing those terms when asked.
//!
//! `check` refuses a public ticket and a comment naming the private term, naming each with
//! where it lands and the term; once both are rewritten it passes, writing each ticket to the
//! drafts source once however often it runs, and `publish` files each ticket where it routes,
//! the private one under the batch project's counterpart created in `vault`. A term the policy
//! gains after `check` passed is caught at `publish`: the refused ticket and comment are
//! recorded `boundary-refused`, nothing of them is sent, every other ticket lands in one copy,
//! `settle` keeps the batch open, the next `prepare` lists both for rewrite, and their rewrites
//! are sent once.

use serde_json::{Value, json};

use crate::journey::{HOOKED, comments, hooks, inputs};
use crate::world::{Ticket, World, answer, filed_body, filed_item};

const BATCH: &str = "nightly-2026-11-29";
/// The invented private repository the route sends to `vault`.
const PRIVATE: &str = "github.com/example-private/quillmark";
/// The private term the policy declares from the start.
const TERM: &str = "quillmark";
/// A private term the policy gains after `check` passed.
const LATE_TERM: &str = "inkwell";
/// The existing public item another batch filed, which this batch's evidence goes to.
const OLDER: &str = "older-export";
const OLDER_CAUSE: &str = "export-drops-unicode";
const OLDER_TITLE: &str = "the export dialog drops unicode titles";

/// A world whose store routes `example-private` tickets to `vault` and holds `followups`'s
/// earlier item, its write policy refusing whatever names a line of `private-terms`.
fn bounded() -> World {
    let world = World::new(&["followups", "vault"], HOOKED);
    hooks(&world);
    inputs(&world, &json!([]));
    let root = world.shell_root();
    world.script(
        "repository-visibility",
        "case \"$(cat)\" in *example-private*) echo '{\"visibility\": \"private\"}' ;; *) echo '{\"visibility\": \"public\"}' ;; esac",
    );
    world.script(
        "boundary-check",
        &format!(
            "input=$(cat)\nwhile read -r term; do\n  case \"$input\" in *\"$term\"*) echo '{{\"verdict\": \"refuse\", \"surface\": \"text\"}}'; exit 1 ;; esac\ndone < {root}/private-terms\necho '{{\"verdict\": \"pass\"}}'"
        ),
    );
    world.script(
        "boundary-terms",
        &format!(
            "cat > /dev/null\nprintf '{{\"terms\": ['\nsep=''\nwhile read -r term; do\n  printf '%s{{\"term\": \"%s\", \"mode\": \"substring\", \"case_sensitive\": false, \"action\": \"reject\"}}' \"$sep\" \"$term\"\n  sep=','\ndone < {root}/private-terms\nprintf ']}}'"
        ),
    );
    terms(&world, &[TERM]);
    let bin = format!("{root}/bin");
    std::fs::write(
        world.root.join("onetaskgraph.yaml"),
        format!(
            "write_policy:
  visibility_command: [sh, {bin}/repository-visibility]
  check_command: [sh, {bin}/boundary-check]
  terms_command: [sh, {bin}/boundary-terms]
sources:
  drafts:
    plugin: local-md
    visibility: private
    config:
      root: drafts-root
  followups:
    plugin: local-md
    visibility: public
    config:
      root: followups-root
    routes:
      - repositories: [\"github.com/example-private/*\"]
        to: vault
  vault:
    plugin: local-md
    visibility: private
    config:
      root: vault-root
"
        ),
    )
    .expect("the store");
    world.item(
        "followups",
        OLDER,
        &filed_item(
            &format!("widgets: {OLDER_TITLE}"),
            "nightly-2026-10-01",
            OLDER_CAUSE,
            &json!({}),
            "medium",
        ),
        &filed_body("The export dialog drops unicode titles."),
    );
    world
}

/// The terms the policy declares, one a line.
fn terms(world: &World, terms: &[&str]) {
    std::fs::write(
        world.root.join("private-terms"),
        terms
            .iter()
            .map(|term| format!("{term}\n"))
            .collect::<String>(),
    )
    .expect("the terms");
}

/// Stage this batch's evidence comment on the earlier item, `body` its evidence.
fn comment(world: &mut World, body: &str) {
    world.ok(
        "agent",
        &[
            "ticket",
            "comment",
            "--batch",
            BATCH,
            "--item",
            &format!("followups:{OLDER}"),
            "--root-cause",
            OLDER_CAUSE,
        ],
        body,
    );
}

/// Write and stage `ticket`.
fn stage(world: &mut World, ticket: &Ticket) {
    world.ticket(BATCH, ticket);
    world.ok(
        "agent",
        &["ticket", "copy", "--batch", BATCH, &ticket.slug],
        "",
    );
}

/// Every file under `<source>-root`, by its path there.
fn files(world: &World, source: &str) -> Vec<String> {
    let mut found = Vec::new();
    let root = world.root.join(format!("{source}-root"));
    let mut pending = vec![root.clone()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory)
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.push(
                    path.strip_prefix(&root)
                        .expect("under the root")
                        .display()
                        .to_string(),
                );
            }
        }
    }
    found.sort();
    found
}

/// The refused writes a failed `check` printed, as `(ticket or item, lands_on, terms)`.
fn refused(printed: &Value) -> Vec<(String, String, Vec<String>)> {
    printed["refused"]
        .as_array()
        .expect("refused writes")
        .iter()
        .map(|one| {
            (
                one["ticket"]
                    .as_str()
                    .or_else(|| one["item"].as_str())
                    .unwrap_or_default()
                    .to_owned(),
                one["lands_on"].as_str().unwrap_or_default().to_owned(),
                one["terms"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
            )
        })
        .collect()
}

#[test]
fn check_refuses_private_text_bound_for_a_public_destination_and_publish_files_each_ticket_where_it_routes()
 {
    let mut world = bounded();
    let leaky = world.draft(
        BATCH,
        "the layout save loses the window size",
        &["src/layout.rs"],
        "Seen.\n",
    );
    let private = world.draft_in(
        BATCH,
        PRIVATE,
        "the ledger close double-counts refunds",
        &["src/close.rs"],
        "Seen.\n",
    );
    let clean = world.draft(
        BATCH,
        "the zoom slider skips its middle step",
        &["src/zoom.rs"],
        "Seen.\n",
    );
    let recurring = world.draft(BATCH, OLDER_TITLE, &["src/export.rs"], "Seen again.\n");
    let prepared = world.ok("prepare", &["prepare", "--batch", BATCH], "");
    // The task the verifying agent receives, and its shipped persona, state the rule and the
    // rewrite it asks for.
    let task = std::fs::read_to_string(prepared["task_template"].as_str().expect("the task"))
        .expect("the task");
    let task = task.split_whitespace().collect::<Vec<_>>().join(" ");
    for stated in [
        "must not name a private repository, its paths or its identifiers",
        "`onefollowup check` reports each private term it finds, with the write and the destination it lands on",
        "The fix is to rewrite the text so it names none of it — never to change a ticket's repositories to get it filed.",
        "never retry it with its repositories removed or changed to get it filed",
    ] {
        assert!(task.contains(stated), "{stated:?} in the task");
    }
    let persona: Value =
        serde_saphyr::from_str(include_str!("../../defaults/persona.yaml")).expect("the persona");
    let persona = persona["system_prompt"]
        .as_str()
        .expect("its prompt")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for stated in [
        "never names a private repository, its paths or its identifiers",
        "`onefollowup check` reports each such term it finds, with the write and its destination",
        "the fix is always to rewrite the text — never to change a ticket's repositories to get it filed",
    ] {
        assert!(persona.contains(stated), "{stated:?} in the persona");
    }

    let mut leaky_ticket = Ticket::new(
        "layout-save-loses-size",
        "the layout save loses the window size",
        &[&leaky],
    );
    leaky_ticket.evidence = format!("The {TERM} importer's run showed the layout losing its size.");
    stage(&mut world, &leaky_ticket);
    let mut private_ticket = Ticket::new(
        "close-double-counts-refunds",
        "the ledger close double-counts refunds",
        &[&private],
    );
    private_ticket.repository = PRIVATE.to_owned();
    stage(&mut world, &private_ticket);
    stage(
        &mut world,
        &Ticket::new(
            "zoom-skips-middle-step",
            "the zoom slider skips its middle step",
            &[&clean],
        ),
    );
    comment(&mut world, &format!("Seen again while {TERM} exported.\n"));
    world.answer(
        BATCH,
        &[
            answer(
                &leaky,
                "root-cause",
                "filed",
                &["layout-save-loses-size"],
                "Verified.",
            ),
            answer(
                &private,
                "root-cause",
                "filed",
                &["close-double-counts-refunds"],
                "Verified.",
            ),
            answer(
                &clean,
                "root-cause",
                "filed",
                &["zoom-skips-middle-step"],
                "Verified.",
            ),
            answer(
                &recurring,
                "root-cause",
                "filed",
                &[OLDER_CAUSE],
                "Evidence.",
            ),
        ],
    );

    // `check` refuses the leaky ticket and the comment, naming each where it lands and its
    // term, and writes nothing to either destination.
    let followups_before = files(&world, "followups");
    let vault_before = files(&world, "vault");
    let (printed, stderr) = world.fails_printing(1, &["check", "--batch", BATCH], "");
    assert_eq!(printed["sound"], false, "{printed}");
    assert_eq!(
        refused(&printed),
        [
            (
                "layout-save-loses-size".to_owned(),
                "followups".to_owned(),
                vec![TERM.to_owned()]
            ),
            (
                format!("followups:{OLDER}"),
                "followups".to_owned(),
                vec![TERM.to_owned()]
            ),
        ],
        "{printed}"
    );
    for named in [
        "the copy of drafts:nightly-2026-11-29/tickets/layout-save-loses-size",
        "the comment on followups:older-export",
        "lands on `followups`",
        &format!("`{TERM}`"),
        "onefollowup ticket copy --batch nightly-2026-11-29 layout-save-loses-size",
        "onefollowup ticket comment --batch nightly-2026-11-29 --item followups:older-export",
    ] {
        assert!(stderr.contains(named), "{named:?} in {stderr}");
    }
    assert_eq!(files(&world, "followups"), followups_before);
    assert_eq!(files(&world, "vault"), vault_before);
    // Every staged ticket is in the drafts source once, and stays there unpublished.
    let drafted = |world: &World| {
        world
            .items("drafts")
            .into_iter()
            .filter(|(_, text)| text.contains("orchestrator.follow-up:"))
            .count()
    };
    assert_eq!(drafted(&world), 3);
    world.fails(1, &["check", "--batch", BATCH], "");
    assert_eq!(drafted(&world), 3, "a second check writes no second draft");
    let refused_publish = world.fails(2, &["publish", "--batch", BATCH], "");
    assert!(refused_publish.contains("no `check`"), "{refused_publish}");

    // The scripted rewrite: the ticket and the comment say it without the private name.
    leaky_ticket.evidence = "An importer's run showed the layout losing its size.".to_owned();
    stage(&mut world, &leaky_ticket);
    comment(&mut world, "Seen again while a report exported.\n");
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    assert!(checked.get("refused").is_none(), "{checked}");
    assert_eq!(drafted(&world), 3, "the rewrite updates its draft");

    world.ok("publish", &["publish", "--batch", BATCH], "");
    let public: Vec<String> = world
        .filed("followups")
        .into_iter()
        .filter(|(id, _)| id != OLDER)
        .map(|(_, text)| text)
        .collect();
    assert_eq!(public.len(), 2, "{public:?}");
    assert!(public.iter().all(|text| !text.contains(TERM)), "{public:?}");
    let private_filed = world.filed("vault");
    assert_eq!(private_filed.len(), 1, "{private_filed:?}");
    assert!(private_filed[0].1.contains("close-double-counts-refunds"));
    let projects: Vec<String> = files(&world, "vault")
        .into_iter()
        .filter(|path| path.starts_with("projects"))
        .collect();
    assert_eq!(
        projects.len(),
        1,
        "the batch project's counterpart, once: {projects:?}"
    );
    let older = comments(&world.read_item("followups", OLDER));
    assert_eq!(
        older.matches("Seen again while a report exported.").count(),
        1
    );
    assert!(!older.contains(TERM), "{older}");

    let settled = world.ok("settle", &["settle", "--batch", BATCH], "");
    assert_ne!(settled["needs_attention"], true, "{settled}");
    assert!(
        world.root.join("settled.log").is_file(),
        "the batch_settled hook ran"
    );
}

#[test]
fn a_term_the_policy_gains_after_check_withholds_only_those_writes_until_their_rewrite() {
    let mut world = bounded();
    let first = world.draft(
        BATCH,
        "the layout save loses the window size",
        &["src/layout.rs"],
        "Seen.\n",
    );
    let second = world.draft(
        BATCH,
        "the zoom slider skips its middle step",
        &["src/zoom.rs"],
        "Seen.\n",
    );
    let late = world.draft(
        BATCH,
        "the palette forgets its pinned colours",
        &["src/palette.rs"],
        "Seen.\n",
    );
    let recurring = world.draft(BATCH, OLDER_TITLE, &["src/export.rs"], "Seen again.\n");
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    stage(
        &mut world,
        &Ticket::new(
            "layout-save-loses-size",
            "the layout save loses the window size",
            &[&first],
        ),
    );
    stage(
        &mut world,
        &Ticket::new(
            "zoom-skips-middle-step",
            "the zoom slider skips its middle step",
            &[&second],
        ),
    );
    let mut late_ticket = Ticket::new(
        "palette-forgets-pins",
        "the palette forgets its pinned colours",
        &[&late],
    );
    late_ticket.evidence = format!("The {LATE_TERM} sync showed the palette forgetting its pins.");
    stage(&mut world, &late_ticket);
    let old_body = format!("Seen again while {LATE_TERM} exported.\n");
    comment(&mut world, &old_body);
    world.answer(
        BATCH,
        &[
            answer(
                &first,
                "root-cause",
                "filed",
                &["layout-save-loses-size"],
                "Verified.",
            ),
            answer(
                &second,
                "root-cause",
                "filed",
                &["zoom-skips-middle-step"],
                "Verified.",
            ),
            answer(
                &late,
                "root-cause",
                "filed",
                &["palette-forgets-pins"],
                "Verified.",
            ),
            answer(
                &recurring,
                "root-cause",
                "filed",
                &[OLDER_CAUSE],
                "Evidence.",
            ),
        ],
    );
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");

    // The policy gains the term after `check` passed.
    terms(&world, &[TERM, LATE_TERM]);
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    let outcomes: Vec<(String, String)> = published["outcomes"]
        .as_array()
        .expect("outcomes")
        .iter()
        .map(|one| {
            (
                one["op"].as_str().unwrap_or_default().to_owned(),
                one["outcome"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        outcomes,
        [
            ("copy".to_owned(), "created".to_owned()),
            ("copy".to_owned(), "created".to_owned()),
            ("copy".to_owned(), "boundary-refused".to_owned()),
            ("comment".to_owned(), "boundary-refused".to_owned()),
        ],
        "{published}"
    );
    let copies: Vec<&Value> = world
        .phases
        .last()
        .expect("publish")
        .1
        .iter()
        .filter(|one| one["op"] == "copy")
        .collect();
    assert_eq!(
        copies.len(),
        1,
        "the admitted tickets in one copy: {copies:?}"
    );
    assert_eq!(copies[0]["items"], 2, "{copies:?}");
    let filed = world.filed("followups");
    assert_eq!(
        filed.len(),
        3,
        "the two admitted tickets beside the older item"
    );
    assert!(filed.iter().all(|(_, text)| !text.contains(LATE_TERM)));
    let receipts = world.receipts(BATCH);
    let withheld: Vec<&Value> = receipts
        .iter()
        .filter(|one| one["outcome"]["error"]["kind"] == "boundary-refused")
        .collect();
    assert_eq!(withheld.len(), 2, "{receipts:?}");
    for one in &withheld {
        assert_eq!(
            one["outcome"]["error"]["boundary"]["terms"],
            json!([LATE_TERM]),
            "{one}"
        );
        assert_eq!(
            one["outcome"]["error"]["boundary"]["destination"], "followups",
            "{one}"
        );
        assert!(
            !one["outcome"]["error"]["message"]
                .as_str()
                .unwrap_or_default()
                .contains(LATE_TERM),
            "the message names no term: {one}"
        );
    }

    // `settle` keeps the batch open, naming both and the rewrite path, and retires nothing.
    let (settled, stderr) = world.fails_printing(1, &["settle", "--batch", BATCH], "");
    assert_eq!(settled["retired"], json!([]), "{settled}");
    assert!(settled["hook"].is_null(), "{settled}");
    let standings: Vec<&str> = settled["unresolved"]
        .as_array()
        .expect("unresolved")
        .iter()
        .map(|one| one["standing"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(
        standings,
        ["awaiting-rewrite", "awaiting-rewrite"],
        "{settled}"
    );
    for named in [
        "the copy of drafts:nightly-2026-11-29/tickets/palette-forgets-pins",
        "the comment on followups:older-export",
        "onefollowup prepare --batch nightly-2026-11-29",
        "onefollowup check --batch nightly-2026-11-29",
        "onefollowup publish --batch nightly-2026-11-29",
    ] {
        assert!(stderr.contains(named), "{named:?} in {stderr}");
    }
    assert!(!world.root.join("settled.log").is_file(), "no hook ran");

    // The next `prepare` lists both for rewrite, with their destination and terms.
    let prepared = world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let task = std::fs::read_to_string(prepared["task_template"].as_str().expect("the task"))
        .expect("the task");
    let section = task
        .split_once("## Writes awaiting a rewrite")
        .and_then(|(_, rest)| rest.split("\n## ").next())
        .expect("the rewrite section");
    for named in [
        "the copy of drafts:nightly-2026-11-29/tickets/palette-forgets-pins: lands on `followups`",
        "the comment on followups:older-export: lands on `followups`",
        &format!("for `{LATE_TERM}`"),
        "onefollowup ticket copy --batch nightly-2026-11-29 palette-forgets-pins",
        "onefollowup ticket comment --batch nightly-2026-11-29 --item followups:older-export --root-cause export-drops-unicode",
    ] {
        assert!(section.contains(named), "{named:?} in {section}");
    }
    // Before the rewrite, `check` still refuses both.
    let (printed, _) = world.fails_printing(1, &["check", "--batch", BATCH], "");
    assert_eq!(refused(&printed).len(), 2, "{printed}");

    // The scripted rewrite of both, then one publish sends each once.
    late_ticket.evidence = "A sync showed the palette forgetting its pins.".to_owned();
    stage(&mut world, &late_ticket);
    comment(&mut world, "Seen again while a report exported.\n");
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    let outcomes: Vec<(String, String)> = published["outcomes"]
        .as_array()
        .expect("outcomes")
        .iter()
        .map(|one| {
            (
                one["op"].as_str().unwrap_or_default().to_owned(),
                one["outcome"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        outcomes,
        [
            ("copy".to_owned(), "created".to_owned()),
            ("comment".to_owned(), "written".to_owned()),
        ],
        "{published}"
    );
    let filed = world.filed("followups");
    assert_eq!(filed.len(), 4, "{filed:?}");
    let older = comments(&world.read_item("followups", OLDER));
    assert_eq!(
        older.matches("Seen again while a report exported.").count(),
        1
    );
    assert!(
        !older.contains(LATE_TERM),
        "the old body was never sent: {older}"
    );
    let settled = world.ok("settle", &["settle", "--batch", BATCH], "");
    assert_ne!(settled["needs_attention"], true, "{settled}");
    assert!(
        world.root.join("settled.log").is_file(),
        "the batch_settled hook ran"
    );
}
