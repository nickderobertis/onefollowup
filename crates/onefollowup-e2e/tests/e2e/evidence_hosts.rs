//! An evidence comment reaches an existing ticket whichever host the board's Host field names,
//! through onetaskgraph's real GitHub Projects source at the loopback GitHub, while every other
//! write to that ticket stays the owning host's.
//!
//! Batch `P` files a ticket of this host; the board then holds it for another host — its Host
//! field moved there (reassigned away), or its record naming another host while the field names
//! this one (awaiting the takeover). A later publish staging an evidence comment on it, alone or
//! beside a re-copy, a withdrawal and its status change, a re-estimate or an assignee, posts the
//! comment and receipts the store's answer, while each other write is receipted with the hold,
//! named withheld in `pending.json`, and never reaches the board. A batch whose publish under
//! 0.19 left its comment withheld `reassigned-away` has it posted by its next publish, once.

use serde_json::{Value, json};

use crate::answering::pending;
use crate::comment_boards::{CONFIG, OTHER_HOST, THIS_HOST, ago, board, mark, ticket, world};
use crate::loopback_comments::{Item, Ledger, body};
use crate::loopback_github::LoopbackGitHub;
use crate::world::{Ticket, World, answer};

/// The batch that files the ticket, and re-copies or withdraws it on its re-dispatch.
pub const P: &str = "nightly-2026-11-20";
/// A later batch whose draft recurs as the ticket.
pub const Q: &str = "nightly-2026-11-22";

pub const SLUG: &str = "layout-save-reads-size-twice";
const TITLE: &str = "a layout save reads one window size";
/// The ticket `P` files: the board's second issue, after `P`'s project issue.
pub const ISSUE: &str = "I_2";
pub const ITEM: &str = "followups:I_2";
/// What `P`'s re-dispatch adds to the ticket's evidence.
const AGAIN: &str = "Seen again on the next run.";
/// The evidence comment's text.
pub const EVIDENCE: &str = "Host build-host-1: the layout save read one window size again.";

/// This host's configuration, its one route assigning every ticket to `alice`.
const ASSIGNING: &str = "host_label: build-host-1
routes:
  - name: owners
    set: {assignee: alice}
";

/// Configure `world` from here on by [`ASSIGNING`], over sources that hold assignees.
pub fn assigning(world: &World) {
    std::fs::write(world.root.join("onefollowup.yaml"), ASSIGNING).expect("the configuration");
    let store = world.root.join("onetaskgraph.yaml");
    let text = std::fs::read_to_string(&store).expect("the store");
    let text = text
        .replace(
            "root: drafts-root\n",
            "root: drafts-root\n      assignees: true\n",
        )
        .replace(
            "priority_mapping: {}\n",
            "priority_mapping: {}\n      assignees: true\n",
        );
    std::fs::write(&store, text).expect("the store");
}

/// How the board holds the ticket away from this host.
#[derive(Debug, Clone, Copy)]
pub enum Hold {
    /// Its Host field names another host.
    ReassignedAway,
    /// Its Host field names this host while its record names another: a takeover under way.
    AwaitingTakeover,
}

impl Hold {
    /// The receipt kind of a write the hold withholds.
    pub fn kind(self) -> &'static str {
        match self {
            Self::ReassignedAway => "reassigned-away",
            Self::AwaitingTakeover => "awaiting-takeover",
        }
    }

    /// Hold the filed ticket on `github`'s board.
    pub fn apply(self, github: &LoopbackGitHub) {
        github.edit_ledger(|ledger| {
            let item = ledger.item_mut(ISSUE);
            match self {
                Self::ReassignedAway => item.host = Some(OTHER_HOST.to_owned()),
                Self::AwaitingTakeover => {
                    let mut record = item.record();
                    record["host"] = json!(OTHER_HOST);
                    item.body = body(item.visible(), &record);
                }
            }
        });
    }
}

/// `batch`'s project issue on the board, its origin field naming the drafts project: a copy files
/// `batch`'s tickets under it, as onetaskgraph's `CopyScope::Tasks` does.
pub fn project(number: u64, batch: &str) -> Item {
    let mut project = ticket(number, "unused", THIS_HOST, &[batch], ago(900));
    project.title = batch.to_owned();
    project.body = format!(
        "\n\n<!-- onetaskgraph.metadata\n{}\n-->",
        json!({"onetaskgraph.item_kind": "project"})
    );
    project.host = None;
    project.runs = None;
    project.origin = Some(format!("drafts:{batch}"));
    project
}

/// A world whose batch `P` filed its ticket on the loopback board as
/// `I_2`, published and settled. Answers the board, the world, its state home, and `P`'s draft.
pub fn filed() -> (LoopbackGitHub, World, tempfile::TempDir, String) {
    let github = LoopbackGitHub::commenting(board(vec![project(1, P)]));
    let (mut world, state) = world(&github, CONFIG);
    mark(&world, ago(120));
    let draft = world.draft(P, TITLE, &["src/layout.rs"], "Lost.\n");
    world.ok("prepare", &["prepare", "--batch", P], "");
    world.ticket(P, &Ticket::new(SLUG, TITLE, &[&draft]));
    world.ok("agent", &["ticket", "copy", "--batch", P, SLUG], "");
    world.answer(
        P,
        &[answer(&draft, "root-cause", "filed", &[SLUG], "Verified.")],
    );
    let checked = world.ok("check", &["check", "--batch", P], "");
    assert_eq!(checked["sound"], true, "{checked}");
    let published = world.ok("publish", &["publish", "--batch", P], "");
    assert_eq!(
        published["outcomes"],
        json!([{"index": 0, "op": "copy", "item": ITEM, "outcome": "created"}]),
        "{published}"
    );
    world.ok("settle", &["settle", "--batch", P], "");
    assert_eq!(github.ledger().item(ISSUE).host.as_deref(), Some(THIS_HOST));
    (github, world, state, draft)
}

/// Stage `batch`'s evidence comment on the ticket.
fn comment(world: &mut World, batch: &str) {
    world.ok(
        "agent",
        &[
            "ticket",
            "comment",
            "--batch",
            batch,
            "--item",
            ITEM,
            "--root-cause",
            SLUG,
        ],
        &format!("{EVIDENCE}\n"),
    );
}

/// `Q`'s draft recurring as the ticket: its evidence comment, and its re-estimate where
/// `re_estimate` asks, checked.
pub fn recurred(world: &mut World, re_estimate: bool) {
    let draft = world.draft(Q, TITLE, &["src/layout.rs"], "Seen again.\n");
    world.ok("prepare", &["prepare", "--batch", Q], "");
    comment(world, Q);
    if re_estimate {
        world.ok("agent", &["ticket", "re-estimate", "--batch", Q, ITEM], "");
    }
    world.answer(
        Q,
        &[answer(
            &draft,
            "root-cause",
            "filed",
            &[SLUG],
            "Evidence on the item.",
        )],
    );
    let checked = world.ok("check", &["check", "--batch", Q], "");
    assert_eq!(checked["sound"], true, "{checked}");
}

/// `P` re-dispatched: its ticket re-copied to its bound item — its evidence grown, or withdrawn
/// where `withdrawn` asks — checked.
pub fn redispatched(world: &mut World, draft: &str, withdrawn: bool) {
    world.ok("prepare", &["prepare", "--batch", P, "--unanswered"], "");
    let mut again = Ticket::new(SLUG, TITLE, &[draft]);
    again.evidence.push_str(&format!(" {AGAIN}"));
    if withdrawn {
        again.status = Some("cancelled".to_owned());
    }
    world.ticket(P, &again);
    world.ok("agent", &["ticket", "copy", "--batch", P, SLUG], "");
    let checked = world.ok("check", &["check", "--batch", P], "");
    assert_eq!(checked["sound"], true, "{checked}");
}

/// Each outcome `printed` records for the ticket's item, by its op.
pub fn outcomes(printed: &Value) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = printed["outcomes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|one| one["item"] == ITEM)
        .map(|one| {
            (
                one["op"].as_str().unwrap_or_default().to_owned(),
                one["outcome"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    found.sort();
    found
}

/// The `pending.json` entries naming the ticket's item for `batch`, by their write and error.
pub fn withheld(world: &World, batch: &str) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = pending(world)
        .into_iter()
        // `pending.json` spells the batch `run`.
        .filter(|entry| entry["item"] == ITEM && entry["run"] == batch)
        .map(|entry| {
            assert_eq!(entry["state"], "withheld", "{entry}");
            (
                entry["write"].as_str().unwrap_or_default().to_owned(),
                entry["error"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    found.sort();
    found
}

/// The comments on the ticket carrying `batch`'s marker for the root cause.
pub fn marked(ledger: &Ledger, batch: &str) -> usize {
    let marker = format!("follow-up-comment run=\"{batch}\" root_cause=\"{SLUG}\"");
    ledger
        .item(ISSUE)
        .comments
        .iter()
        .filter(|comment| comment.body.contains(&marker))
        .count()
}

/// What the board wrote to the ticket after its first `from` writes.
pub fn written_since(ledger: &Ledger, from: usize) -> Vec<String> {
    ledger.writes[from..]
        .iter()
        .filter(|write| write.issue == ISSUE)
        .map(|write| write.what.clone())
        .collect()
}

/// `batch`'s latest comment receipt: it records the store's written comment, and no error.
fn comment_written(world: &World, batch: &str) {
    let receipt = world
        .receipts(batch)
        .into_iter()
        .rev()
        .find(|receipt| receipt["command"] == "comment")
        .unwrap_or_else(|| panic!("{batch} receipted its comment: {:?}", world.receipts(batch)));
    let outcome = &receipt["outcome"];
    assert!(
        outcome["id"].as_str().is_some_and(|id| !id.is_empty())
            && outcome["url"].as_str().is_some_and(|url| !url.is_empty())
            && outcome["error"].is_null(),
        "the receipt carries the store's written answer: {receipt}"
    );
}

/// The publishes of `batches`, the last `Q`'s, beside `held` — the batch's op on the held
/// ticket and its `pending.json` write: `Q`'s comment is written and receipted, the op alone is
/// receipted `hold`'s kind and named withheld in `pending.json`, and nothing but the comment
/// reaches the board.
fn evidence_alone_reaches(
    github: &LoopbackGitHub,
    world: &mut World,
    hold: Hold,
    batches: &[&str],
    held: (&str, &str, &str),
) {
    let before = github.ledger();
    let from = before.writes.len();
    let mut published = Vec::new();
    for batch in batches {
        let printed = world.ok("publish", &["publish", "--batch", batch], "");
        published.extend(outcomes(&printed));
    }
    published.sort();
    let (batch, op, pending_write) = held;
    let mut expected = vec![
        ("comment".to_owned(), "written".to_owned()),
        (op.to_owned(), hold.kind().to_owned()),
    ];
    expected.sort();
    assert_eq!(published, expected, "{hold:?}");
    comment_written(world, Q);
    let entries = withheld(world, batch);
    assert_eq!(entries.len(), 1, "{hold:?}: {entries:?}");
    assert_eq!(entries[0].0, pending_write, "{hold:?}: {entries:?}");
    assert!(
        entries[0].1.starts_with(&format!("{}: ", hold.kind())),
        "{hold:?}: {entries:?}"
    );
    let ledger = github.ledger();
    assert_eq!(
        written_since(&ledger, from),
        ["comment"],
        "{hold:?}: the comment alone reaches the board"
    );
    assert_eq!(marked(&ledger, Q), 1, "{hold:?}");
    let (was, is) = (before.item(ISSUE), ledger.item(ISSUE));
    assert_eq!(
        (&is.status, &is.priority, is.visible(), &is.host, is.open),
        (
            &was.status,
            &was.priority,
            was.visible(),
            &was.host,
            was.open
        ),
        "{hold:?}: the ticket's status, priority, content and Host field are as they were"
    );
}

#[test]
fn an_evidence_comment_alone_reaches_another_hosts_closed_ticket_without_a_host_listing() {
    for hold in [Hold::ReassignedAway, Hold::AwaitingTakeover] {
        let (github, mut world, _state, _) = filed();
        hold.apply(&github);
        github.edit_ledger(|ledger| {
            let item = ledger.item_mut(ISSUE);
            item.status = "Done".to_owned();
            item.open = false;
        });
        recurred(&mut world, false);
        let from = github.ledger().writes.len();
        let published = world.ok("publish", &["publish", "--batch", Q], "");
        assert_eq!(
            outcomes(&published),
            [("comment".to_owned(), "written".to_owned())],
            "{hold:?}: {published}"
        );
        comment_written(&world, Q);
        assert_eq!(withheld(&world, Q), Vec::<(String, String)>::new());
        let operations: Vec<String> = published["store_operations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|one| one["op"].as_str().map(str::to_owned))
            .collect();
        assert!(
            !operations.iter().any(|one| one.contains("list")),
            "{hold:?}: a publish whose only write to the ticket is its comment lists no host's items: {published}"
        );
        let ledger = github.ledger();
        assert_eq!(written_since(&ledger, from), ["comment"], "{hold:?}");
        assert_eq!(marked(&ledger, Q), 1, "{hold:?}");
        let item = ledger.item(ISSUE);
        assert_eq!(
            (item.status.as_str(), item.open),
            ("Done", false),
            "{hold:?}: nothing reopens it"
        );
        // Publish again: the receipt confirms the comment, so nothing is sent.
        let again = world.ok("publish", &["publish", "--batch", Q], "");
        assert_eq!(again["outcomes"], json!([]), "{hold:?}: {again}");
        assert_eq!(marked(&github.ledger(), Q), 1, "{hold:?}: posted once");
    }
}

#[test]
fn a_re_copy_beside_the_comment_is_withheld_while_the_comment_lands() {
    for hold in [Hold::ReassignedAway, Hold::AwaitingTakeover] {
        let (github, mut world, _state, draft) = filed();
        hold.apply(&github);
        redispatched(&mut world, &draft, false);
        recurred(&mut world, false);
        evidence_alone_reaches(
            &github,
            &mut world,
            hold,
            &[P, Q],
            (P, "copy", "ticket-copy"),
        );
        assert!(!github.ledger().item(ISSUE).visible().contains(AGAIN));
    }
}

#[test]
fn a_withdrawal_and_its_status_change_beside_the_comment_are_withheld_while_the_comment_lands() {
    for hold in [Hold::ReassignedAway, Hold::AwaitingTakeover] {
        let (github, mut world, _state, draft) = filed();
        hold.apply(&github);
        redispatched(&mut world, &draft, true);
        recurred(&mut world, false);
        evidence_alone_reaches(
            &github,
            &mut world,
            hold,
            &[P, Q],
            (P, "copy", "withdrawal"),
        );
    }
}

#[test]
fn a_re_estimate_beside_the_comment_is_withheld_while_the_comment_lands() {
    for hold in [Hold::ReassignedAway, Hold::AwaitingTakeover] {
        let (github, mut world, _state, _) = filed();
        hold.apply(&github);
        recurred(&mut world, true);
        evidence_alone_reaches(
            &github,
            &mut world,
            hold,
            &[Q],
            (Q, "re-estimate", "priority"),
        );
    }
}

#[test]
fn an_assignee_beside_the_comment_is_withheld_while_the_comment_lands() {
    for hold in [Hold::ReassignedAway, Hold::AwaitingTakeover] {
        let (github, mut world, _state, _) = filed();
        hold.apply(&github);
        assigning(&world);
        recurred(&mut world, true);
        // The route's assignee rides the item's re-estimate, withheld with it.
        evidence_alone_reaches(
            &github,
            &mut world,
            hold,
            &[Q],
            (Q, "re-estimate", "priority"),
        );
        assert!(
            !github
                .received()
                .iter()
                .any(|request| request.document.contains("assigneeIds")),
            "{hold:?}: no assignee write reaches the board"
        );
    }
}

/// Rewrite `Q`'s publish record as 0.19 left it: its comment, which this release posted, never
/// posted — gone from the board — and receipted `reassigned-away` and named withheld in
/// `pending.json` beside its held re-estimate, exactly as 0.19's held-to-board path wrote them.
fn as_0_19_left_it(github: &LoopbackGitHub, world: &World) {
    let posted = github.edit_ledger(|ledger| {
        let item = ledger.item_mut(ISSUE);
        let at = item
            .comments
            .iter()
            .position(|comment| comment.body.contains(EVIDENCE))
            .expect("the comment this release posted");
        item.comments.remove(at).body
    });
    let message = format!(
        "{ITEM} is reassigned away: the listing of the items whose Host field names this host (`{THIS_HOST}`) does not list it — its Host field names another host, or it is gone — so this host writes nothing to it; publish sends it once its Host field names this host"
    );
    let journal = world.work().join(format!("receipts/{Q}.jsonl"));
    let lines: Vec<String> = world
        .receipts(Q)
        .into_iter()
        .map(|mut receipt| {
            if receipt["command"] == "comment" {
                receipt["outcome"]["id"] = Value::Null;
                receipt["outcome"]["url"] = Value::Null;
                receipt["outcome"]["error"] = json!({
                    "kind": "reassigned-away",
                    "message": message,
                });
            }
            receipt.to_string()
        })
        .collect();
    std::fs::write(&journal, lines.join("\n") + "\n").expect("the 0.19 journal");
    let path = world.work().join("feedback/pending.json");
    let mut pending: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("pending.json")).expect("JSON");
    let entries = pending["entries"].as_array_mut().expect("entries");
    let mut held = entries
        .iter()
        .find(|entry| entry["run"] == Q && entry["write"] == "priority")
        .expect("the held re-estimate's entry")
        .clone();
    held["write"] = json!("comment");
    held["intended"] = json!({"root_cause": SLUG, "body": posted});
    held["error"] = json!(format!("reassigned-away: {message}"));
    entries.push(held);
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&pending).expect("JSON") + "\n",
    )
    .expect("the 0.19 pending.json");
}

#[test]
fn a_comment_0_19_withheld_reassigned_away_is_posted_once_by_the_next_publish() {
    let (github, mut world, _state, _) = filed();
    Hold::ReassignedAway.apply(&github);
    recurred(&mut world, true);
    world.ok("publish", &["publish", "--batch", Q], "");
    as_0_19_left_it(&github, &world);
    world.ok("settle", &["settle", "--batch", Q], "");
    let mut held = withheld(&world, Q);
    held.iter_mut().for_each(|(_, error)| error.truncate(16));
    assert_eq!(
        held,
        [
            ("comment".to_owned(), "reassigned-away:".to_owned()),
            ("priority".to_owned(), "reassigned-away:".to_owned()),
        ],
        "the batch stands as 0.19 left it, its publish open"
    );
    assert_eq!(marked(&github.ledger(), Q), 0);

    let published = world.ok("publish", &["publish", "--batch", Q], "");
    assert_eq!(
        outcomes(&published),
        [
            ("comment".to_owned(), "written".to_owned()),
            ("re-estimate".to_owned(), "reassigned-away".to_owned()),
        ],
        "{published}"
    );
    comment_written(&world, Q);
    let entries = withheld(&world, Q);
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].0, "priority", "{entries:?}");
    assert!(entries[0].1.starts_with("reassigned-away: "), "{entries:?}");
    assert_eq!(marked(&github.ledger(), Q), 1);

    world.ok("settle", &["settle", "--batch", Q], "");
    let again = world.ok("publish", &["publish", "--batch", Q], "");
    assert_eq!(
        outcomes(&again),
        [("re-estimate".to_owned(), "reassigned-away".to_owned())],
        "only the held re-estimate is tried again: {again}"
    );
    assert_eq!(
        marked(&github.ledger(), Q),
        1,
        "the ticket holds exactly one comment of the batch's marker"
    );
}

/// Close the filed ticket on `github`'s board at `status`, its metadata holding an expiry record
/// another writer left — `reopened_at` null — beside its follow-up record.
fn expired_at(github: &LoopbackGitHub, status: &str) {
    github.edit_ledger(|ledger| {
        let item = ledger.item_mut(ISSUE);
        let metadata = json!({
            crate::loopback_comments::RECORD_KEY: item.record(),
            "orchestrator.expiry": {
                "schema_version": 1,
                "expired_at": "2026-12-01T00:00:00Z",
                "latest_evidence_at": "2026-10-20T00:00:00Z",
                "by": "plan-store-sweep",
                "reopened_at": null,
            },
        });
        item.body = format!(
            "{}\n\n<!-- onetaskgraph.metadata\n{metadata}\n-->",
            item.visible()
        );
        item.status = status.to_owned();
        item.open = false;
    });
}

/// The expiry record in the filed ticket's metadata slot.
fn expiry_record(ledger: &Ledger) -> Value {
    crate::loopback_comments::metadata(&ledger.item(ISSUE).body)["orchestrator.expiry"].clone()
}

/// The ops of each store operation `printed` made.
fn operations(printed: &Value) -> Vec<String> {
    printed["store_operations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|one| one["op"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn evidence_reopens_another_hosts_expired_issue_at_the_proposal_option_without_a_host_listing() {
    for hold in [Hold::ReassignedAway, Hold::AwaitingTakeover] {
        for re_estimate in [false, true] {
            let (github, mut world, _state, _) = filed();
            hold.apply(&github);
            expired_at(&github, "Cancelled");
            recurred(&mut world, re_estimate);
            let host = github.ledger().item(ISSUE).host.clone();
            let published = world.ok("publish", &["publish", "--batch", Q], "");
            let mut expected = vec![
                ("comment".to_owned(), "written".to_owned()),
                ("reopen".to_owned(), "written".to_owned()),
            ];
            if re_estimate {
                expected.push(("re-estimate".to_owned(), hold.kind().to_owned()));
            }
            expected.sort();
            assert_eq!(outcomes(&published), expected, "{hold:?}: {published}");
            comment_written(&world, Q);
            if re_estimate {
                let entries = withheld(&world, Q);
                assert_eq!(entries.len(), 1, "{hold:?}: {entries:?}");
                assert_eq!(
                    entries[0].0, "priority",
                    "{hold:?}: the re-estimate is withheld"
                );
            } else {
                assert!(
                    !operations(&published)
                        .iter()
                        .any(|one| one.contains("list")),
                    "{hold:?}: a publish of only comments and reopens lists no host's items: {published}"
                );
            }
            let ledger = github.ledger();
            let item = ledger.item(ISSUE);
            assert_eq!(
                (item.status.as_str(), item.open),
                ("Backlog", true),
                "{hold:?}: reopened at the proposal option"
            );
            assert!(
                expiry_record(&ledger)["reopened_at"].is_string(),
                "{hold:?}: marked reopened: {}",
                item.body
            );
            assert_eq!(
                expiry_record(&ledger)["by"],
                "plan-store-sweep",
                "{hold:?}: the other writer's record, kept"
            );
            assert_eq!(marked(&ledger, Q), 1, "{hold:?}");
            assert_eq!(
                item.host, host,
                "{hold:?}: its Host field is as the hold left it"
            );
            let again = world.ok("publish", &["publish", "--batch", Q], "");
            assert!(
                !outcomes(&again).iter().any(|(op, _)| op == "reopen"),
                "{hold:?}: a reopen is sent once: {again}"
            );
            assert_eq!(marked(&github.ledger(), Q), 1, "{hold:?}: posted once");
        }
    }
}

#[test]
fn another_hosts_done_issue_with_an_expiry_record_stays_closed() {
    let (github, mut world, _state, _) = filed();
    Hold::ReassignedAway.apply(&github);
    expired_at(&github, "Done");
    recurred(&mut world, false);
    let published = world.ok("publish", &["publish", "--batch", Q], "");
    assert_eq!(
        outcomes(&published),
        [("comment".to_owned(), "written".to_owned())],
        "{published}"
    );
    let ledger = github.ledger();
    let item = ledger.item(ISSUE);
    assert_eq!((item.status.as_str(), item.open), ("Done", false));
    assert_eq!(expiry_record(&ledger)["reopened_at"], Value::Null);
}
