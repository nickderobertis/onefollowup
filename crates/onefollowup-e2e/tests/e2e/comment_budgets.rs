//! The workloads the comment pass's two budgets measure, each recorded as the budget's
//! telemetry; the comparison with the threshold is onebudgetspec's.
//!
//! - `comment-pass-graphql-points`: the GitHub points one realistic comment pass spends, the
//!   built binary over onetaskgraph's real GitHub Projects source at the loopback GitHub
//!   (`loopback_comments`), each request at its published price, which the loopback reports
//!   back as the request's `actualCost`. The board: 2,000 tickets of 3 hosts, 600 of them open,
//!   200 open ones this host's by their Host field, every ticket's Host and Owning runs fields
//!   projecting its record. On it, 40 people's comments on 20 of this host's tickets owned by 6
//!   batches — 2 of them filed before this clone answered comments, none with a local record — 2
//!   of those tickets' Owning runs fields edited by a person, 2 others reassigned here from a
//!   second host by their Host field, each carrying 3 of the comments from before the watermark,
//!   and 20 of the second host's tickets commented on since it. Gathered once at a page size of 100, answered by one
//!   dispatch per owning batch, 10 tickets changed by the answers, settled once: every request
//!   from `comments gather` to `comments settle`, the detail giving each store operation's
//!   items, requests and points.
//! - `ticket-lifecycle-store-operations`: one ticket filed by one batch, re-copied by a
//!   re-dispatch of that batch, and answered once by a comment pass whose answer withdraws it,
//!   on a destination holding 60 other items — every destination operation of its whole life,
//!   the local drafts source excluded.
//!
//! Neither counts the reply writes the answering agents make, one per comment answered.

use crate::answering::{
    DESTINATION, account, comment, item_text, launches, post_reply, quoted, replies_to, response,
    withdraw_ticket,
};
use crate::comment_boards::{
    CONFIG, OTHER_HOST, THIS_HOST, ago, board, commented, dispatch, mark, ticket, world,
};
use crate::journey::front;
use crate::loopback_comments::Item;
use crate::loopback_github::{Charged, LoopbackGitHub};
use crate::telemetry;
use crate::world::{Ticket, World, answer};

/// The comment pass's budget.
pub const PASS: &str = "comment-pass-graphql-points";
/// One ticket's whole life's budget.
pub const LIFECYCLE: &str = "ticket-lifecycle-store-operations";

/// The host that holds the rest of the board.
const THIRD_HOST: &str = "build-host-3";

/// The six batches owning this host's tickets; the last two filed before this clone answered
/// comments.
const BATCHES: [&str; 6] = [
    "nightly-2026-11-01",
    "nightly-2026-11-02",
    "nightly-2026-11-03",
    "nightly-2026-11-04",
    "nightly-2026-10-20",
    "nightly-2026-10-21",
];

/// Each destination operation kept, as the detail names it.
fn detail(world: &World) -> String {
    world
        .destination_operations()
        .iter()
        .map(|(phase, op, source, items)| format!("{phase}: {op} on {source} ({items} items)"))
        .collect::<Vec<_>>()
        .join("; ")
}

/// The pass's board: `(board, this host's commented issues with the batch owning each, the
/// reassigned issues)`. This host's 200 open tickets by their Host field are every third of the
/// first 600; the first 20 carry 40 comments: 16 carry 2 each, the 2 whose Owning runs field a
/// person extended 1 each, and the 2 reassigned here 3 each from before the watermark.
fn pass_board() -> (Vec<Item>, Vec<(String, String)>, Vec<String>) {
    let hosts = [THIS_HOST, OTHER_HOST, THIRD_HOST];
    let mut items = Vec::new();
    let mut ours = 0;
    let mut theirs_commented = 0;
    let mut commented_ours: Vec<(String, String)> = Vec::new();
    let mut reassigned: Vec<String> = Vec::new();
    // Which batch owns each of this host's first 20 open tickets: 4, 4, 3, 3, 3, 3.
    let owner_of = |at: usize| match at {
        0..4 => 0,
        4..8 => 1,
        8..11 => 2,
        11..14 => 3,
        14..17 => 4,
        _ => 5,
    };
    for at in 0..2000_u64 {
        let host = hosts[(at % 3) as usize];
        let open = at < 600;
        let number = at + 1;
        let cause = format!("cause-{number}");
        if host == THIS_HOST && open {
            let batch = BATCHES[if ours < 20 { owner_of(ours) } else { ours % 6 }];
            let mut item = ticket(number, &cause, host, &[batch], ago(2000));
            if ours < 20 {
                let mut owner = batch.to_owned();
                match ours {
                    // Two Owning runs fields a person extended with another batch of this host.
                    16 | 17 => {
                        owner = BATCHES[ours - 16].to_owned();
                        item.runs = Some(format!("{batch}\n{owner}"));
                        commented(
                            &mut item,
                            &format!("person-{ours}-0"),
                            ago(100 - i64::try_from(ours * 2).unwrap_or(0)),
                            "Is this still seen after the last release?",
                        );
                    }
                    // Two the second host had taken, reassigned here by a person who named
                    // this host's batch to own them; three comments from before the watermark.
                    18 | 19 => {
                        let earlier = format!("nightly-2026-09-{:02}", at % 28 + 1);
                        item = ticket(number, &cause, OTHER_HOST, &[&earlier], ago(2000));
                        item.host = Some(THIS_HOST.to_owned());
                        item.runs = Some(format!("{earlier}\n{owner}"));
                        for one in 0..3 {
                            commented(
                                &mut item,
                                &format!("reporter-{number}-{one}"),
                                ago(600 - one),
                                "This keeps happening on the build farm.",
                            );
                        }
                        reassigned.push(item.id.clone());
                    }
                    _ => {
                        for one in 0..2 {
                            commented(
                                &mut item,
                                &format!("person-{ours}-{one}"),
                                ago(100 - i64::try_from(ours * 2 + one).unwrap_or(0)),
                                "Is this still seen after the last release?",
                            );
                        }
                    }
                }
                commented_ours.push((item.id.clone(), owner));
            }
            ours += 1;
            items.push(item);
            continue;
        }
        let batch = format!("nightly-2026-09-{:02}", at % 28 + 1);
        let mut item = ticket(number, &cause, host, &[&batch], ago(2000));
        if !open {
            item.open = false;
            item.status = "Done".to_owned();
        }
        if host == OTHER_HOST && open && theirs_commented < 20 {
            commented(
                &mut item,
                &format!("watcher-{number}"),
                ago(90),
                "Seen on the second host's run too.",
            );
            theirs_commented += 1;
        }
        items.push(item);
    }
    (items, commented_ours, reassigned)
}

/// Where the pass is as it sends a request: gathering — listing, then its comments since the
/// watermark, then the reassigned tickets' whole history — or settling — reading, listing, then
/// writing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Listing,
    Since,
    History,
    Reading,
    Relisting,
    Writing,
}

impl Step {
    /// The step `charged` is in, the last request having been in `self`: the gathering's
    /// whole-history listing starts at its first request reading the reassigned issues `taken`
    /// or searching from the epoch; the settle's write-time listing is its `FIELD_ITEMS` reads.
    fn next(self, charged: &Charged, taken: &[String]) -> Self {
        let variables = charged.variables.to_string();
        let history = taken
            .iter()
            .any(|id| variables.contains(&format!("\"{id}\"")))
            || variables.contains("updated:>=1970-01-01");
        match (self, charged.document.as_str()) {
            (Self::Listing, "FIELD_ITEMS") => Self::Listing,
            (Self::Listing | Self::Since, _) if history => Self::History,
            (Self::Listing | Self::Since, _) => Self::Since,
            (Self::History, _) => Self::History,
            (Self::Reading | Self::Relisting, "FIELD_ITEMS") => Self::Relisting,
            (Self::Reading, _) => Self::Reading,
            (Self::Relisting | Self::Writing, _) => Self::Writing,
        }
    }

    /// The store operation the step makes.
    fn operation(self) -> &'static str {
        match self {
            Self::Listing => "field-narrowed task list",
            Self::Since => "comments-since",
            Self::History => "whole-history listing",
            Self::Reading => "verifying read",
            Self::Relisting => "write-time field-narrowed task list",
            Self::Writing => "update-many",
        }
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "the workload's board, then its one pass and its breakdown"
)]
fn a_realistic_comment_pass_records_the_graphql_points_it_spends() {
    let (items, commented_ours, reassigned) = pass_board();
    let github = LoopbackGitHub::commenting(board(items));
    let (mut world, _state) = world(&github, CONFIG);
    mark(&world, ago(120));
    world.reset_phases();

    let start = github.charged().len();
    let gathered = world.ok("gather", &["comments", "gather"], "");
    let gathering = github.charged()[start..].to_vec();
    let selected: u64 = gathered["selected"]
        .as_object()
        .expect("selected")
        .values()
        .map(|count| count.as_u64().unwrap_or_default())
        .sum();
    assert_eq!(
        selected, 40,
        "34 comments since the watermark and the 6 behind it: {gathered}"
    );
    assert_eq!(
        gathered["takeovers"].as_array().map(Vec::len),
        Some(2),
        "{gathered}"
    );
    let snapshot = gathered["snapshot"]
        .as_str()
        .expect("a snapshot")
        .to_owned();
    let launched = launches(&world.ok(
        "launches",
        &["comments", "launches", "--snapshot", &snapshot],
        "",
    ));
    assert_eq!(launched.len(), 6, "one dispatch per owning batch");
    let changes: Vec<String> = commented_ours
        .iter()
        .take(10)
        .map(|(issue, _)| format!("followups:{issue}"))
        .collect();
    for (batch, feedback) in &launched {
        dispatch(&github, batch, feedback, "confirms", &changes);
        let checked = world.ok(
            "check",
            &[
                "comments",
                "check",
                "--feedback",
                &feedback.display().to_string(),
            ],
            "",
        );
        assert_eq!(checked["sound"], true, "{checked}");
    }
    let before_settle = github.charged().len();
    let settled = world.ok(
        "settle",
        &["comments", "settle", "--snapshot", &snapshot],
        "",
    );
    let settling = github.charged()[before_settle..].to_vec();
    let verified: u64 = settled["settled"]
        .as_array()
        .expect("settled")
        .iter()
        .map(|launch| launch["verified"].as_u64().unwrap_or_default())
        .sum();
    assert_eq!(verified, 40, "{settled}");
    assert!(settled.get("needs_attention").is_none(), "{settled}");
    let ledger = github.ledger();
    let written: std::collections::BTreeSet<&str> = ledger
        .writes
        .iter()
        .filter(|write| write.what != "comment")
        .map(|write| write.issue.as_str())
        .collect();
    for change in &changes {
        assert!(
            written.contains(change.trim_start_matches("followups:")),
            "{change} was written: {written:?}"
        );
    }

    // The breakdown: each store operation's items, requests and points, in order.
    let operations: Vec<(String, u64)> = gathered["store_operations"]
        .as_array()
        .into_iter()
        .chain(settled["store_operations"].as_array())
        .flatten()
        .filter(|one| one["destination"] == true)
        .map(|one| {
            (
                one["op"].as_str().unwrap_or_default().to_owned(),
                one["items"].as_u64().unwrap_or_default(),
            )
        })
        .collect();
    let mut breakdown: Vec<(&'static str, u64, u64)> = Vec::new();
    let mut step = Step::Listing;
    for (settle, charged) in gathering
        .iter()
        .map(|one| (false, one))
        .chain(settling.iter().map(|one| (true, one)))
    {
        if charged.document == "rate_limit" {
            continue;
        }
        if settle && matches!(step, Step::Listing | Step::Since | Step::History) {
            step = Step::Reading;
        }
        step = step.next(charged, &reassigned);
        let operation = step.operation();
        match breakdown.last_mut() {
            Some((last, requests, points)) if *last == operation => {
                *requests += 1;
                *points += charged.points;
            }
            _ => breakdown.push((operation, 1, charged.points)),
        }
    }
    let points: u64 = breakdown.iter().map(|(_, _, points)| points).sum();
    let lines: Vec<String> = breakdown
        .iter()
        .map(|(operation, requests, points)| {
            format!("{operation}: {requests} requests, {points} points")
        })
        .collect();
    let items: Vec<String> = operations
        .iter()
        .map(|(op, items)| format!("{op} ({items} items)"))
        .collect();
    telemetry::record(
        PASS,
        usize::try_from(points).unwrap_or(usize::MAX),
        &format!(
            "{points} GraphQL points from comments gather to comments settle, each request at its published price as its actualCost reported it, beside the {} replies the answering agents posted: {}; the store operations: {}",
            verified,
            lines.join("; "),
            items.join(", "),
        ),
    );
}

#[test]
#[allow(clippy::too_many_lines, reason = "one ticket's whole life")]
fn one_tickets_whole_life_records_its_destination_store_operations() {
    const BATCH: &str = "nightly-2026-11-12";
    let mut world = World::new(&[DESTINATION], "host_label: build-host-1\n");
    world.seed(DESTINATION, 60);
    let slug = "layout-save-reads-size-twice";

    // Filed.
    let draft = world.draft(
        BATCH,
        "a layout save reads one window size",
        &["src/layout.rs"],
        "Lost.\n",
    );
    world.ok("filed", &["prepare", "--batch", BATCH], "");
    world.ticket(
        BATCH,
        &Ticket::new(slug, "a layout save reads one window size", &[&draft]),
    );
    world.ok("filed", &["ticket", "copy", "--batch", BATCH, slug], "");
    world.answer(
        BATCH,
        &[answer(&draft, "root-cause", "filed", &[slug], "Verified.")],
    );
    let checked = world.ok("filed", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    world.ok("filed", &["publish", "--batch", BATCH], "");
    world.ok("filed", &["settle", "--batch", BATCH], "");
    let card = format!("{DESTINATION}:{}", world.filed(DESTINATION)[0].0);

    // Re-copied by a re-dispatch of the batch.
    world.ok(
        "re-copied",
        &["prepare", "--batch", BATCH, "--unanswered"],
        "",
    );
    let mut ticket = Ticket::new(slug, "a layout save reads one window size", &[&draft]);
    ticket.evidence.push_str(" Seen again on the next run.");
    world.ticket(BATCH, &ticket);
    world.ok("re-copied", &["ticket", "copy", "--batch", BATCH, slug], "");
    let checked = world.ok("re-copied", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    world.ok("re-copied", &["publish", "--batch", BATCH], "");
    world.ok("re-copied", &["settle", "--batch", BATCH], "");
    assert!(item_text(&world, &card).contains("Seen again on the next run."));

    // Answered once by a comment pass whose answer withdraws it.
    comment(
        &world,
        &card,
        "20261112T120000Z-1",
        "pat",
        "2026-11-12T12:00:00Z",
        "The layout rewrite removed this code path; is it still relevant?",
    );
    let gathered = world.ok("answered", &["comments", "gather"], "");
    let snapshot = gathered["snapshot"]
        .as_str()
        .expect("a snapshot")
        .to_owned();
    let launched = launches(&world.ok(
        "answered",
        &["comments", "launches", "--snapshot", &snapshot],
        "",
    ));
    let (batch, feedback) = &launched[0];
    let one = &quoted(feedback)[0];
    withdraw_ticket(&one.ticket);
    let reply = post_reply(
        &world,
        one,
        "does-not-confirm",
        "The rewrite removed it: withdrawn.",
    );
    account(
        feedback,
        batch,
        &[response(
            one,
            &reply,
            "does-not-confirm",
            "Withdrew the ticket.",
        )],
    );
    world.ok(
        "answered",
        &[
            "comments",
            "check",
            "--feedback",
            &feedback.display().to_string(),
        ],
        "",
    );
    world.ok(
        "answered",
        &["comments", "settle", "--snapshot", &snapshot],
        "",
    );
    assert_eq!(front(&item_text(&world, &card))["status"], "cancelled");
    assert_eq!(replies_to(&world, &card, "20261112T120000Z-1"), 1);

    let operations = world.destination_operations();
    telemetry::record(
        LIFECYCLE,
        operations.len(),
        &format!(
            "{} destination store operations over one ticket's whole life, the drafts source and the one reply the answering agent posted excluded: {}",
            operations.len(),
            detail(&world)
        ),
    );
}
