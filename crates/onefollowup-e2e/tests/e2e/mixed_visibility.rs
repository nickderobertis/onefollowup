//! One batch mixing public and private work, filed over two GitHub boards (`boundary_boards`):
//! a public ticket whose text names the invented private repository, a ticket about that
//! repository, a clean public ticket, and an evidence comment on an earlier public item whose
//! body names it too. `check` refuses the leaky ticket and the comment — each named with the
//! destination it lands on and the term — and `ticket validate` sends the boards nothing; once
//! the scripted agent rewrites both, `check` passes, and one `publish` files each public ticket
//! on the public board, the private one on the private board under the batch project's
//! counterpart created there once, and the rewritten comment once. `settle` closes the batch and
//! runs its hook.
//!
//! What `check` reads of the boards is what the copy's own reference rewriting reads: a body
//! the copy could take for one holding an address — the shipped render's collapsed blocks close
//! with `</details>` — has the private board's item locations read first, by the copy and by
//! its screen alike; a body holding none is screened with no board request at all.

use serde_json::Value;

use crate::boundary_boards::{
    AUTHORED, Boards, OLDER, OLDER_CAUSE, OLDER_TITLE, PRIVATE, PRIVATE_PROJECT, PUBLIC,
    PUBLIC_PROJECT, TERM, boards, configured, copy_alone, private_locations, refused,
};
use crate::world::{Ticket, answer};

const BATCH: &str = "nightly-2026-11-29";

/// The batch's leaky public ticket, as the scripted agent first writes it.
fn leaky_ticket(draft: &str) -> Ticket {
    let mut ticket = Ticket::new(
        "layout-save-loses-size",
        "the layout save loses the window size",
        &[draft],
    );
    ticket.evidence = format!("The {TERM} importer's run showed the layout losing its size.");
    ticket
}

/// Draft, prepare and stage the mixed batch, `ticket validate` sending the boards nothing for
/// the leaky ticket; answers that ticket.
fn staged(boards: &mut Boards) -> Ticket {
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
    let recurring = world.draft_in(
        BATCH,
        PUBLIC,
        OLDER_TITLE,
        &["src/export.rs"],
        "Seen again.\n",
    );
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let leaky_ticket = leaky_ticket(&leaky);
    let mut private_ticket = Ticket::new(
        "close-double-counts-refunds",
        "the ledger close double-counts refunds",
        &[&private],
    );
    private_ticket.repository = PRIVATE.to_owned();
    boards.world.ticket(BATCH, &leaky_ticket);
    let (validated, _) = boards.unread(
        "agent",
        &[
            "ticket",
            "validate",
            "--batch",
            BATCH,
            "layout-save-loses-size",
        ],
        0,
    );
    assert_eq!(validated["sound"], true, "{validated}");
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
    boards.comment(BATCH, &format!("Seen again while {TERM} exported.\n"));
    boards.world.answer(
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
    leaky_ticket
}

/// Require a refused `check`'s document and standard error to name the leaky ticket and the
/// comment, each where it lands with the term.
fn refuses_both(printed: &Value, stderr: &str) {
    assert_eq!(printed["sound"], false, "{printed}");
    assert_eq!(
        refused(printed),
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
        "the comment on followups:I_older_export",
        "lands on `followups`",
        "`quillmark`",
    ] {
        assert!(stderr.contains(named), "{named:?} in {stderr}");
    }
}

/// The scripted rewrite: the ticket and the comment say it without the private name, the
/// ticket validated again with no board request.
fn rewrite(boards: &mut Boards, mut ticket: Ticket) {
    ticket.evidence = "An importer's run showed the layout losing its size.".to_owned();
    boards.world.ticket(BATCH, &ticket);
    let (validated, _) = boards.unread(
        "agent",
        &[
            "ticket",
            "validate",
            "--batch",
            BATCH,
            "layout-save-loses-size",
        ],
        0,
    );
    assert_eq!(validated["sound"], true, "{validated}");
    boards.stage(BATCH, &ticket);
    boards.comment(BATCH, "Seen again while a report exported.\n");
}

#[test]
fn a_mixed_batch_is_refused_at_check_for_private_text_and_then_files_each_ticket_where_it_routes() {
    let mut boards = boards(BATCH, &[TERM]);
    let leaky = staged(&mut boards);

    // `check` refuses the leaky ticket and the comment, writing nothing to either board; what
    // it reads is the private board's item locations, which a copy of a body that may hold an
    // address reads first.
    let (printed, stderr, read) = boards.sending("check", &["check", "--batch", BATCH], 1);
    refuses_both(&printed, &stderr);
    assert!(
        !read.is_empty()
            && read.iter().all(|(document, variables)| {
                !crate::loopback_boards::writes(document)
                    && (variables["owner"] == "vault-org"
                        || variables["search"]
                            .as_str()
                            .is_some_and(|search| search.starts_with("project:vault-org/2 ")))
            }),
        "check reads only the private board's locations: {read:?}"
    );

    rewrite(&mut boards, leaky);
    let (checked, _, read) = boards.sending("check", &["check", "--batch", BATCH], 0);
    assert_eq!(checked["sound"], true, "{checked}");

    let before = boards.graphql().len();
    boards
        .world
        .ok("publish", &["publish", "--batch", BATCH], "");
    let published = boards.graphql()[before..].to_vec();
    // `publish`, its screen and its copy together, lists the private board's locations with
    // exactly the requests `check` sent, no more; that they are the copy's own reads is held
    // by `check_reads_what_the_copy_itself_reads`, which runs the copy alone.
    let checked_reads = private_locations(&read);
    assert_eq!(
        checked_reads.len(),
        read.len(),
        "check read nothing else: {read:?}"
    );
    assert_eq!(
        private_locations(&published),
        checked_reads,
        "{published:?}"
    );
    let creates = boards.creates();
    let titled = |title: &str| {
        creates
            .iter()
            .filter(|(one, _)| one.contains(title))
            .count()
    };
    assert_eq!(
        titled("the layout save loses the window size"),
        1,
        "{creates:?}"
    );
    assert_eq!(
        titled("the zoom slider skips its middle step"),
        1,
        "{creates:?}"
    );
    assert_eq!(
        titled("the ledger close double-counts refunds"),
        1,
        "{creates:?}"
    );
    assert!(
        creates
            .iter()
            .filter(|(title, _)| !title.starts_with("quillmark:"))
            .all(|(title, body)| !title.contains(TERM) && !body.contains(TERM)),
        "{creates:?}"
    );
    // Two public tickets on the public board; on the private one, the batch project's
    // counterpart once and the private ticket under it.
    assert_eq!(boards.created_on(PUBLIC_PROJECT).len(), 2, "{creates:?}");
    assert_eq!(boards.created_on(PRIVATE_PROJECT).len(), 2, "{creates:?}");
    assert_eq!(
        titled(BATCH),
        1,
        "the counterpart is created once: {creates:?}"
    );
    let comments = boards.comments_sent();
    assert_eq!(
        comments
            .iter()
            .map(|(on, _)| on.as_str())
            .collect::<Vec<_>>(),
        [OLDER],
        "{comments:?}"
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
}

#[test]
fn check_screens_writes_whose_bodies_hold_no_reference_with_no_board_request() {
    let mut boards = configured(BATCH, &[TERM], AUTHORED);
    let leaky = staged(&mut boards);
    let (printed, stderr) = boards.unread("check", &["check", "--batch", BATCH], 1);
    refuses_both(&printed, &stderr);
    rewrite(&mut boards, leaky);
    let (checked, _) = boards.unread("check", &["check", "--batch", BATCH], 0);
    assert_eq!(checked["sound"], true, "{checked}");
}

#[test]
fn check_reads_what_the_copy_itself_reads() {
    let mut boards = boards(BATCH, &[TERM]);
    let clean = boards.world.draft_in(
        BATCH,
        PUBLIC,
        "the zoom slider skips its middle step",
        &["src/zoom.rs"],
        "Seen.\n",
    );
    boards
        .world
        .ok("prepare", &["prepare", "--batch", BATCH], "");
    boards.stage(
        BATCH,
        &Ticket::new(
            "zoom-skips-middle-step",
            "the zoom slider skips its middle step",
            &[&clean],
        ),
    );
    boards.world.answer(
        BATCH,
        &[answer(
            &clean,
            "root-cause",
            "filed",
            &["zoom-skips-middle-step"],
            "Verified.",
        )],
    );
    let (checked, _, read) = boards.sending("check", &["check", "--batch", BATCH], 0);
    assert_eq!(checked["sound"], true, "{checked}");
    let checked_reads = private_locations(&read);
    assert!(
        !checked_reads.is_empty(),
        "the shipped body may address an item: {read:?}"
    );
    assert_eq!(
        checked_reads.len(),
        read.len(),
        "check read nothing else: {read:?}"
    );

    // The real copy of that ticket, made alone — no screen before it — reads the private board
    // with the same requests as `check`, as many times.
    let state: Value = serde_json::from_str(
        &std::fs::read_to_string(boards.world.work().join(format!("state/{BATCH}.json")))
            .expect("the batch state"),
    )
    .expect("JSON");
    let item = state["tickets"]["zoom-skips-middle-step"]
        .as_str()
        .expect("check wrote the ticket to the drafts source");
    let before = boards.requests();
    let copied = copy_alone(&boards.world, item);
    assert!(
        copied.len() == 1 && copied[0].starts_with("Created"),
        "the copy landed: {copied:?}"
    );
    let sent: Vec<(String, Value)> = boards.github.charged()[before..]
        .iter()
        .map(|one| (one.document.clone(), one.variables.clone()))
        .collect();
    assert_eq!(private_locations(&sent), checked_reads, "{sent:?}");
    assert_eq!(boards.created_on(PUBLIC_PROJECT).len(), 1);
}
