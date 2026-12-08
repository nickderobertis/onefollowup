//! One landing source's refusal kept to the tickets that land on it, over the two GitHub boards
//! of `boundary_boards`: the public `followups`, whose route sends the invented private
//! repository's tickets to the private `vault`. onetaskgraph's copy is all-or-nothing, so the
//! private board refusing its writes takes back the whole call that carried the batch; `publish`
//! then sends each landing source's tickets again as a call of its own, within the same publish.
//! The public tickets are filed, the private ones are receipted `store-refused` against
//! themselves alone, and the next publish — the private board taking writes again — sends only
//! those. A publish nothing refuses, and a refused one whose tickets all land on one board, send
//! exactly the one call they sent before.
//!
//! The private board refuses as a tracker whose credential stopped taking writes does: every
//! write to it is answered HTTP 403 (`LoopbackGitHub::refuse_writes_on`), every read as before.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use onefollowup::api::BatchArgs;
use onefollowup::config::{Inputs, resolve};
use onefollowup::governor::{self, Clock, Parts, Pending};
use serde_json::{Value, json};

use crate::boundary_boards::{
    Boards, PRIVATE, PRIVATE_PROJECT, PUBLIC, PUBLIC_PROJECT, TERM, boards, configured,
};
use crate::journey::HOOKED;
use crate::loopback_boards::{Holding, name_of, writes};
use crate::world::{Ticket, answer};

const BATCH: &str = "nightly-2026-12-06";

/// One ticket of a batch: its root cause, its title and the repository it is about.
type Staged<'a> = (&'a str, &'a str, &'a str);

const LAYOUT: Staged<'static> = (
    "layout-save-loses-size",
    "the layout save loses the window size",
    PUBLIC,
);
const ZOOM: Staged<'static> = (
    "zoom-skips-middle-step",
    "the zoom slider skips its middle step",
    PUBLIC,
);
const LEDGER: Staged<'static> = (
    "close-double-counts-refunds",
    "the ledger close double-counts refunds",
    PRIVATE,
);

/// The title a ticket's issue is filed under: its repository's name, then its own.
fn filed_title((_, title, repository): Staged<'_>) -> String {
    let name = repository.rsplit('/').next().unwrap_or_default();
    format!("{name}: {title}")
}

/// One pass of the batch as the scripted agent verifies it: every ticket written so far, and
/// the answer to each draft.
#[derive(Default)]
struct Pass {
    tickets: Vec<Ticket>,
    answers: Vec<Value>,
}

impl Pass {
    /// Record a draft of each of `tickets`, in order, and write the ticket it is filed as.
    fn draft(&mut self, boards: &mut Boards, tickets: &[Staged<'_>]) {
        for (slug, title, repository) in tickets {
            let draft = boards
                .world
                .draft_in(BATCH, repository, title, &["src/lib.rs"], "Seen.\n");
            let mut ticket = Ticket::new(slug, title, &[&draft]);
            ticket.repository = (*repository).to_owned();
            self.answers
                .push(answer(&draft, "root-cause", "filed", &[slug], "Verified."));
            self.tickets.push(ticket);
        }
    }

    /// The ticket of `staged`, to rewrite.
    fn ticket(&mut self, (slug, _, _): Staged<'_>) -> &mut Ticket {
        self.tickets
            .iter_mut()
            .find(|ticket| ticket.slug == slug)
            .expect("a ticket of the pass")
    }

    /// Prepare the batch, stage every ticket as it now reads, answer every draft and check.
    fn check(&self, boards: &mut Boards) {
        boards
            .world
            .ok("prepare", &["prepare", "--batch", BATCH], "");
        for ticket in &self.tickets {
            boards.stage(BATCH, ticket);
        }
        boards.world.answer(BATCH, &self.answers);
        let checked = boards.world.ok("check", &["check", "--batch", BATCH], "");
        assert_eq!(checked["sound"], true, "{checked}");
    }
}

/// A batch of `tickets`, in order, drafted, staged and checked.
fn staged(boards: &mut Boards, tickets: &[Staged<'_>]) -> Pass {
    let mut pass = Pass::default();
    pass.draft(boards, tickets);
    pass.check(boards);
    pass
}

/// A request the boards received, a refused one too: its document's name, its variables, and
/// the project id of each board it would write to.
type Sent = (String, Value, Vec<String>);

/// Every request the boards received from the `from`th on.
fn sent_since(boards: &Boards, from: usize) -> Vec<Sent> {
    boards.github.addressed()[from..]
        .iter()
        .map(|(received, written)| {
            (
                name_of(&received.document),
                received.variables.clone(),
                written.clone(),
            )
        })
        .collect()
}

/// One publish by the built binary: its document, and every request the boards received
/// meanwhile.
fn publish(boards: &mut Boards) -> (Value, Vec<Sent>) {
    let before = boards.github.addressed().len();
    let published = boards
        .world
        .ok("publish", &["publish", "--batch", BATCH], "");
    (published, sent_since(boards, before))
}

/// The `copy` and `locate` store operations of a publish, in the order made, as `(op, how many
/// tickets it carried)`: its copy calls, and each placement read between them.
fn calls(published: &Value) -> Vec<(String, u64)> {
    published["store_operations"]
        .as_array()
        .expect("store operations")
        .iter()
        .filter(|one| one["op"] == "copy" || one["op"] == "locate")
        .map(|one| {
            (
                one["op"].as_str().unwrap_or_default().to_owned(),
                one["items"].as_u64().unwrap_or_default(),
            )
        })
        .collect()
}

/// `calls` as [`calls`] answers them.
fn named(calls: &[(&str, u64)]) -> Vec<(String, u64)> {
    calls
        .iter()
        .map(|(op, items)| ((*op).to_owned(), *items))
        .collect()
}

/// How many tickets each `copy` store operation of a publish carried, in the order sent.
fn copies(published: &Value) -> Vec<u64> {
    calls(published)
        .into_iter()
        .filter(|(op, _)| op == "copy")
        .map(|(_, items)| items)
        .collect()
}

/// The latest receipt of `ticket`'s copy in the batch's journal, as `(action, error kind, error
/// message)`.
fn receipted(boards: &Boards, ticket: Staged<'_>) -> (String, String, String) {
    let receipts = boards.world.receipts(BATCH);
    let item = filed_title(ticket).replace(": ", "-").replace(' ', "-");
    let one = receipts
        .iter()
        .rev()
        .find(|one| one["command"] == "copy" && one["ticket"] == format!("drafts:{item}"))
        .unwrap_or_else(|| panic!("no copy receipt of {item}: {receipts:?}"));
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    (
        text(&one["outcome"]["action"]),
        text(&one["outcome"]["error"]["kind"]),
        text(&one["outcome"]["error"]["message"]),
    )
}

/// The requests among `sent` that create or rewrite a ticket on the public board: every write
/// to it but onetaskgraph's own record of the batch project's members on that project's issue,
/// which is no ticket and carries only the members' ids.
fn ticket_writes_to_public(sent: &[Sent]) -> Vec<&Sent> {
    sent.iter()
        .filter(|(name, variables, written)| {
            writes(name)
                && written.iter().any(|one| one == PUBLIC_PROJECT)
                && !(name == "UPDATE_ISSUE"
                    && variables["input"]["id"] == format!("I_project_{BATCH}")
                    && variables["input"]["title"].is_null())
        })
        .collect()
}

/// Require a ticket's copy to be receipted as landed: `action`, with no error.
fn landed(boards: &Boards, ticket: Staged<'_>, action: &str) {
    let receipt = receipted(boards, ticket);
    assert_eq!(
        (receipt.0.as_str(), receipt.1.as_str()),
        (action, ""),
        "{}: {receipt:?}",
        ticket.0
    );
}

/// Require a ticket's copy to be receipted `store-refused` with the private board's refusal.
fn refused_by_the_private_board(boards: &Boards, ticket: Staged<'_>) {
    let (action, kind, message) = receipted(boards, ticket);
    assert_eq!(
        (action.as_str(), kind.as_str()),
        ("failed", "store-refused"),
        "{}: {message}",
        ticket.0
    );
    assert!(
        message.contains("source vault could not do it") && message.contains("HTTP 403"),
        "{}: the private board's own refusal: {message}",
        ticket.0
    );
}

/// The titles of the issues publish created that the board of `project` holds now, sorted:
/// each ticket it holds once names its title once.
fn titles(boards: &Boards, project: &str) -> Vec<String> {
    let mut titles: Vec<String> = boards
        .github
        .held_on(project)
        .into_iter()
        .map(|one| one.title)
        .collect();
    titles.sort();
    titles
}

/// The filed titles of `tickets`, sorted.
fn filed(tickets: &[Staged<'_>]) -> Vec<String> {
    let mut titles: Vec<String> = tickets.iter().map(|ticket| filed_title(*ticket)).collect();
    titles.sort();
    titles
}

/// What the private board holds once it holds `tickets`: the batch project's counterpart,
/// created there once, and each ticket once.
fn vault(tickets: &[Staged<'_>]) -> Vec<String> {
    let mut titles = filed(tickets);
    titles.push(BATCH.to_owned());
    titles.sort();
    titles
}

/// The issue the board of `project` holds for `ticket`: exactly one.
fn held(boards: &Boards, project: &str, ticket: Staged<'_>) -> Holding {
    let title = filed_title(ticket);
    let mut found: Vec<Holding> = boards
        .github
        .held_on(project)
        .into_iter()
        .filter(|one| one.title == title)
        .collect();
    assert_eq!(found.len(), 1, "{title} on {project}: {found:?}");
    found.remove(0)
}

/// Settle, requiring the batch to stay open with exactly `unsent` named as not sent.
fn stays_open(boards: &Boards, unsent: &[Staged<'_>]) {
    let (settled, stderr) = boards
        .world
        .fails_printing(1, &["settle", "--batch", BATCH], "");
    assert_eq!(settled["needs_attention"], true, "{settled}");
    let unresolved: Vec<(&str, &str)> = settled["unresolved"]
        .as_array()
        .expect("unresolved writes")
        .iter()
        .map(|one| {
            (
                one["item"].as_str().unwrap_or_default(),
                one["standing"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    let expected: Vec<(String, &str)> = unsent
        .iter()
        .map(|(slug, _, _)| (format!("drafts:{BATCH}/tickets/{slug}"), "store-refused"))
        .collect();
    assert_eq!(
        unresolved,
        expected
            .iter()
            .map(|(item, standing)| (item.as_str(), *standing))
            .collect::<Vec<_>>(),
        "{settled}"
    );
    for (item, _) in &expected {
        assert!(stderr.contains(item.as_str()), "{item} in {stderr}");
    }
    assert!(
        !boards.world.root.join("settled.log").is_file(),
        "no hook ran: the pass stays open"
    );
}

/// Settle, requiring the batch to close and its hook to run.
fn closes(boards: &mut Boards) {
    let settled = boards.world.ok("settle", &["settle", "--batch", BATCH], "");
    assert_ne!(settled["needs_attention"], true, "{settled}");
    assert!(settled.get("unresolved").is_none(), "{settled}");
    assert!(
        boards.world.root.join("settled.log").is_file(),
        "the batch_settled hook ran"
    );
}

/// Whether a request is one the private board alone receives: a write to it and no other
/// board, or a read naming its owner, its project, its repository or nothing but its items.
fn private_alone((name, variables, written): &Sent) -> bool {
    if writes(name) {
        return written.iter().all(|project| project == PRIVATE_PROJECT);
    }
    variables["owner"] == "vault-org"
        || variables["owner"] == "example-private"
        || variables["repositoryOwner"] == "example-private"
        || variables["search"]
            .as_str()
            .is_some_and(|search| search.starts_with("project:vault-org/2 "))
}

/// Require that no request of `sent` the public board receives carries anything of `private`:
/// its title, any line of its body, or its repository's name.
fn nothing_private_reaches_the_public_board(sent: &[Sent], pass: &Pass) {
    let (private, public): (Vec<&Ticket>, Vec<&Ticket>) = pass
        .tickets
        .iter()
        .partition(|ticket| ticket.repository == PRIVATE);
    assert!(!private.is_empty() && !public.is_empty(), "a mixed batch");
    let shared: Vec<String> = public
        .iter()
        .flat_map(|ticket| {
            ticket
                .render(BATCH)
                .lines()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect();
    let mut secrets = vec![TERM.to_owned(), "example-private".to_owned()];
    for ticket in private {
        secrets.push(ticket.title.clone());
        secrets.push(ticket.slug.clone());
        secrets.extend(
            ticket
                .render(BATCH)
                .lines()
                .map(str::trim)
                .filter(|line| line.len() > 20 && !shared.iter().any(|one| one.trim() == *line))
                .map(str::to_owned),
        );
    }
    let mut received = 0;
    for one in sent.iter().filter(|one| !private_alone(one)) {
        received += 1;
        let carried = serde_json::to_string(&one.1).expect("JSON");
        for secret in &secrets {
            let spelled = serde_json::to_string(secret).expect("JSON");
            let spelled = spelled.trim_matches('"');
            assert!(
                !carried.contains(spelled),
                "a request the public board received carries {secret:?}: {} {carried}",
                one.0
            );
        }
    }
    assert!(received > 0, "the public board received requests: {sent:?}");
}

#[test]
fn a_refused_private_board_holds_back_its_own_ticket_alone_and_the_next_publish_sends_only_that() {
    let mut boards = boards(BATCH, &[TERM]);
    let pass = staged(&mut boards, &[LAYOUT, LEDGER, ZOOM]);
    let from = boards.github.addressed().len();

    // The private board refuses every write: the call carrying the batch is refused whole, and
    // the same publish sends each landing source's tickets as a call of its own — the public
    // board's two, then the private board's one, which is refused again.
    boards.github.refuse_writes_on(&[PRIVATE_PROJECT]);
    let (published, _) = publish(&mut boards);
    assert_eq!(
        calls(&published),
        named(&[("copy", 3), ("locate", 3), ("copy", 2), ("copy", 1)]),
        "{published}"
    );
    assert_eq!(titles(&boards, PUBLIC_PROJECT), filed(&[LAYOUT, ZOOM]));
    assert_eq!(titles(&boards, PRIVATE_PROJECT), Vec::<String>::new());
    landed(&boards, LAYOUT, "created");
    landed(&boards, ZOOM, "created");
    refused_by_the_private_board(&boards, LEDGER);
    stays_open(&boards, &[LEDGER]);

    // The private board takes writes again: the next publish sends the private ticket alone,
    // and the public board no request that creates or rewrites a ticket.
    boards.github.refuse_writes_on(&[]);
    let (published, sent) = publish(&mut boards);
    assert_eq!(calls(&published), named(&[("copy", 1)]), "{published}");
    assert_eq!(ticket_writes_to_public(&sent), Vec::<&Sent>::new());
    assert_eq!(titles(&boards, PRIVATE_PROJECT), vault(&[LEDGER]));
    assert_eq!(titles(&boards, PUBLIC_PROJECT), filed(&[LAYOUT, ZOOM]));
    landed(&boards, LEDGER, "created");
    closes(&mut boards);

    nothing_private_reaches_the_public_board(&sent_since(&boards, from), &pass);
}

#[test]
fn a_mixed_batch_no_board_refuses_is_sent_in_the_one_copy_call_it_always_was() {
    let mut boards = boards(BATCH, &[TERM]);
    staged(&mut boards, &[LAYOUT, LEDGER, ZOOM]);
    let (published, _) = publish(&mut boards);
    assert_eq!(calls(&published), named(&[("copy", 3)]), "{published}");
    assert_eq!(titles(&boards, PUBLIC_PROJECT), filed(&[LAYOUT, ZOOM]));
    assert_eq!(titles(&boards, PRIVATE_PROJECT), vault(&[LEDGER]));
    closes(&mut boards);
}

#[test]
fn a_refused_batch_landing_on_one_board_is_sent_once_and_filed_by_the_next_publish() {
    let mut boards = boards(BATCH, &[TERM]);
    staged(&mut boards, &[LAYOUT, ZOOM]);
    boards.github.refuse_writes_on(&[PUBLIC_PROJECT]);
    let (published, _) = publish(&mut boards);
    assert_eq!(copies(&published), [2], "{published}");
    assert_eq!(titles(&boards, PUBLIC_PROJECT), Vec::<String>::new());
    for ticket in [LAYOUT, ZOOM] {
        let (action, kind, message) = receipted(&boards, ticket);
        assert_eq!(
            (action.as_str(), kind.as_str()),
            ("failed", "store-refused"),
            "{message}"
        );
        assert!(message.contains("HTTP 403"), "{message}");
    }
    stays_open(&boards, &[LAYOUT, ZOOM]);

    boards.github.refuse_writes_on(&[]);
    let (published, _) = publish(&mut boards);
    assert_eq!(calls(&published), named(&[("copy", 2)]), "{published}");
    assert_eq!(titles(&boards, PUBLIC_PROJECT), filed(&[LAYOUT, ZOOM]));
    assert_eq!(titles(&boards, PRIVATE_PROJECT), Vec::<String>::new());
    landed(&boards, LAYOUT, "created");
    landed(&boards, ZOOM, "created");
    closes(&mut boards);
}

const AUDIT: Staged<'static> = (
    "audit-export-omits-voids",
    "the audit export omits voided entries",
    PRIVATE,
);
const RULER: Staged<'static> = (
    "ruler-drifts-on-zoom",
    "the ruler drifts when zooming",
    PUBLIC,
);
const PAYOUT: Staged<'static> = (
    "payout-rounds-down-twice",
    "the payout batch rounds down twice",
    PRIVATE,
);

/// The evidence the second pass rewrites a bound ticket with.
const AGAIN: &str = "A second run showed it again, after the first fix.";

/// This journey makes no sweep of the public board's requests for private text, as the
/// journey of new tickets does: onetaskgraph's own lookup of a bound ticket's counterpart asks
/// the public board for the ticket's drafts id before every copy of one, refused or not
/// (manager ruling `a1`), which no copy of a new ticket does.
#[test]
#[allow(clippy::too_many_lines, reason = "one journey, end to end")]
fn a_refused_private_board_holds_back_its_own_updates_and_withdrawals_alone() {
    let mut boards = boards(BATCH, &[TERM]);
    // An earlier pass filed two tickets on each board.
    let mut pass = staged(&mut boards, &[LAYOUT, LEDGER, ZOOM, AUDIT]);
    let (published, _) = publish(&mut boards);
    assert_eq!(calls(&published), named(&[("copy", 4)]), "{published}");
    closes(&mut boards);
    std::fs::remove_file(boards.world.root.join("settled.log")).expect("the setup's log");

    // This pass rewrites one bound ticket of each board, withdraws the other, and files one
    // new ticket on each.
    pass.draft(&mut boards, &[RULER, PAYOUT]);
    for bound in [LAYOUT, LEDGER] {
        pass.ticket(bound).evidence = AGAIN.to_owned();
    }
    for withdrawn in [ZOOM, AUDIT] {
        pass.ticket(withdrawn).status = Some("cancelled".to_owned());
    }
    pass.check(&mut boards);

    // The private board refuses every write: each group's one call — the new tickets, the bound
    // ones, the withdrawals — is refused whole and sent again per landing source.
    boards.github.refuse_writes_on(&[PRIVATE_PROJECT]);
    let (published, _) = publish(&mut boards);
    assert_eq!(
        calls(&published),
        named(&[("copy", 2), ("locate", 2), ("copy", 1), ("copy", 1)].repeat(3)),
        "{published}"
    );
    // The public board's update and withdrawal reached their existing counterparts, and its
    // new ticket is there once.
    assert_eq!(
        titles(&boards, PUBLIC_PROJECT),
        filed(&[LAYOUT, ZOOM, RULER])
    );
    let layout = held(&boards, PUBLIC_PROJECT, LAYOUT);
    assert!(layout.open && layout.body.contains(AGAIN), "{layout:?}");
    let zoom = held(&boards, PUBLIC_PROJECT, ZOOM);
    assert!(
        !zoom.open && zoom.status.as_deref() == Some("Cancelled"),
        "{zoom:?}"
    );
    landed(&boards, LAYOUT, "updated");
    landed(&boards, ZOOM, "updated");
    landed(&boards, RULER, "created");
    // The private board's stand as the earlier pass left them.
    assert_eq!(titles(&boards, PRIVATE_PROJECT), vault(&[LEDGER, AUDIT]));
    let ledger = held(&boards, PRIVATE_PROJECT, LEDGER);
    assert!(ledger.open && !ledger.body.contains(AGAIN), "{ledger:?}");
    let audit = held(&boards, PRIVATE_PROJECT, AUDIT);
    assert!(
        audit.open && audit.status.as_deref() != Some("Cancelled"),
        "{audit:?}"
    );
    for refused in [LEDGER, AUDIT, PAYOUT] {
        refused_by_the_private_board(&boards, refused);
    }
    stays_open(&boards, &[LEDGER, AUDIT, PAYOUT]);
    let public_before = boards.github.held_on(PUBLIC_PROJECT);

    // The private board takes writes again: the next publish applies only its writes, each to
    // the counterpart the board already holds.
    boards.github.refuse_writes_on(&[]);
    let (published, sent) = publish(&mut boards);
    assert_eq!(
        calls(&published),
        named(&[("copy", 1), ("copy", 1), ("copy", 1)]),
        "{published}"
    );
    assert_eq!(ticket_writes_to_public(&sent), Vec::<&Sent>::new());
    assert_eq!(boards.github.held_on(PUBLIC_PROJECT), public_before);
    assert_eq!(
        titles(&boards, PRIVATE_PROJECT),
        vault(&[LEDGER, AUDIT, PAYOUT])
    );
    let ledger = held(&boards, PRIVATE_PROJECT, LEDGER);
    assert!(ledger.open && ledger.body.contains(AGAIN), "{ledger:?}");
    let audit = held(&boards, PRIVATE_PROJECT, AUDIT);
    assert!(
        !audit.open && audit.status.as_deref() == Some("Cancelled"),
        "{audit:?}"
    );
    landed(&boards, LEDGER, "updated");
    landed(&boards, AUDIT, "updated");
    landed(&boards, PAYOUT, "created");
    closes(&mut boards);
}

/// The shipped configuration with both hooks, its content-write caps taking two tickets a call.
fn capped() -> String {
    format!("{HOOKED}governor:\n  max_content_writes_per_minute: 2\n")
}

/// A clock that moves only when waited on, a wait passing at once.
struct Doubled(Mutex<DateTime<Utc>>);

impl Clock for Doubled {
    fn now(&self) -> DateTime<Utc> {
        *self.0.lock().expect("the clock")
    }

    fn sleep(&self, duration: Duration) -> Pending<'_, ()> {
        *self.0.lock().expect("the clock") += chrono::Duration::from_std(duration).expect("a wait");
        Box::pin(async {})
    }
}

/// One publish by the library in this process, as the binary runs it over the same world and
/// boards but for its clock: the governor's content-write window is a real minute, which the
/// binary can only sleep out, so `clock` passes each wait at once (manager ruling `a0`).
/// Answers its document, every request the boards received meanwhile, and how many times the
/// governor held a call for the content-write caps.
fn governed_publish(boards: &Boards, clock: &Arc<Doubled>) -> (Value, Vec<Sent>, usize) {
    let settings = resolve(&Inputs {
        config_file: None,
        set: Vec::new(),
        destination: None,
        drafts_source: None,
        store: None,
        environment: boards.world.environment(),
        working_directory: boards.world.root.clone(),
        hostname: None,
    })
    .expect("the world's configuration resolves");
    let before = boards.github.addressed().len();
    let parts = Parts {
        clock: clock.clone(),
        readings: None,
        notices: Arc::new(|_: &str| {}),
    };
    let published = governor::with_parts(parts, || {
        onefollowup::api::publish(
            &settings,
            BatchArgs {
                batch: BATCH.to_owned(),
            },
        )
    })
    .expect("the publish completes");
    let published = serde_json::to_value(&published).expect("JSON");
    let waits = published["governor"]["waits"].as_array().expect("waits");
    assert!(
        waits
            .iter()
            .all(|wait| wait["reason"] == "content-per-minute" && wait["seconds"] == json!(60)),
        "every hold is the content-write minute's: {published}"
    );
    let holds = waits.len();
    (published, sent_since(boards, before), holds)
}

#[test]
fn a_capped_batch_keeps_a_refused_private_board_to_its_own_tickets_in_every_part() {
    let mut boards = configured(BATCH, &[TERM], &capped());
    // Two tickets a call: two parts, each one public ticket and one private.
    let pass = staged(&mut boards, &[LAYOUT, LEDGER, ZOOM, AUDIT]);
    let from = boards.github.addressed().len();
    let clock = Arc::new(Doubled(Mutex::new(Utc::now())));

    // The private board refuses every write: each part is refused whole and sent again per
    // landing source, and the part after a refused one is still sent.
    boards.github.refuse_writes_on(&[PRIVATE_PROJECT]);
    let (published, _, holds) = governed_publish(&boards, &clock);
    assert_eq!(
        calls(&published),
        named(&[("copy", 2), ("locate", 2), ("copy", 1), ("copy", 1)].repeat(2)),
        "{published}"
    );
    // Every resent call is a governed copy call within the same caps: the first part's
    // refused creates filled the minute, so its public resend, the second part and that
    // part's public resend each wait one out.
    assert_eq!(holds, 3, "{published}");
    assert_eq!(titles(&boards, PUBLIC_PROJECT), filed(&[LAYOUT, ZOOM]));
    assert_eq!(titles(&boards, PRIVATE_PROJECT), Vec::<String>::new());
    landed(&boards, LAYOUT, "created");
    landed(&boards, ZOOM, "created");
    refused_by_the_private_board(&boards, LEDGER);
    refused_by_the_private_board(&boards, AUDIT);
    stays_open(&boards, &[LEDGER, AUDIT]);

    // The private board takes writes again: the next publish copies the private tickets alone.
    boards.github.refuse_writes_on(&[]);
    let (published, sent, holds) = governed_publish(&boards, &clock);
    assert_eq!(calls(&published), named(&[("copy", 2)]), "{published}");
    assert_eq!(holds, 1, "{published}");
    assert_eq!(ticket_writes_to_public(&sent), Vec::<&Sent>::new());
    assert_eq!(titles(&boards, PRIVATE_PROJECT), vault(&[LEDGER, AUDIT]));
    assert_eq!(titles(&boards, PUBLIC_PROJECT), filed(&[LAYOUT, ZOOM]));
    landed(&boards, LEDGER, "created");
    landed(&boards, AUDIT, "created");
    closes(&mut boards);

    nothing_private_reaches_the_public_board(&sent_since(&boards, from), &pass);
}

#[test]
fn a_capped_mixed_batch_no_board_refuses_is_sent_in_one_copy_call_a_part() {
    let mut boards = configured(BATCH, &[TERM], &capped());
    staged(&mut boards, &[LAYOUT, LEDGER, ZOOM, AUDIT]);
    let clock = Arc::new(Doubled(Mutex::new(Utc::now())));
    let (published, _, holds) = governed_publish(&boards, &clock);
    assert_eq!(
        calls(&published),
        named(&[("copy", 2), ("copy", 2)]),
        "{published}"
    );
    assert_eq!(holds, 1, "the second part waits the first one's minute out");
    assert_eq!(titles(&boards, PUBLIC_PROJECT), filed(&[LAYOUT, ZOOM]));
    assert_eq!(titles(&boards, PRIVATE_PROJECT), vault(&[LEDGER, AUDIT]));
    closes(&mut boards);
}
