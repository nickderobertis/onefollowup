//! What the comment journeys over a GitHub Projects board share: a world whose `followups`
//! destination is onetaskgraph's real GitHub Projects source at the loopback GitHub
//! (`loopback_comments`), projecting each ticket record's `host` onto the board's `Host` text
//! field and its `owning_runs` onto `Owning runs`; tickets placed on that board as earlier
//! batches and people left them; people's comments; and the answering agent's replies, posted
//! through the loopback's GraphQL endpoint as the agent posts one through GitHub.

use std::io::{Read as _, Write as _};

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use crate::loopback_comments::{Comment, Item, Ledger, RECORD_KEY, body, lines};
use crate::loopback_github::LoopbackGitHub;
use crate::world::{HOST, Ticket, World};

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
pub fn filed(root_cause: &str, host: &str, runs: &[&str]) -> (String, Value, String) {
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
    let (title, record, visible) = filed(root_cause, host, runs);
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
pub fn world(github: &LoopbackGitHub, config: &str) -> (World, tempfile::TempDir) {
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

/// Post `text` as a comment on the issue `issue` through the loopback's GraphQL endpoint, as
/// the answering agent posts a reply through GitHub: answers the comment's id.
pub fn post(github: &LoopbackGitHub, issue: &str, text: &str) -> String {
    let request = json!({
        "query": "mutation($input:AddCommentInput!){addComment(input:$input){commentEdge{node{id url}}}}",
        "variables": {"input": {"subjectId": issue, "body": text}},
    })
    .to_string();
    let mut stream =
        std::net::TcpStream::connect(("127.0.0.1", github.port)).expect("the loopback answers");
    write!(
        stream,
        "POST /graphql HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nAuthorization: bearer loopback\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{request}",
        request.len()
    )
    .expect("the request is sent");
    stream
        .shutdown(std::net::Shutdown::Write)
        .expect("the request ends");
    let mut answer = String::new();
    // The loopback keeps the connection for a next request; one answer is all this reads.
    let mut buffer = [0_u8; 4096];
    loop {
        let read = stream.read(&mut buffer).expect("the answer");
        if read == 0 {
            break;
        }
        answer.push_str(&String::from_utf8_lossy(&buffer[..read]));
        if let Some(at) = answer.find("\r\n\r\n") {
            let length: usize = answer[..at]
                .lines()
                .find_map(|line| {
                    line.to_lowercase()
                        .strip_prefix("content-length:")
                        .map(|value| value.trim().parse().unwrap_or(0))
                })
                .unwrap_or(0);
            if answer.len() >= at + 4 + length {
                break;
            }
        }
    }
    let payload: Value =
        serde_json::from_str(&answer[answer.find("\r\n\r\n").expect("a body") + 4..])
            .expect("JSON");
    payload["data"]["addComment"]["commentEdge"]["node"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("a reply was added: {payload}"))
        .to_owned()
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
    github: &LoopbackGitHub,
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
        let reply = post(
            github,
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
/// and the settle's printed results, and each launch's `(batch, feedback file)`.
pub fn pass(
    world: &mut World,
    github: &LoopbackGitHub,
    changes: &[String],
    between: impl FnOnce(&LoopbackGitHub),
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
        dispatch(github, batch, feedback, "confirms", changes);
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

/// How many comments on the issue `issue` are replies the token's account posted to `comment`.
#[must_use]
pub fn replies(ledger: &Ledger, issue: &str, comment: &str) -> usize {
    ledger
        .item(issue)
        .comments
        .iter()
        .filter(|one| one.author == crate::loopback_comments::BOT_LOGIN)
        .filter(|one| {
            one.body
                .contains(&format!("kind=\"reply\" answers=\"{comment}\""))
        })
        .count()
}

/// Whether `printed` names the issue `issue` anywhere.
#[must_use]
pub fn names(printed: &Value, issue: &str) -> bool {
    printed
        .to_string()
        .contains(&format!("followups:{issue}\""))
}
