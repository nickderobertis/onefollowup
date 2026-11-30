//! Two writes the public boundary refuses only at `publish`, over the two GitHub boards of
//! `boundary_boards`: a ticket copy and an evidence comment on an earlier public item, whose
//! invented term the write policy gains after `check` passed. `publish` screens before it
//! writes: every other ticket lands in one copy, and the refused ticket and comment are each
//! recorded `boundary-refused` with their terms and sent nowhere. `settle` keeps the batch open,
//! naming both and the rewrite path; the next `prepare` lists both in the verifying agent's
//! task; once the scripted agent rewrites both, `check` passes and `publish` sends only the
//! two rewrites, each once — neither old body is ever sent — and `settle` closes the batch.

use serde_json::{Value, json};

use crate::boundary_boards::{
    OLDER, OLDER_CAUSE, OLDER_TITLE, PUBLIC, TERM, boards, declare, outcomes, refused,
};
use crate::world::{Ticket, answer};

const BATCH: &str = "nightly-2026-11-30";
/// The invented private term the policy gains after `check` passed.
const LATE_TERM: &str = "inkwell";

#[test]
fn writes_refused_only_at_publish_are_recorded_for_rewrite_and_sent_once_rewritten() {
    let mut boards = boards(BATCH, &[TERM]);
    let world = &mut boards.world;
    let first = world.draft_in(
        BATCH,
        PUBLIC,
        "the layout save loses the window size",
        &["src/layout.rs"],
        "Seen.\n",
    );
    let second = world.draft_in(
        BATCH,
        PUBLIC,
        "the zoom slider skips its middle step",
        &["src/zoom.rs"],
        "Seen.\n",
    );
    let late = world.draft_in(
        BATCH,
        PUBLIC,
        "the palette forgets its pinned colours",
        &["src/palette.rs"],
        "Seen.\n",
    );
    let recurring = world.draft_in(
        BATCH,
        PUBLIC,
        OLDER_TITLE,
        &["src/export.rs"],
        "Seen again.\n",
    );
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    boards.stage(
        BATCH,
        &Ticket::new(
            "layout-save-loses-size",
            "the layout save loses the window size",
            &[&first],
        ),
    );
    boards.stage(
        BATCH,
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
    boards.stage(BATCH, &late_ticket);
    boards.comment(BATCH, &format!("Seen again while {LATE_TERM} exported.\n"));
    boards.world.answer(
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
    let checked = boards.world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");

    // The policy gains the term after `check` passed: `publish` withholds those two alone.
    declare(&boards.world, &[TERM, LATE_TERM]);
    let published = boards
        .world
        .ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(
        outcomes(&published),
        [
            ("copy".to_owned(), "created".to_owned()),
            ("copy".to_owned(), "created".to_owned()),
            ("copy".to_owned(), "boundary-refused".to_owned()),
            ("comment".to_owned(), "boundary-refused".to_owned()),
        ],
        "{published}"
    );
    let copies: Vec<&Value> = boards
        .world
        .phases
        .last()
        .expect("publish")
        .1
        .iter()
        .filter(|one| one["op"] == "copy")
        .collect();
    assert_eq!(copies.len(), 1, "the other tickets in one copy: {copies:?}");
    assert_eq!(copies[0]["items"], 2, "{copies:?}");
    let creates = boards.creates();
    assert_eq!(creates.len(), 2, "{creates:?}");
    assert!(
        creates
            .iter()
            .all(|(title, body)| !title.contains("palette") && !body.contains(LATE_TERM)),
        "the refused ticket was sent nowhere: {creates:?}"
    );
    assert!(
        boards.comments_sent().is_empty(),
        "the refused comment was sent nowhere"
    );
    let receipts = boards.world.receipts(BATCH);
    let withheld: Vec<&Value> = receipts
        .iter()
        .filter(|one| one["outcome"]["error"]["kind"] == "boundary-refused")
        .collect();
    assert_eq!(
        withheld
            .iter()
            .map(|one| one["command"].as_str().unwrap_or_default())
            .collect::<Vec<_>>(),
        ["copy", "comment"],
        "{receipts:?}"
    );
    for one in &withheld {
        let boundary = &one["outcome"]["error"]["boundary"];
        assert_eq!(boundary["terms"], json!([LATE_TERM]), "{one}");
        assert_eq!(boundary["destination"], "followups", "{one}");
    }

    // `settle` keeps the batch open, naming both and the rewrite path, and retires nothing.
    let (settled, stderr) = boards
        .world
        .fails_printing(1, &["settle", "--batch", BATCH], "");
    assert_eq!(settled["retired"], json!([]), "{settled}");
    assert!(settled["hook"].is_null(), "{settled}");
    let unresolved: Vec<(&str, &str)> = settled["unresolved"]
        .as_array()
        .expect("unresolved")
        .iter()
        .map(|one| {
            (
                one["write"].as_str().unwrap_or_default(),
                one["standing"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        unresolved,
        [
            (
                "publishes[0].writes[2]: the copy of drafts:nightly-2026-11-30/tickets/palette-forgets-pins",
                "awaiting-rewrite"
            ),
            (
                "publishes[0].writes[3]: the comment on followups:I_older_export",
                "awaiting-rewrite"
            ),
        ],
        "{settled}"
    );
    for named in [
        "onefollowup prepare --batch nightly-2026-11-30",
        "onefollowup ticket copy",
        "onefollowup ticket comment",
        "onefollowup check --batch nightly-2026-11-30",
        "onefollowup publish --batch nightly-2026-11-30",
    ] {
        assert!(stderr.contains(named), "{named:?} in {stderr}");
    }
    assert!(
        !boards.world.root.join("settled.log").is_file(),
        "no hook ran"
    );
    assert!(
        boards
            .world
            .work()
            .join(format!("outbox/{BATCH}.json"))
            .is_file(),
        "nothing was retired"
    );

    // The next `prepare` lists both in the verifying agent's task, with destination and terms.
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
        "the copy of drafts:nightly-2026-11-30/tickets/palette-forgets-pins: lands on `followups`",
        "the comment on followups:I_older_export: lands on `followups`",
        "for `inkwell`",
        "onefollowup ticket copy --batch nightly-2026-11-30 palette-forgets-pins",
        "onefollowup ticket comment --batch nightly-2026-11-30 --item followups:I_older_export --root-cause export-drops-unicode",
    ] {
        assert!(section.contains(named), "{named:?} in {section}");
    }
    let (printed, _) = boards
        .world
        .fails_printing(1, &["check", "--batch", BATCH], "");
    assert_eq!(
        refused(&printed)
            .into_iter()
            .map(|(write, _, terms)| (write, terms))
            .collect::<Vec<_>>(),
        [
            (
                "palette-forgets-pins".to_owned(),
                vec![LATE_TERM.to_owned()]
            ),
            (format!("followups:{OLDER}"), vec![LATE_TERM.to_owned()]),
        ],
        "{printed}"
    );

    // The scripted rewrite of both; `check` passes and `publish` sends only the two, once.
    late_ticket.evidence = "A sync showed the palette forgetting its pins.".to_owned();
    boards.stage(BATCH, &late_ticket);
    boards.comment(BATCH, "Seen again while a report exported.\n");
    let checked = boards.world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    let created_before = boards.creates().len();
    let published = boards
        .world
        .ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(
        outcomes(&published),
        [
            ("copy".to_owned(), "created".to_owned()),
            ("comment".to_owned(), "written".to_owned()),
        ],
        "{published}"
    );
    let creates = boards.creates();
    assert_eq!(creates.len(), created_before + 1, "{creates:?}");
    assert!(
        creates[created_before]
            .0
            .contains("the palette forgets its pinned colours")
    );
    assert!(
        creates
            .iter()
            .all(|(title, body)| !title.contains(LATE_TERM) && !body.contains(LATE_TERM)),
        "{creates:?}"
    );
    let comments = boards.comments_sent();
    assert_eq!(comments.len(), 1, "{comments:?}");
    assert!(
        comments[0]
            .1
            .contains("Seen again while a report exported.")
    );
    assert!(!comments[0].1.contains(LATE_TERM), "{comments:?}");
    let settled = boards.world.ok("settle", &["settle", "--batch", BATCH], "");
    assert_ne!(settled["needs_attention"], true, "{settled}");
    assert!(
        boards.world.root.join("settled.log").is_file(),
        "the batch_settled hook ran"
    );
}
