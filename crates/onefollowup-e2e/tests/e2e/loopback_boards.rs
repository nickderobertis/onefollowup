//! Generated GitHub Projects boards the loopback answers from: board-scoped issue searches,
//! one at a time (`SEARCH_ISSUES`) or batched (`SEARCH_BATCH`), issue reads by node id
//! (`ISSUE_DETAILS`, `ISSUE_DETAIL`, `ISSUE`) and their relations (`ISSUE_RELATIONS`, every
//! issue without sub-issues), each answer shaped as onetaskgraph's documents select it — under
//! 0.17.3 a batched search's rows its scalar fields alone, under the 0.17.0 an earlier release
//! sent each row the whole issue. What a request costs is the loopback GitHub's to say.
//!
//! A board seeded from a recorded real request ([`Board::recorded`]) answers what GitHub
//! answered it: its search index each recorded page's rows in the order GitHub listed them,
//! the rows the recording dropped as not public kept as holes a cursor still counts, and each
//! issue read as the recording holds it.
//!
//! Filing ([`Filed`]), the boards also take what one `onefollowup publish` writes: a
//! create-only copy (`CREATION_CONTEXT`, `CREATE_ISSUE`, `CREATED_BOARD_ITEMS`,
//! `WRITE_FIELD_VALUES`), a comment add-many (`ADD_COMMENTS`) and an update-many's field round
//! (`WRITE_TASKS`), every later read of an issue showing what was written to it. A filing
//! board carries the `Priority` single-select field a source with `priority_mapping` writes,
//! every issue at `Medium` until written, and the `onetaskgraph.origin` text field a copy
//! writes.
//!
//! Search follows GitHub's own rules as far as the walk needs them: the `project:<owner>/<n>`
//! and `is:` qualifiers scope it, `in:title`, `in:body` or `in:title,body` pick the fields, each
//! quoted phrase must appear in one of them (word-start match, case-insensitive, so a term
//! finds its plural as GitHub's stemming does), results come newest first, and no search
//! answers past its 1,000th result.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, LazyLock, Mutex};

use serde_json::{Value, json};

pub use crate::loopback_wire::{Answered, Received, cursor, name_of, offset_of};

/// GitHub's issue search answers at most this many results of one query.
pub const SEARCH_CAP: usize = 1000;

/// One issue on a board.
#[derive(Debug, Clone)]
pub struct BoardIssue {
    /// Its node id.
    pub id: String,
    pub number: u64,
    pub title: String,
    /// Its whole body: visible text and the onetaskgraph metadata slot.
    pub body: String,
    /// `owner/name`.
    pub repository: String,
    pub open: bool,
    /// `COMPLETED`, `DUPLICATE` or `NOT_PLANNED` for a closed issue.
    pub state_reason: Option<String>,
    /// Its Status option on the board.
    pub status: String,
    /// How many labels it carries: each answered as one of the board's labels.
    pub labels: usize,
    /// Each text field it holds a value of, by the field's name: on a filing board, its Host
    /// and Owning runs.
    pub texts: Vec<(String, String)>,
    /// Normalized title and body, for search.
    title_words: String,
    body_words: String,
}

impl BoardIssue {
    #[allow(
        clippy::too_many_arguments,
        reason = "one argument per field of the issue GitHub answers, each a different value the board generator sets"
    )]
    pub fn new(
        id: String,
        number: u64,
        title: String,
        body: String,
        repository: String,
        open: bool,
        state_reason: Option<&str>,
        status: &str,
    ) -> Self {
        let title_words = normalized(&title);
        let body_words = normalized(visible(&body));
        Self {
            id,
            number,
            title,
            body,
            repository,
            open,
            state_reason: state_reason.map(str::to_owned),
            status: status.to_owned(),
            labels: 0,
            texts: Vec::new(),
            title_words,
            body_words,
        }
    }
}

impl BoardIssue {
    /// The same issue, its whole body `body`.
    #[must_use]
    pub fn with_body(mut self, body: String) -> Self {
        self.body_words = normalized(visible(&body));
        self.body = body;
        self
    }

    /// The same issue, its text field `field` holding `text`.
    #[must_use]
    pub fn with_text(mut self, field: &str, text: &str) -> Self {
        self.texts.retain(|(name, _)| name != field);
        self.texts.push((field.to_owned(), text.to_owned()));
        self
    }

    /// The same issue, carrying `labels` labels.
    #[must_use]
    pub fn with_labels(mut self, labels: usize) -> Self {
        self.labels = labels;
        self
    }
}

/// How many issues of `boards` the board-scoped `search` matches, uncapped: GitHub's count of
/// them, which no walk past its 1,000th result reads.
pub fn counted(boards: &[Board], text: &str) -> usize {
    let query = parse_search(text);
    boards
        .iter()
        .find(|board| board.owner == query.owner && board.number == query.number)
        .map_or(0, |board| {
            board
                .issues
                .iter()
                .filter(|issue| matches(issue, &query))
                .count()
        })
}

/// One board: a project of its owner, and its issues, newest first — or, seeded from a
/// recorded real request, what GitHub answered that request.
#[derive(Debug, Clone)]
pub struct Board {
    pub owner: String,
    pub number: u64,
    pub issues: Vec<BoardIssue>,
    pub recorded: Option<Arc<Recorded>>,
}

impl Board {
    pub fn project_id(&self) -> String {
        format!("PVT_{}_{}", self.owner, self.number)
    }

    /// The board one recorded real request was answered from, `owner`'s project `number`: its
    /// search index and its issues as the sanitized answer holds them.
    pub fn recorded(
        owner: &str,
        number: u64,
        document: &str,
        variables: &Value,
        data: &Value,
    ) -> Self {
        let mut recorded = Recorded::default();
        match document {
            "SEARCH_BATCH" => {
                for slot in 0..onetaskgraph_github_projects::SEARCH_BATCH {
                    if variables[format!("ask{slot}")] != true {
                        continue;
                    }
                    let text = variables[format!("search{slot}")]
                        .as_str()
                        .unwrap_or_default();
                    let page = &data[format!("s{slot}")];
                    let from = offset_of(&variables[format!("after{slot}")]);
                    let to = if page["pageInfo"]["endCursor"].is_string() {
                        offset_of(&page["pageInfo"]["endCursor"])
                    } else {
                        from
                    };
                    let nodes = page["nodes"].as_array().cloned().unwrap_or_default();
                    let (positions, more) = recorded.searches.entry(text.to_owned()).or_default();
                    // Whether GitHub has more is what its furthest page said.
                    if positions.len() <= to {
                        positions.resize(to, None);
                        *more = page["pageInfo"]["hasNextPage"] == true;
                    }
                    // GitHub's rows in its order, then the rows the recording dropped as not
                    // public: a hole is no row of the answer, though a cursor counts it.
                    for (at, node) in nodes.iter().enumerate() {
                        let id = node["id"].as_str().unwrap_or_default().to_owned();
                        positions[from + at] = Some(id.clone());
                        recorded.hits.insert(id, node.clone());
                    }
                }
            }
            "ISSUE_DETAILS" => {
                let comments = variables["comments"] == true;
                for slot in 0..onetaskgraph_github_projects::DETAIL_BATCH {
                    let node = &data[format!("i{slot}")];
                    if let Some(id) = variables[format!("id{slot}")].as_str()
                        && !node.is_null()
                    {
                        recorded
                            .details
                            .insert((id.to_owned(), comments), node.clone());
                    }
                }
            }
            "ISSUE" => {
                if let Some(id) = variables["id"].as_str() {
                    recorded.issues.insert(id.to_owned(), data["node"].clone());
                }
            }
            other => panic!("no recorded {other} seeds a board"),
        }
        Self {
            owner: owner.to_owned(),
            number,
            issues: Vec::new(),
            recorded: Some(Arc::new(recorded)),
        }
    }
}

impl Board {
    /// This recorded board, holding `other`'s recorded answers beside its own: a walk across
    /// rounds, each page as GitHub answered it.
    pub fn merge(&mut self, other: &Self) {
        let (Some(mine), Some(theirs)) = (&self.recorded, &other.recorded) else {
            panic!("only recorded boards merge");
        };
        let mut merged = Recorded::clone(mine);
        for (text, (positions, more)) in &theirs.searches {
            let (held, beyond) = merged.searches.entry(text.clone()).or_default();
            if held.len() <= positions.len() {
                held.resize(positions.len(), None);
                *beyond = *more;
            }
            for (at, id) in positions.iter().enumerate() {
                if id.is_some() {
                    held[at] = id.clone();
                }
            }
        }
        merged.hits.extend(theirs.hits.clone());
        merged.details.extend(theirs.details.clone());
        merged.issues.extend(theirs.issues.clone());
        self.recorded = Some(Arc::new(merged));
    }
}

/// What a board seeded from a recorded real request answers.
#[derive(Debug, Default, Clone)]
pub struct Recorded {
    /// Each search text's rows by position, `None` for a row the recording dropped, and
    /// whether GitHub said there was more past the last.
    searches: HashMap<String, (Vec<Option<String>>, bool)>,
    /// Each issue as a search row carried it.
    hits: HashMap<String, Value>,
    /// Each issue as a detail read carried it, by whether that read asked its comments.
    details: HashMap<(String, bool), Value>,
    /// Each issue as a single-issue read carried it.
    issues: HashMap<String, Value>,
}

/// What of `body` a search reads: its text before onetaskgraph's metadata slot, the HTML
/// comment no rendered body shows and onetaskgraph's own text match does not read either — so
/// a search's hits are the ones onetaskgraph keeps, and a record's own words (`intermittent`,
/// `onetaskgraph`) match no issue that does not say them.
fn visible(body: &str) -> &str {
    body.find("<!-- onetaskgraph.metadata")
        .map_or(body, |slot| &body[..slot])
}

/// Lower-case words joined by single spaces, wrapped in spaces.
fn normalized(text: &str) -> String {
    let mut out = String::from(" ");
    for word in text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
    {
        out.push_str(&word.to_lowercase());
        out.push(' ');
    }
    out
}

/// One parsed board-scoped search.
struct Query {
    owner: String,
    number: u64,
    open_only: bool,
    title: bool,
    body: bool,
    phrases: Vec<String>,
}

fn parse_search(search: &str) -> Query {
    let mut query = Query {
        owner: String::new(),
        number: 0,
        open_only: false,
        title: true,
        body: true,
        phrases: Vec::new(),
    };
    let chars: Vec<char> = search.chars().collect();
    let mut at = 0;
    let mut words: Vec<(String, bool)> = Vec::new();
    while at < chars.len() {
        if chars[at].is_whitespace() {
            at += 1;
        } else if chars[at] == '"' {
            let mut phrase = String::new();
            at += 1;
            while at < chars.len() && chars[at] != '"' {
                if chars[at] == '\\' && at + 1 < chars.len() {
                    at += 1;
                }
                phrase.push(chars[at]);
                at += 1;
            }
            at += 1;
            words.push((phrase, true));
        } else {
            let start = at;
            while at < chars.len() && !chars[at].is_whitespace() {
                at += 1;
            }
            words.push((chars[start..at].iter().collect(), false));
        }
    }
    for (word, quoted) in words {
        if !quoted {
            if let Some(project) = word.strip_prefix("project:") {
                let (owner, number) = project.split_once('/').expect("project:<owner>/<n>");
                query.owner = owner.to_owned();
                query.number = number.parse().expect("a project number");
                continue;
            }
            if word == "is:issue" {
                continue;
            }
            if word == "is:open" || word == "state:open" {
                query.open_only = true;
                continue;
            }
            if let Some(fields) = word.strip_prefix("in:") {
                query.title = fields.split(',').any(|field| field == "title");
                query.body = fields.split(',').any(|field| field == "body");
                continue;
            }
        }
        let phrase = normalized(&word);
        if phrase.trim().is_empty() {
            continue;
        }
        // A word-start match: the trailing space is dropped so a term finds its longer forms.
        query.phrases.push(phrase.trim_end().to_owned());
    }
    query
}

fn matches(issue: &BoardIssue, query: &Query) -> bool {
    if query.open_only && !issue.open {
        return false;
    }
    query.phrases.iter().all(|phrase| {
        (query.title && issue.title_words.contains(phrase.as_str()))
            || (query.body && issue.body_words.contains(phrase.as_str()))
    })
}

/// The node id of every issue of `boards` the board-scoped `search` matches, in the order a walk
/// of every page of it lists them.
pub fn matched(boards: &[Board], text: &str) -> Vec<String> {
    let query = parse_search(text);
    let Some(board) = boards
        .iter()
        .find(|board| board.owner == query.owner && board.number == query.number)
    else {
        return Vec::new();
    };
    search(boards, text)
        .iter()
        .map(|at| board.issues[*at].id.clone())
        .collect()
}

/// The positions on its board of every issue `search` finds, newest first, capped as GitHub
/// caps a search; remembered per set of boards and search text, so a walk's later pages cost
/// the loopback nothing. A loopback's boards live as long as the process, so no two sets share
/// an address.
fn search(boards: &[Board], search: &str) -> Arc<Vec<usize>> {
    type Found = HashMap<(usize, String), Arc<Vec<usize>>>;
    static FOUND: LazyLock<Mutex<Found>> = LazyLock::new(|| Mutex::new(HashMap::new()));
    let key = (boards.as_ptr() as usize, search.to_owned());
    if let Some(found) = FOUND.lock().expect("the cache").get(&key) {
        return Arc::clone(found);
    }
    let query = parse_search(search);
    let found: Vec<usize> = boards
        .iter()
        .find(|board| board.owner == query.owner && board.number == query.number)
        .map(|board| {
            board
                .issues
                .iter()
                .enumerate()
                .filter(|(_, issue)| matches(issue, &query))
                .map(|(at, _)| at)
                .take(SEARCH_CAP)
                .collect()
        })
        .unwrap_or_default();
    let found = Arc::new(found);
    FOUND
        .lock()
        .expect("the cache")
        .insert(key, Arc::clone(&found));
    found
}

fn status_field() -> Value {
    json!({"__typename": "ProjectV2SingleSelectField", "id": "F_status", "name": "Status", "options": [
        {"id": "O_backlog", "name": "Backlog"},
        {"id": "O_todo", "name": "Todo"},
        {"id": "O_progress", "name": "In Progress"},
        {"id": "O_done", "name": "Done"},
        {"id": "O_cancelled", "name": "Cancelled"},
    ]})
}

/// `issue` of `board`, as `BoardIssue` selects it.
fn node(board: &Board, issue: &BoardIssue) -> Value {
    json!({
        "__typename": "Issue",
        "id": issue.id,
        "number": issue.number,
        "title": issue.title,
        "body": issue.body,
        "url": format!("https://github.com/{}/issues/{}", issue.repository, issue.number),
        "createdAt": "2026-10-01T00:00:00Z",
        "updatedAt": "2026-10-01T00:00:00Z",
        "state": if issue.open { "OPEN" } else { "CLOSED" },
        "stateReason": issue.state_reason,
        "repository": {"nameWithOwner": issue.repository},
        "parent": null,
        "subIssuesSummary": {"total": 0},
        "commentCount": {"totalCount": 0},
        "relationshipEvents": {"totalCount": 0},
        "labels": {
            "nodes": (0..issue.labels)
                .map(|at| json!({"id": format!("LA_{}_{at}", issue.id), "name": format!("area-{at}"), "color": "ededed"}))
                .collect::<Vec<_>>(),
            "pageInfo": {"hasNextPage": false},
        },
        "projectItems": {
            "nodes": [{
                "id": format!("PVTI_{}", issue.id),
                "updatedAt": "2026-10-01T00:00:00Z",
                "project": {"id": board.project_id(), "number": board.number},
                "fieldValues": {"nodes": std::iter::once(json!({
                    "name": issue.status,
                    "field": {"id": "F_status", "name": "Status", "options": status_field()["options"].clone()},
                }))
                .chain(issue.texts.iter().map(|(name, text)| json!({
                    "text": text,
                    "field": {"id": text_field_id(name), "name": name},
                })))
                .collect::<Vec<_>>(), "pageInfo": {"hasNextPage": false}},
            }],
            "pageInfo": {"hasNextPage": false, "endCursor": null},
        },
    })
}

/// The node `id` names, with an empty first page of comments when `comments` asks for them:
/// what a detail read selects of it — on a recorded board, as the recording holds it.
fn commented(boards: &[Board], id: &str, comments: bool) -> Option<Value> {
    boards.iter().find_map(|board| {
        if let Some(recorded) = &board.recorded {
            return recorded.details.get(&(id.to_owned(), comments)).cloned();
        }
        board
            .issues
            .iter()
            .find(|issue| issue.id == id)
            .map(|issue| {
                let mut node = node(board, issue);
                if comments {
                    node["comments"] =
                        json!({"nodes": [], "pageInfo": {"hasNextPage": false, "endCursor": null}});
                }
                node
            })
    })
}

/// The node `id` names as a single-issue read selects it: with its board's fields and no
/// blockers — on a recorded board, as the recording holds it.
fn single(boards: &[Board], id: &str) -> Option<Value> {
    boards.iter().find_map(|board| {
        if let Some(recorded) = &board.recorded {
            return recorded.issues.get(id).cloned();
        }
        board
            .issues
            .iter()
            .find(|issue| issue.id == id)
            .map(|issue| {
                let mut node = node(board, issue);
                node["boards"] = json!({"nodes": [{"project": {
                    "id": board.project_id(),
                    "number": board.number,
                    "fields": {"nodes": [status_field()], "pageInfo": {"hasNextPage": false}},
                }}]});
                node["blockedBy"] =
                    json!({"nodes": [], "pageInfo": {"hasNextPage": false, "endCursor": null}});
                node
            })
    })
}

/// The node `id` names, with no sub-issues: what a relations read selects of it.
fn childless(boards: &[Board], id: &str) -> Option<Value> {
    boards.iter().find_map(|board| {
        board
            .issues
            .iter()
            .find(|issue| issue.id == id)
            .map(|issue| {
                let mut node = node(board, issue);
                node["subIssues"] = json!({"nodes": [], "pageInfo": {"hasNextPage": false}});
                node
            })
    })
}

/// `issue` as one row of a batched search slot selects it: its scalar fields alone.
fn hit(issue: &BoardIssue) -> Value {
    json!({
        "__typename": "Issue",
        "id": issue.id,
        "number": issue.number,
        "title": issue.title,
        "state": if issue.open { "OPEN" } else { "CLOSED" },
        "updatedAt": "2026-10-01T00:00:00Z",
        "repository": {"nameWithOwner": issue.repository},
    })
}

/// One page of `search`, after the cursor `after`, of `first` rows, each row as `row` shapes
/// it: its connection, and the rows it holds. Its cursor counts rows as GitHub does, a
/// recorded board's holes among them.
fn page(
    boards: &[Board],
    text: &str,
    first: u64,
    after: &Value,
    row: fn(&Board, &BoardIssue) -> Value,
) -> (Value, u64) {
    let query = parse_search(text);
    let Some(board) = boards
        .iter()
        .find(|board| board.owner == query.owner && board.number == query.number)
    else {
        return (
            json!({"pageInfo": {"hasNextPage": false, "endCursor": null}, "nodes": []}),
            0,
        );
    };
    let offset = offset_of(after);
    let first = usize::try_from(first).unwrap_or(0);
    let (nodes, end, more): (Vec<Value>, usize, bool) = match &board.recorded {
        Some(recorded) => {
            let (positions, beyond) = recorded
                .searches
                .get(text)
                .map_or((&[][..], false), |(positions, beyond)| {
                    (&positions[..], *beyond)
                });
            let end = (offset + first).min(positions.len());
            let nodes = positions[offset.min(end)..end]
                .iter()
                .flatten()
                .map(|id| recorded.hits[id].clone())
                .collect();
            (nodes, end, end < positions.len() || beyond)
        }
        None => {
            let found = search(boards, text);
            let end = (offset + first).min(found.len());
            let nodes = found[offset.min(end)..end]
                .iter()
                .map(|at| row(board, &board.issues[*at]))
                .collect();
            (nodes, end, end < found.len())
        }
    };
    let rows = nodes.len() as u64;
    (
        json!({
            "pageInfo": {"hasNextPage": more, "endCursor": if end > offset { json!(cursor(end)) } else { Value::Null }},
            "nodes": nodes,
        }),
        rows,
    )
}

/// Answer one GraphQL request from `boards`.
pub fn answer(boards: &[Board], received: &Received) -> Answered {
    let variables = &received.variables;
    let document = name_of(&received.document);
    let mut rows = 0;
    let mut searches = Vec::new();
    let data = match document.as_str() {
        "SEARCH_BATCH" => {
            let mut result = serde_json::Map::new();
            for slot in 0..onetaskgraph_github_projects::SEARCH_BATCH {
                if variables[format!("ask{slot}")] != true {
                    continue;
                }
                let text = variables[format!("search{slot}")]
                    .as_str()
                    .unwrap_or_default();
                searches.push(text.to_owned());
                // 0.17.3 reads which issues match, each row its scalar fields; an earlier
                // release read each row whole.
                let whole = received
                    .document
                    .contains("nodes{__typename ...BoardIssue}}");
                let (connection, held) = page(
                    boards,
                    text,
                    variables[format!("first{slot}")].as_u64().unwrap_or(0),
                    &variables[format!("after{slot}")],
                    if whole { node } else { |_, issue| hit(issue) },
                );
                rows += held;
                result.insert(format!("s{slot}"), connection);
            }
            for slot in 0..onetaskgraph_github_projects::SEARCH_BATCH_ORIGINS {
                assert_ne!(
                    variables[format!("origin{slot}")],
                    true,
                    "the loopback boards answer no origin lookup"
                );
            }
            Value::Object(result)
        }
        "SEARCH_ISSUES" => {
            searches.push(variables["search"].as_str().unwrap_or_default().to_owned());
            let (connection, held) = page(
                boards,
                variables["search"].as_str().unwrap_or_default(),
                variables["first"].as_u64().unwrap_or(0),
                &variables["after"],
                node,
            );
            rows = held;
            json!({"search": connection})
        }
        "ISSUE_DETAILS" | "ISSUE_RELATIONS" => {
            let relations = document == "ISSUE_RELATIONS";
            let comments = variables["comments"] != false;
            let mut result = serde_json::Map::new();
            let mut distinct = BTreeSet::new();
            for slot in 0..onetaskgraph_github_projects::DETAIL_BATCH {
                let id = variables[format!("id{slot}")].as_str().unwrap_or_default();
                let node = if relations {
                    childless(boards, id)
                } else {
                    commented(boards, id, comments)
                };
                if node.is_some() && distinct.insert(id.to_owned()) {
                    rows += 1;
                }
                result.insert(format!("i{slot}"), node.unwrap_or(Value::Null));
            }
            Value::Object(result)
        }
        "ISSUE_DETAIL" => {
            let id = variables["id"].as_str().unwrap_or_default();
            let node = commented(boards, id, true);
            rows = u64::from(node.is_some());
            json!({"node": node})
        }
        "ISSUE" => {
            let id = variables["id"].as_str().unwrap_or_default();
            let node = single(boards, id);
            rows = u64::from(node.is_some());
            json!({"node": node})
        }
        // The issues a text's references name, each by its repository and number: what a
        // public body's screen asks a private board about the addresses it names.
        "ISSUES_BY_REFERENCE" => {
            let mut result = serde_json::Map::new();
            for slot in 0..onetaskgraph_github_projects::REFERENCE_BATCH {
                let repository = format!(
                    "{}/{}",
                    variables[format!("owner{slot}")]
                        .as_str()
                        .unwrap_or_default(),
                    variables[format!("name{slot}")]
                        .as_str()
                        .unwrap_or_default()
                );
                let number = variables[format!("number{slot}")].as_u64();
                let issue = boards.iter().find_map(|board| {
                    board
                        .issues
                        .iter()
                        .find(|issue| {
                            issue.repository == repository && Some(issue.number) == number
                        })
                        .map(|issue| node(board, issue))
                });
                rows += u64::from(issue.is_some());
                result.insert(format!("r{slot}"), json!({"issue": issue}));
            }
            Value::Object(result)
        }
        other => panic!(
            "the loopback boards answer no {other} (variables {variables}); grow loopback_boards.rs"
        ),
    };
    Answered {
        answer: json!({"data": data}),
        document,
        rows,
        searches,
    }
}

/// The board's `Priority` field: the options a source's `priority_mapping` lands on by default.
fn priority_field() -> Value {
    json!({"__typename": "ProjectV2SingleSelectField", "id": "F_priority", "name": "Priority", "options": [
        {"id": "O_urgent", "name": "Urgent"},
        {"id": "O_high", "name": "High"},
        {"id": "O_medium", "name": "Medium"},
        {"id": "O_low", "name": "Low"},
    ]})
}

/// The id of the filing board's text field `name`.
fn text_field_id(name: &str) -> String {
    format!("F_{}", name.to_lowercase().replace(' ', "_"))
}

/// The filing board's text fields projecting each ticket record's host and owning runs.
fn owner_fields() -> [Value; 2] {
    ["Host", "Owning runs"].map(|name| {
        json!({"__typename": "ProjectV2Field", "id": text_field_id(name), "name": name, "dataType": "TEXT"})
    })
}

/// The board's text field onetaskgraph writes a copied item's origin to.
fn origin_field() -> Value {
    json!({"__typename": "ProjectV2Field", "id": "F_origin", "name": "onetaskgraph.origin", "dataType": "TEXT"})
}

/// The name of the option `id` of a filing board's single-select `field`.
fn option_name(field: &Value, id: &str) -> Option<String> {
    field["options"]
        .as_array()?
        .iter()
        .find(|option| option["id"] == id)
        .and_then(|option| option["name"].as_str())
        .map(str::to_owned)
}

/// An issue a filing loopback created, the board it was filed on, by its project id, and what
/// it was created as.
#[derive(Debug, Clone)]
struct Created {
    id: String,
    project: String,
    number: u64,
    title: String,
    body: String,
    /// `owner/name`.
    repository: String,
    /// The issue it was created under, its create's `parentIssueId`.
    parent: Option<String>,
}

/// An issue publish created, as its board holds it now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holding {
    /// The board it is on, by project id.
    pub project: String,
    pub title: String,
    pub body: String,
    /// Whether it is open: a withdrawal closes it.
    pub open: bool,
    /// Its board Status, where one was written.
    pub status: Option<String>,
}

/// What publish wrote to a filing loopback's boards: the issues it created, each issue's board
/// field values written since, by issue id and field name, its title and body, the comments
/// added to each, and when each was last changed.
#[derive(Debug, Default)]
pub struct Filed {
    created: Vec<Created>,
    fields: HashMap<String, std::collections::BTreeMap<String, String>>,
    /// Each issue's title and body as an update wrote them, by issue id and key.
    issues: HashMap<String, std::collections::BTreeMap<String, String>>,
    comments: HashMap<String, u64>,
    changed: HashMap<String, String>,
    comments_added: u64,
    /// How many issues were ever created, those since deleted too: no number is given twice.
    creations: u64,
}

impl Filed {
    /// What a board holds before publish writes anything: each `(issue id, origin)` given, an
    /// issue of the board whose origin field already holds that origin — a project an earlier
    /// copy filed, which a task copy files its tasks under.
    #[must_use]
    pub fn holding(origins: &[(String, String)]) -> Self {
        let mut filed = Self::default();
        for (issue, origin) in origins {
            filed
                .fields
                .entry(issue.clone())
                .or_default()
                .insert("onetaskgraph.origin".to_owned(), origin.clone());
        }
        filed
    }

    /// Each issue publish created, by its id, beside the board it was filed on, by project id,
    /// in the order they were created.
    #[must_use]
    pub fn created(&self) -> Vec<(String, String)> {
        self.created
            .iter()
            .map(|created| (created.id.clone(), created.project.clone()))
            .collect()
    }

    /// Each issue publish created that its board still holds — one a refused copy took back is
    /// gone — as it stands after every write since, in the order created.
    #[must_use]
    pub fn holds(&self) -> Vec<Holding> {
        self.created
            .iter()
            .map(|created| {
                let written = |key: &str| self.issues.get(&created.id)?.get(key).cloned();
                Holding {
                    project: created.project.clone(),
                    title: written("title").unwrap_or_else(|| created.title.clone()),
                    body: written("body").unwrap_or_else(|| created.body.clone()),
                    open: written("state").is_none_or(|state| state == "OPEN"),
                    status: self
                        .fields
                        .get(&created.id)
                        .and_then(|fields| fields.get("Status"))
                        .cloned(),
                }
            })
            .collect()
    }

    /// Create the issue one `CreateIssueInput` names, on the board its `projectV2Ids` names,
    /// as GitHub does, changed `now`: answers its `createIssue` payload.
    fn create_issue(&mut self, input: &Value, now: &str) -> Value {
        let repository = input["repositoryId"]
            .as_str()
            .and_then(|id| id.strip_prefix("R_"))
            .unwrap_or_default()
            .to_owned();
        let project = input["projectV2Ids"][0]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        self.creations += 1;
        let number = 100_000 + self.creations;
        let id = format!("I_created_{number}");
        self.created.push(Created {
            id: id.clone(),
            project,
            number,
            title: input["title"].as_str().unwrap_or_default().to_owned(),
            body: input["body"].as_str().unwrap_or_default().to_owned(),
            repository: repository.clone(),
            parent: input["parentIssueId"].as_str().map(str::to_owned),
        });
        self.changed.insert(id.clone(), now.to_owned());
        json!({"issue": {
            "id": id,
            "number": number,
            "url": format!("https://github.com/{repository}/issues/{number}"),
        }})
    }

    /// Delete the issue one `DeleteIssueInput` names, as GitHub does — its board item goes with
    /// it — which a copy that could not finish sends over the issues it created: answers its
    /// `deleteIssue` payload.
    fn delete_issue(&mut self, input: &Value) -> Value {
        let id = input["issueId"].as_str().unwrap_or_default();
        let at = self
            .created
            .iter()
            .position(|created| created.id == id)
            .unwrap_or_else(|| panic!("a filing board deletes only what publish created: {id}"));
        let deleted = self.created.remove(at);
        self.fields.remove(id);
        self.issues.remove(id);
        self.comments.remove(id);
        self.changed.remove(id);
        json!({"repository": {"id": format!("R_{}", deleted.repository)}})
    }

    /// The project id of each board a write `received` names would change, once each: the
    /// board a create files on, and the board holding each issue or board item another write
    /// names. None for a read.
    #[must_use]
    pub fn written(&self, boards: &[Board], received: &Received) -> Vec<String> {
        let variables = &received.variables;
        let holding = |id: &str| {
            let issue = Self::issue_of(id);
            self.created
                .iter()
                .find(|created| created.id == issue)
                .map(|created| created.project.clone())
                .or_else(|| {
                    boards
                        .iter()
                        .find(|board| board.issues.iter().any(|one| one.id == issue))
                        .map(Board::project_id)
                })
        };
        let named = |input: &Value| {
            input["projectV2Ids"][0]
                .as_str()
                .map(str::to_owned)
                .or_else(|| {
                    ["itemId", "id", "issueId", "subjectId"]
                        .iter()
                        .find_map(|key| input[*key].as_str())
                        .and_then(holding)
                })
        };
        let slots = |prefix: &str, send: &str| -> Vec<Value> {
            (0..21)
                .filter(|slot| variables[format!("{send}{slot}")] == true)
                .map(|slot| variables[format!("{prefix}{slot}")].clone())
                .collect()
        };
        let inputs: Vec<Value> = match name_of(&received.document).as_str() {
            "CREATE_ISSUE" | "UPDATE_ISSUE" | "DELETE_ISSUE" | "ADD_COMMENT" | "UPDATE_FIELD" => {
                vec![variables["input"].clone()]
            }
            "CREATE_ISSUES" => slots("create", "send"),
            "DELETE_ISSUES" => slots("delete", "send"),
            "WRITE_FIELD_VALUES" => slots("field", "send"),
            "ADD_COMMENTS" => slots("comment", "send"),
            "WRITE_TASKS" => [
                slots("field", "sendField"),
                slots("clear", "sendClear"),
                slots("update", "sendUpdate"),
            ]
            .concat(),
            _ => Vec::new(),
        };
        let mut projects: Vec<String> = inputs.iter().filter_map(named).collect();
        projects.sort();
        projects.dedup();
        projects
    }

    /// Add the comment one `AddCommentInput` names, as the token's account, `now`: answers its
    /// `addComment` payload.
    fn add_comment(&mut self, input: &Value, now: &str) -> Value {
        let subject = input["subjectId"].as_str().unwrap_or_default().to_owned();
        self.comments_added += 1;
        *self.comments.entry(subject.clone()).or_default() += 1;
        self.changed.insert(subject.clone(), now.to_owned());
        let number = self.comments_added;
        json!({
            "subject": {"id": subject},
            "commentEdge": {"node": {
                "id": format!("IC_filed_{number}"),
                "databaseId": number,
                "url": format!("https://github.com/{}#issuecomment-{number}", subject),
                "author": {"__typename": "User", "login": "follow-up-bot"},
                "body": input["body"],
                "createdAt": now,
                "updatedAt": now,
                "lastEditedAt": null,
            }},
        })
    }

    /// Every issue of the board `owner`'s project `number` holds: its own, then each publish
    /// created there.
    fn on_board(&self, boards: &[Board], owner: &Value, number: &Value) -> Vec<String> {
        let Some(board) = boards.iter().find(|board| {
            board.owner == owner.as_str().unwrap_or_default()
                && Some(board.number) == number.as_u64()
        }) else {
            return Vec::new();
        };
        board
            .issues
            .iter()
            .map(|issue| issue.id.clone())
            .chain(
                self.created
                    .iter()
                    .filter(|created| created.project == board.project_id())
                    .map(|created| created.id.clone()),
            )
            .collect()
    }

    /// The issue `id` as a detail read answers it, when publish created it: on the board it
    /// was filed on, with what has been written to it since, and an empty first page of
    /// comments when `comments` asks for them.
    fn created_node(&self, boards: &[Board], id: &str, comments: bool) -> Option<Value> {
        let created = self.created.iter().find(|one| one.id == id)?;
        let board = boards
            .iter()
            .find(|board| board.project_id() == created.project)?;
        let issue = BoardIssue::new(
            created.id.clone(),
            created.number,
            created.title.clone(),
            created.body.clone(),
            created.repository.clone(),
            true,
            None,
            "Backlog",
        );
        let mut node = node(board, &issue);
        if let Some(parent) = &created.parent {
            node["parent"] = json!({"id": parent});
        }
        if comments {
            node["comments"] =
                json!({"nodes": [], "pageInfo": {"hasNextPage": false, "endCursor": null}});
        }
        self.overlay(&mut node);
        Some(node)
    }

    /// The issue whose board item is `item`: every item id is `PVTI_` and its issue's id.
    fn issue_of(item: &str) -> String {
        item.strip_prefix("PVTI_").unwrap_or(item).to_owned()
    }

    /// Write one `updateProjectV2ItemFieldValue` input, as GitHub would: its option or text on
    /// the field it names, the item changed now. Answers the item it wrote.
    fn write_field(&mut self, input: &Value, now: &str) -> Value {
        let item = input["itemId"].as_str().unwrap_or_default();
        let issue = Self::issue_of(item);
        let field = input["fieldId"].as_str().unwrap_or_default();
        let option = input["value"]["singleSelectOptionId"].as_str();
        let (name, value) = match field {
            "F_status" => (
                "Status",
                option.and_then(|id| option_name(&status_field(), id)),
            ),
            "F_priority" => (
                "Priority",
                option.and_then(|id| option_name(&priority_field(), id)),
            ),
            "F_origin" => (
                "onetaskgraph.origin",
                input["value"]["text"].as_str().map(str::to_owned),
            ),
            "F_host" => ("Host", input["value"]["text"].as_str().map(str::to_owned)),
            "F_owning_runs" => (
                "Owning runs",
                input["value"]["text"].as_str().map(str::to_owned),
            ),
            other => panic!("a filing board has no field {other}"),
        };
        let value = value.unwrap_or_else(|| panic!("no option of {name} in {input}"));
        self.fields
            .entry(issue.clone())
            .or_default()
            .insert(name.to_owned(), value);
        self.changed.insert(issue, now.to_owned());
        json!({"projectV2Item": {"id": item}})
    }

    /// Clear one field value a `clearProjectV2ItemFieldValue` input names, the item changed now.
    /// Answers the item it cleared.
    fn clear_field(&mut self, input: &Value, now: &str) -> Value {
        let item = input["itemId"].as_str().unwrap_or_default();
        let issue = Self::issue_of(item);
        let name = match input["fieldId"].as_str().unwrap_or_default() {
            "F_priority" => "Priority",
            "F_origin" => "onetaskgraph.origin",
            "F_host" => "Host",
            "F_owning_runs" => "Owning runs",
            other => panic!("a filing board clears no field {other}"),
        };
        self.fields
            .entry(issue.clone())
            .or_default()
            .insert(name.to_owned(), String::new());
        self.changed.insert(issue, now.to_owned());
        json!({"projectV2Item": {"id": item}})
    }

    /// Every `Issue` object in `answer` as it reads after what was written: its board item's
    /// field values, its item's `updatedAt` and its comment count — a `Priority` of `Medium`
    /// where none was written.
    pub fn overlay(&self, answer: &mut Value) {
        match answer {
            Value::Array(values) => values.iter_mut().for_each(|one| self.overlay(one)),
            Value::Object(object) => {
                if object.get("__typename").and_then(Value::as_str) == Some("Issue")
                    && let Some(id) = object.get("id").and_then(Value::as_str).map(str::to_owned)
                {
                    self.overlay_issue(&id, object);
                }
                object.values_mut().for_each(|one| self.overlay(one));
            }
            _ => {}
        }
    }

    fn overlay_issue(&self, id: &str, issue: &mut serde_json::Map<String, Value>) {
        let written = self.fields.get(id);
        if let Some(updated) = self.issues.get(id) {
            for (key, text) in updated {
                issue.insert(key.clone(), json!(text));
            }
        }
        if let Some(at) = self.changed.get(id)
            && issue.contains_key("updatedAt")
            && self.issues.contains_key(id)
        {
            issue.insert("updatedAt".to_owned(), json!(at));
        }
        if let Some(count) = self.comments.get(id)
            && let Some(total) = issue
                .get_mut("commentCount")
                .and_then(|count| count.get_mut("totalCount"))
        {
            *total = json!(total.as_u64().unwrap_or(0) + count);
        }
        if let Some(fields) = issue
            .get_mut("boards")
            .and_then(|boards| boards["nodes"].as_array_mut())
        {
            for board in fields {
                if let Some(nodes) = board["project"]["fields"]["nodes"].as_array_mut()
                    && !nodes.iter().any(|field| field["name"] == "Priority")
                {
                    nodes.push(priority_field());
                    nodes.push(origin_field());
                    nodes.extend(owner_fields());
                }
            }
        }
        let Some(items) = issue
            .get_mut("projectItems")
            .and_then(|items| items["nodes"].as_array_mut())
        else {
            return;
        };
        for item in items {
            if let Some(at) = self.changed.get(id) {
                item["updatedAt"] = json!(at);
            }
            let Some(values) = item["fieldValues"]["nodes"].as_array_mut() else {
                continue;
            };
            let priority = written
                .and_then(|fields| fields.get("Priority"))
                .map_or("Medium", String::as_str);
            if let Some(status) = written.and_then(|fields| fields.get("Status")) {
                for value in values.iter_mut() {
                    if value["field"]["name"] == "Status" {
                        value["name"] = json!(status);
                    }
                }
            }
            if !priority.is_empty()
                && !values
                    .iter()
                    .any(|value| value["field"]["name"] == "Priority")
            {
                values.push(json!({"name": priority, "field": priority_field()}));
            }
            if let Some(origin) = written
                .and_then(|fields| fields.get("onetaskgraph.origin"))
                .filter(|origin| !origin.is_empty())
            {
                values.push(json!({"text": origin, "field": origin_field()}));
            }
            for name in ["Host", "Owning runs"] {
                let Some(text) = written.and_then(|fields| fields.get(name)) else {
                    continue;
                };
                values.retain(|value| value["field"]["name"] != name);
                if !text.is_empty() {
                    values.push(
                        json!({"text": text, "field": {"id": text_field_id(name), "name": name}}),
                    );
                }
            }
        }
    }
}

/// Answer one GraphQL request a publish sends a filing loopback that only a filing board takes —
/// a write, or a read of what a create needs or made — or `None` for a read [`answer`] answers.
/// `now` is the instant GitHub answers at, which every write stamps on what it changed.
pub fn answer_filing(
    boards: &[Board],
    filed: &mut Filed,
    received: &Received,
    now: &str,
) -> Option<Answered> {
    let variables = &received.variables;
    let document = name_of(&received.document);
    let fields = || {
        let [host, runs] = owner_fields();
        json!({"nodes": [status_field(), priority_field(), origin_field(), host, runs], "pageInfo": {"hasNextPage": false}})
    };
    let board_of = |owner: &Value, number: &Value| {
        boards
            .iter()
            .find(|board| {
                board.owner == owner.as_str().unwrap_or_default()
                    && Some(board.number) == number.as_u64()
            })
            .map(|board| json!({"projectV2": {"id": board.project_id(), "fields": fields()}}))
    };
    let repository = |owner: &Value, name: &Value| {
        let name_with_owner = format!(
            "{}/{}",
            owner.as_str().unwrap_or_default(),
            name.as_str().unwrap_or_default()
        );
        json!({"id": format!("R_{name_with_owner}"), "nameWithOwner": name_with_owner})
    };
    // Each sent slot `<prefix><n>` of a batched write, by its alias and input.
    let sent = |prefix: &str, send: &str, slots: usize| -> Vec<(String, Value)> {
        (0..slots)
            .filter(|slot| variables[format!("{send}{slot}")] == true)
            .map(|slot| {
                (
                    format!("{prefix}{slot}"),
                    variables[format!("{prefix}{slot}")].clone(),
                )
            })
            .collect()
    };
    let data = match document.as_str() {
        // A batched search carrying origin lookups — a find asking where the batch's own
        // earlier copies landed: its searches answered as the boards answer them, and each
        // origin slot with the asked board's items, created ones too, whose origin field holds
        // that origin.
        "SEARCH_BATCH"
            if (0..onetaskgraph_github_projects::SEARCH_BATCH_ORIGINS)
                .any(|slot| variables[format!("origin{slot}")] == true) =>
        {
            let mut searched = received.clone();
            for slot in 0..onetaskgraph_github_projects::SEARCH_BATCH_ORIGINS {
                searched.variables[format!("origin{slot}")] = json!(false);
            }
            let mut answered = answer(boards, &searched);
            for slot in 0..onetaskgraph_github_projects::SEARCH_BATCH_ORIGINS {
                if variables[format!("origin{slot}")] != true {
                    continue;
                }
                let origin = variables[format!("filter{slot}")]
                    .as_str()
                    .and_then(|filter| filter.strip_prefix("onetaskgraph.origin:\""))
                    .and_then(|rest| rest.strip_suffix('"'))
                    .unwrap_or_default()
                    .to_owned();
                let nodes: Vec<Value> = filed
                    .on_board(boards, &variables["owner"], &variables["number"])
                    .into_iter()
                    .filter(|id| {
                        filed
                            .fields
                            .get(id)
                            .and_then(|fields| fields.get("onetaskgraph.origin"))
                            == Some(&origin)
                    })
                    .map(|id| json!({"id": format!("PVTI_{id}"), "content": {"__typename": "Issue", "id": id}}))
                    .collect();
                answered.answer["data"][format!("o{slot}")] = json!({"projectV2": {"items": {
                    "nodes": nodes,
                    "pageInfo": {"hasNextPage": false, "endCursor": null},
                }}});
            }
            return Some(answered);
        }
        // The board's items whose origin field holds the origin asked for, by the board's own
        // field filter; the body search answers nothing more. Only the board asked answers: two
        // boards each holding a counterpart of one origin hold different items.
        "ORIGIN_LOOKUP" => {
            let filter = variables["filter"].as_str().unwrap_or_default();
            let origin = filter
                .strip_prefix("onetaskgraph.origin:\"")
                .and_then(|rest| rest.strip_suffix('"'))
                .unwrap_or_default();
            let items: Vec<Value> = boards
                .iter()
                .filter(|board| {
                    board.owner == variables["owner"].as_str().unwrap_or_default()
                        && Some(board.number) == variables["number"].as_u64()
                })
                .flat_map(|board| board.issues.iter().map(move |issue| (board, issue)))
                .filter(|(_, issue)| {
                    filed
                        .fields
                        .get(&issue.id)
                        .and_then(|fields| fields.get("onetaskgraph.origin"))
                        == Some(&origin.to_owned())
                })
                .map(|(board, issue)| {
                    let mut content = node(board, issue);
                    filed.overlay(&mut content);
                    let mut item = content["projectItems"]["nodes"][0].clone();
                    if let Some(held) = content.as_object_mut() {
                        held.remove("projectItems");
                    }
                    item["content"] = content;
                    item
                })
                .collect();
            assert!(
                filed.created.iter().all(|created| filed
                    .fields
                    .get(&created.id)
                    .and_then(|fields| fields.get("onetaskgraph.origin"))
                    != Some(&origin.to_owned())),
                "an origin lookup of an issue the loopback created: grow loopback_boards.rs"
            );
            json!({
                "originItems": {"projectV2": {"items": {"nodes": items, "pageInfo": {"hasNextPage": false, "endCursor": null}}}},
                "search": {"pageInfo": {"hasNextPage": false, "endCursor": null}, "nodes": []},
            })
        }
        // One page of the board asked — its fields and every issue it holds, none created by
        // publish: what a copy reads of a source declared private to learn where its items
        // live before it writes a public body that may address one.
        "BOARD" => {
            let board = boards.iter().find(|board| {
                board.owner == variables["owner"].as_str().unwrap_or_default()
                    && Some(board.number) == variables["number"].as_u64()
            });
            let items: Vec<Value> = board
                .map(|board| {
                    board
                        .issues
                        .iter()
                        .map(|issue| {
                            let mut content = node(board, issue);
                            filed.overlay(&mut content);
                            let mut item = content["projectItems"]["nodes"][0].clone();
                            if let Some(held) = content.as_object_mut() {
                                held.remove("projectItems");
                            }
                            item["content"] = content;
                            item
                        })
                        .collect()
                })
                .unwrap_or_default();
            json!({"owner": board.map(|board| json!({"projectV2": {
                "id": board.project_id(),
                "title": format!("{} board {}", board.owner, board.number),
                "fields": fields(),
                "items": {"nodes": items, "pageInfo": {"hasNextPage": false, "endCursor": null}},
            }}))})
        }
        // Where a listing of the board's projects begins: every issue the board holds, each filed
        // nowhere, as its `no:parent-issue` filter answers them, as its newest items and as its
        // issue search do — by the few fields a project is told by, none of them its body.
        "LISTED_ITEMS" => {
            let board = boards.iter().find(|board| {
                board.owner == variables["owner"].as_str().unwrap_or_default()
                    && Some(board.number) == variables["number"].as_u64()
            });
            let issues = board.map_or(&[][..], |board| &board.issues[..]);
            let first = variables["first"].as_u64().unwrap_or_default() as usize;
            assert!(
                variables["filter"] == "no:parent-issue" && issues.len() <= first,
                "a listing of more than one page, or by another filter: grow loopback_boards.rs"
            );
            let rows: Vec<Value> = issues
                .iter()
                .map(|issue| {
                    json!({
                        "__typename": "Issue",
                        "id": issue.id,
                        "createdAt": "2026-10-01T00:00:00Z",
                        "number": issue.number,
                        "parent": null,
                        "subIssuesSummary": {"total": 0},
                    })
                })
                .collect();
            // A board lists its items in the order they were added, the oldest first.
            let items: Vec<Value> = rows
                .iter()
                .rev()
                .map(|row| {
                    json!({
                        "id": format!("PVTI_{}", row["id"].as_str().unwrap_or_default()),
                        "fullDatabaseId": row["number"].to_string(),
                        "content": row,
                    })
                })
                .collect();
            let ended = json!({"hasNextPage": false, "endCursor": null});
            json!({
                "listedItems": board.map(|board| json!({"projectV2": {
                    "id": board.project_id(),
                    "matching": {"totalCount": items.len(), "nodes": items, "pageInfo": ended},
                    "newest": {"nodes": items},
                }})),
                "search": {"issueCount": rows.len(), "nodes": rows, "pageInfo": ended},
            })
        }
        // The bodies of the issues a listing could not tell by those fields alone.
        "LISTED_BODIES" => {
            let mut bodies = serde_json::Map::new();
            for slot in (0..).take_while(|slot| !variables[format!("send{slot}")].is_null()) {
                if variables[format!("send{slot}")] != true {
                    continue;
                }
                let node = boards
                    .iter()
                    .flat_map(|board| &board.issues)
                    .find(|issue| {
                        Some(issue.id.as_str()) == variables[format!("id{slot}")].as_str()
                    })
                    .map_or(
                        Value::Null,
                        |issue| json!({"__typename": "Issue", "id": issue.id, "body": issue.body}),
                    );
                bodies.insert(format!("i{slot}"), node);
            }
            Value::Object(bodies)
        }
        // The board's items one Host field filter answers — `host:"<value>"`, matching the
        // whole value case-insensitively, or the `no:host` bucket — a page at a time.
        "FIELD_ITEMS" => {
            let filter = variables["filter"].as_str().unwrap_or_default();
            let wanted = filter
                .strip_prefix("host:\"")
                .and_then(|rest| rest.strip_suffix('"'));
            assert!(
                wanted.is_some() || filter == "no:host",
                "the filing boards filter by no {filter}; grow loopback_boards.rs"
            );
            let board = boards.iter().find(|board| {
                board.owner == variables["owner"].as_str().unwrap_or_default()
                    && Some(board.number) == variables["number"].as_u64()
            });
            let items: Vec<Value> = board
                .map(|board| {
                    board
                        .issues
                        .iter()
                        .map(|issue| {
                            let mut content = node(board, issue);
                            filed.overlay(&mut content);
                            let mut item = content["projectItems"]["nodes"][0].clone();
                            if let Some(held) = content.as_object_mut() {
                                held.remove("projectItems");
                            }
                            item["content"] = content;
                            item
                        })
                        .filter(|item| {
                            let host = item["fieldValues"]["nodes"]
                                .as_array()
                                .and_then(|values| {
                                    values.iter().find(|value| value["field"]["name"] == "Host")
                                })
                                .and_then(|value| value["text"].as_str())
                                .filter(|text| !text.is_empty());
                            match wanted {
                                Some(value) => {
                                    host.is_some_and(|host| host.eq_ignore_ascii_case(value))
                                }
                                None => host.is_none(),
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            json!({"fieldItems": board.map(|board| json!({"projectV2": {
                "id": board.project_id(),
                "title": format!("{} board {}", board.owner, board.number),
                "fields": fields(),
                "items": crate::loopback_comments::paged(items, &variables["first"], &variables["after"]),
            }}))})
        }
        // Whether the board's Project is public: the private board's is not.
        "PROJECT_VISIBILITY" => json!({"visibility": {"projectV2": {
            "public": variables["owner"].as_str() != Some("vault-org"),
        }}}),
        "CREATION_CONTEXT" => json!({
            "boardFields": board_of(&variables["owner"], &variables["number"]),
            "repository": repository(&variables["repositoryOwner"], &variables["repositoryName"]),
        }),
        "BOARD_FIELDS" => {
            json!({"boardFields": board_of(&variables["owner"], &variables["number"])})
        }
        "REPOSITORY" => json!({"repository": repository(&variables["owner"], &variables["name"])}),
        // A detail read naming an issue publish created — a read-back of what it wrote —
        // answers each such issue as created, and every other as the boards hold it.
        "ISSUE_DETAILS"
            if (0..onetaskgraph_github_projects::DETAIL_BATCH).any(|slot| {
                variables[format!("id{slot}")]
                    .as_str()
                    .is_some_and(|id| filed.created.iter().any(|one| one.id == id))
            }) =>
        {
            let comments = variables["comments"] != false;
            let mut result = serde_json::Map::new();
            for slot in 0..onetaskgraph_github_projects::DETAIL_BATCH {
                let id = variables[format!("id{slot}")].as_str().unwrap_or_default();
                let node = filed
                    .created_node(boards, id, comments)
                    .or_else(|| commented(boards, id, comments));
                result.insert(format!("i{slot}"), node.unwrap_or(Value::Null));
            }
            Value::Object(result)
        }
        "ISSUE_DETAIL"
            if variables["id"]
                .as_str()
                .is_some_and(|id| filed.created.iter().any(|one| one.id == id)) =>
        {
            json!({"node": filed.created_node(boards, variables["id"].as_str().unwrap_or_default(), true)})
        }
        // A single-issue read of an issue publish created — what a copy reads of the
        // counterpart it is about to update — answers it as created, with its board's fields.
        "ISSUE"
            if variables["id"]
                .as_str()
                .is_some_and(|id| filed.created.iter().any(|one| one.id == id)) =>
        {
            let id = variables["id"].as_str().unwrap_or_default();
            let mut node = filed.created_node(boards, id, false);
            if let Some(node) = node.as_mut() {
                let project = node["projectItems"]["nodes"][0]["project"].clone();
                node["boards"] = json!({"nodes": [{"project": {
                    "id": project["id"],
                    "number": project["number"],
                    "fields": fields(),
                }}]});
                node["blockedBy"] =
                    json!({"nodes": [], "pageInfo": {"hasNextPage": false, "endCursor": null}});
            }
            json!({"node": node})
        }
        "CREATE_ISSUE" => json!({"createIssue": filed.create_issue(&variables["input"], now)}),
        // One issue's title or body rewritten, as a copy records a project's members on it.
        "UPDATE_ISSUE" => {
            let input = &variables["input"];
            let id = input["id"].as_str().unwrap_or_default().to_owned();
            for key in ["title", "body"] {
                if let Some(text) = input[key].as_str() {
                    filed
                        .issues
                        .entry(id.clone())
                        .or_default()
                        .insert(key.to_owned(), text.to_owned());
                }
            }
            // Its state, as a withdrawal closes it and a copy taking one back reopens it.
            if let Some(state) = input["stateInput"]["value"].as_str() {
                let held = filed.issues.entry(id.clone()).or_default();
                held.insert("state".to_owned(), state.to_owned());
                match input["stateInput"]["stateReason"].as_str() {
                    Some(reason) => held.insert("stateReason".to_owned(), reason.to_owned()),
                    None => held.remove("stateReason"),
                };
            }
            filed.changed.insert(id.clone(), now.to_owned());
            json!({"updateIssue": {"issue": {"id": id}}})
        }
        // What a copy that could not finish sends over the issues it created: each deleted.
        "DELETE_ISSUE" => json!({"deleteIssue": filed.delete_issue(&variables["input"])}),
        "DELETE_ISSUES" => {
            let mut result = serde_json::Map::new();
            for (alias, input) in sent("delete", "send", onetaskgraph_github_projects::DELETE_BATCH)
            {
                result.insert(alias, filed.delete_issue(&input));
            }
            Value::Object(result)
        }
        // Up to eleven issues in one request, each created as `CREATE_ISSUE` creates one.
        "CREATE_ISSUES" => {
            let mut result = serde_json::Map::new();
            for (alias, input) in sent("create", "send", 11) {
                result.insert(alias, filed.create_issue(&input, now));
            }
            Value::Object(result)
        }
        "CREATED_BOARD_ITEMS" => {
            let mut result = serde_json::Map::new();
            for slot in 0..21 {
                if variables[format!("read{slot}")] != true {
                    continue;
                }
                let id = variables[format!("id{slot}")].as_str().unwrap_or_default();
                let node = filed
                    .created
                    .iter()
                    .find(|one| one.id == id)
                    .map(|created| {
                        let status = filed
                            .fields
                            .get(id)
                            .and_then(|fields| fields.get("Status"))
                            .map(|name| json!({"name": name}));
                        json!({"id": created.id, "projectItems": {"nodes": [{
                            "id": format!("PVTI_{}", created.id),
                            "project": {"id": created.project},
                            "status": status,
                        }]}})
                    });
                result.insert(format!("i{slot}"), node.unwrap_or(Value::Null));
            }
            Value::Object(result)
        }
        // One board field of one item written, as a withdrawal writes its status.
        "UPDATE_FIELD" => {
            assert_eq!(
                variables["readPriority"], false,
                "a filing board reads no priority back from a field write; grow loopback_boards.rs"
            );
            json!({"updateProjectV2ItemFieldValue": filed.write_field(&variables["input"], now)})
        }
        "WRITE_FIELD_VALUES" => {
            let mut result = serde_json::Map::new();
            for (alias, input) in sent("field", "send", 19) {
                result.insert(alias, filed.write_field(&input, now));
            }
            Value::Object(result)
        }
        "WRITE_TASKS" => {
            let mut result = serde_json::Map::new();
            for (alias, input) in sent("field", "sendField", 19) {
                result.insert(alias, filed.write_field(&input, now));
            }
            for (alias, input) in sent("clear", "sendClear", 11) {
                result.insert(alias, filed.clear_field(&input, now));
            }
            for (alias, input) in sent("update", "sendUpdate", 11) {
                let id = input["id"].as_str().unwrap_or_default().to_owned();
                // Its title and body rewritten, and its state where a withdrawal closes it.
                for key in ["title", "body", "state", "stateReason"] {
                    if let Some(text) = input[key].as_str() {
                        filed
                            .issues
                            .entry(id.clone())
                            .or_default()
                            .insert(key.to_owned(), text.to_owned());
                    }
                }
                assert!(
                    input["labelIds"].is_null(),
                    "a filing board updates an issue's title, body and state alone: {input}"
                );
                filed.changed.insert(id.clone(), now.to_owned());
                let mut node = filed
                    .created_node(boards, &id, false)
                    .or_else(|| commented(boards, &id, false))
                    .unwrap_or_else(|| panic!("no issue {id} on the filing boards"));
                filed.overlay(&mut node);
                result.insert(alias, json!({"issue": node}));
            }
            Value::Object(result)
        }
        "ADD_COMMENT" => json!({"addComment": filed.add_comment(&variables["input"], now)}),
        "ADD_COMMENTS" => {
            let mut result = serde_json::Map::new();
            for (alias, input) in sent("comment", "send", 11) {
                result.insert(alias, filed.add_comment(&input, now));
            }
            Value::Object(result)
        }
        _ => return None,
    };
    let rows = match document.as_str() {
        "CREATED_BOARD_ITEMS" => data.as_object().map_or(0, |held| {
            held.values().filter(|one| !one.is_null()).count() as u64
        }),
        _ => 0,
    };
    Some(Answered {
        answer: json!({"data": data}),
        document,
        rows,
        searches: Vec::new(),
    })
}

/// Whether `document`, by the name [`name_of`] gives it, writes rather than reads.
pub fn writes(document: &str) -> bool {
    matches!(
        document,
        "CREATE_ISSUE"
            | "CREATE_ISSUES"
            | "UPDATE_ISSUE"
            | "DELETE_ISSUE"
            | "DELETE_ISSUES"
            | "UPDATE_FIELD"
            | "WRITE_FIELD_VALUES"
            | "WRITE_TASKS"
            | "ADD_COMMENT"
            | "ADD_COMMENTS"
    )
}
