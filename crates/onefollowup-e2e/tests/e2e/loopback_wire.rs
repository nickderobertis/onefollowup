//! What every loopback GitHub shares at its wire: the request it received, what it answered
//! it with, the name onetaskgraph gives a GraphQL document, and GitHub's search cursors.
//!
//! The `onefollowup` crate's library journeys over a GitHub Projects board include this file
//! and `loopback_comments.rs` by path, serving the same board in process.

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use onetaskgraph_github_projects::graphql as documents;
use serde_json::Value;

/// One GraphQL request the loopback answered: its document and variables.
#[derive(Debug, Clone)]
pub struct Received {
    pub document: String,
    pub variables: Value,
}

impl Received {
    /// Whether it adds a comment: a content-creating write.
    pub fn adds_comment(&self) -> bool {
        self.document.contains("addComment(")
    }
}

/// The requests one loopback has in flight: received, and not answered yet.
#[derive(Default)]
pub struct Flight {
    counts: Mutex<Counts>,
    landed: Condvar,
}

#[derive(Default)]
struct Counts {
    now: usize,
    most: usize,
    landed: usize,
}

/// One request in flight, until this is dropped.
pub struct Flying(Arc<Flight>);

impl Drop for Flying {
    fn drop(&mut self) {
        let mut counts = self.0.counts.lock().expect("the counts");
        counts.now -= 1;
        counts.landed += 1;
        self.0.landed.notify_all();
    }
}

impl Flight {
    /// One more request in flight.
    pub fn take_off(self: &Arc<Self>) -> Flying {
        let mut counts = self.counts.lock().expect("the counts");
        counts.now += 1;
        counts.most = counts.most.max(counts.now);
        Flying(Arc::clone(self))
    }

    /// The most requests it ever had in flight at once.
    pub fn most(&self) -> usize {
        self.counts.lock().expect("the counts").most
    }

    /// How many requests it has answered.
    pub fn landed(&self) -> usize {
        self.counts.lock().expect("the counts").landed
    }

    /// Wait until it has answered `wanted` requests: whether it did within `patience`.
    pub fn wait_for(&self, wanted: usize, patience: Duration) -> bool {
        let until = Instant::now() + patience;
        let mut counts = self.counts.lock().expect("the counts");
        while counts.landed < wanted {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            counts = self
                .landed
                .wait_timeout(counts, left)
                .expect("the counts")
                .0;
        }
        true
    }
}

/// What the loopback answered one GraphQL request with.
pub struct Answered {
    pub answer: Value,
    pub document: String,
    pub rows: u64,
    /// The text of each search it asked.
    pub searches: Vec<String>,
}

/// The name onetaskgraph gives `document` — as it was written, without the `actualCost` every
/// read it sends selects — or a prefix of it. A document of an earlier release is named by
/// what it selects, as the recording forwarder names one.
pub fn name_of(document: &str) -> String {
    let written = documents::without_reported_cost(document);
    let document = written.as_deref().unwrap_or(document);
    // A source opted in to assignees selects them on the reads it already makes.
    let plain = documents::without_assignees(document);
    let document = plain.as_deref().unwrap_or(document);
    for (name, known) in [
        ("SEARCH_BATCH", documents::SEARCH_BATCH),
        ("SEARCH_ISSUES", documents::SEARCH_ISSUES),
        ("ISSUE_DETAILS", documents::ISSUE_DETAILS),
        ("ISSUE_DETAIL", documents::ISSUE_DETAIL),
        ("ISSUE_RELATIONS", documents::ISSUE_RELATIONS),
        ("ISSUE", documents::ISSUE),
        ("ORIGIN_LOOKUP", documents::ORIGIN_LOOKUP),
        ("CREATION_CONTEXT", documents::CREATION_CONTEXT),
        ("BOARD_FIELDS", documents::BOARD_FIELDS),
        ("REPOSITORY", documents::REPOSITORY),
        ("CREATE_ISSUE", documents::CREATE_ISSUE),
        ("CREATE_ISSUES", documents::CREATE_ISSUES),
        ("UPDATE_ISSUE", documents::UPDATE_ISSUE),
        ("DELETE_ISSUE", documents::DELETE_ISSUE),
        ("DELETE_ISSUES", documents::DELETE_ISSUES),
        ("CREATED_BOARD_ITEMS", documents::CREATED_BOARD_ITEMS),
        ("WRITE_FIELD_VALUES", documents::WRITE_FIELD_VALUES),
        ("ADD_COMMENTS", documents::ADD_COMMENTS),
        ("ADD_COMMENT", documents::ADD_COMMENT),
        ("WRITE_TASKS", documents::WRITE_TASKS),
        ("BOARD", documents::BOARD),
        ("LISTED_ITEMS", documents::LISTED_ITEMS),
        ("LISTED_BODIES", documents::LISTED_BODIES),
        ("FIELD_ITEMS", documents::FIELD_ITEMS),
        ("OPEN_ITEMS", documents::OPEN_ITEMS),
        ("ISSUE_COMMENTS", documents::ISSUE_COMMENTS),
        ("UPDATE_ISSUE_TOKEN", documents::UPDATE_ISSUE_TOKEN),
        ("UPDATE_FIELD", documents::UPDATE_FIELD),
        ("UPDATE_FIELDS", documents::UPDATE_FIELDS),
        ("CLEAR_FIELD", documents::CLEAR_FIELD),
        ("UPDATE_FIELD_TOKEN", documents::UPDATE_FIELD_TOKEN),
        ("CLEAR_FIELD_TOKEN", documents::CLEAR_FIELD_TOKEN),
        ("PROJECT_VISIBILITY", documents::PROJECT_VISIBILITY),
        ("ISSUES_BY_REFERENCE", documents::ISSUES_BY_REFERENCE),
    ] {
        if document == known {
            return name.to_owned();
        }
    }
    let named = if document.contains("s0:search(") {
        Some("SEARCH_BATCH")
    } else if document.starts_with("query($search:String!") {
        Some("SEARCH_ISSUES")
    } else if document.contains("$id23:ID!") {
        Some(if document.contains("subIssues") {
            "ISSUE_RELATIONS"
        } else {
            "ISSUE_DETAILS"
        })
    } else if document.contains("node(id:$id)") && document.contains("blockedBy(") {
        Some("ISSUE")
    } else if document.contains("node(id:$id)") && document.contains("comments(first:") {
        Some("ISSUE_DETAIL")
    } else {
        None
    };
    named.map_or_else(
        || format!("other:{}", document.chars().take(120).collect::<String>()),
        str::to_owned,
    )
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// A search cursor as GitHub spells one: `cursor:<rows so far>`, base64-encoded.
pub fn cursor(at: usize) -> String {
    let bytes = format!("cursor:{at}").into_bytes();
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let word = chunk.iter().enumerate().fold(0_u32, |word, (at, byte)| {
            word | u32::from(*byte) << (16 - 8 * at)
        });
        for at in 0..4 {
            if at <= chunk.len() {
                out.push(char::from(BASE64[(word >> (18 - 6 * at) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The rows before the cursor `after` names, as [`cursor`] spells it.
pub fn offset_of(after: &Value) -> usize {
    let Some(text) = after.as_str() else {
        return 0;
    };
    let mut bytes = Vec::new();
    let (mut word, mut bits) = (0_u32, 0);
    for one in text.bytes().take_while(|one| *one != b'=') {
        let Some(value) = BASE64.iter().position(|known| *known == one) else {
            return 0;
        };
        word = word << 6 | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((word >> bits & 255) as u8);
        }
    }
    String::from_utf8(bytes)
        .ok()
        .and_then(|text| text.strip_prefix("cursor:")?.parse().ok())
        .unwrap_or(0)
}
