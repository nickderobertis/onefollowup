//! A batch stuck as onefollowup 0.16.0 left this host's mixed batches, written with invented
//! names over the two GitHub boards of `boundary_boards`, recovered through the ordinary
//! sequence alone — `prepare`, the scripted verification, `check`, `publish` and `settle` — with
//! no file under `.onefollowup/` edited once the fixture stands.
//!
//! The fixture is what 0.16.0's publish of a checked batch recorded when the store refused its
//! one copy whole for the routed parent it could not find on the board: the open publish record
//! holding the batch's three copies — a clean public ticket, a public ticket whose text names
//! the invented private repository, and a ticket about that repository, which routes to the
//! private board — each receipted `store-refused` with that message; three evidence comments,
//! two receipted landed and one recorded as the per-item error the boundary's private-term
//! refusal left; the outbox emptied. Its tickets are written to the drafts source and bound in
//! the state, as 0.16.0's publish wrote them before the copy.
//!
//! `prepare` lists the leaky ticket and the refused comment for rewrite; `check` refuses both,
//! naming each with the destination it lands on and the term, and sends the boards nothing;
//! once both are rewritten `check` passes, and one `publish` lands every ticket once where it
//! routes, posts the rewritten comment once and neither landed comment again; `settle` closes
//! the batch.

use serde_json::{Value, json};

use crate::boundary_boards::{
    AUTHORED, OLDER, OLDER_CAUSE, OLDER_TITLE, OLDERS, PRIVATE, PRIVATE_PROJECT, PUBLIC,
    PUBLIC_PROJECT, TERM, configured, declare, refused,
};
use crate::world::{Ticket, World, answer};

const BATCH: &str = "nightly-2026-11-27";

/// The message 0.16.0 receipted each copy of the refused call with: the store's refusal of the
/// routed parent its copy could not find on the board.
fn routed_parent_refusal() -> String {
    format!(
        "a copy to `followups` failed: the copy was refused: the project `drafts:{BATCH}` its tasks are filed under was not found on the board of `vault`, so none of the copy's writes were made"
    )
}

/// The per-item error 0.16.0 recorded for the comment the boundary refused.
const BOUNDARY_REFUSAL: &str = "the write to followups:I_older_export was refused: `followups` is not a destination which is not verified private: it carries a term of a private repository in its text";

/// One 0.16.0 journal line, its keys as the journal spells them.
fn line(card: Option<&str>, command: &str, ticket: Option<&str>, outcome: &Value) -> String {
    json!({
        "card": card,
        "command": command,
        "outcome": outcome,
        "run": BATCH,
        "schema": 3,
        "ticket": ticket,
    })
    .to_string()
}

/// Leave the checked batch as 0.16.0's refused publish left it: the outbox moved into an open
/// publish record, each copy receipted `store-refused`, two comments landed and the third the
/// boundary's per-item error.
fn as_left_by_0_16_0(world: &World) {
    let work = world.work();
    let state_path = work.join(format!("state/{BATCH}.json"));
    let outbox_path = work.join(format!("outbox/{BATCH}.json"));
    let journal_path = work.join(format!("receipts/{BATCH}.jsonl"));
    let mut state: Value =
        serde_json::from_str(&std::fs::read_to_string(&state_path).expect("the state"))
            .expect("JSON");
    let mut outbox: Value =
        serde_json::from_str(&std::fs::read_to_string(&outbox_path).expect("the outbox"))
            .expect("JSON");
    let journal = std::fs::read_to_string(&journal_path).unwrap_or_default();
    let writes = outbox["writes"].take();
    let checked = state["checked"].take();
    state["publishes"] = json!([{
        "journal_from": journal.lines().count(),
        "writes": writes,
        "digests": {},
        "checked": checked,
        "settled": false,
    }]);
    let mut lines = Vec::new();
    let mut landed = 0;
    for write in writes.as_array().expect("writes") {
        match write["op"].as_str().unwrap_or_default() {
            "copy" => {
                let slug = write["ticket"]
                    .as_str()
                    .and_then(|key| key.rsplit('/').next())
                    .unwrap_or_default();
                let item = state["tickets"][slug].as_str().expect("its drafts item");
                lines.push(line(
                    None,
                    "copy",
                    Some(item),
                    &json!({
                        "action": "failed",
                        "result": null,
                        "status_condition": null,
                        "priority_condition": null,
                        "error": {"kind": "store-refused", "message": routed_parent_refusal()},
                        "held": null,
                    }),
                ));
            }
            "comment" => {
                let item = write["item"].as_str().unwrap_or_default();
                let root_cause = write["root_cause"].as_str().unwrap_or_default();
                let outcome = if item == format!("followups:{OLDER}") {
                    json!({
                        "item": item,
                        "root_cause": root_cause,
                        "error": {"kind": "error", "message": BOUNDARY_REFUSAL},
                    })
                } else {
                    landed += 1;
                    json!({
                        "id": format!("IC_landed_{landed}"),
                        "item": item,
                        "root_cause": root_cause,
                        "url": format!("https://github.com/example/widgets/issues/{landed}#issuecomment-{landed}"),
                    })
                };
                lines.push(line(Some(item), "comment", None, &outcome));
            }
            other => panic!("the fixture stages no {other}"),
        }
    }
    outbox["writes"] = json!([]);
    std::fs::write(
        &state_path,
        serde_json::to_string_pretty(&state).expect("JSON"),
    )
    .expect("the state");
    std::fs::write(
        &outbox_path,
        serde_json::to_string_pretty(&outbox).expect("JSON"),
    )
    .expect("the outbox");
    std::fs::create_dir_all(journal_path.parent().expect("the receipts")).expect("the receipts");
    std::fs::write(&journal_path, journal + &lines.join("\n") + "\n").expect("the journal");
}

/// Every file under `.onefollowup/`, by path, with its text.
fn records(world: &World) -> Vec<(String, String)> {
    let root = world.work();
    let mut found = Vec::new();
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
                found.push((
                    path.strip_prefix(&root)
                        .expect("under the work")
                        .display()
                        .to_string(),
                    std::fs::read_to_string(&path).unwrap_or_default(),
                ));
            }
        }
    }
    found.sort();
    found
}

#[test]
fn a_batch_0_16_0_left_stuck_recovers_through_prepare_check_publish_and_settle() {
    let mut boards = configured(BATCH, &[], AUTHORED);
    let world = &mut boards.world;
    let leaky = world.draft_in(
        BATCH,
        PUBLIC,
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
    let clean = world.draft_in(
        BATCH,
        PUBLIC,
        "the zoom slider skips its middle step",
        &["src/zoom.rs"],
        "Seen.\n",
    );
    let mut recurring = vec![(
        world.draft_in(
            BATCH,
            PUBLIC,
            OLDER_TITLE,
            &["src/export.rs"],
            "Seen again.\n",
        ),
        OLDER,
        OLDER_CAUSE,
    )];
    for (id, cause, title) in OLDERS {
        recurring.push((
            world.draft_in(BATCH, PUBLIC, title, &["src/a.rs"], "Seen again.\n"),
            id,
            cause,
        ));
    }
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let mut leaky_ticket = Ticket::new(
        "layout-save-loses-size",
        "the layout save loses the window size",
        &[&leaky],
    );
    leaky_ticket.evidence = format!("The {TERM} importer's run showed the layout losing its size.");
    let mut private_ticket = Ticket::new(
        "close-double-counts-refunds",
        "the ledger close double-counts refunds",
        &[&private],
    );
    private_ticket.repository = PRIVATE.to_owned();
    boards.stage(BATCH, &leaky_ticket);
    boards.stage(BATCH, &private_ticket);
    boards.stage(
        BATCH,
        &Ticket::new(
            "zoom-skips-middle-step",
            "the zoom slider skips its middle step",
            &[&clean],
        ),
    );
    for (_, id, cause) in &recurring {
        let body = if *id == OLDER {
            format!("Seen again while {TERM} exported.\n")
        } else {
            "Seen again at the basis.\n".to_owned()
        };
        boards.comment_on(BATCH, id, cause, &body);
    }
    let mut answers = vec![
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
    ];
    for (draft, _, cause) in &recurring {
        answers.push(answer(draft, "root-cause", "filed", &[cause], "Evidence."));
    }
    boards.world.answer(BATCH, &answers);
    // Checked before the policy declared the term, as the batch was when 0.16.0 published it.
    let checked = boards.world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    as_left_by_0_16_0(&boards.world);
    declare(&boards.world, &[TERM]);
    let fixture = records(&boards.world);

    // `prepare` continues the open pass and lists the leaky ticket and the refused comment.
    let prepared = boards
        .world
        .ok("prepare", &["prepare", "--batch", BATCH], "");
    let task = std::fs::read_to_string(prepared["task_template"].as_str().expect("the task"))
        .expect("the task");
    let section = task
        .split_once("## Writes awaiting a rewrite")
        .and_then(|(_, rest)| rest.split("\n## ").next())
        .expect("the rewrite section");
    for named in [
        "publishes[0].writes[0]: the copy of drafts:nightly-2026-11-27/tickets/layout-save-loses-size: lands on `followups`",
        "publishes[0].writes[3]: the comment on followups:I_older_export: lands on `followups`",
        "for `quillmark`",
    ] {
        assert!(section.contains(named), "{named:?} in {section}");
    }
    assert!(!section.contains("zoom-skips-middle-step"), "{section}");
    assert!(
        !section.contains("close-double-counts-refunds"),
        "{section}"
    );

    // Before the rewrite, `check` refuses both with their destination and term, and sends the
    // boards nothing.
    let (printed, stderr) = boards.unread("check", &["check", "--batch", BATCH], 1);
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
        "publishes[0].writes[0]: the copy of drafts:nightly-2026-11-27/tickets/layout-save-loses-size",
        "publishes[0].writes[3]: the comment on followups:I_older_export",
        "lands on `followups`",
        "`quillmark`",
    ] {
        assert!(stderr.contains(named), "{named:?} in {stderr}");
    }

    // The scripted verification rewrites both through the documented path.
    leaky_ticket.evidence = "An importer's run showed the layout losing its size.".to_owned();
    boards.stage(BATCH, &leaky_ticket);
    boards.comment(BATCH, "Seen again while a report exported.\n");
    let (checked, _) = boards.unread("check", &["check", "--batch", BATCH], 0);
    assert_eq!(checked["sound"], true, "{checked}");

    boards
        .world
        .ok("publish", &["publish", "--batch", BATCH], "");
    let creates = boards.creates();
    let titled = |title: &str| {
        creates
            .iter()
            .filter(|(one, _)| one.contains(title))
            .count()
    };
    for title in [
        "the layout save loses the window size",
        "the zoom slider skips its middle step",
        "the ledger close double-counts refunds",
    ] {
        assert_eq!(titled(title), 1, "{title}: {creates:?}");
    }
    assert!(
        creates
            .iter()
            .filter(|(title, _)| !title.starts_with("quillmark:"))
            .all(|(title, body)| !title.contains(TERM) && !body.contains(TERM)),
        "{creates:?}"
    );
    assert_eq!(boards.created_on(PUBLIC_PROJECT).len(), 2, "{creates:?}");
    assert_eq!(boards.created_on(PRIVATE_PROJECT).len(), 2, "{creates:?}");
    let comments = boards.comments_sent();
    assert_eq!(
        comments
            .iter()
            .map(|(on, _)| on.as_str())
            .collect::<Vec<_>>(),
        [OLDER],
        "only the rewritten comment is posted; the landed ones are not again: {comments:?}"
    );
    assert!(
        comments[0]
            .1
            .contains("Seen again while a report exported.")
    );
    assert!(!comments[0].1.contains(TERM), "{comments:?}");

    let settled = boards.world.ok("settle", &["settle", "--batch", BATCH], "");
    assert_ne!(settled["needs_attention"], true, "{settled}");
    assert!(
        boards.world.root.join("settled.log").is_file(),
        "the batch_settled hook ran"
    );
    // Nothing but the verbs wrote under `.onefollowup/` since the fixture stood: the journal it
    // held only grew, each of its lines kept as it was.
    let journal = format!("receipts/{BATCH}.jsonl");
    let held = |records: &[(String, String)]| {
        records
            .iter()
            .find(|(path, _)| *path == journal)
            .map(|(_, text)| text.clone())
            .unwrap_or_default()
    };
    assert!(held(&records(&boards.world)).starts_with(&held(&fixture)));
}
