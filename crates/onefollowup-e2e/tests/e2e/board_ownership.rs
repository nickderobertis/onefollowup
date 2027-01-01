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
//!
//! `publish` asks the same of the handful of tickets it writes, by reading them: it lists no
//! board. A re-copy, a re-estimate, an assignee and a withdrawal reach a ticket whose Host field
//! names this host, carrying the Owning runs a person edited there; each is withheld from a
//! ticket that moved to another host, came under takeover or went from the board after `prepare`
//! read it, while the evidence comment beside it still lands, and is sent once the ticket is
//! this host's again.

use serde_json::{Value, json};

use crate::comment_boards::{
    CONFIG, FIX, OTHER_HOST, THIS_HOST, ago, board, commented, mark, names, pass, replies,
    selected, ticket, world,
};
use crate::evidence_hosts::{self, Hold, ISSUE, ITEM, P, Q};
use crate::loopback_boards::name_of;
use crate::loopback_github::{Faults, LoopbackGitHub};
use crate::world::World;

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

/// Publish `batch`, and hold that it read the board's fields of the tickets it writes, never a
/// listing of the board: answers what it printed.
fn published(github: &LoopbackGitHub, world: &mut World, batch: &str) -> Value {
    let from = github.received().len();
    let printed = world.ok("publish", &["publish", "--batch", batch], "");
    let sent: Vec<String> = github.received()[from..]
        .iter()
        .map(|one| name_of(&one.document))
        .collect();
    assert!(
        !sent
            .iter()
            .any(|one| ["FIELD_ITEMS", "OPEN_ITEMS", "BOARD"].contains(&one.as_str())),
        "publish lists no board: {sent:?}"
    );
    assert!(
        !printed["store_operations"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|one| one["op"] == "list"),
        "{printed}"
    );
    printed
}

/// The outcome of `op` on the ticket `printed` records.
fn outcome_of(printed: &Value, op: &str) -> Option<String> {
    evidence_hosts::outcomes(printed)
        .into_iter()
        .find(|(one, _)| one == op)
        .map(|(_, outcome)| outcome)
}

#[test]
fn every_write_to_this_hosts_ticket_lands_carrying_a_persons_owning_runs_and_lists_no_board() {
    let (github, mut world, _state, draft) = evidence_hosts::filed();
    // Before each publish a person adds one more batch to the Owning runs field.
    let mut runs = vec![P.to_owned()];
    let mut edit = |batch: &str| -> Value {
        runs.push(batch.to_owned());
        let text = runs.join("\n");
        github.edit_ledger(|ledger| ledger.item_mut(ISSUE).runs = Some(text));
        json!(runs)
    };

    evidence_hosts::redispatched(&mut world, &draft, false);
    let held = edit("nightly-2026-11-02");
    let printed = published(&github, &mut world, P);
    assert_eq!(
        outcome_of(&printed, "copy").as_deref(),
        Some("updated"),
        "{printed}"
    );
    assert_eq!(github.ledger().item(ISSUE).record()["owning_runs"], held);
    world.ok("settle", &["settle", "--batch", P], "");

    evidence_hosts::assigning(&world);
    evidence_hosts::recurred(&mut world, true);
    let held = edit("nightly-2026-11-03");
    let printed = published(&github, &mut world, Q);
    for op in ["re-estimate", "assign", "comment"] {
        assert_eq!(
            outcome_of(&printed, op).as_deref(),
            Some("written"),
            "{op}: {printed}"
        );
    }
    let ledger = github.ledger();
    assert_eq!(ledger.item(ISSUE).record()["owning_runs"], held);
    assert_eq!(ledger.assigned, [(ISSUE.to_owned(), "alice".to_owned())]);
    world.ok("settle", &["settle", "--batch", Q], "");

    evidence_hosts::redispatched(&mut world, &draft, true);
    let held = edit("nightly-2026-11-04");
    let printed = published(&github, &mut world, P);
    assert_eq!(
        outcome_of(&printed, "copy").as_deref(),
        Some("updated"),
        "{printed}"
    );
    let ledger = github.ledger();
    let item = ledger.item(ISSUE);
    assert_eq!(item.record()["owning_runs"], held);
    assert_eq!(item.status, "Cancelled", "withdrawn with its status");
}

/// A write of an existing ticket `publish` sends: its batch and how it is receipted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Write {
    ReCopy,
    Withdrawal,
    ReEstimateAndAssignee,
}

impl Write {
    /// Stage and check it, the ticket this host's.
    fn stage(self, world: &mut World, draft: &str) {
        match self {
            Self::ReCopy => evidence_hosts::redispatched(world, draft, false),
            Self::Withdrawal => evidence_hosts::redispatched(world, draft, true),
            Self::ReEstimateAndAssignee => {
                evidence_hosts::assigning(world);
                evidence_hosts::recurred(world, true);
            }
        }
    }

    fn batch(self) -> &'static str {
        match self {
            Self::ReCopy | Self::Withdrawal => P,
            Self::ReEstimateAndAssignee => Q,
        }
    }

    fn op(self) -> &'static str {
        match self {
            Self::ReCopy | Self::Withdrawal => "copy",
            Self::ReEstimateAndAssignee => "re-estimate",
        }
    }
}

const WRITES: [Write; 3] = [
    Write::ReCopy,
    Write::Withdrawal,
    Write::ReEstimateAndAssignee,
];

#[test]
fn a_ticket_moved_away_after_prepare_read_it_is_written_by_no_path_until_it_is_this_hosts_again() {
    for hold in [Hold::ReassignedAway, Hold::AwaitingTakeover] {
        for write in WRITES {
            let (github, mut world, _state, draft) = evidence_hosts::filed();
            write.stage(&mut world, &draft);
            let before = github.ledger().item(ISSUE).clone();
            hold.apply(&github);

            let from = github.ledger().writes.len();
            let printed = published(&github, &mut world, write.batch());
            assert_eq!(
                outcome_of(&printed, write.op()).as_deref(),
                Some(hold.kind()),
                "{hold:?} {write:?}: {printed}"
            );
            assert_eq!(
                outcome_of(&printed, "assign"),
                None,
                "{hold:?} {write:?}: {printed}"
            );
            let withheld = evidence_hosts::withheld(&world, write.batch());
            assert!(
                withheld.len() == 1 && withheld[0].1.starts_with(&format!("{}: ", hold.kind())),
                "{hold:?} {write:?}: {withheld:?}"
            );
            // Only the evidence comment, where the batch stages one, reaches the ticket.
            let wanted: &[&str] = if write == Write::ReEstimateAndAssignee {
                &["comment"]
            } else {
                &[]
            };
            assert_eq!(
                evidence_hosts::written_since(&github.ledger(), from),
                wanted,
                "{hold:?} {write:?}"
            );

            // A person gives the ticket back: the next publish sends what was withheld.
            github.edit_ledger(|ledger| {
                let item = ledger.item_mut(ISSUE);
                item.host.clone_from(&before.host);
                item.body.clone_from(&before.body);
            });
            let printed = published(&github, &mut world, write.batch());
            assert!(
                outcome_of(&printed, write.op())
                    .is_some_and(|outcome| ["updated", "written"].contains(&outcome.as_str())),
                "{hold:?} {write:?}: {printed}"
            );
            assert_eq!(
                evidence_hosts::withheld(&world, write.batch()),
                Vec::<(String, String)>::new(),
                "{hold:?} {write:?}"
            );
        }
    }
}

#[test]
fn a_ticket_gone_from_the_board_after_prepare_read_it_is_written_by_no_path() {
    for write in WRITES {
        let (github, mut world, _state, draft) = evidence_hosts::filed();
        write.stage(&mut world, &draft);
        github.edit_ledger(|ledger| ledger.items.retain(|item| item.id != ISSUE));
        let from = github.ledger().writes.len();
        let printed = published(&github, &mut world, write.batch());
        assert_eq!(
            outcome_of(&printed, write.op()).as_deref(),
            Some("reassigned-away"),
            "{write:?}: {printed}"
        );
        let withheld = evidence_hosts::withheld(&world, write.batch());
        assert!(
            withheld
                .iter()
                .any(|(_, error)| error.contains(&format!("{ITEM} is reassigned away: it is gone"))),
            "{write:?}: {withheld:?}"
        );
        assert_eq!(
            evidence_hosts::written_since(&github.ledger(), from),
            Vec::<String>::new(),
            "{write:?}"
        );
    }
}

#[test]
fn a_ticket_whose_board_fields_cannot_be_read_is_written_nothing_until_they_can() {
    for write in [Write::ReCopy, Write::Withdrawal] {
        let (github, mut world, _state, draft) = evidence_hosts::filed();
        write.stage(&mut world, &draft);
        let from = github.ledger().writes.len();
        github.set_faults(Faults {
            refuse_reads: true,
            ..Faults::default()
        });
        let printed = published(&github, &mut world, write.batch());
        assert_eq!(
            outcome_of(&printed, write.op()).as_deref(),
            Some("store-refused"),
            "{write:?}: {printed}"
        );
        assert!(
            printed.to_string().contains(&format!(
                "reading the Host field of {ITEM} failed, so nothing was written to it"
            )),
            "{write:?}: {printed}"
        );
        assert_eq!(
            evidence_hosts::written_since(&github.ledger(), from),
            Vec::<String>::new(),
            "{write:?}"
        );

        github.set_faults(Faults::default());
        let printed = published(&github, &mut world, write.batch());
        assert_eq!(
            outcome_of(&printed, write.op()).as_deref(),
            Some("updated"),
            "{write:?}: the next publish sends it: {printed}"
        );
    }
}
