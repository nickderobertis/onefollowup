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
    bounded_routing(true)
}

/// [`bounded`], `followups` routing the invented repository's tickets to `vault` only when
/// `routing`; while a file `policy-down` exists the check cannot decide.
fn bounded_routing(routing: bool) -> World {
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
            "input=$(cat)\nif [ -f {root}/policy-down ]; then echo '{{\"verdict\": \"unavailable\", \"reason\": \"registry\"}}'; exit 2; fi\nwhile read -r term; do\n  case \"$input\" in *\"$term\"*) echo '{{\"verdict\": \"refuse\", \"surface\": \"text\"}}'; exit 1 ;; esac\ndone < {root}/private-terms\necho '{{\"verdict\": \"pass\"}}'"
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
    let routes = if routing {
        "    routes:\n      - repositories: [\"github.com/example-private/*\"]\n        to: vault\n"
    } else {
        ""
    };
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
{routes}  vault:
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
    // A write withheld for its text still awaits its rewrite once the policy no longer refuses
    // it: nothing resends it as it stands.
    terms(&world, &[TERM]);
    let (printed, stderr) = world.fails_printing(1, &["check", "--batch", BATCH], "");
    let verdicts: Vec<&str> = printed["refused"]
        .as_array()
        .expect("refused")
        .iter()
        .map(|one| one["verdict"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(
        verdicts,
        ["awaiting-rewrite", "awaiting-rewrite"],
        "{printed}"
    );
    assert!(
        stderr.contains("an earlier publish withheld this write"),
        "{stderr}"
    );
    assert!(stderr.contains(&format!("`{LATE_TERM}`")), "{stderr}");
    terms(&world, &[TERM, LATE_TERM]);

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

#[test]
fn a_policy_that_cannot_decide_refuses_check_and_leaves_publish_s_writes_to_be_resent() {
    let mut world = bounded();
    let first = world.draft(
        BATCH,
        "the layout save loses the window size",
        &["src/layout.rs"],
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
    comment(&mut world, "Seen again at the basis.\n");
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
                &recurring,
                "root-cause",
                "filed",
                &[OLDER_CAUSE],
                "Evidence.",
            ),
        ],
    );
    // While the policy cannot decide, `check` holds nothing it could not screen.
    let down = world.root.join("policy-down");
    std::fs::write(&down, "").expect("the policy is down");
    let (checked, _) = world.fails_printing(1, &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], false, "{checked}");
    let problems = checked["problems"].to_string();
    assert!(
        problems.contains("could not be screened against the public boundary"),
        "{checked}"
    );
    std::fs::remove_file(&down).expect("the policy is up");
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");

    // A publish whose screens cannot decide sends nothing, and records each write to resend.
    std::fs::write(&down, "").expect("the policy is down");
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    let words: Vec<&str> = published["outcomes"]
        .as_array()
        .expect("outcomes")
        .iter()
        .map(|one| one["outcome"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(words, ["store-refused", "store-refused"], "{published}");
    assert_eq!(world.filed("followups").len(), 1, "nothing was filed");
    std::fs::remove_file(&down).expect("the policy is up");
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(published["resumed"], 2, "{published}");
    assert_eq!(world.filed("followups").len(), 2);
    let settled = world.ok("settle", &["settle", "--batch", BATCH], "");
    assert_ne!(settled["needs_attention"], true, "{settled}");
}

#[test]
fn a_private_ticket_no_route_sends_anywhere_private_is_unplaceable_at_check() {
    let mut world = bounded_routing(false);
    let private = world.draft_in(
        BATCH,
        PRIVATE,
        "the ledger close double-counts refunds",
        &["src/close.rs"],
        "Seen.\n",
    );
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let mut ticket = Ticket::new(
        "close-double-counts-refunds",
        "the ledger close double-counts refunds",
        &[&private],
    );
    ticket.repository = PRIVATE.to_owned();
    stage(&mut world, &ticket);
    world.answer(
        BATCH,
        &[answer(
            &private,
            "root-cause",
            "filed",
            &["close-double-counts-refunds"],
            "Verified.",
        )],
    );
    let (printed, stderr) = world.fails_printing(1, &["check", "--batch", BATCH], "");
    assert_eq!(printed["refused"][0]["verdict"], "unplaceable", "{printed}");
    assert!(printed["refused"][0]["lands_on"].is_null(), "{printed}");
    assert!(
        stderr.contains("the routes leave this write nowhere declared private to land"),
        "{stderr}"
    );
    // The recovery keeps what the ticket is about: its repositories stay, and the routing is
    // what places it.
    assert!(
        stderr.contains("keep the ticket `close-double-counts-refunds`'s repositories as they are — never change them to get it filed"),
        "{stderr}"
    );
    assert!(
        stderr.contains("route that repository's tickets to a source declared private"),
        "{stderr}"
    );
    assert!(!stderr.contains("give the ticket a repository"), "{stderr}");
    assert!(!stderr.contains("rewrite the ticket"), "{stderr}");
}

#[test]
fn a_ticket_its_routes_leave_unplaceable_at_publish_recovers_by_routing_with_its_repositories_kept()
{
    let mut world = bounded();
    let private = world.draft_in(
        BATCH,
        PRIVATE,
        "the ledger close double-counts refunds",
        &["src/close.rs"],
        "Seen.\n",
    );
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let mut ticket = Ticket::new(
        "close-double-counts-refunds",
        "the ledger close double-counts refunds",
        &[&private],
    );
    ticket.repository = PRIVATE.to_owned();
    stage(&mut world, &ticket);
    world.answer(
        BATCH,
        &[answer(
            &private,
            "root-cause",
            "filed",
            &["close-double-counts-refunds"],
            "Verified.",
        )],
    );
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");

    // The route goes after `check` passed: `publish` withholds the ticket as unplaceable.
    let store = world.root.join("onetaskgraph.yaml");
    let routed = std::fs::read_to_string(&store).expect("the store");
    let route = "    routes:\n      - repositories: [\"github.com/example-private/*\"]\n        to: vault\n";
    assert!(routed.contains(route), "{routed}");
    std::fs::write(&store, routed.replacen(route, "", 1)).expect("the store");
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(
        published["outcomes"][0]["outcome"], "boundary-refused",
        "{published}"
    );
    assert!(world.filed("vault").is_empty() && world.filed("followups").len() == 1);

    // The task lists it with the routing recovery, never a rewrite of its repositories.
    let prepared = world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let task = std::fs::read_to_string(prepared["task_template"].as_str().expect("the task"))
        .expect("the task");
    let section = task
        .split_once("## Writes awaiting a rewrite")
        .and_then(|(_, rest)| rest.split("\n## ").next())
        .expect("the rewrite section");
    let section = section.split_whitespace().collect::<Vec<_>>().join(" ");
    for stated in [
        "refused at its unplaceable",
        "keep the ticket `close-double-counts-refunds`'s repositories as they are — never change them to get it filed",
        "route that repository's tickets to a source declared private, then stage it again with `onefollowup ticket copy --batch nightly-2026-11-29 close-double-counts-refunds`",
    ] {
        assert!(section.contains(stated), "{stated:?} in {section}");
    }
    assert!(!section.contains("rewrite the ticket"), "{section}");

    // The route restored and the ticket staged again, unchanged, it lands where it routes.
    std::fs::write(&store, &routed).expect("the store");
    stage(&mut world, &ticket);
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    world.ok("publish", &["publish", "--batch", BATCH], "");
    let filed = world.filed("vault");
    assert_eq!(filed.len(), 1, "{filed:?}");
    assert!(
        filed[0].1.contains(PRIVATE),
        "its repositories are kept: {}",
        filed[0].1
    );
    let settled = world.ok("settle", &["settle", "--batch", BATCH], "");
    assert_ne!(settled["needs_attention"], true, "{settled}");
}

/// One journal line as onefollowup 0.16.0 wrote it.
fn line(card: Option<&str>, command: &str, ticket: Option<&str>, outcome: &Value) -> String {
    json!({"card": card, "command": command, "outcome": outcome, "run": BATCH, "schema": 3, "ticket": ticket})
        .to_string()
}

#[test]
fn a_batch_0_16_0_left_with_refused_writes_is_rewritten_and_recovered() {
    let mut world = bounded();
    let clean = world.draft(
        BATCH,
        "the zoom slider skips its middle step",
        &["src/zoom.rs"],
        "Seen.\n",
    );
    let recurring = world.draft(BATCH, OLDER_TITLE, &["src/export.rs"], "Seen again.\n");
    world.item(
        "followups",
        "older-print",
        &filed_item(
            "widgets: the print preview cuts the last row",
            "nightly-2026-10-01",
            "print-cuts-last-row",
            &json!({}),
            "medium",
        ),
        &filed_body("The print preview cuts the last row."),
    );
    let printing = world.draft(
        BATCH,
        "the print preview cuts the last row",
        &["src/print.rs"],
        "Seen again.\n",
    );
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    stage(
        &mut world,
        &Ticket::new(
            "zoom-skips-middle-step",
            "the zoom slider skips its middle step",
            &[&clean],
        ),
    );
    // Staged and checked before the policy declared the term, as 0.16.0 published them.
    terms(&world, &[]);
    comment(&mut world, &format!("Seen again while {TERM} exported.\n"));
    world.ok(
        "agent",
        &[
            "ticket",
            "comment",
            "--batch",
            BATCH,
            "--item",
            "followups:older-print",
            "--root-cause",
            "print-cuts-last-row",
        ],
        &format!("Seen again while {TERM} printed.\n"),
    );
    world.answer(
        BATCH,
        &[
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
            answer(
                &printing,
                "root-cause",
                "filed",
                &["print-cuts-last-row"],
                "Evidence.",
            ),
        ],
    );
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    // What 0.16.0's publish left: its copy refused whole, the export comment the boundary's
    // per-item error, the print comment refused whole with the copy's request.
    let work = world.work();
    let state_path = work.join(format!("state/{BATCH}.json"));
    let outbox_path = work.join(format!("outbox/{BATCH}.json"));
    let mut state: Value =
        serde_json::from_str(&std::fs::read_to_string(&state_path).expect("state")).expect("JSON");
    let mut outbox: Value =
        serde_json::from_str(&std::fs::read_to_string(&outbox_path).expect("outbox"))
            .expect("JSON");
    let writes = outbox["writes"].take();
    outbox["writes"] = json!([]);
    let checked = state["checked"].take();
    state["publishes"] = json!([{"journal_from": 0, "writes": writes, "digests": {}, "checked": checked, "settled": false}]);
    let drafted = state["tickets"]["zoom-skips-middle-step"]
        .as_str()
        .expect("its drafts item")
        .to_owned();
    let journal = [
        line(
            None,
            "copy",
            Some(&drafted),
            &json!({"action": "failed", "result": null, "status_condition": null, "priority_condition": null, "held": null,
                    "error": {"kind": "store-refused", "message": "a copy to `followups` failed: the routed parent was not found on the board"}}),
        ),
        line(
            Some("followups:older-export"),
            "comment",
            None,
            &json!({"item": "followups:older-export", "root_cause": OLDER_CAUSE,
                    "error": {"kind": "error", "message": "the write to followups:older-export was refused: `followups` is not a destination which is not verified private: it carries a term of a private repository in its text"}}),
        ),
        line(
            Some("followups:older-print"),
            "comment",
            None,
            &json!({"item": "followups:older-print", "root_cause": "print-cuts-last-row",
                    "error": {"kind": "store-refused", "message": "the comment batch was refused: the source could not be reached"}}),
        ),
    ];
    std::fs::write(
        &state_path,
        serde_json::to_string_pretty(&state).expect("JSON"),
    )
    .expect("state");
    std::fs::write(&outbox_path, outbox.to_string()).expect("outbox");
    std::fs::create_dir_all(work.join("receipts")).expect("receipts");
    std::fs::write(
        work.join(format!("receipts/{BATCH}.jsonl")),
        journal.join("\n") + "\n",
    )
    .expect("journal");
    terms(&world, &[TERM]);

    // `settle` keeps the batch open; `prepare` lists both comments for rewrite.
    let (settled, _) = world.fails_printing(1, &["settle", "--batch", BATCH], "");
    let standings: Vec<(&str, &str)> = settled["unresolved"]
        .as_array()
        .expect("unresolved")
        .iter()
        .map(|one| {
            (
                one["standing"].as_str().unwrap_or_default(),
                one["lands_on"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        standings,
        [
            ("store-refused", ""),
            ("awaiting-rewrite", "followups"),
            ("store-refused", ""),
        ],
        "{settled}"
    );
    let prepared = world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let rewrites: Vec<&str> = prepared["rewrites"]
        .as_array()
        .expect("rewrites")
        .iter()
        .map(|one| one["item"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(
        rewrites,
        ["followups:older-export", "followups:older-print"],
        "{prepared}"
    );

    // Both comments rewritten; the refused bodies are superseded, the copy resent.
    comment(&mut world, "Seen again while a report exported.\n");
    world.ok(
        "agent",
        &[
            "ticket",
            "comment",
            "--batch",
            BATCH,
            "--item",
            "followups:older-print",
            "--root-cause",
            "print-cuts-last-row",
        ],
        "Seen again while a report printed.\n",
    );
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    let outcomes: Vec<(&str, &str)> = published["outcomes"]
        .as_array()
        .expect("outcomes")
        .iter()
        .map(|one| {
            (
                one["op"].as_str().unwrap_or_default(),
                one["outcome"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        outcomes,
        [
            ("comment", "written"),
            ("comment", "written"),
            ("copy", "created")
        ],
        "{published}"
    );
    for (item, said) in [
        ("older-export", "Seen again while a report exported."),
        ("older-print", "Seen again while a report printed."),
    ] {
        let held = comments(&world.read_item("followups", item));
        assert_eq!(held.matches(said).count(), 1, "{held}");
        assert!(
            !held.contains(TERM),
            "the refused body was never sent: {held}"
        );
    }
    let settled = world.ok("settle", &["settle", "--batch", BATCH], "");
    assert_ne!(settled["needs_attention"], true, "{settled}");
}
