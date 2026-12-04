//! A reassignment the board's field index has not caught up on, through onetaskgraph's real
//! GitHub Projects source at the loopback GitHub: a person moved a ticket's Host field to this
//! host, but the field filter still answers the Host it held before, and the `no:host` bucket
//! does not hold it either.
//!
//! The ordinary pass that runs meanwhile cannot see the ticket: it names nothing about it,
//! records nothing of it, and still answers the other comments it lists and moves the
//! watermark past them. The next ordinary pass — no `--since` — finds it once the filter does,
//! lists it as taken over, and reads its whole history: each of its older comments, from
//! before the watermark, is answered by a verified reply or named unanswered, none skipped.

use serde_json::{Value, json};

use crate::answering::watermark;
use crate::comment_boards::{
    CONFIG, OTHER_HOST, THIS_HOST, ago, board, commented, mark, names, pass, replies, selected,
    ticket, world,
};
use crate::loopback_github::LoopbackGitHub;

const A: &str = "nightly-2026-11-01";

#[test]
fn a_reassignment_the_field_index_lags_is_taken_over_on_the_next_ordinary_pass() {
    let mut moved = ticket(1, "export-drops-unicode", OTHER_HOST, &[A], ago(900));
    let older = vec![
        commented(
            &mut moved,
            "alice",
            ago(300),
            "Does this drop every non-ASCII character?",
        ),
        commented(
            &mut moved,
            "bob",
            ago(290),
            "It drops emoji for me, not accents.",
        ),
    ];
    let own = ticket(2, "layout-save-reads-size-twice", THIS_HOST, &[A], ago(900));
    let github = LoopbackGitHub::commenting(board(vec![moved, own]));
    let (mut world, _state) = world(&github, CONFIG);
    mark(&world, ago(120));
    let before = watermark(&world, "followups").expect("the watermark")["since"].clone();

    // A person reassigns the ticket here; the field index still holds its previous Host. A
    // person comments on this host's own ticket meanwhile.
    let mut fresh = String::new();
    github.edit_ledger(|ledger| {
        let item = ledger.item_mut("I_1");
        item.host = Some(THIS_HOST.to_owned());
        item.indexed_host = Some(Some(OTHER_HOST.to_owned()));
        fresh = commented(
            ledger.item_mut("I_2"),
            "carol",
            ago(30),
            "Which layouts does this hit?",
        );
    });

    let (gathered, settled, _) = pass(&mut world, &github, &[], |_| {});
    assert!(
        !names(&gathered, "I_1"),
        "the pass names nothing about a ticket its listing cannot see: {gathered}"
    );
    assert!(gathered["takeovers"].is_null(), "{gathered}");
    let snapshot = std::fs::read_to_string(
        std::path::Path::new(gathered["snapshot"].as_str().expect("a snapshot"))
            .join("snapshot.json"),
    )
    .expect("the snapshot record");
    assert!(
        !snapshot.contains("followups:I_1"),
        "and records nothing of it: {snapshot}"
    );
    assert_eq!(selected(&gathered, A), [fresh.as_str()], "{gathered}");
    assert_eq!(settled["settled"][0]["verified"], 1, "{settled}");
    assert!(!names(&settled, "I_1"), "{settled}");
    let moved_to = watermark(&world, "followups").expect("the watermark")["since"].clone();
    assert!(
        moved_to.as_str() > before.as_str(),
        "the watermark still moves past the comment it answered: {before} -> {moved_to}"
    );
    let ledger = github.ledger();
    assert_eq!(replies(&ledger, "I_2", &fresh), 1);
    assert!(
        ledger.writes.iter().all(|write| write.issue != "I_1"),
        "nothing is written to the ticket it cannot see: {:?}",
        ledger.writes
    );

    // The field index catches up.
    github.edit_ledger(|ledger| ledger.item_mut("I_1").indexed_host = None);
    let (gathered, settled, _) = pass(&mut world, &github, &[], |_| {});
    assert_eq!(
        gathered["takeovers"],
        json!(["followups:I_1"]),
        "the next ordinary pass lists it as taken over: {gathered}"
    );
    let unanswered: Vec<&Value> = gathered["unanswered"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    for comment in &older {
        let chosen = selected(&gathered, A).contains(comment);
        let named = unanswered
            .iter()
            .any(|one| one["comment"] == comment.as_str());
        assert!(
            chosen != named,
            "{comment}, from before the watermark, is answered or named unanswered: {gathered}"
        );
    }
    assert_eq!(
        selected(&gathered, A),
        older,
        "its Owning runs field's last batch answers its whole history: {gathered}"
    );
    assert_eq!(settled["settled"][0]["verified"], 2, "{settled}");
    assert_eq!(settled["unanswered"], json!([]), "{settled}");
    let ledger = github.ledger();
    for comment in &older {
        assert_eq!(
            replies(&ledger, "I_1", comment),
            1,
            "{comment} has one reply"
        );
    }
    assert_eq!(
        ledger.item("I_1").record()["host"],
        THIS_HOST,
        "the takeover ends with the record naming this host"
    );
}
