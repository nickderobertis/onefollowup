//! Who owns a ticket is the board's to say, read through onetaskgraph's real GitHub Projects
//! source at the loopback GitHub: the `Host` field names the host that answers and writes it,
//! and the last line of the `Owning runs` field the batch that answers its comments, whatever
//! the ticket record in the issue body says and whatever this clone holds of it.
//!
//! A ticket a person reassigned to this host, its record still naming another, is listed by
//! this host's pass — its older comments, behind the watermark, read whole — answered by the
//! field's last batch, and its record then carries the board's fields; a pass of the host its
//! record names neither lists it nor writes it. A ticket whose Owning runs field a person
//! edited is answered by the batch they named, and its record takes their value while the field
//! keeps their text. A field shortened past its limit that disagrees with the record names its
//! comment unanswered rather than guess an owner.

use serde_json::{Value, json};

use crate::comment_boards::{
    CONFIG, FIX, OTHER_HOST, THIS_HOST, ago, board, commented, mark, names, pass, replies,
    selected, ticket, world,
};
use crate::loopback_github::LoopbackGitHub;

const A: &str = "nightly-2026-11-01";
const B: &str = "nightly-2026-11-05";

/// The configuration of the host the reassigned ticket's record names.
const OTHER_CONFIG: &str = "host_label: build-host-2\n";

/// A board holding, as issue `I_1`, a ticket batch `A` of `OTHER_HOST` filed whose Host field a
/// person changed to this host and whose Owning runs field they extended with `B`, carrying
/// three comments from before this host's watermark; and, as `I_2`, this host's own ticket of
/// `A`, uncommented. Answers the board and the three comments' ids.
fn reassigned() -> (crate::loopback_comments::Ledger, Vec<String>) {
    let mut moved = ticket(1, "export-drops-unicode", OTHER_HOST, &[A], ago(900));
    moved.host = Some(THIS_HOST.to_owned());
    moved.runs = Some(format!("{A}\n{B}"));
    let comments = vec![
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
        commented(
            &mut moved,
            "carol",
            ago(280),
            "Seen again after the 2.3 release.",
        ),
    ];
    let own = ticket(2, "layout-save-reads-size-twice", THIS_HOST, &[A], ago(900));
    (board(vec![moved, own]), comments)
}

#[test]
fn a_ticket_reassigned_here_is_answered_by_its_owning_runs_field_and_takes_its_board_fields() {
    let (ledger, comments) = reassigned();
    let github = LoopbackGitHub::commenting(ledger);
    let (mut world, _state) = world(&github, CONFIG);
    mark(&world, ago(120));

    let (gathered, settled, launched) = pass(&mut world, &github, &[], |_| {});

    assert_eq!(
        gathered["takeovers"],
        json!(["followups:I_1"]),
        "the reassigned ticket is listed as taken over: {gathered}"
    );
    assert_eq!(
        selected(&gathered, B),
        comments,
        "every older comment, behind the watermark, is selected for the field's last batch: {gathered}"
    );
    assert_eq!(gathered["selection"][A], Value::Null, "{gathered}");
    assert_eq!(
        launched
            .iter()
            .map(|(batch, _)| batch.as_str())
            .collect::<Vec<_>>(),
        [B]
    );
    let verified: Vec<(&str, i64)> = settled["settled"]
        .as_array()
        .expect("settled")
        .iter()
        .map(|one| {
            (
                one["batch"].as_str().expect("a batch"),
                one["verified"].as_i64().unwrap_or(0),
            )
        })
        .collect();
    assert_eq!(verified, [(B, 3)], "{settled}");
    assert_eq!(settled["unanswered"], json!([]), "{settled}");

    let ledger = github.ledger();
    for comment in &comments {
        assert_eq!(
            replies(&ledger, "I_1", comment),
            1,
            "{comment} has one reply"
        );
    }
    let record = ledger.item("I_1").record();
    assert_eq!(
        (record["host"].clone(), record["owning_runs"].clone()),
        (json!(THIS_HOST), json!([A, B])),
        "the stored record carries the board's Host and Owning runs: {record}"
    );
    assert_eq!(ledger.item("I_1").host.as_deref(), Some(THIS_HOST));
    assert_eq!(
        ledger.item("I_1").runs.as_deref(),
        Some(format!("{A}\n{B}").as_str())
    );
    assert!(
        ledger.writes_to("I_2").is_empty(),
        "the uncommented ticket is not written: {:?}",
        ledger.writes_to("I_2")
    );
}

#[test]
fn the_host_a_reassigned_tickets_record_names_neither_lists_nor_writes_it() {
    let (ledger, _) = reassigned();
    let github = LoopbackGitHub::commenting(ledger);
    let (mut world, _state) = world(&github, OTHER_CONFIG);
    mark(&world, ago(120));

    let (gathered, settled, launched) = pass(&mut world, &github, &[], |_| {});

    assert!(
        !names(&gathered, "I_1"),
        "a ticket whose Host field names another host is no item of this pass: {gathered}"
    );
    assert_eq!(gathered["selection"], json!({}), "{gathered}");
    assert!(launched.is_empty(), "nothing is launched: {launched:?}");
    assert!(!names(&settled, "I_1"), "{settled}");
    let ledger = github.ledger();
    assert!(
        ledger.writes.is_empty(),
        "the record's host writes nothing to the board: {:?}",
        ledger.writes
    );
}

#[test]
fn an_owning_runs_field_a_person_edited_answers_its_comments_and_keeps_their_text() {
    let mut edited = ticket(1, "export-drops-unicode", THIS_HOST, &[A], ago(900));
    edited.runs = Some(format!("{A}\n{B}"));
    let comment = commented(&mut edited, "alice", ago(60), "Is this still happening?");
    let github = LoopbackGitHub::commenting(board(vec![edited]));
    let (mut world, _state) = world(&github, CONFIG);
    mark(&world, ago(120));

    let (gathered, settled, _) = pass(&mut world, &github, &["followups:I_1".to_owned()], |_| {});

    assert_eq!(selected(&gathered, B), [comment.as_str()], "{gathered}");
    assert_eq!(settled["settled"][0]["verified"], 1, "{settled}");
    assert_eq!(settled["settled"][0]["writes"], 1, "{settled}");
    let ledger = github.ledger();
    assert_eq!(replies(&ledger, "I_1", &comment), 1);
    let item = ledger.item("I_1");
    assert!(
        item.visible().contains("before the indicator shows"),
        "the agent's ticket change is written: {}",
        item.body
    );
    assert_eq!(
        item.record()["owning_runs"],
        json!([A, B]),
        "the record takes the person's Owning runs: {}",
        item.record()
    );
    assert_eq!(
        item.runs.as_deref(),
        Some(format!("{A}\n{B}").as_str()),
        "the field keeps the person's text"
    );
    assert!(
        ledger
            .writes_to("I_1")
            .iter()
            .all(|write| write.what != "Owning runs" && write.what != "Host"),
        "no write sends a field: {:?}",
        ledger.writes_to("I_1")
    );
    assert!(!item.visible().contains(FIX), "{}", item.body);
}

#[test]
fn a_shortened_owning_runs_field_is_owned_only_where_the_record_agrees() {
    let runs = ["nightly-2026-10-01", A, B];
    let mut agreeing = ticket(1, "export-drops-unicode", THIS_HOST, &runs, ago(900));
    agreeing.runs =
        Some("nightly-2026-10-01\n\u{2026} 2 more lines in this item's metadata".to_owned());
    let answered = commented(&mut agreeing, "alice", ago(60), "Is this still happening?");
    let mut disagreeing = ticket(
        2,
        "layout-save-reads-size-twice",
        THIS_HOST,
        &runs,
        ago(900),
    );
    disagreeing.runs =
        Some("nightly-2026-09-01\n\u{2026} 2 more lines in this item's metadata".to_owned());
    let unowned = commented(
        &mut disagreeing,
        "bob",
        ago(50),
        "Which layouts does this hit?",
    );
    let github = LoopbackGitHub::commenting(board(vec![agreeing, disagreeing]));
    let (mut world, _state) = world(&github, CONFIG);
    mark(&world, ago(120));

    let (gathered, settled, _) = pass(&mut world, &github, &[], |_| {});

    assert_eq!(
        selected(&gathered, B),
        [answered.as_str()],
        "the field the record begins with is owned by the record's last batch: {gathered}"
    );
    let unanswered = gathered["unanswered"].as_array().expect("unanswered");
    assert_eq!(unanswered.len(), 1, "{gathered}");
    assert_eq!(unanswered[0]["item"], "followups:I_2", "{gathered}");
    assert_eq!(unanswered[0]["comment"], unowned.as_str(), "{gathered}");
    assert_eq!(
        unanswered[0]["reason"], "Owning runs field shortened and disagrees with the record",
        "{gathered}"
    );
    assert!(
        settled["unanswered"]
            .as_array()
            .expect("unanswered")
            .iter()
            .any(|one| one["comment"] == unowned.as_str()),
        "the settle names it unanswered too: {settled}"
    );
    let ledger = github.ledger();
    assert_eq!(replies(&ledger, "I_1", &answered), 1);
    assert_eq!(replies(&ledger, "I_2", &unowned), 0);
    assert!(
        ledger.writes_to("I_2").is_empty(),
        "{:?}",
        ledger.writes_to("I_2")
    );
}
