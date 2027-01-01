//! Every write path held to the board's ownership fields, through onetaskgraph's real GitHub
//! Projects source at a loopback GitHub served in process (`board_loopback`): publish's bound
//! copy, a re-estimate, and a comment pass's settle. (`crates/onefollowup-e2e`'s
//! `takeover_writes` runs the same journeys against the built binary.)
//!
//! A ticket a person reassigned to this host while its record names another host, a person's
//! comment on it still unanswered, is under takeover: each of the three is withheld into
//! `pending.json`, "awaiting the takeover", and the record keeps the other host; a later
//! batch's evidence comment on it is no such write, and lands meanwhile. The next
//! ordinary pass lists it as taken over and answers the comment; once a verified reply does,
//! the record carries the Host field's host and the Owning runs field's lines, and the withheld
//! publish writes go out on the next `publish` and land.
//!
//! A ticket of this host whose Owning runs field a person edited carries the field's lines into
//! its record on each of the three paths, and the field keeps the person's text: none of them
//! writes it.

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use crate::answering::pending;
use crate::board_loopback::BoardGitHub;
use crate::loopback_comments::{Comment, Item, Ledger, RECORD_KEY, body, lines};
use crate::world::{HOST, Ticket, World, answer};

/// The host every journey's own tickets name.
pub const THIS_HOST: &str = HOST;

/// The board's owner and project number, and the repository its issues live in.
pub const OWNER: &str = "example";
pub const NUMBER: u64 = 7;
pub const ISSUES: &str = "example/widgets";

/// The host every other host's tickets name.
pub const OTHER_HOST: &str = "build-host-2";

/// This host's configuration.
pub const CONFIG: &str = "host_label: build-host-1\n";

/// The ticket record and visible body a batch's sound ticket for `root_cause` carries, as
/// the verify loop files one, on `host` and owned by `runs`: `(title, record, body)`.
#[must_use]
pub fn filed_record(root_cause: &str, host: &str, runs: &[&str]) -> (String, Value, String) {
    let rendered = Ticket::new(
        root_cause,
        &format!("the {root_cause} breaks saving"),
        &[&format!("drafts:{}/drafts/x", runs[0])],
    )
    .render(runs[0]);
    let (front, visible) = rendered
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .expect("front matter");
    let title = front
        .lines()
        .find_map(|line| line.strip_prefix("title: "))
        .expect("a title")
        .trim_matches('"')
        .to_owned();
    let mut record: Value = serde_json::from_str(
        front
            .lines()
            .find_map(|line| line.trim().strip_prefix(&format!("{RECORD_KEY}: ")))
            .expect("a record"),
    )
    .expect("JSON");
    // A filed ticket's record carries the estimate its board priority was written from.
    record["priority_estimate"] = json!("medium");
    record["host"] = json!(host);
    record["owning_runs"] = json!(runs);
    (title, record, visible.trim_end().to_owned())
}

/// A ticket on the board, issue `I_<number>`: its record names `host` and `runs`, its fields
/// project them as onetaskgraph wrote them, open in the Backlog, last changed `at`.
#[must_use]
pub fn ticket(number: u64, root_cause: &str, host: &str, runs: &[&str], at: DateTime<Utc>) -> Item {
    let runs_owned: Vec<String> = runs.iter().map(|run| (*run).to_owned()).collect();
    let (title, record, visible) = filed_record(root_cause, host, runs);
    Item {
        id: format!("I_{number}"),
        number,
        title,
        body: body(&visible, &record),
        open: true,
        status: "Backlog".to_owned(),
        priority: "Medium".to_owned(),
        host: Some(host.to_owned()),
        runs: Some(lines(&runs_owned)),
        indexed_host: None,
        origin: None,
        parent: None,
        comments: Vec::new(),
        updated_at: at,
    }
}

/// `item` with a person's comment `n` on it, by `author`, at `at` — its issue changed then.
pub fn commented(item: &mut Item, author: &str, at: DateTime<Utc>, text: &str) -> String {
    let id = format!("IC_{}_{}", item.id, item.comments.len() + 1);
    item.comments.push(Comment {
        id: id.clone(),
        author: author.to_owned(),
        bot: false,
        body: text.to_owned(),
        created_at: at,
        updated_at: at,
    });
    if at > item.updated_at {
        item.updated_at = at;
    }
    id
}

/// An instant `minutes` before now, to the second.
#[must_use]
pub fn ago(minutes: i64) -> DateTime<Utc> {
    let now = Utc::now() - Duration::minutes(minutes);
    DateTime::from_timestamp(now.timestamp(), 0).expect("an instant")
}

/// A board of this repository's shape holding `items`.
#[must_use]
pub fn board(items: Vec<Item>) -> Ledger {
    let mut ledger = Ledger::new(OWNER, NUMBER, ISSUES);
    ledger.items = items;
    ledger
}

/// A world whose `followups` destination is the loopback's board, projecting `host` and
/// `owning_runs` onto its `Host` and `Owning runs` fields, beside a local-md `drafts`; its
/// governor's state under a home of its own.
pub fn world(github: &BoardGitHub, config: &str) -> (World, tempfile::TempDir) {
    let mut world = World::new(&[], config);
    std::fs::write(
        world.root.join("onetaskgraph.yaml"),
        format!(
            "sources:
  drafts:
    plugin: local-md
    config:
      root: drafts-root
  followups:
    plugin: github-projects
    config:
      owner: {OWNER}
      project_number: {NUMBER}
      endpoint: {endpoint}
      token_env: LOOPBACK_TOKEN
      repository: {ISSUES}
      priority_mapping: {{}}
      metadata_fields:
        - {{field: Host, key: orchestrator.follow-up, path: [host]}}
        - {{field: Owning runs, key: orchestrator.follow-up, path: [owning_runs]}}
      pacing:
        min_mutation_interval_ms: 0
",
            endpoint = github.endpoint()
        ),
    )
    .expect("the store");
    std::fs::create_dir_all(world.root.join("drafts-root/tasks")).expect("the drafts root");
    let state = tempfile::tempdir().expect("a state home");
    world.variables.extend([
        // A loopback board's token: it reaches nothing but this test's server.
        ("LOOPBACK_TOKEN".to_owned(), "loopback".to_owned()),
        (
            "XDG_STATE_HOME".to_owned(),
            state.path().display().to_string(),
        ),
        // A test driving the real GitHub plugin at a fake host (AGENTS.md).
        (
            "DBUS_SESSION_BUS_ADDRESS".to_owned(),
            "disabled:".to_owned(),
        ),
    ]);
    (world, state)
}

/// Write `followups`' watermark as an earlier pass of this host left it: its next gathering
/// reads from `since`.
pub fn mark(world: &World, since: DateTime<Utc>) {
    let path = world.work().join("feedback/.watermark-followups.json");
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("the feedback directory");
    let spelled = since.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&json!({
            "schema": 1,
            "board": "followups",
            "since": spelled,
            "queried_at": spelled,
        }))
        .expect("JSON")
            + "\n",
    )
    .expect("the watermark");
}

/// The text every journey's agent edits in a ticket it changes: its fix's first sentence.
pub const FIX: &str = "Read the window size once per save.";

/// What the answering agent does with one feedback file: replies to every comment it quotes,
/// through GitHub, each carrying the marker of `verdict`; edits the ticket of each issue in
/// `changes` by rewriting its fix; and writes its account.
pub fn dispatch(
    github: &BoardGitHub,
    batch: &str,
    feedback: &std::path::Path,
    verdict: &str,
    changes: &[String],
) -> Vec<crate::answering::Quoted> {
    let quoted = crate::answering::quoted(feedback);
    let mut responses = Vec::new();
    let mut edited: Vec<std::path::PathBuf> = Vec::new();
    for one in &quoted {
        let issue = one.issue.split_once(':').map_or("", |(_, id)| id);
        let marker = if verdict == "confirms" {
            &one.confirms
        } else {
            &one.does_not_confirm
        };
        let reply = github.post(
            issue,
            &format!(
                "{}\n\nThank you: the ticket now says so.\n\n{marker}",
                one.opening
            ),
        );
        if changes.contains(&one.issue) && !edited.contains(&one.ticket) {
            crate::answering::edit_ticket(
                &one.ticket,
                FIX,
                "Read the window size once per save, before the indicator shows.",
            );
            edited.push(one.ticket.clone());
        }
        responses.push(crate::answering::response(
            one,
            &reply,
            verdict,
            "Read the ticket against the comment.",
        ));
    }
    crate::answering::account(feedback, batch, &responses);
    quoted
}

/// One comment pass as a host runs it, phase by phase: gather, launch each batch's dispatch
/// (`dispatch`, the issues in `changes` getting a ticket change), check each account, and
/// settle — `between` run after the dispatches and before the settle. Answers the gathering's
/// and the settle's printed results, and each launch's `(batch, feedback file)`. Every reply
/// confirms the comment.
pub fn pass(
    world: &mut World,
    github: &BoardGitHub,
    changes: &[String],
    between: impl FnOnce(&BoardGitHub),
) -> (Value, Value, Vec<(String, std::path::PathBuf)>) {
    pass_replying(world, github, "confirms", changes, between)
}

/// [`pass`], every reply carrying `verdict`.
pub fn pass_replying(
    world: &mut World,
    github: &BoardGitHub,
    verdict: &str,
    changes: &[String],
    between: impl FnOnce(&BoardGitHub),
) -> (Value, Value, Vec<(String, std::path::PathBuf)>) {
    let gathered = world.ok("gather", &["comments", "gather"], "");
    let snapshot = gathered["snapshot"]
        .as_str()
        .expect("a snapshot")
        .to_owned();
    let launched = crate::answering::launches(&world.ok(
        "launches",
        &["comments", "launches", "--snapshot", &snapshot],
        "",
    ));
    for (batch, feedback) in &launched {
        dispatch(github, batch, feedback, verdict, changes);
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
    between(github);
    let settled = world.ok(
        "settle",
        &["comments", "settle", "--snapshot", &snapshot],
        "",
    );
    (gathered, settled, launched)
}

/// The comment ids a gathering selected for `batch`.
#[must_use]
pub fn selected(gathered: &Value, batch: &str) -> Vec<String> {
    gathered["selection"][batch]
        .as_array()
        .into_iter()
        .flatten()
        .map(|comment| comment["comment"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// The batch that files the ticket, and re-copies it on its re-dispatch.
const P: &str = "nightly-2026-11-20";
/// A later batch whose draft recurs as the ticket: an evidence comment and a re-estimate.
const Q: &str = "nightly-2026-11-22";
/// Batches a person adds to the ticket's Owning runs field.
const B: &str = "nightly-2026-11-05";
const C: &str = "nightly-2026-11-06";

const SLUG: &str = "layout-save-reads-size-twice";
const TITLE: &str = "a layout save reads one window size";
/// The ticket `P` files: the board's second issue, after `P`'s project issue.
const ISSUE: &str = "I_2";
const ITEM: &str = "followups:I_2";
/// What `P`'s re-dispatch adds to the ticket's evidence.
const AGAIN: &str = "Seen again on the next run.";

/// `P`'s project issue on the board, its origin field naming the drafts project: a copy files
/// `P`'s ticket under it, as onetaskgraph's `CopyScope::Tasks` does.
fn project() -> Item {
    let mut project = ticket(1, "unused", THIS_HOST, &[P], ago(900));
    project.title = P.to_owned();
    project.body = format!(
        "\n\n<!-- onetaskgraph.metadata\n{}\n-->",
        json!({"onetaskgraph.item_kind": "project"})
    );
    project.host = None;
    project.runs = None;
    project.origin = Some(format!("drafts:{P}"));
    project
}

/// A world whose batch `P` filed its ticket on the loopback board as `I_2`, published and
/// settled; the watermark two hours back. Answers the board, the world, its state home, and
/// `P`'s draft.
fn filed() -> (BoardGitHub, World, tempfile::TempDir, String) {
    let github = BoardGitHub::serving(board(vec![project()]));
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
    let ledger = github.ledger();
    let filed = ledger.item(ISSUE);
    assert_eq!(filed.host.as_deref(), Some(THIS_HOST));
    assert_eq!(filed.runs.as_deref(), Some(P));
    (github, world, state, draft)
}

/// `P` re-dispatched: its ticket's evidence grown, re-copied to its bound item, checked.
fn recopied(world: &mut World, draft: &str) {
    world.ok("prepare", &["prepare", "--batch", P, "--unanswered"], "");
    let mut again = Ticket::new(SLUG, TITLE, &[draft]);
    again.evidence.push_str(&format!(" {AGAIN}"));
    world.ticket(P, &again);
    world.ok("agent", &["ticket", "copy", "--batch", P, SLUG], "");
    let checked = world.ok("check", &["check", "--batch", P], "");
    assert_eq!(checked["sound"], true, "{checked}");
}

/// `Q`'s draft recurring as the ticket: its evidence comment and its re-estimate, checked.
fn recurred(world: &mut World) {
    let draft = world.draft(Q, TITLE, &["src/layout.rs"], "Seen again.\n");
    world.ok("prepare", &["prepare", "--batch", Q], "");
    world.ok(
        "agent",
        &[
            "ticket",
            "comment",
            "--batch",
            Q,
            "--item",
            ITEM,
            "--root-cause",
            SLUG,
        ],
        "Host build-host-1: the layout save read one window size again.\n",
    );
    world.ok("agent", &["ticket", "re-estimate", "--batch", Q, ITEM], "");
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

/// The host the ticket's record names.
fn record_host(ledger: &Ledger) -> String {
    ledger.item(ISSUE).record()["host"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// The batches the ticket's record names as its owners.
fn record_runs(ledger: &Ledger) -> Value {
    ledger.item(ISSUE).record()["owning_runs"].clone()
}

/// The board writes to the ticket after the first `from`, comments aside, by what they wrote.
fn written_since(ledger: &Ledger, from: usize) -> Vec<String> {
    ledger.writes[from..]
        .iter()
        .filter(|write| write.issue == ISSUE && write.what != "comment")
        .map(|write| write.what.clone())
        .collect()
}

/// Each outcome `printed` records for the ticket's item, by its op.
fn outcomes(printed: &Value) -> Vec<(String, String)> {
    printed["outcomes"]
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
        .collect()
}

/// The `pending.json` entries naming the ticket's item for `batch`.
fn withheld(world: &World, batch: &str) -> Vec<Value> {
    pending(world)
        .into_iter()
        // `pending.json` spells the batch `run`.
        .filter(|entry| entry["item"] == ITEM && entry["run"] == batch)
        .collect()
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one takeover, from its start to its end"
)]
fn every_write_to_a_ticket_under_takeover_waits_until_its_comments_are_answered() {
    let (github, mut world, _state, draft) = filed();
    let earlier = github.edit_ledger(|ledger| {
        commented(
            ledger.item_mut(ISSUE),
            "alice",
            ago(60),
            "Does every layout lose its size?",
        )
    });

    // An earlier pass's agent changes the ticket. Before its settle, the ticket is taken over:
    // build-host-2 had taken it (its record names that host), a person reassigns its Host field
    // here and comments on it.
    let mut unanswered = String::new();
    let (gathered, settled, _) = pass(&mut world, &github, &[ITEM.to_owned()], |github| {
        github.edit_ledger(|ledger| {
            let item = ledger.item_mut(ISSUE);
            let mut record = item.record();
            record["host"] = json!(OTHER_HOST);
            item.body = body(item.visible(), &record);
            unanswered = commented(item, "bob", ago(1), "Is this still happening after 2.4?");
        });
    });
    assert_eq!(selected(&gathered, P), [earlier.as_str()], "{gathered}");
    let from = github.ledger().writes.len();
    assert_eq!(settled["settled"][0]["writes"], 0, "{settled}");
    let entries = withheld(&world, P);
    assert!(
        entries.iter().any(|entry| entry["error"]
            .as_str()
            .is_some_and(|error| error.contains("is awaiting the takeover"))),
        "the earlier snapshot's settle withholds its change: {entries:?} {settled}"
    );

    // P's re-dispatch re-copies the ticket to its bound item; Q re-estimates it.
    recopied(&mut world, &draft);
    let copied = world.ok("publish", &["publish", "--batch", P], "");
    assert_eq!(
        outcomes(&copied),
        [("copy".to_owned(), "awaiting-takeover".to_owned())],
        "{copied}"
    );
    recurred(&mut world);
    let estimated = world.ok("publish", &["publish", "--batch", Q], "");
    assert!(
        outcomes(&estimated).contains(&("re-estimate".to_owned(), "awaiting-takeover".to_owned())),
        "{estimated}"
    );
    // Q's evidence comment is no write the takeover waits for: it lands now.
    assert!(
        outcomes(&estimated).contains(&("comment".to_owned(), "written".to_owned())),
        "{estimated}"
    );
    for batch in [P, Q] {
        let entries = withheld(&world, batch);
        assert!(
            entries.iter().any(|entry| entry["error"]
                .as_str()
                .is_some_and(|error| error.contains("is awaiting the takeover"))),
            "{batch}'s write is named in pending.json: {:?}",
            pending(&world)
        );
    }
    let ledger = github.ledger();
    assert_eq!(
        record_host(&ledger),
        OTHER_HOST,
        "the record keeps its host"
    );
    assert_eq!(
        written_since(&ledger, from),
        Vec::<String>::new(),
        "nothing is written to a ticket under takeover"
    );
    assert!(!ledger.item(ISSUE).visible().contains(AGAIN));

    // The next ordinary pass lists it as taken over and answers the person's comment.
    let (gathered, settled, _) = pass(&mut world, &github, &[], |_| {});
    assert_eq!(gathered["takeovers"], json!([ITEM]), "{gathered}");
    assert!(
        selected(&gathered, P).contains(&unanswered),
        "the comment the takeover waits on is answered: {gathered}"
    );
    assert!(
        settled["settled"][0]["verified"].as_u64() >= Some(1),
        "{settled}"
    );
    let ledger = github.ledger();
    assert_eq!(
        record_host(&ledger),
        THIS_HOST,
        "the record carries the Host field's host"
    );
    assert_eq!(
        record_runs(&ledger),
        json!([P]),
        "and the Owning runs field's lines"
    );

    // The withheld publish writes go out on the next publish, and land. `Q`'s first: its
    // re-estimate carries the content its prepare read, and the loopback's items all changed
    // within GitHub's minute, so no version holds a write to them as one would hours into a
    // real takeover.
    for batch in [Q, P] {
        let published = world.ok("publish", &["publish", "--batch", batch], "");
        assert!(
            outcomes(&published)
                .iter()
                .all(|(_, outcome)| outcome != "awaiting-takeover"),
            "{published}"
        );
        world.ok("settle", &["settle", "--batch", batch], "");
        let still: Vec<Value> = withheld(&world, batch)
            .into_iter()
            .filter(|entry| {
                entry["error"]
                    .as_str()
                    .is_some_and(|error| error.contains("awaiting"))
            })
            .collect();
        assert_eq!(
            still,
            Vec::<Value>::new(),
            "{batch}: nothing awaits the takeover"
        );
    }
    let ledger = github.ledger();
    assert!(
        ledger.item(ISSUE).visible().contains(AGAIN),
        "the re-copy landed"
    );
    assert_eq!(
        ledger
            .item(ISSUE)
            .comments
            .iter()
            .filter(|comment| comment.body.contains("read one window size again"))
            .count(),
        1,
        "Q's evidence comment landed once"
    );
    assert_eq!(record_host(&ledger), THIS_HOST);
}

#[test]
fn each_write_path_carries_a_persons_owning_runs_edit_and_keeps_their_text() {
    let (github, mut world, _state, draft) = filed();
    // Each step a person adds one batch to the field; the write that follows carries it.
    let edit = |github: &BoardGitHub, runs: &[&str]| -> String {
        let text = lines(&runs.iter().map(|run| (*run).to_owned()).collect::<Vec<_>>());
        github.edit_ledger(|ledger| ledger.item_mut(ISSUE).runs = Some(text.clone()));
        text
    };

    // Publish's bound copy.
    let text = edit(&github, &[P, B]);
    let from = github.ledger().writes.len();
    recopied(&mut world, &draft);
    let copied = world.ok("publish", &["publish", "--batch", P], "");
    assert_eq!(
        outcomes(&copied),
        [("copy".to_owned(), "updated".to_owned())],
        "{copied}"
    );
    world.ok("settle", &["settle", "--batch", P], "");
    let ledger = github.ledger();
    assert_eq!(
        record_runs(&ledger),
        json!([P, B]),
        "the bound copy carries it"
    );
    assert_eq!(ledger.item(ISSUE).runs.as_deref(), Some(text.as_str()));
    assert!(
        !written_since(&ledger, from).contains(&"Owning runs".to_owned()),
        "{:?}",
        written_since(&ledger, from)
    );

    // A re-estimate.
    let text = edit(&github, &[P, B, C]);
    let from = github.ledger().writes.len();
    recurred(&mut world);
    let estimated = world.ok("publish", &["publish", "--batch", Q], "");
    assert!(
        outcomes(&estimated).contains(&("re-estimate".to_owned(), "written".to_owned())),
        "{estimated}"
    );
    world.ok("settle", &["settle", "--batch", Q], "");
    let ledger = github.ledger();
    assert_eq!(
        record_runs(&ledger),
        json!([P, B, C]),
        "the re-estimate carries it"
    );
    assert_eq!(ledger.item(ISSUE).runs.as_deref(), Some(text.as_str()));
    assert!(
        !written_since(&ledger, from).contains(&"Owning runs".to_owned()),
        "{:?}",
        written_since(&ledger, from)
    );

    // A comment pass's settle. The batch the person added last, `C`, owns the ticket: this
    // checkout holds no ticket of `C`'s, so its answering agent edits the ticket `P` authored,
    // and the board shows it rendered once.
    let text = edit(&github, &[P, B, C]);
    let collapsed = github
        .ledger()
        .item(ISSUE)
        .visible()
        .matches("<details>")
        .count();
    let comment = github.edit_ledger(|ledger| {
        commented(
            ledger.item_mut(ISSUE),
            "alice",
            ago(1),
            "Does every layout lose its size?",
        )
    });
    let from = github.ledger().writes.len();
    let (gathered, settled, _) = pass(&mut world, &github, &[ITEM.to_owned()], |_| {});
    assert_eq!(selected(&gathered, C), [comment.as_str()], "{gathered}");
    assert_eq!(settled["settled"][0]["verified"], 1, "{settled}");
    let ledger = github.ledger();
    assert!(
        ledger
            .item(ISSUE)
            .visible()
            .contains("once per save, before the indicator shows"),
        "the settle wrote the change: {settled}"
    );
    assert_eq!(
        ledger.item(ISSUE).visible().matches("<details>").count(),
        collapsed,
        "the ticket is rendered once, never its rendering again"
    );
    assert_eq!(
        record_runs(&ledger),
        json!([P, B, C]),
        "the settle carries it"
    );
    assert_eq!(ledger.item(ISSUE).runs.as_deref(), Some(text.as_str()));
    assert!(
        !written_since(&ledger, from).contains(&"Owning runs".to_owned()),
        "{:?}",
        written_since(&ledger, from)
    );
}

#[test]
fn a_write_to_a_ticket_reassigned_away_or_with_a_shortened_owning_runs_field_waits_and_keeps_its_publish_open()
 {
    let (github, mut world, _state, draft) = filed();
    let from = github.ledger().writes.len();

    // A person reassigns the ticket's Host field to another host: publish reads
    // it there, and its re-copy waits.
    github.edit_ledger(|ledger| ledger.item_mut(ISSUE).host = Some(OTHER_HOST.to_owned()));
    recopied(&mut world, &draft);
    let copied = world.ok("publish", &["publish", "--batch", P], "");
    assert_eq!(
        outcomes(&copied),
        [("copy".to_owned(), "reassigned-away".to_owned())],
        "{copied}"
    );
    world.ok("settle", &["settle", "--batch", P], "");
    let entries = withheld(&world, P);
    assert!(
        entries.iter().any(|entry| entry["state"] == "withheld"
            && entry["error"]
                .as_str()
                .is_some_and(|error| error.starts_with("reassigned-away: "))),
        "settle keeps the held copy's publish open, named in pending.json: {:?}",
        pending(&world)
    );

    // Back on this host, its Owning runs field shortened past the field's limit and naming
    // batches the record does not: no write may carry it, so the re-copy waits again.
    github.edit_ledger(|ledger| {
        let item = ledger.item_mut(ISSUE);
        item.host = Some(THIS_HOST.to_owned());
        item.runs = Some(format!("{B}\n… 2 more lines in this item's metadata"));
    });
    let copied = world.ok("publish", &["publish", "--batch", P], "");
    assert_eq!(
        outcomes(&copied),
        [("copy".to_owned(), "owning-runs-shortened".to_owned())],
        "{copied}"
    );
    let ledger = github.ledger();
    assert_eq!(
        written_since(&ledger, from),
        Vec::<String>::new(),
        "nothing is written while the board holds it"
    );
    assert_eq!(
        record_runs(&ledger),
        json!([P]),
        "the record keeps its runs"
    );

    // Once the field reads whole again, the next publish sends the re-copy, and it lands.
    github.edit_ledger(|ledger| ledger.item_mut(ISSUE).runs = Some(lines(&[P.to_owned()])));
    let copied = world.ok("publish", &["publish", "--batch", P], "");
    assert_eq!(
        outcomes(&copied),
        [("copy".to_owned(), "updated".to_owned())],
        "{copied}"
    );
    world.ok("settle", &["settle", "--batch", P], "");
    assert_eq!(withheld(&world, P), Vec::<Value>::new(), "nothing waits");
    assert!(github.ledger().item(ISSUE).visible().contains(AGAIN));
}

/// Publish `P`'s re-copy, hold that it is withheld under `kind`, saying `why`, and that nothing
/// reached the ticket.
fn held_back(github: &BoardGitHub, world: &mut World, kind: &str, why: &str) {
    let from = github.ledger().writes.len();
    let copied = world.ok("publish", &["publish", "--batch", P], "");
    assert_eq!(
        outcomes(&copied),
        [("copy".to_owned(), kind.to_owned())],
        "{copied}"
    );
    assert!(copied.to_string().contains(why), "{why}: {copied}");
    assert_eq!(
        github.ledger().writes.len(),
        from,
        "{why}: nothing is written"
    );
}

#[test]
fn a_ticket_unreadable_then_hosted_by_none_then_gone_is_written_nothing_until_it_is_this_hosts() {
    let (github, mut world, _state, draft) = filed();
    recopied(&mut world, &draft);

    // GitHub refuses the read of the ticket's fields: nothing says whose it is.
    github.refuse(true);
    held_back(
        &github,
        &mut world,
        "store-refused",
        &format!("reading the Host field of {ITEM} failed, so nothing was written to it"),
    );
    github.refuse(false);

    // A person clears the Host field.
    github.edit_ledger(|ledger| ledger.item_mut(ISSUE).host = None);
    held_back(
        &github,
        &mut world,
        "reassigned-away",
        &format!("{ITEM} is reassigned away: its Host field names no host"),
    );

    // A person takes the ticket off the board altogether.
    let mut item = github.ledger().item(ISSUE).clone();
    github.edit_ledger(|ledger| ledger.items.retain(|one| one.id != ISSUE));
    held_back(
        &github,
        &mut world,
        "reassigned-away",
        &format!("{ITEM} is reassigned away: it is gone from `followups`"),
    );

    // Back, and this host's: the next publish sends the re-copy.
    item.host = Some(THIS_HOST.to_owned());
    github.edit_ledger(|ledger| ledger.items.push(item));
    let copied = world.ok("publish", &["publish", "--batch", P], "");
    assert_eq!(
        outcomes(&copied),
        [("copy".to_owned(), "updated".to_owned())],
        "{copied}"
    );
    assert!(github.ledger().item(ISSUE).visible().contains(AGAIN));
}

#[test]
fn an_evidence_comment_waits_with_its_items_writes_while_their_route_command_fails() {
    let (github, mut world, _state, _) = filed();
    // From here on every ticket's route runs a command, and that command fails.
    std::fs::write(
        world.root.join("onefollowup.yaml"),
        format!("{CONFIG}routes:\n  - name: paged\n    command: [pager]\n"),
    )
    .expect("the configuration");
    world.script(
        "pager",
        "cat >/dev/null\necho 'the pager is down' >&2\nexit 1",
    );
    let from = github.ledger().writes.len();
    recurred(&mut world);
    let published = world.ok("publish", &["publish", "--batch", Q], "");
    assert_eq!(
        outcomes(&published),
        [
            ("comment".to_owned(), "route-command-failed".to_owned()),
            ("re-estimate".to_owned(), "route-command-failed".to_owned()),
        ],
        "{published}"
    );
    let comment = world
        .receipts(Q)
        .into_iter()
        .find(|receipt| receipt["command"] == "comment")
        .expect("the comment's receipt");
    assert_eq!(
        comment["outcome"]["error"]["kind"], "route-command-failed",
        "{comment}"
    );
    let ledger = github.ledger();
    assert_eq!(
        ledger.writes[from..]
            .iter()
            .filter(|write| write.issue == ISSUE)
            .count(),
        0,
        "nothing reaches the ticket, its comment included: {:?}",
        &ledger.writes[from..]
    );
}

/// The ticket `P` filed, answered from another checkout of this host: one holding no batch's
/// receipts, state or authored ticket, its watermark two hours back. The person adds `B` to
/// the ticket's Owning runs field, last, and comments; `B` owns it. Answers that checkout and
/// its state home, the comment, and how many collapsed blocks the board's rendering shows.
fn answered_elsewhere(github: &BoardGitHub) -> (World, tempfile::TempDir, String, usize) {
    let (clone, state) = world(github, CONFIG);
    mark(&clone, ago(120));
    let comment = github.edit_ledger(|ledger| {
        let item = ledger.item_mut(ISSUE);
        item.runs = Some(lines(&[P.to_owned(), B.to_owned()]));
        commented(item, "alice", ago(1), "Does every layout lose its size?")
    });
    let rendered = github.ledger().item(ISSUE).visible().to_owned();
    let collapsed = rendered.matches("<details>").count();
    assert!(
        collapsed > 0 && rendered.contains(FIX),
        "the board shows the ticket as the renderer wrote it: {rendered}"
    );
    (clone, state, comment, collapsed)
}

#[test]
fn a_batch_added_to_the_owning_runs_field_answers_from_the_listed_rendering_and_settles_it_rendered_once()
 {
    let (github, _filer, _filer_state, _) = filed();
    let (mut clone, _state, comment, collapsed) = answered_elsewhere(&github);
    let from = github.ledger().writes.len();

    let (gathered, settled, _) = pass(&mut clone, &github, &[ITEM.to_owned()], |_| {});
    assert_eq!(selected(&gathered, B), [comment.as_str()], "{gathered}");
    assert_eq!(settled["settled"][0]["verified"], 1, "{settled}");
    assert_eq!(settled["settled"][0]["writes"], 1, "{settled}");
    let ledger = github.ledger();
    let visible = ledger.item(ISSUE).visible();
    assert!(
        visible.contains("once per save, before the indicator shows") && !visible.contains(FIX),
        "the settle wrote B's change: {visible}"
    );
    assert_eq!(
        visible.matches("<details>").count(),
        collapsed,
        "the ticket is rendered once, never its rendering again: {visible}"
    );
    assert_eq!(
        record_runs(&ledger),
        json!([P, B]),
        "the settle carries the field"
    );
    assert_eq!(record_host(&ledger), THIS_HOST);
    assert!(
        !written_since(&ledger, from).contains(&"Owning runs".to_owned()),
        "{:?}",
        written_since(&ledger, from)
    );
    assert_eq!(pending(&clone), Vec::<Value>::new(), "nothing waits");
}

#[test]
fn a_person_editing_the_listed_rendering_before_the_settle_keeps_their_edit_and_withholds_the_change()
 {
    let (github, _filer, _filer_state, _) = filed();
    let (mut clone, _state, comment, _) = answered_elsewhere(&github);
    const EDIT: &str = "A person's note, added after the gathering.";

    let (gathered, settled, _) = pass(&mut clone, &github, &[ITEM.to_owned()], |github| {
        github.edit_ledger(|ledger| {
            let item = ledger.item_mut(ISSUE);
            let visible = format!("{}\n\n{EDIT}", item.visible());
            item.body = body(&visible, &item.record());
        });
    });
    assert_eq!(selected(&gathered, B), [comment.as_str()], "{gathered}");
    assert_eq!(settled["settled"][0]["writes"], 0, "{settled}");
    let visible = github.ledger().item(ISSUE).visible().to_owned();
    assert!(
        visible.contains(EDIT) && visible.contains(FIX),
        "the person's edit stands: {visible}"
    );
    assert!(
        withheld(&clone, B).iter().any(|entry| entry["error"]
            .as_str()
            .is_some_and(|error| error.contains("differs from what onefollowup last wrote"))),
        "the change is withheld against the listed baseline: {:?}",
        pending(&clone)
    );
}

#[test]
fn a_takeover_whose_answers_change_nothing_ends_with_a_record_only_write() {
    let (github, mut world, _state, _) = filed();
    // build-host-2 had taken the ticket (its record names that host); a person reassigns its
    // Host field here and comments on it.
    let comment = github.edit_ledger(|ledger| {
        let item = ledger.item_mut(ISSUE);
        let mut record = item.record();
        record["host"] = json!(OTHER_HOST);
        item.body = body(item.visible(), &record);
        commented(item, "bob", ago(1), "Is this still happening after 2.4?")
    });
    let visible = github.ledger().item(ISSUE).visible().to_owned();
    let from = github.ledger().writes.len();

    // A reply that does not confirm the comment leaves the ticket's estimate as it stood.
    let (gathered, settled, _) =
        pass_replying(&mut world, &github, "does-not-confirm", &[], |_| {});
    assert_eq!(gathered["takeovers"], json!([ITEM]), "{gathered}");
    assert_eq!(selected(&gathered, P), [comment.as_str()], "{gathered}");
    assert_eq!(settled["settled"][0]["verified"], 1, "{settled}");
    assert_eq!(settled["unanswered"], json!([]), "{settled}");
    let ledger = github.ledger();
    assert_eq!(
        record_host(&ledger),
        THIS_HOST,
        "the record carries the Host field's host"
    );
    assert_eq!(record_runs(&ledger), json!([P]));
    assert_eq!(
        ledger.item(ISSUE).visible(),
        visible,
        "the write changes the record alone"
    );
    assert!(
        !written_since(&ledger, from).is_empty(),
        "the takeover ends with a write"
    );
    assert_eq!(pending(&world), Vec::<Value>::new(), "nothing waits");

    // Its record and field now agree: the next pass takes nothing over.
    let gathered = world.ok("gather", &["comments", "gather"], "");
    assert!(
        gathered["takeovers"].as_array().is_none_or(Vec::is_empty),
        "{gathered}"
    );
}

#[test]
fn a_ticket_reassigned_away_between_gathering_and_settle_gets_no_write_from_the_settle() {
    let (github, mut world, _state, _) = filed();
    let comment = github.edit_ledger(|ledger| {
        commented(
            ledger.item_mut(ISSUE),
            "alice",
            ago(1),
            "Does every layout lose its size?",
        )
    });
    let from = github.ledger().writes.len();

    let (gathered, settled, _) = pass(&mut world, &github, &[ITEM.to_owned()], |github| {
        github.edit_ledger(|ledger| ledger.item_mut(ISSUE).host = Some(OTHER_HOST.to_owned()));
    });
    assert_eq!(selected(&gathered, P), [comment.as_str()], "{gathered}");
    assert_eq!(settled["settled"][0]["writes"], 0, "{settled}");
    assert_eq!(
        written_since(&github.ledger(), from),
        Vec::<String>::new(),
        "this host writes nothing to a ticket another host owns"
    );
    assert!(
        withheld(&world, P).iter().any(|entry| entry["error"]
            .as_str()
            .is_some_and(|error| error.contains("is reassigned away"))),
        "the change is withheld, named as reassigned away: {:?}",
        pending(&world)
    );
}

#[test]
fn a_settle_change_waits_while_the_owning_runs_field_reads_shortened_and_disagrees() {
    let (github, mut world, _state, _) = filed();
    let comment = github.edit_ledger(|ledger| {
        commented(
            ledger.item_mut(ISSUE),
            "alice",
            ago(1),
            "Does every layout lose its size?",
        )
    });
    let from = github.ledger().writes.len();

    let (gathered, settled, _) = pass(&mut world, &github, &[ITEM.to_owned()], |github| {
        github.edit_ledger(|ledger| {
            ledger.item_mut(ISSUE).runs =
                Some(format!("{B}\n… 2 more lines in this item's metadata"));
        });
    });
    assert_eq!(selected(&gathered, P), [comment.as_str()], "{gathered}");
    assert_eq!(settled["settled"][0]["writes"], 0, "{settled}");
    let ledger = github.ledger();
    assert_eq!(
        written_since(&ledger, from),
        Vec::<String>::new(),
        "nothing is written while the field disagrees"
    );
    assert_eq!(
        record_runs(&ledger),
        json!([P]),
        "the record keeps its runs"
    );
    assert!(
        withheld(&world, P).iter().any(|entry| entry["error"]
            .as_str()
            .is_some_and(|error| error.contains("so no write may carry it"))),
        "the change is withheld, named: {:?}",
        pending(&world)
    );
}

#[test]
fn a_re_estimate_waits_while_the_owning_runs_field_reads_shortened_and_disagrees() {
    let (github, mut world, _state, _) = filed();
    github.edit_ledger(|ledger| {
        ledger.item_mut(ISSUE).runs = Some(format!("{B}\n… 2 more lines in this item's metadata"));
    });
    let from = github.ledger().writes.len();
    recurred(&mut world);
    let estimated = world.ok("publish", &["publish", "--batch", Q], "");
    assert!(
        outcomes(&estimated)
            .contains(&("re-estimate".to_owned(), "owning-runs-shortened".to_owned())),
        "{estimated}"
    );
    let ledger = github.ledger();
    assert_eq!(
        written_since(&ledger, from),
        Vec::<String>::new(),
        "nothing is written while the field disagrees"
    );
    assert_eq!(
        record_runs(&ledger),
        json!([P]),
        "the record keeps its runs"
    );
}
