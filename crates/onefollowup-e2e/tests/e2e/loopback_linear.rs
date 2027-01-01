//! Linear on 127.0.0.1, as far as one `onefollowup prepare` of a Linear team asks of it: the
//! team's issues searched, and the kept ones read with their comments, each alone or — as
//! onetaskgraph's Linear source batches them, with the store's cache on as off — many to one
//! aliased document (`a0: issues(...) a1: issues(...)`), its variables suffixed by alias.
//!
//! It serves a generated board (`loopback_boards::Board`), the same tickets a GitHub loopback
//! would: a search keeps the issues the filter it is sent keeps, newest first, a page at a time.
//! Every response carries Linear's rate-limit headers, of an allowance of its own, which is what
//! makes a Linear team a board on a different allowance from any GitHub one.
//!
//! Every request it answers is logged ([`LinearRequest`]) as it was asked, and each can be held
//! or refused first ([`LoopbackLinear::before_each`], [`LoopbackLinear::refuse`]).

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpListener;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use onetaskgraph_linear::graphql as documents;
use serde_json::{Value, json};

use crate::loopback_boards::{Board, BoardIssue};
use crate::loopback_wire::Flight;

/// The team every issue is in, and its source's configured `team`.
pub const TEAM: &str = "FLW";

/// What one request asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Asked {
    /// Searches of the team's issues.
    Search,
    /// Issues read by their ids, with their comments.
    Detail,
}

/// One request the loopback answered.
#[derive(Debug, Clone)]
pub struct LinearRequest {
    pub asked: Asked,
    /// How many searches or reads it carried: 1 for a document sent alone.
    pub aliases: usize,
    pub document: String,
    pub variables: Value,
    /// The seconds Linear takes to answer it ([`seconds_of`]): charged, never slept but for the
    /// share of them a paced loopback holds its answer ([`LoopbackLinear::pace`]).
    pub seconds: f64,
    /// When it was received, and when its answer went out.
    pub began: Instant,
    pub ended: Instant,
}

/// What a Linear request is charged, as committed: its `about` says where each figure is from.
static SECONDS: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("fixtures/real-board/linear.json"))
        .expect("the Linear seconds are JSON")
});

/// The seconds Linear takes for a request of `aliases` searches or reads.
pub fn seconds_of(aliases: usize) -> f64 {
    SECONDS[if aliases > 1 {
        "aliased_seconds"
    } else {
        "alone_seconds"
    }]
    .as_f64()
    .expect("seconds")
}

/// What runs before each request is answered, told what it asks and how many of its kind came
/// before it.
pub type Before = Arc<dyn Fn(Asked, usize) + Send + Sync>;

#[derive(Default)]
struct Held {
    received: Vec<LinearRequest>,
    before: Option<Before>,
    refusing: Option<Asked>,
    pace: f64,
}

/// The loopback Linear.
pub struct LoopbackLinear {
    port: u16,
    held: Arc<Mutex<Held>>,
    pub flight: Arc<Flight>,
}

impl LoopbackLinear {
    /// A loopback answering for `board`'s issues as the issues of [`TEAM`].
    pub fn serving(board: Board) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let port = listener.local_addr().expect("its address").port();
        let held = Arc::new(Mutex::new(Held::default()));
        let flight = Arc::new(Flight::default());
        let (serving, flying, issues) = (
            Arc::clone(&held),
            Arc::clone(&flight),
            Arc::new(board.issues),
        );
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let (held, flight, issues) = (
                    Arc::clone(&serving),
                    Arc::clone(&flying),
                    Arc::clone(&issues),
                );
                std::thread::spawn(move || serve(stream, &held, &flight, &issues));
            }
        });
        Self { port, held, flight }
    }

    /// The endpoint a source of this loopback names.
    pub fn endpoint(&self) -> String {
        format!("http://127.0.0.1:{}/graphql", self.port)
    }

    /// Run `before` ahead of each answer from now on.
    pub fn before_each(&self, before: Before) {
        self.held.lock().expect("the log").before = Some(before);
    }

    /// Refuse every request asking `refusing` with HTTP 401 from now on, as Linear does a
    /// revoked key; none when it names nothing.
    pub fn refuse(&self, refusing: Option<Asked>) {
        self.held.lock().expect("the log").refusing = refusing;
    }

    /// Hold each answer, from now on, for `share` of the seconds it is charged
    /// (`LoopbackGitHub::pace`).
    pub fn pace(&self, share: f64) {
        self.held.lock().expect("the log").pace = share;
    }

    /// Every request answered so far, in the order received.
    pub fn received(&self) -> Vec<LinearRequest> {
        self.held.lock().expect("the log").received.clone()
    }
}

/// Serve one connection, request after request, until the client closes it.
fn serve(
    stream: std::net::TcpStream,
    held: &Mutex<Held>,
    flight: &Arc<Flight>,
    issues: &[BoardIssue],
) {
    let mut writer = stream.try_clone().expect("a stream");
    let mut reader = BufReader::new(stream);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let mut length = 0;
        loop {
            let mut header = String::new();
            if reader.read_line(&mut header).unwrap_or(0) == 0 {
                return;
            }
            if header == "\r\n" {
                break;
            }
            if let Some(value) = header.to_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap_or(0);
            }
        }
        let mut body = vec![0; length];
        if reader.read_exact(&mut body).is_err() {
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let document = request["query"].as_str().unwrap_or_default().to_owned();
        let variables = request["variables"].clone();
        let flying = flight.take_off();
        let began = Instant::now();
        let mut ended = began;
        let (status, answer) = match parse(&document, &variables) {
            Err(why) => ("400 Bad Request", refusal(&why)),
            Ok((asked, each)) => {
                let (before, earlier, refusing) = {
                    let mut held = held.lock().expect("the log");
                    let earlier = held
                        .received
                        .iter()
                        .filter(|one| one.asked == asked)
                        .count();
                    let seconds = seconds_of(each.len());
                    ended = began + Duration::from_secs_f64(seconds * held.pace);
                    held.received.push(LinearRequest {
                        seconds,
                        began,
                        ended,
                        asked,
                        aliases: each.len(),
                        document: document.clone(),
                        variables: variables.clone(),
                    });
                    (held.before.clone(), earlier, held.refusing)
                };
                if let Some(before) = before {
                    before(asked, earlier);
                }
                if refusing == Some(asked) {
                    ("401 Unauthorized", refusal("authentication required"))
                } else {
                    answer(
                        asked,
                        &each,
                        variables["id"].is_null() && variables["first"].is_null(),
                        issues,
                    )
                }
            }
        };
        let text = answer.to_string();
        std::thread::sleep(ended.saturating_duration_since(Instant::now()));
        drop(flying);
        let reset = (chrono::Utc::now().timestamp() + 3600) * 1000;
        if write!(
            writer,
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n\
             x-ratelimit-requests-limit: 5000\r\nx-ratelimit-requests-remaining: 4900\r\n\
             x-ratelimit-requests-reset: {reset}\r\nContent-Length: {}\r\n\r\n{text}",
            text.len()
        )
        .is_err()
        {
            return;
        }
    }
}

/// A GraphQL refusal saying `why`.
fn refusal(why: &str) -> Value {
    json!({"errors": [{"message": why}]})
}

/// What `document` asks, and each alias's own variables, or why this loopback cannot say: one of
/// the source's own documents — with the store's cache on or off — sent alone or aliased.
fn parse(document: &str, variables: &Value) -> Result<(Asked, Vec<Value>), String> {
    for (asked, single, own) in [
        (Asked::Search, documents::ISSUES_CACHED, "first"),
        (Asked::Search, documents::ISSUES, "first"),
        (Asked::Detail, documents::ISSUE_DETAIL_CACHED, "id"),
        (Asked::Detail, documents::ISSUE_DETAIL, "id"),
    ] {
        if document == single {
            return Ok((asked, vec![variables.clone()]));
        }
        // Each alias's variables carry its number: `filter_3` is alias `a3`'s `filter`.
        let count = (0..)
            .take_while(|at| !variables[format!("{own}_{at}")].is_null())
            .count();
        if count > 0 && document == documents::aliased(single, count) {
            let each = (0..count)
                .map(|at| {
                    let suffix = format!("_{at}");
                    variables
                        .as_object()
                        .into_iter()
                        .flatten()
                        .filter_map(|(name, value)| {
                            Some((name.strip_suffix(&suffix)?.to_owned(), value.clone()))
                        })
                        .collect()
                })
                .map(Value::Object)
                .collect();
            return Ok((asked, each));
        }
    }
    Err(format!(
        "the loopback Linear answers no `{}`; grow loopback_linear.rs",
        document.chars().take(120).collect::<String>()
    ))
}

/// The answer to one document of `each`, `aliased` when it carries them under aliases.
fn answer(
    asked: Asked,
    each: &[Value],
    aliased: bool,
    issues: &[BoardIssue],
) -> (&'static str, Value) {
    let mut data = serde_json::Map::new();
    for (at, variables) in each.iter().enumerate() {
        let (root, value) = match asked {
            Asked::Search => match search(variables, issues) {
                Ok(page) => ("issues", page),
                Err(why) => return ("400 Bad Request", refusal(&why)),
            },
            Asked::Detail => {
                let id = variables["id"].as_str().unwrap_or_default();
                let found = issues.iter().find(|issue| issue.id == id);
                ("issue", found.map_or(Value::Null, detail))
            }
        };
        let name = if aliased {
            format!("a{at}")
        } else {
            root.to_owned()
        };
        data.insert(name, value);
    }
    ("200 OK", json!({"data": data}))
}

/// The page of issues `variables` asks for, newest first.
fn search(variables: &Value, issues: &[BoardIssue]) -> Result<Value, String> {
    let mut kept: Vec<&BoardIssue> = Vec::new();
    for issue in issues {
        if keeps(&variables["filter"], issue)? {
            kept.push(issue);
        }
    }
    let from = match variables["after"].as_str() {
        None => 0,
        Some(after) => kept
            .iter()
            .position(|issue| issue.id == after)
            .map(|at| at + 1)
            .ok_or_else(|| "cursor not found".to_owned())?,
    };
    let first = variables["first"].as_u64().unwrap_or(50) as usize;
    let page: Vec<&BoardIssue> = kept[from..].iter().copied().take(first).collect();
    let nodes: Vec<Value> = page
        .iter()
        .map(|issue| {
            let mut node = node(issue);
            node["comments"] = json!({"nodes": [], "pageInfo": {"hasNextPage": false}});
            node
        })
        .collect();
    Ok(json!({
        "nodes": nodes,
        "pageInfo": {
            "hasNextPage": from + page.len() < kept.len(),
            "endCursor": page.last().map(|issue| &issue.id),
        },
    }))
}

/// Whether the `IssueFilter` `filter` keeps `issue`: every member this loopback has met, and a
/// refusal naming any other.
fn keeps(filter: &Value, issue: &BoardIssue) -> Result<bool, String> {
    let Some(members) = filter.as_object() else {
        return Ok(true);
    };
    for (member, wanted) in members {
        let kept = match member.as_str() {
            "and" => {
                let mut all = true;
                for one in wanted.as_array().into_iter().flatten() {
                    all &= keeps(one, issue)?;
                }
                all
            }
            "or" => {
                let mut any = false;
                for one in wanted.as_array().into_iter().flatten() {
                    any |= keeps(one, issue)?;
                }
                any
            }
            "team" => wanted["key"]["eqIgnoreCase"]
                .as_str()
                .is_some_and(|key| key.eq_ignore_ascii_case(TEAM)),
            "title" => holds(&issue.title, wanted)?,
            "description" => holds(&issue.body, wanted)?,
            other => {
                return Err(format!(
                    "the loopback Linear filters by no `{other}`; grow loopback_linear.rs"
                ));
            }
        };
        if !kept {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether `text` holds what the string comparator `wanted` asks.
fn holds(text: &str, wanted: &Value) -> Result<bool, String> {
    if let Some(words) = wanted["containsIgnoreCase"].as_str() {
        return Ok(text.to_lowercase().contains(&words.to_lowercase()));
    }
    if let Some(words) = wanted["contains"].as_str() {
        return Ok(text.contains(words));
    }
    Err(format!(
        "the loopback Linear compares no {wanted}; grow loopback_linear.rs"
    ))
}

/// `issue` as Linear answers an issue, its connections but its comments empty.
fn node(issue: &BoardIssue) -> Value {
    let kind = match issue.status.as_str() {
        "Done" => "completed",
        "Cancelled" => "canceled",
        _ => "backlog",
    };
    json!({
        "id": issue.id,
        "identifier": format!("{TEAM}-{}", issue.number),
        "title": issue.title,
        "description": issue.body,
        "descriptionState": null,
        "url": format!("https://linear.app/example/issue/{TEAM}-{}", issue.number),
        "createdAt": "2026-10-01T00:00:00.000Z",
        "updatedAt": "2026-10-01T00:00:00.000Z",
        "archivedAt": null,
        "state": {"name": issue.status, "type": kind},
        "priority": 3,
        "labels": {"nodes": []},
        "project": null,
        "relations": {"nodes": [], "pageInfo": {"hasNextPage": false}},
        "inverseRelations": {"nodes": [], "pageInfo": {"hasNextPage": false}},
    })
}

/// `issue` read with its newest comments: one a person left on it, so a read of its comments is
/// told from a search that has none.
fn detail(issue: &BoardIssue) -> Value {
    let mut node = node(issue);
    node["comments"] = json!({
        "nodes": [{
            "id": format!("comment-{}", issue.id),
            "body": format!("Seen on {}.", issue.title),
            "url": format!("https://linear.app/example/issue/{TEAM}-{}#comment", issue.number),
            "createdAt": "2026-10-02T00:00:00.000Z",
            "updatedAt": "2026-10-02T00:00:00.000Z",
            "user": {"displayName": "alice"},
        }],
        "pageInfo": {"hasPreviousPage": false, "startCursor": null},
    });
    node
}
