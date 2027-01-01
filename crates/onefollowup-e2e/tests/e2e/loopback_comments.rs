//! A GitHub Projects board as far as one comment pass asks of it, behind the loopback GitHub
//! ([`crate::loopback_github::LoopbackGitHub::commenting`]): the board's `Host` and `Owning
//! runs` text fields projecting each ticket record's `host` and `owning_runs`, each item's
//! issue with its comments and its `updatedAt`, and what the pass and the answering agent write.
//!
//! It answers every document onetaskgraph's GitHub Projects source sends for a pass:
//!
//! - **`FIELD_ITEMS`**, the board's `items(query:)` under one field filter: `host:"<value>"`
//!   answers the items whose Host field holds the value, whole and case-insensitively, as
//!   GitHub's filter does, and `no:host` the items whose field is empty. The filter reads the
//!   field **index**, which can lag a person's edit ([`Item::indexed_host`]): until it catches
//!   up, the filter still answers the Host the item held before.
//! - **`OPEN_ITEMS`**, the board's `items(query:"is:open")`: every open item, as grooming lists
//!   a destination's open tickets.
//! - **`SEARCH_ISSUES`**, the board-scoped issue search with an `updated:>=` qualifier, newest
//!   first, over every state unless `is:open` narrows it.
//! - **`ISSUE_COMMENTS`**, **`ISSUE_DETAIL`**, **`ISSUE_DETAILS`** and **`ISSUE`**: an issue by
//!   its node id, with its comments, oldest first, where the document asks for them.
//! - **`WRITE_TASKS`**: an update-many's issue bodies, titles and states (`stateInput`: a
//!   status write closing or reopening the issue) and its field writes, and
//!   **`ADD_COMMENT`** / **`ADD_COMMENTS`**: the answering agent's replies, as the token's
//!   account. Each write moves the issue's `updatedAt` to the instant GitHub answers at.
//! - **`CREATE_ISSUE`** of an issue off the board, then **`addProjectV2ItemById`** adding it:
//!   how a drafts board's project and draft are created; and **`addSubIssue`**, filing the draft
//!   under its project.
//!
//! An item's fields are its own: a person may have edited one so it differs from the record in
//! the body's metadata slot ([`Item::host`], [`Item::runs`]), or a projection may have shortened
//! it past the field's limit, ending it in `… N more lines in this item's metadata`.

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::loopback_wire::{Answered, Received, cursor, name_of, offset_of};

/// The metadata key every ticket record sits under.
pub const RECORD_KEY: &str = "orchestrator.follow-up";

/// The login every reply and every write through the loopback's token is made as.
pub const BOT_LOGIN: &str = "follow-up-bot";

/// One comment on an issue.
#[derive(Debug, Clone)]
pub struct Comment {
    /// Its node id.
    pub id: String,
    pub author: String,
    /// Whether GitHub answers its author as a `Bot`.
    pub bot: bool,
    pub body: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// One issue on the board, with its board item.
#[derive(Debug, Clone)]
pub struct Item {
    /// Its issue's node id; its board item is `PVTI_` and this.
    pub id: String,
    pub number: u64,
    pub title: String,
    /// Its whole body: visible text and the onetaskgraph metadata slot.
    pub body: String,
    pub open: bool,
    /// Its Status option, empty while it holds none.
    pub status: String,
    /// Its Priority option, empty while it holds none.
    pub priority: String,
    /// The Host field's text, `None` when it holds nothing.
    pub host: Option<String>,
    /// The Owning runs field's text, `None` when it holds nothing.
    pub runs: Option<String>,
    /// What the board's field index holds for the Host field, where it lags the field: the
    /// filter answers this rather than [`Self::host`] until it catches up.
    pub indexed_host: Option<Option<String>>,
    /// The `onetaskgraph.origin` field's text: the drafts-source item a copy created it from.
    pub origin: Option<String>,
    /// The issue it is a sub-issue of: a ticket a copy filed, its batch's project issue.
    pub parent: Option<String>,
    pub comments: Vec<Comment>,
    pub updated_at: DateTime<Utc>,
}

impl Item {
    /// The ticket record in its body's metadata slot.
    #[must_use]
    pub fn record(&self) -> Value {
        metadata(&self.body)[RECORD_KEY].clone()
    }

    /// The body's visible text, before its metadata slot.
    #[must_use]
    pub fn visible(&self) -> &str {
        self.body
            .find("\n\n<!-- onetaskgraph.metadata")
            .map_or(self.body.as_str(), |slot| &self.body[..slot])
    }

    /// The Host the field filter reads.
    fn filtered_host(&self) -> Option<&str> {
        match &self.indexed_host {
            Some(indexed) => indexed.as_deref(),
            None => self.host.as_deref(),
        }
    }
}

/// The reason a closed issue reads as closed for: `NOT_PLANNED` at the Cancelled option, as
/// onetaskgraph closes a cancelled one, else `COMPLETED`; `null` while it is open.
fn reason(item: &Item) -> Value {
    match (item.open, item.status.as_str()) {
        (true, _) => Value::Null,
        (false, "Cancelled") => json!("NOT_PLANNED"),
        (false, _) => json!("COMPLETED"),
    }
}

/// The person `login` names, as GitHub answers a user.
fn user(login: &str) -> Value {
    json!({"id": format!("U_{login}"), "login": login})
}

/// Lower-case words joined by single spaces, wrapped in spaces: what a word-start match reads.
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

/// The metadata in `body`'s slot, or `null`.
#[must_use]
pub fn metadata(body: &str) -> Value {
    body.find("<!-- onetaskgraph.metadata\n")
        .map(|at| &body[at + "<!-- onetaskgraph.metadata\n".len()..])
        .and_then(|rest| rest.find("\n-->").map(|end| &rest[..end]))
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or(Value::Null)
}

/// `visible` with `record` in the metadata slot, as onetaskgraph writes a body.
#[must_use]
pub fn body(visible: &str, record: &Value) -> String {
    format!(
        "{visible}\n\n<!-- onetaskgraph.metadata\n{}\n-->",
        json!({ RECORD_KEY: record })
    )
}

/// The text a board text field holds for a list of lines, as onetaskgraph's projection writes
/// it: one per line.
#[must_use]
pub fn lines(values: &[String]) -> String {
    values.join("\n")
}

/// One write the board took: the issue it changed and what it changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Write {
    pub issue: String,
    /// `body`, `title`, a field's name, or `comment`.
    pub what: String,
    /// The text written.
    pub text: String,
}

/// The board, its items, and every write it took.
#[derive(Debug, Clone)]
pub struct Ledger {
    pub owner: String,
    pub number: u64,
    pub repository: String,
    pub items: Vec<Item>,
    pub writes: Vec<Write>,
    added: u64,
    /// Each issue created off the board and not yet added to it.
    off_board: Vec<String>,
    /// Who each issue is assigned to: the issue and a login, one entry a person.
    pub assigned: Vec<(String, String)>,
}

const HOST_FIELD: &str = "F_host";
const RUNS_FIELD: &str = "F_runs";
const ORIGIN_FIELD: &str = "F_origin";
const PRIORITY_FIELD: &str = "F_priority";
const STATUS_FIELD: &str = "F_status";

/// The board's `Priority` field, the options a source's `priority_mapping` lands on by default.
fn priority_field() -> Value {
    json!({"__typename": "ProjectV2SingleSelectField", "id": PRIORITY_FIELD, "name": "Priority", "options": [
        {"id": "O_urgent", "name": "Urgent"},
        {"id": "O_high", "name": "High"},
        {"id": "O_medium", "name": "Medium"},
        {"id": "O_low", "name": "Low"},
    ]})
}

fn status_field() -> Value {
    json!({"__typename": "ProjectV2SingleSelectField", "id": STATUS_FIELD, "name": "Status", "options": [
        {"id": "O_backlog", "name": "Backlog"},
        {"id": "O_todo", "name": "Todo"},
        {"id": "O_progress", "name": "In Progress"},
        {"id": "O_done", "name": "Done"},
        {"id": "O_cancelled", "name": "Cancelled"},
    ]})
}

/// The board's fields: Status, Priority, the two projected text fields, and onetaskgraph's
/// origin field.
fn fields() -> Value {
    json!({"nodes": [
        status_field(),
        priority_field(),
        {"__typename": "ProjectV2Field", "id": HOST_FIELD, "name": "Host", "dataType": "TEXT"},
        {"__typename": "ProjectV2Field", "id": RUNS_FIELD, "name": "Owning runs", "dataType": "TEXT"},
        {"__typename": "ProjectV2Field", "id": ORIGIN_FIELD, "name": "onetaskgraph.origin", "dataType": "TEXT"},
    ], "pageInfo": {"hasNextPage": false}})
}

fn spelled(at: &DateTime<Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// One page of `rows` after the cursor `after`, `first` long.
pub fn paged(rows: Vec<Value>, first: &Value, after: &Value) -> Value {
    let offset = offset_of(after);
    let first = usize::try_from(first.as_u64().unwrap_or(100)).unwrap_or(100);
    let end = (offset + first).min(rows.len());
    let nodes: Vec<Value> = rows[offset.min(end)..end].to_vec();
    json!({
        "nodes": nodes,
        "pageInfo": {
            "hasNextPage": end < rows.len(),
            "endCursor": if end > offset { json!(cursor(end)) } else { Value::Null },
        },
    })
}

impl Ledger {
    /// An empty board, project `number` of `owner`, its issues in `repository` (`owner/name`).
    #[must_use]
    pub fn new(owner: &str, number: u64, repository: &str) -> Self {
        Self {
            owner: owner.to_owned(),
            number,
            repository: repository.to_owned(),
            items: Vec::new(),
            writes: Vec::new(),
            added: 0,
            off_board: Vec::new(),
            assigned: Vec::new(),
        }
    }

    fn project_id(&self) -> String {
        format!("PVT_{}_{}", self.owner, self.number)
    }

    /// The item whose issue is `id`.
    ///
    /// # Panics
    ///
    /// No such item.
    #[must_use]
    pub fn item(&self, id: &str) -> &Item {
        self.items
            .iter()
            .find(|item| item.id == id)
            .unwrap_or_else(|| panic!("no item {id} on the loopback board"))
    }

    /// The item whose issue is `id`, to change.
    ///
    /// # Panics
    ///
    /// No such item.
    pub fn item_mut(&mut self, id: &str) -> &mut Item {
        self.items
            .iter_mut()
            .find(|item| item.id == id)
            .unwrap_or_else(|| panic!("no item {id} on the loopback board"))
    }

    /// The writes the board took to the issue `id`, comments aside.
    #[must_use]
    pub fn writes_to(&self, id: &str) -> Vec<&Write> {
        self.writes
            .iter()
            .filter(|write| write.issue == id && write.what != "comment")
            .collect()
    }

    /// The field values of `item`, as `board_item_values!` selects them.
    fn values(item: &Item) -> Value {
        let mut values = Vec::new();
        if !item.status.is_empty() {
            values.push(json!({
                "name": item.status,
                "field": {"id": "F_status", "name": "Status", "options": status_field()["options"].clone()},
            }));
        }
        if !item.priority.is_empty() {
            values.push(json!({"name": item.priority, "field": priority_field()}));
        }
        for (id, name, text) in [
            (HOST_FIELD, "Host", &item.host),
            (RUNS_FIELD, "Owning runs", &item.runs),
            (ORIGIN_FIELD, "onetaskgraph.origin", &item.origin),
        ] {
            if let Some(text) = text {
                values.push(json!({"text": text, "field": {"id": id, "name": name}}));
            }
        }
        json!({"nodes": values, "pageInfo": {"hasNextPage": false}})
    }

    fn comment(&self, item: &Item, comment: &Comment) -> Value {
        json!({
            "id": comment.id,
            "author": {"__typename": if comment.bot { "Bot" } else { "User" }, "login": comment.author},
            "createdAt": spelled(&comment.created_at),
            "updatedAt": spelled(&comment.updated_at),
            "body": comment.body,
            "url": format!("https://github.com/{}/issues/{}#issuecomment-{}", self.repository, item.number, comment.id),
        })
    }

    /// One page of `item`'s comments, oldest first.
    fn comments(&self, item: &Item, first: &Value, after: &Value) -> Value {
        paged(
            item.comments
                .iter()
                .map(|one| self.comment(item, one))
                .collect(),
            first,
            after,
        )
    }

    /// `item`'s issue, as `board_issue_fields!` selects it.
    fn node(&self, item: &Item) -> Value {
        json!({
            "__typename": "Issue",
            "id": item.id,
            "number": item.number,
            "title": item.title,
            "body": item.body,
            "url": format!("https://github.com/{}/issues/{}", self.repository, item.number),
            "createdAt": "2026-10-01T00:00:00Z",
            "updatedAt": spelled(&item.updated_at),
            "state": if item.open { "OPEN" } else { "CLOSED" },
            "stateReason": reason(item),
            "repository": {"nameWithOwner": self.repository},
            "parent": item.parent.as_ref().map(|id| json!({"id": id})),
            "subIssuesSummary": {"total": self.items.iter().filter(|one| one.parent.as_ref() == Some(&item.id)).count()},
            "commentCount": {"totalCount": item.comments.len()},
            "relationshipEvents": {"totalCount": 0},
            "labels": {"nodes": [], "pageInfo": {"hasNextPage": false}},
            // A source not opted in to assignees never selects this.
            "assignees": {"nodes": self
                .assigned
                .iter()
                .filter(|(id, _)| *id == item.id)
                .map(|(_, login)| user(login))
                .collect::<Vec<_>>()},
            "projectItems": {
                "nodes": [{
                    "id": format!("PVTI_{}", item.id),
                    "updatedAt": spelled(&item.updated_at),
                    "project": {"id": self.project_id(), "number": self.number},
                    "fieldValues": Self::values(item),
                }],
                "pageInfo": {"hasNextPage": false, "endCursor": null},
            },
        })
    }

    /// `item` as the board's own `items` connection selects it: the item, its values, and its
    /// issue as content.
    fn board_item(&self, item: &Item) -> Value {
        let mut content = self.node(item);
        let mut held = content["projectItems"]["nodes"][0].clone();
        if let Some(object) = content.as_object_mut() {
            object.remove("projectItems");
        }
        held["content"] = content;
        held
    }

    /// The items `filter` answers, as GitHub's field filter reads its index.
    fn filtered(&self, filter: &str) -> Vec<&Item> {
        if filter == "no:host" {
            return self
                .items
                .iter()
                .filter(|item| item.filtered_host().is_none_or(str::is_empty))
                .collect();
        }
        let Some(value) = filter
            .strip_prefix("host:\"")
            .and_then(|rest| rest.strip_suffix('"'))
        else {
            panic!("the loopback board filters by no {filter}; grow loopback_comments.rs");
        };
        self.items
            .iter()
            .filter(|item| {
                item.filtered_host()
                    .is_some_and(|held| held.eq_ignore_ascii_case(value))
            })
            .collect()
    }

    /// The issues the board-scoped `search` finds, newest first.
    fn searched(&self, search: &str) -> Vec<&Item> {
        let mut since: Option<DateTime<Utc>> = None;
        let mut open_only = false;
        for word in search.split_whitespace() {
            if let Some(project) = word.strip_prefix("project:") {
                assert_eq!(
                    project,
                    format!("{}/{}", self.owner, self.number),
                    "a search of another board"
                );
            } else if let Some(at) = word.strip_prefix("updated:>=") {
                since = Some(
                    DateTime::parse_from_rfc3339(at)
                        .unwrap_or_else(|_| panic!("an instant: {at}"))
                        .with_timezone(&Utc),
                );
            } else if word == "is:open" || word == "state:open" {
                open_only = true;
            } else if word != "is:issue" {
                panic!("the loopback board searches by no {word}; grow loopback_comments.rs");
            }
        }
        let mut found: Vec<&Item> = self
            .items
            .iter()
            .filter(|item| !open_only || item.open)
            .filter(|item| since.is_none_or(|since| item.updated_at >= since))
            .collect();
        found.sort_by_key(|item| std::cmp::Reverse(item.updated_at));
        found
    }

    /// The issues one batched search slot's `search` finds, newest first: each quoted phrase or
    /// bare word in the fields `in:` names (title and visible body by default), matched at a
    /// word start, case-insensitively, as GitHub's index matches one.
    fn matched(&self, search: &str) -> Vec<&Item> {
        let (mut title, mut body, mut open_only) = (true, true, false);
        let mut phrases: Vec<String> = Vec::new();
        let mut rest = search;
        while let Some(at) = rest.find('"') {
            let end = rest[at + 1..]
                .find('"')
                .map_or(rest.len(), |end| at + 1 + end);
            phrases.push(normalized(&rest[at + 1..end]).trim_end().to_owned());
            rest = if end < rest.len() {
                &rest[end + 1..]
            } else {
                ""
            };
        }
        let bare = search
            .split('"')
            .step_by(2)
            .flat_map(str::split_whitespace)
            .collect::<Vec<_>>();
        for word in bare {
            if let Some(fields) = word.strip_prefix("in:") {
                title = fields.split(',').any(|field| field == "title");
                body = fields.split(',').any(|field| field == "body");
            } else if word == "is:open" || word == "state:open" {
                open_only = true;
            } else if !(word.starts_with("project:") || word == "is:issue") {
                phrases.push(normalized(word).trim_end().to_owned());
            }
        }
        let mut found: Vec<&Item> = self
            .items
            .iter()
            .filter(|item| !open_only || item.open)
            .filter(|item| {
                let (in_title, in_body) = (normalized(&item.title), normalized(item.visible()));
                phrases.iter().all(|phrase| {
                    (title && in_title.contains(phrase.as_str()))
                        || (body && in_body.contains(phrase.as_str()))
                })
            })
            .collect();
        found.sort_by_key(|item| std::cmp::Reverse(item.updated_at));
        found
    }

    fn find(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|item| item.id == id)
    }

    /// Add a comment as the token's account to the issue `input` names, `now`: answers its
    /// `addComment` payload.
    fn add_comment(&mut self, input: &Value, now: DateTime<Utc>) -> Value {
        let subject = input["subjectId"].as_str().unwrap_or_default().to_owned();
        let body = input["body"].as_str().unwrap_or_default().to_owned();
        self.added += 1;
        let comment = Comment {
            id: format!("IC_reply_{}", self.added),
            author: BOT_LOGIN.to_owned(),
            bot: false,
            body: body.clone(),
            created_at: now,
            updated_at: now,
        };
        let item = self
            .items
            .iter_mut()
            .find(|item| item.id == subject)
            .unwrap_or_else(|| panic!("a comment on no item of the board: {subject}"));
        item.comments.push(comment.clone());
        item.updated_at = now;
        let item = item.clone();
        self.writes.push(Write {
            issue: subject.clone(),
            what: "comment".to_owned(),
            text: body,
        });
        json!({"subject": {"id": subject}, "commentEdge": {"node": self.comment(&item, &comment)}})
    }

    /// Write one `updateProjectV2ItemFieldValue` input's text to the field it names.
    fn write_field(&mut self, input: &Value, now: DateTime<Utc>, clear: bool) -> Value {
        let item_id = input["itemId"].as_str().unwrap_or_default().to_owned();
        let issue = item_id.strip_prefix("PVTI_").unwrap_or(&item_id).to_owned();
        let field = input["fieldId"].as_str().unwrap_or_default();
        if field == PRIORITY_FIELD || field == STATUS_FIELD {
            let (options, what) = if field == PRIORITY_FIELD {
                (priority_field(), "Priority")
            } else {
                (status_field(), "Status")
            };
            let option = input["value"]["singleSelectOptionId"].as_str();
            let name = options["options"]
                .as_array()
                .and_then(|options| {
                    options
                        .iter()
                        .find(|one| one["id"].as_str() == option)
                        .and_then(|one| one["name"].as_str())
                })
                .unwrap_or_else(|| panic!("a {what} option: {input}"))
                .to_owned();
            let item = self.item_mut(&issue);
            if field == PRIORITY_FIELD {
                item.priority.clone_from(&name);
            } else {
                item.status.clone_from(&name);
            }
            item.updated_at = now;
            self.writes.push(Write {
                issue,
                what: what.to_owned(),
                text: name,
            });
            return json!({"projectV2Item": {"id": item_id}});
        }
        let text = if clear {
            None
        } else {
            Some(
                input["value"]["text"]
                    .as_str()
                    .unwrap_or_else(|| panic!("a text field write: {input}"))
                    .to_owned(),
            )
        };
        let name = match field {
            HOST_FIELD => "Host",
            RUNS_FIELD => "Owning runs",
            ORIGIN_FIELD => "onetaskgraph.origin",
            other => panic!("the loopback board writes no field {other}: {input}"),
        };
        let item = self.item_mut(&issue);
        match field {
            HOST_FIELD => {
                item.host.clone_from(&text);
                item.indexed_host = None;
            }
            RUNS_FIELD => item.runs.clone_from(&text),
            _ => item.origin.clone_from(&text),
        }
        item.updated_at = now;
        self.writes.push(Write {
            issue,
            what: name.to_owned(),
            text: text.unwrap_or_default(),
        });
        json!({"projectV2Item": {"id": item_id}})
    }

    /// Create the issue one `CreateIssueInput` gives, on the board, `now`: answers its
    /// `createIssue` payload. It holds no field value until a write gives it one.
    fn create_issue(&mut self, input: &Value, now: DateTime<Utc>) -> Value {
        assert_eq!(
            input["repositoryId"].as_str(),
            Some(format!("R_{}", self.repository).as_str()),
            "an issue created in another repository: {input}"
        );
        // An issue created off the board is added to it next, as onetaskgraph creates a
        // project, or a task under none; every other issue is created on it.
        let off_board = input["projectV2Ids"].is_null();
        if !off_board {
            assert_eq!(
                input["projectV2Ids"],
                json!([self.project_id()]),
                "an issue created off the board: {input}"
            );
        }
        let number = self.items.iter().map(|item| item.number).max().unwrap_or(0) + 1;
        let item = Item {
            id: format!("I_{number}"),
            number,
            title: input["title"].as_str().unwrap_or_default().to_owned(),
            body: input["body"].as_str().unwrap_or_default().to_owned(),
            open: true,
            status: String::new(),
            priority: String::new(),
            host: None,
            runs: None,
            indexed_host: None,
            origin: None,
            parent: input["parentIssueId"].as_str().map(str::to_owned),
            comments: Vec::new(),
            updated_at: now,
        };
        self.writes.push(Write {
            issue: item.id.clone(),
            what: "created".to_owned(),
            text: item.body.clone(),
        });
        let answer = json!({"issue": {
            "id": item.id,
            "number": number,
            "url": format!("https://github.com/{}/issues/{number}", self.repository),
        }});
        if off_board {
            self.off_board.push(item.id.clone());
        }
        self.items.push(item);
        answer
    }

    /// Rewrite the title, body and state one `UpdateIssueInput` gives: its `stateInput` closes
    /// the issue (the reason its Status option then reads, [`reason`]) or reopens it.
    fn update_issue(&mut self, input: &Value, now: DateTime<Utc>) -> String {
        assert!(
            input["state"].is_null() && input["labelIds"].is_null(),
            "a pass updates an issue's title, body and `stateInput` alone: {input}"
        );
        let id = input["id"].as_str().unwrap_or_default().to_owned();
        let mut written = Vec::new();
        let mut assigned = None;
        let item = self.item_mut(&id);
        if let Some(state) = input["stateInput"]["value"].as_str() {
            item.open = state == "OPEN";
            written.push(("state", state.to_owned()));
        }
        if let Some(people) = input["assigneeIds"].as_array() {
            let people: Vec<String> = people
                .iter()
                .filter_map(|one| one.as_str()?.strip_prefix("U_"))
                .map(str::to_owned)
                .collect();
            written.push(("assignees", people.join(", ")));
            assigned = Some(people);
        }
        for key in ["title", "body"] {
            if let Some(text) = input[key].as_str() {
                if key == "title" {
                    item.title = text.to_owned();
                } else {
                    item.body = text.to_owned();
                }
                written.push((key, text.to_owned()));
            }
        }
        item.updated_at = now;
        if let Some(people) = assigned {
            self.assigned.retain(|(issue, _)| *issue != id);
            self.assigned
                .extend(people.into_iter().map(|login| (id.clone(), login)));
        }
        for (key, text) in written {
            self.writes.push(Write {
                issue: id.clone(),
                what: key.to_owned(),
                text,
            });
        }
        id
    }

    /// Answer one GraphQL request, `now` the instant GitHub answers at.
    ///
    /// # Panics
    ///
    /// A document the board does not answer, naming it.
    pub fn answer(&mut self, received: &Received, now: DateTime<Utc>) -> Answered {
        let variables = &received.variables;
        let document = name_of(&received.document);
        let mut rows = 0;
        let mut searches = Vec::new();
        let board = |ledger: &Self, items: Vec<Value>| {
            json!({"projectV2": {
                "id": ledger.project_id(),
                "title": "followups",
                "fields": fields(),
                "items": paged(items, &variables["first"], &variables["after"]),
            }})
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
            "FIELD_ITEMS" => {
                let filter = variables["filter"].as_str().unwrap_or_default();
                searches.push(filter.to_owned());
                let items: Vec<Value> = self
                    .filtered(filter)
                    .into_iter()
                    .map(|item| self.board_item(item))
                    .collect();
                let answer = board(self, items);
                rows = answer["projectV2"]["items"]["nodes"]
                    .as_array()
                    .map_or(0, Vec::len) as u64;
                json!({"fieldItems": answer})
            }
            // What a listing of every open ticket reads: the board's open items, `is:open`.
            "OPEN_ITEMS" => {
                let filter = variables["filter"].as_str().unwrap_or_default();
                assert_eq!(
                    filter, "is:open",
                    "the loopback board filters open items alone"
                );
                searches.push(filter.to_owned());
                let items: Vec<Value> = self
                    .items
                    .iter()
                    .filter(|item| item.open)
                    .map(|item| self.board_item(item))
                    .collect();
                let answer = board(self, items);
                rows = answer["projectV2"]["items"]["nodes"]
                    .as_array()
                    .map_or(0, Vec::len) as u64;
                json!({"openItems": answer})
            }
            // What a create reads first: the board's fields and the repository's node id.
            "CREATION_CONTEXT" => {
                assert_eq!(
                    format!(
                        "{}/{}",
                        variables["repositoryOwner"].as_str().unwrap_or_default(),
                        variables["repositoryName"].as_str().unwrap_or_default()
                    ),
                    self.repository,
                    "a create in another repository"
                );
                json!({
                    "boardFields": {"projectV2": {"id": self.project_id(), "fields": fields()}},
                    "repository": {"id": format!("R_{}", self.repository), "nameWithOwner": self.repository},
                })
            }
            // Where a batch's earlier copies landed: the board's items whose origin field holds
            // the origin, by the board's own field filter; the body search adds none.
            "ORIGIN_LOOKUP" => {
                let filter = variables["filter"].as_str().unwrap_or_default();
                let origin = filter
                    .strip_prefix("onetaskgraph.origin:\"")
                    .and_then(|rest| rest.strip_suffix('"'))
                    .unwrap_or_else(|| panic!("an origin filter: {filter}"));
                let items: Vec<Value> = self
                    .items
                    .iter()
                    .filter(|item| item.origin.as_deref() == Some(origin))
                    .map(|item| self.board_item(item))
                    .collect();
                rows = items.len() as u64;
                json!({
                    "originItems": {"projectV2": {"items": {
                        "nodes": items,
                        "pageInfo": {"hasNextPage": false, "endCursor": null},
                    }}},
                    "search": {"pageInfo": {"hasNextPage": false, "endCursor": null}, "nodes": []},
                })
            }
            "REPOSITORY" => {
                json!({"repository": {"id": format!("R_{}", self.repository), "nameWithOwner": self.repository}})
            }
            "CREATE_ISSUE" => json!({"createIssue": self.create_issue(&variables["input"], now)}),
            "CREATE_ISSUES" => {
                let mut result = serde_json::Map::new();
                for (alias, input) in sent(
                    "create",
                    "send",
                    onetaskgraph_github_projects::MUTATION_BATCH,
                ) {
                    result.insert(alias, self.create_issue(&input, now));
                }
                Value::Object(result)
            }
            // The board items each created issue is on, with each one's Status.
            "CREATED_BOARD_ITEMS" => {
                let mut result = serde_json::Map::new();
                for slot in 0..onetaskgraph_github_projects::COPY_DETAIL_BATCH {
                    if variables[format!("read{slot}")] != true {
                        continue;
                    }
                    let id = variables[format!("id{slot}")].as_str().unwrap_or_default();
                    let node = self.find(id).map(|item| {
                        let status =
                            (!item.status.is_empty()).then(|| json!({"name": item.status}));
                        json!({"id": item.id, "projectItems": {"nodes": [{
                            "id": format!("PVTI_{}", item.id),
                            "project": {"id": self.project_id()},
                            "status": status,
                        }]}})
                    });
                    rows += u64::from(node.is_some());
                    result.insert(format!("i{slot}"), node.unwrap_or(Value::Null));
                }
                Value::Object(result)
            }
            "WRITE_FIELD_VALUES" => {
                let mut result = serde_json::Map::new();
                for (alias, input) in
                    sent("field", "send", onetaskgraph_github_projects::WRITE_BATCH)
                {
                    result.insert(alias, self.write_field(&input, now, false));
                }
                Value::Object(result)
            }
            "BOARD_FIELDS" => {
                json!({"boardFields": {"projectV2": {"id": self.project_id(), "fields": fields()}}})
            }
            "SEARCH_ISSUES" => {
                let search = variables["search"].as_str().unwrap_or_default();
                searches.push(search.to_owned());
                let found: Vec<Value> = self
                    .searched(search)
                    .into_iter()
                    .map(|item| self.node(item))
                    .collect();
                let page = paged(found, &variables["first"], &variables["after"]);
                rows = page["nodes"].as_array().map_or(0, Vec::len) as u64;
                json!({"search": page})
            }
            // A prepare's batched find: each asked slot's page of rows, scalar fields alone.
            "SEARCH_BATCH" => {
                let mut result = serde_json::Map::new();
                for slot in 0..onetaskgraph_github_projects::SEARCH_BATCH {
                    if variables[format!("ask{slot}")] != true {
                        continue;
                    }
                    let search = variables[format!("search{slot}")]
                        .as_str()
                        .unwrap_or_default();
                    searches.push(search.to_owned());
                    let found: Vec<Value> = self
                        .matched(search)
                        .into_iter()
                        .map(|item| {
                            json!({
                                "__typename": "Issue",
                                "id": item.id,
                                "number": item.number,
                                "title": item.title,
                                "state": if item.open { "OPEN" } else { "CLOSED" },
                                "updatedAt": spelled(&item.updated_at),
                                "repository": {"nameWithOwner": self.repository},
                            })
                        })
                        .collect();
                    let page = paged(
                        found,
                        &variables[format!("first{slot}")],
                        &variables[format!("after{slot}")],
                    );
                    rows += page["nodes"].as_array().map_or(0, Vec::len) as u64;
                    result.insert(format!("s{slot}"), page);
                }
                // Each origin lookup's board half: the items whose origin field holds it.
                for slot in 0..onetaskgraph_github_projects::SEARCH_BATCH_ORIGINS {
                    if variables[format!("origin{slot}")] != true {
                        continue;
                    }
                    let filter = variables[format!("filter{slot}")]
                        .as_str()
                        .unwrap_or_default();
                    let origin = filter
                        .strip_prefix("onetaskgraph.origin:\"")
                        .and_then(|rest| rest.strip_suffix('"'))
                        .unwrap_or_else(|| panic!("an origin filter: {filter}"));
                    let nodes: Vec<Value> = self
                        .items
                        .iter()
                        .filter(|item| item.origin.as_deref() == Some(origin))
                        .map(|item| json!({"id": format!("PVTI_{}", item.id), "content": {"__typename": "Issue", "id": item.id}}))
                        .collect();
                    rows += nodes.len() as u64;
                    result.insert(
                        format!("o{slot}"),
                        json!({"projectV2": {"items": {
                            "nodes": nodes,
                            "pageInfo": {"hasNextPage": false, "endCursor": null},
                        }}}),
                    );
                }
                Value::Object(result)
            }
            // Each issue's relations: no sub-issues.
            "ISSUE_RELATIONS" => {
                let mut result = serde_json::Map::new();
                for slot in 0..onetaskgraph_github_projects::DETAIL_BATCH {
                    let id = variables[format!("id{slot}")].as_str().unwrap_or_default();
                    let node = self.find(id).map(|item| {
                        let mut node = self.node(item);
                        node["subIssues"] =
                            json!({"nodes": [], "pageInfo": {"hasNextPage": false}});
                        node
                    });
                    result.insert(format!("i{slot}"), node.unwrap_or(Value::Null));
                }
                Value::Object(result)
            }
            "ISSUE_COMMENTS" => {
                let id = variables["id"].as_str().unwrap_or_default();
                let node = self.find(id).map(|item| {
                    json!({"__typename": "Issue", "comments": self.comments(item, &variables["first"], &variables["after"])})
                });
                rows = u64::from(node.is_some());
                json!({"node": node})
            }
            "ISSUE_DETAIL" => {
                let id = variables["id"].as_str().unwrap_or_default();
                let node = self.find(id).map(|item| {
                    let mut node = self.node(item);
                    node["comments"] =
                        self.comments(item, &variables["first"], &variables["after"]);
                    node
                });
                rows = u64::from(node.is_some());
                json!({"node": node})
            }
            "ISSUE_DETAILS" => {
                let comments = variables["comments"] != false;
                let mut result = serde_json::Map::new();
                let mut distinct = std::collections::BTreeSet::new();
                for slot in 0..onetaskgraph_github_projects::DETAIL_BATCH {
                    let id = variables[format!("id{slot}")].as_str().unwrap_or_default();
                    let node = self.find(id).map(|item| {
                        let mut node = self.node(item);
                        if comments {
                            node["comments"] =
                                self.comments(item, &variables["first"], &Value::Null);
                        }
                        node
                    });
                    if node.is_some() && distinct.insert(id.to_owned()) {
                        rows += 1;
                    }
                    result.insert(format!("i{slot}"), node.unwrap_or(Value::Null));
                }
                Value::Object(result)
            }
            "ISSUE" => {
                let id = variables["id"].as_str().unwrap_or_default();
                let node = self.find(id).map(|item| {
                    let mut node = self.node(item);
                    node["boards"] = json!({"nodes": [{"project": {
                        "id": self.project_id(),
                        "number": self.number,
                        "fields": fields(),
                    }}]});
                    node["blockedBy"] =
                        json!({"nodes": [], "pageInfo": {"hasNextPage": false, "endCursor": null}});
                    node
                });
                rows = u64::from(node.is_some());
                json!({"node": node})
            }
            "WRITE_TASKS" => {
                let mut result = serde_json::Map::new();
                for (alias, input) in sent(
                    "field",
                    "sendField",
                    onetaskgraph_github_projects::TASK_FIELD_BATCH,
                ) {
                    result.insert(alias, self.write_field(&input, now, false));
                }
                for (alias, input) in sent(
                    "clear",
                    "sendClear",
                    onetaskgraph_github_projects::MUTATION_BATCH,
                ) {
                    result.insert(alias, self.write_field(&input, now, true));
                }
                for (alias, input) in sent(
                    "update",
                    "sendUpdate",
                    onetaskgraph_github_projects::MUTATION_BATCH,
                ) {
                    let id = self.update_issue(&input, now);
                    let node = self.node(self.item(&id));
                    result.insert(alias, json!({"issue": node}));
                }
                Value::Object(result)
            }
            "UPDATE_ISSUE" => {
                let id = self.update_issue(&variables["input"], now);
                json!({"updateIssue": {"issue": {"id": id}}})
            }
            // A targeted update: the issue it wrote, as a read of it selects it.
            "UPDATE_ISSUE_TOKEN" => {
                let id = self.update_issue(&variables["input"], now);
                json!({"updateIssue": {"issue": self.node(self.item(&id))}})
            }
            // Up to six field values and three clears of one item in one mutation, each sent
            // where its `write…` flag is set.
            "UPDATE_FIELDS" => {
                let mut result = serde_json::Map::new();
                for (input, flag, alias, clear) in [
                    (
                        "input",
                        "writeFirst",
                        "updateProjectV2ItemFieldValue",
                        false,
                    ),
                    ("second", "writeSecond", "second", false),
                    ("third", "writeThird", "third", false),
                    ("fourth", "writeFourth", "fourth", false),
                    ("fifth", "writeFifth", "fifth", false),
                    ("sixth", "writeSixth", "sixth", false),
                    ("clear", "writeClear", "cleared", true),
                    ("clearSecond", "writeClearSecond", "clearedSecond", true),
                    ("clearThird", "writeClearThird", "clearedThird", true),
                ] {
                    if variables[flag] == true {
                        let item = self.write_field(&variables[input].clone(), now, clear);
                        result.insert(
                            alias.to_owned(),
                            json!({"projectV2Item": {"id": item["projectV2Item"]["id"].clone()}}),
                        );
                    }
                }
                Value::Object(result)
            }
            // One field written on its own — a priority the batched write could not carry —
            // answered as the item it wrote, its Priority read back when asked.
            "UPDATE_FIELD" | "CLEAR_FIELD" => {
                let clear = document == "CLEAR_FIELD";
                let input = &variables["input"];
                let mut item = self.write_field(input, now, clear);
                if variables["readPriority"] == true {
                    let issue = input["itemId"]
                        .as_str()
                        .and_then(|id| id.strip_prefix("PVTI_"))
                        .unwrap_or_default()
                        .to_owned();
                    item["projectV2Item"]["fieldValueByName"] =
                        json!({"name": self.item(&issue).priority, "field": priority_field()});
                }
                let root = if clear {
                    "clearProjectV2ItemFieldValue"
                } else {
                    "updateProjectV2ItemFieldValue"
                };
                json!({ root: item })
            }
            "UPDATE_FIELD_TOKEN" | "CLEAR_FIELD_TOKEN" => {
                let clear = document == "CLEAR_FIELD_TOKEN";
                let input = &variables["input"];
                let mut item = self.write_field(input, now, clear);
                let issue = input["itemId"]
                    .as_str()
                    .and_then(|id| id.strip_prefix("PVTI_"))
                    .unwrap_or_default()
                    .to_owned();
                let held = self.item(&issue).clone();
                if variables["readPriority"] == true {
                    item["projectV2Item"]["fieldValueByName"] =
                        json!({"name": held.priority, "field": priority_field()});
                }
                item["projectV2Item"]["content"] = self.node(&held);
                let root = if clear {
                    "clearProjectV2ItemFieldValue"
                } else {
                    "updateProjectV2ItemFieldValue"
                };
                json!({ root: item })
            }
            "ADD_COMMENTS" => {
                let mut result = serde_json::Map::new();
                for (alias, input) in sent(
                    "comment",
                    "send",
                    onetaskgraph_github_projects::COMMENT_BATCH,
                ) {
                    result.insert(alias, self.add_comment(&input, now));
                }
                Value::Object(result)
            }
            _ if received.adds_comment() => {
                json!({"addComment": self.add_comment(&variables["input"], now)})
            }
            // An issue filed under its parent, as a draft is filed under its run's project.
            _ if received.document.contains("addSubIssue(") => {
                let input = &variables["input"];
                let parent = input["issueId"].as_str().unwrap_or_default().to_owned();
                assert!(
                    self.find(&parent).is_some(),
                    "a parent the board holds: {input}"
                );
                let child = input["subIssueId"].as_str().unwrap_or_default();
                let item = self
                    .items
                    .iter_mut()
                    .find(|item| item.id == child)
                    .unwrap_or_else(|| panic!("a sub-issue the board holds: {input}"));
                item.parent = Some(parent.clone());
                item.updated_at = now;
                json!({"addSubIssue": {"issue": {"id": parent}, "subIssue": {"id": child}}})
            }
            // An issue created off the board, added to it.
            _ if received.document.contains("addProjectV2ItemById(") => {
                let input = &variables["input"];
                assert_eq!(input["projectId"], json!(self.project_id()), "{input}");
                let id = input["contentId"].as_str().unwrap_or_default();
                let at = self
                    .off_board
                    .iter()
                    .position(|one| one == id)
                    .unwrap_or_else(|| panic!("an issue created off the board: {input}"));
                self.off_board.remove(at);
                let item = self
                    .find(input["contentId"].as_str().unwrap_or_default())
                    .unwrap_or_else(|| panic!("an issue the board created: {input}"));
                json!({"addProjectV2ItemById": {"item": {"id": self.board_item(item)["id"]}}})
            }
            // The people an assignee write names, each by the login asked for.
            other if other.starts_with("other:query($login0:") => {
                let people = variables.as_object().into_iter().flatten();
                people
                    .filter_map(|(name, login)| {
                        let at = name.strip_prefix("login")?;
                        Some((format!("u{at}"), user(login.as_str()?)))
                    })
                    .collect()
            }
            other => panic!(
                "the loopback comment board answers no {other} (variables {variables}); grow loopback_comments.rs"
            ),
        };
        Answered {
            answer: json!({"data": data}),
            document: if received.adds_comment() && document.starts_with("other:") {
                "ADD_COMMENT".to_owned()
            } else {
                document
            },
            rows,
            searches,
        }
    }
}
