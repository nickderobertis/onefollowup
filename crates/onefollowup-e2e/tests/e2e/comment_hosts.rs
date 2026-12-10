//! What this host's comment pass leaves alone on a shared GitHub Projects board, read and
//! written through onetaskgraph's real GitHub Projects source at the loopback GitHub.
//!
//! A ticket whose Host field names a second host, commented on by people, is never selected,
//! launched, replied to or written. A ticket filed before this clone answered comments — its
//! record naming the host and its owning runs, and no receipt, batch state or drafts-source
//! ticket here — that a person edits between the gathering and the settle has the agent's
//! change withheld into `pending.json`, the person's text intact. And a ticket whose Host field
//! a person moves to another host between the gathering and the settle gets no write from that
//! settle: withheld, naming it reassigned away.
//!
//! An evidence comment this host's publish posts on a second host's ticket hands it none of
//! that ticket's comments: the comment pass still neither selects, replies to nor writes it.

use serde_json::Value;

use crate::answering::pending;
use crate::comment_boards::{
    CONFIG, FIX, OTHER_HOST, THIS_HOST, ago, board, commented, mark, names, pass, replies,
    selected, ticket, world,
};
use crate::evidence_hosts::{self, Hold, ISSUE, ITEM, Q};
use crate::loopback_github::LoopbackGitHub;

const A: &str = "nightly-2026-11-01";

/// The settle's withheld entry for `item`.
fn withheld<'a>(entries: &'a [Value], item: &str) -> &'a Value {
    entries
        .iter()
        .find(|entry| entry["item"] == item)
        .unwrap_or_else(|| panic!("{item} is withheld: {entries:?}"))
}

#[test]
fn a_second_hosts_commented_ticket_is_never_selected_launched_replied_to_or_written() {
    let mut own = ticket(1, "export-drops-unicode", THIS_HOST, &[A], ago(900));
    let answered = commented(&mut own, "alice", ago(60), "Is this still happening?");
    let mut theirs = ticket(
        2,
        "layout-save-reads-size-twice",
        OTHER_HOST,
        &["nightly-2026-11-02"],
        ago(900),
    );
    commented(&mut theirs, "bob", ago(50), "Which layouts does this hit?");
    commented(
        &mut theirs,
        "carol",
        ago(40),
        "Every layout with a sidebar.",
    );
    let github = LoopbackGitHub::commenting(board(vec![own, theirs]));
    let (mut world, _state) = world(&github, CONFIG);
    mark(&world, ago(120));

    let (gathered, settled, launched) = pass(&mut world, &github, &[], |_| {});

    assert!(!names(&gathered, "I_2"), "never selected: {gathered}");
    assert_eq!(selected(&gathered, A), [answered.as_str()], "{gathered}");
    assert_eq!(
        launched
            .iter()
            .map(|(batch, _)| batch.as_str())
            .collect::<Vec<_>>(),
        [A],
        "never launched"
    );
    for (_, feedback) in &launched {
        let text = std::fs::read_to_string(feedback).expect("the feedback file");
        assert!(!text.contains("followups:I_2"), "never quoted: {text}");
    }
    assert!(!names(&settled, "I_2"), "{settled}");
    let ledger = github.ledger();
    assert_eq!(replies(&ledger, "I_1", &answered), 1);
    assert!(
        ledger.writes.iter().all(|write| write.issue != "I_2"),
        "never replied to or written: {:?}",
        ledger.writes
    );
}

#[test]
fn a_pre_adoption_ticket_a_person_edits_before_the_settle_keeps_their_text() {
    let mut own = ticket(1, "export-drops-unicode", THIS_HOST, &[A], ago(900));
    let comment = commented(&mut own, "alice", ago(60), "Is this still happening?");
    let github = LoopbackGitHub::commenting(board(vec![own]));
    let (mut world, _state) = world(&github, CONFIG);
    mark(&world, ago(120));
    assert!(
        !world.work().join(format!("receipts/{A}.jsonl")).exists()
            && !world.work().join(format!("tasks/{A}")).exists(),
        "no receipt, batch state or ticket of the batch is on this host"
    );

    let person = "A person's note: seen on every save since 2.3.";
    let (gathered, settled, _) = pass(
        &mut world,
        &github,
        &["followups:I_1".to_owned()],
        |github| {
            github.edit_ledger(|ledger| {
                let item = ledger.item_mut("I_1");
                item.body = item.body.replacen(
                    "## Evidence\n\n",
                    &format!("## Evidence\n\n{person}\n\n"),
                    1,
                );
                item.updated_at = chrono::Utc::now();
            });
        },
    );

    assert_eq!(selected(&gathered, A), [comment.as_str()], "{gathered}");
    assert_eq!(settled["settled"][0]["verified"], 1, "{settled}");
    assert_eq!(settled["settled"][0]["writes"], 0, "{settled}");
    assert_eq!(settled["settled"][0]["pending"], 1, "{settled}");
    let entries = pending(&world);
    let entry = withheld(&entries, "followups:I_1");
    assert_eq!(entry["write"], "ticket-copy", "{entry}");
    assert!(
        entry["intended"]["content"]
            .as_str()
            .is_some_and(|content| content.contains("before the indicator shows")),
        "the agent's change is held: {entry}"
    );
    let ledger = github.ledger();
    let item = ledger.item("I_1");
    assert!(item.visible().contains(person), "{}", item.body);
    assert!(item.visible().contains(FIX), "{}", item.body);
    assert!(
        ledger.writes_to("I_1").is_empty(),
        "nothing is written over the person's edit: {:?}",
        ledger.writes_to("I_1")
    );
    assert_eq!(replies(&ledger, "I_1", &comment), 1);
}

#[test]
fn a_ticket_reassigned_away_before_the_settle_gets_no_write_from_it() {
    let mut own = ticket(1, "export-drops-unicode", THIS_HOST, &[A], ago(900));
    let comment = commented(&mut own, "alice", ago(60), "Is this still happening?");
    let github = LoopbackGitHub::commenting(board(vec![own]));
    let (mut world, _state) = world(&github, CONFIG);
    mark(&world, ago(120));

    let (gathered, settled, _) = pass(
        &mut world,
        &github,
        &["followups:I_1".to_owned()],
        |github| {
            github.edit_ledger(|ledger| {
                ledger.item_mut("I_1").host = Some(OTHER_HOST.to_owned());
            });
        },
    );

    assert_eq!(selected(&gathered, A), [comment.as_str()], "{gathered}");
    assert_eq!(settled["settled"][0]["writes"], 0, "{settled}");
    let entries = pending(&world);
    let entry = withheld(&entries, "followups:I_1");
    assert!(
        entry["error"]
            .as_str()
            .is_some_and(|error| error.contains("reassigned away")),
        "{entry}"
    );
    let ledger = github.ledger();
    assert!(
        ledger.writes_to("I_1").is_empty(),
        "the settle writes nothing to a ticket another host now owns: {:?}",
        ledger.writes_to("I_1")
    );
    assert_eq!(ledger.item("I_1").host.as_deref(), Some(OTHER_HOST));
    assert!(ledger.item("I_1").visible().contains(FIX));
}

#[test]
fn an_evidence_comment_on_a_second_hosts_ticket_hands_this_hosts_comment_pass_nothing_there() {
    let (github, mut world, _state, _) = evidence_hosts::filed();
    Hold::ReassignedAway.apply(&github);
    evidence_hosts::recurred(&mut world, false);
    let published = world.ok("publish", &["publish", "--batch", Q], "");
    assert_eq!(
        evidence_hosts::outcomes(&published),
        [("comment".to_owned(), "written".to_owned())],
        "{published}"
    );
    let asked = github.edit_ledger(|ledger| {
        commented(
            ledger.item_mut(ISSUE),
            "bob",
            ago(1),
            "Does this still happen after 2.4?",
        )
    });
    let from = github.ledger().writes.len();

    let (gathered, settled, launched) = pass(&mut world, &github, &[ITEM.to_owned()], |_| {});

    assert!(!names(&gathered, ISSUE), "never selected: {gathered}");
    assert!(launched.is_empty(), "nothing is launched: {launched:?}");
    assert!(!names(&settled, ISSUE), "{settled}");
    let ledger = github.ledger();
    assert_eq!(replies(&ledger, ISSUE, &asked), 0);
    assert_eq!(
        evidence_hosts::written_since(&ledger, from),
        Vec::<String>::new(),
        "the second host's ticket gets no reply or write from this host's pass"
    );
    assert_eq!(evidence_hosts::marked(&ledger, Q), 1);
}
