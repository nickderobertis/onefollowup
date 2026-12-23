//! Grooming's expiry under `groom.expire_after_days`, through the built binary: the local-md
//! journeys of `tests/groom/expiry.rs` — which the `onefollowup` crate's suite runs in process
//! too — and one over onetaskgraph's real GitHub Projects source at the loopback GitHub,
//! counting the requests deciding expiry sends.

use crate::groom::expiry;
use crate::grooming::Binary;

#[test]
fn a_keyed_pass_expires_exactly_the_tickets_without_recent_evidence() {
    expiry::a_keyed_pass_expires_exactly_the_tickets_without_recent_evidence(&Binary);
}

#[test]
fn a_batch_of_only_expiries_is_written_checked_and_published_once() {
    expiry::a_batch_of_only_expiries_is_written_checked_and_published_once(&Binary);
}

#[test]
fn an_expiry_whose_answer_was_lost_is_confirmed_by_the_rerun() {
    expiry::an_expiry_whose_answer_was_lost_is_confirmed_by_the_rerun(&Binary);
}

#[test]
fn a_reopen_mark_on_a_ticket_changed_since_it_was_listed_is_kept() {
    expiry::a_reopen_mark_on_a_ticket_changed_since_it_was_listed_is_kept(&Binary);
}

#[test]
fn an_expiry_breaking_protection_is_refused_by_check_and_left_by_publish() {
    expiry::an_expiry_breaking_protection_is_refused_by_check_and_left_by_publish(&Binary);
}

#[test]
fn unset_nothing_expires_and_a_rewritten_groom_record_rewrites_its_evidence_record() {
    expiry::unset_nothing_expires_and_a_rewritten_groom_record_rewrites_its_evidence_record(
        &Binary,
    );
}

#[test]
fn an_uncovered_ticket_is_decided_from_its_whole_comment_list_at_no_further_request() {
    expiry::an_uncovered_ticket_is_decided_from_its_whole_comment_list_at_no_further_request(
        &Binary,
    );
}

/// The loopback journey: a board of filed tickets whose evidence comments are 20 to 45 days old,
/// groomed twice with `groom.expire_after_days: 30` and twice with the key unset.
mod loopback {
    use chrono::{DateTime, Duration, Utc};
    use serde_json::{Value, json};

    use crate::comment_boards::{CONFIG, THIS_HOST, ago, board, ticket, world};
    use crate::groom_comments::local_repository;
    use crate::loopback_comments::{Comment, Item, RECORD_KEY};
    use crate::loopback_github::LoopbackGitHub;
    use crate::world::{REPOSITORY, World};

    const FILED_BY: &str = "nightly-2026-10-01";

    /// The requests that list comments or page one issue's; an issue read asking for its
    /// comments (`"comments": true`) is a comment read too.
    const COMMENT_READS: [&str; 2] = ["SEARCH_ISSUES", "ISSUE_COMMENTS"];

    /// A ticket filed by [`FILED_BY`], issue `I_<number>`: an evidence comment `evidence` days
    /// ago and an evidence record of then, its `groom` record verified `groomed` days ago and
    /// matching nothing, so every pass's first selects it.
    fn filed(number: u64, evidence: i64, groomed: i64) -> Item {
        let at = ago(evidence * 1440);
        let mut item = ticket(
            number,
            &format!("cause-{number}"),
            THIS_HOST,
            &[FILED_BY],
            at,
        );
        let record = item.record();
        let groom = json!({
            "schema_version": 1,
            "batch": "groom-20261101T000000000Z",
            "verified_at": ago(groomed * 1440).to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            "verdict": "keep",
            "repository": REPOSITORY,
            "commit": "0123456789abcdef0123456789abcdef01234567",
            "evidence_paths": ["layout.rs"],
            "content_digest": "sha256:0",
            "overlap_comments": [],
        });
        let metadata = json!({
            RECORD_KEY: record,
            "orchestrator.groom": groom,
            "orchestrator.evidence": {
                "schema_version": 1,
                "latest_evidence_at": at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            },
        });
        item.body = format!(
            "{}\n\n<!-- onetaskgraph.metadata\n{metadata}\n-->",
            item.visible()
        );
        item.comments.push(Comment {
            id: format!("IC_{number}_1"),
            author: crate::loopback_comments::BOT_LOGIN.to_owned(),
            bot: false,
            body: format!(
                "Seen again.\n\n<!-- orchestrator:follow-up-comment run=\"{FILED_BY}\" root_cause=\"cause-{number}\" -->"
            ),
            created_at: at,
            updated_at: at,
        });
        item
    }

    /// The board: evidence 20, 25 (its `groom` record older than `max_age_days`), 35 and 45 days
    /// old, and one more at 22 that both passes' agents close as obsolete.
    fn tickets() -> Vec<Item> {
        vec![
            filed(1, 20, 1),
            filed(2, 25, 40),
            filed(3, 35, 1),
            filed(4, 45, 1),
            filed(5, 22, 1),
        ]
    }

    /// One pass's requests: each document by name, rate-limit reads aside.
    struct Pass {
        /// The requests that list comments, or read issues with their comments.
        comment_reads: usize,
        documents: Vec<String>,
        /// The `updated:>=` start of each comment listing, as sent.
        starts: Vec<DateTime<Utc>>,
        /// When the batch began its comment read.
        verified_at: DateTime<Utc>,
    }

    fn starts(value: &Value, into: &mut Vec<DateTime<Utc>>) {
        match value {
            Value::String(text) => {
                for word in text.split_whitespace() {
                    if let Some(at) = word.strip_prefix("updated:>=") {
                        into.push(
                            DateTime::parse_from_rfc3339(at)
                                .expect("an instant")
                                .with_timezone(&Utc),
                        );
                    }
                }
            }
            Value::Array(values) => values.iter().for_each(|one| starts(one, into)),
            Value::Object(map) => map.values().for_each(|one| starts(one, into)),
            _ => {}
        }
    }

    /// One full pass over `world`: prepare, the agents' verdicts — `obsolete` on issue 5 at the
    /// fetched commit, `keep` on the rest — check and publish.
    fn pass(github: &LoopbackGitHub, world: &mut World) -> Pass {
        let from = github.charged().len();
        let prepared = world.ok("groom", &["groom", "prepare"], "");
        let batch = prepared["batch"].as_str().expect("a batch").to_owned();
        let directory = world.root.join(format!(".onefollowup/groom/{batch}"));
        let record: Value = std::fs::read_to_string(directory.join("batch.json"))
            .ok()
            .map(|text| serde_json::from_str(&text).expect("JSON"))
            .unwrap_or(Value::Null);
        let verified_at = record["verified_at"]
            .as_str()
            .map(|at| {
                DateTime::parse_from_rfc3339(at)
                    .expect("an instant")
                    .with_timezone(&Utc)
            })
            .unwrap_or_else(Utc::now);
        let written = record.is_object();
        if written {
            let commit = record["repositories"][0]["commit"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            for shard in record["shards"].as_array().into_iter().flatten() {
                let mut text = String::new();
                for ticket in shard["tickets"].as_array().expect("tickets") {
                    let obsolete = *ticket == json!("followups:I_5");
                    text.push_str(
                        &json!({
                            "schema_version": 2,
                            "ticket": ticket,
                            "verdict": if obsolete { "obsolete" } else { "keep" },
                            "confidence": "high",
                            "evidence": "Read `layout.rs`'s save at main.",
                            "deciding_commit": if obsolete { json!(commit) } else { Value::Null },
                            "evidence_paths": ["layout.rs"],
                            "duplicate_of": null,
                            "root_cause": null,
                            "seam_repository": null,
                            "caused_by": null,
                            "new_evidence": null,
                        })
                        .to_string(),
                    );
                    text.push('\n');
                }
                std::fs::write(shard["verdicts"].as_str().expect("a path"), text)
                    .expect("verdicts");
            }
            world.ok("groom", &["groom", "check", "--batch", &batch], "");
            world.ok("groom", &["groom", "publish", "--batch", &batch], "");
        }
        let sent: Vec<crate::loopback_github::Charged> = github.charged()[from..]
            .iter()
            .filter(|one| one.document != "rate_limit")
            .cloned()
            .collect();
        let mut found = Vec::new();
        for one in sent.iter().filter(|one| one.document == "SEARCH_ISSUES") {
            starts(&one.variables, &mut found);
        }
        Pass {
            comment_reads: sent
                .iter()
                .filter(|one| {
                    COMMENT_READS.contains(&one.document.as_str())
                        || (one.document.starts_with("ISSUE") && one.variables["comments"] == true)
                })
                .count(),
            documents: sent.iter().map(|one| one.document.clone()).collect(),
            starts: found,
            verified_at,
        }
    }

    fn groomed(config: &str) -> (LoopbackGitHub, World, tempfile::TempDir) {
        let github = LoopbackGitHub::commenting(board(tickets()));
        let (mut world, state) = world(&github, &format!("{CONFIG}{config}"));
        local_repository(&world);
        world
            .variables
            .push(("GIT_CONFIG_NOSYSTEM".to_owned(), "1".to_owned()));
        (github, world, state)
    }

    #[test]
    fn deciding_expiry_sends_no_comment_request_an_unset_pass_does_not() {
        let (keyed_github, mut keyed, _keyed_state) =
            groomed("groom: {expire_after_days: 30, max_age_days: 30}\n");
        let (unset_github, mut unset, _unset_state) = groomed("groom: {max_age_days: 30}\n");
        let overlap = Duration::seconds(3600);
        let mut previous: Option<(DateTime<Utc>, DateTime<Utc>)> = None;
        for round in 1..=2 {
            let with_key = pass(&keyed_github, &mut keyed);
            let without = pass(&unset_github, &mut unset);
            assert_eq!(
                with_key.comment_reads, without.comment_reads,
                "pass {round}: {:?} against {:?}",
                with_key.documents, without.documents
            );
            assert!(without.comment_reads > 0, "pass {round} lists comments");
            for kind in &with_key.documents {
                assert!(
                    without.documents.contains(kind),
                    "pass {round}: {kind} is sent only with the key set"
                );
            }
            // Each start is the window's: floored at `max_age_days` and the overlap on the first
            // pass, the earliest record of the first pass less the overlap on the second.
            for (one, starts, verified_at, first) in [
                (
                    "keyed",
                    &with_key.starts,
                    with_key.verified_at,
                    previous.map(|(keyed, _)| keyed),
                ),
                (
                    "unset",
                    &without.starts,
                    without.verified_at,
                    previous.map(|(_, unset)| unset),
                ),
            ] {
                let expected = match first {
                    None => verified_at - Duration::days(30) - overlap,
                    Some(earlier) => earlier - overlap,
                };
                assert!(!starts.is_empty(), "{one} pass {round} sent a listing");
                for start in starts {
                    assert!(
                        (*start - expected).num_seconds().abs() <= 1,
                        "{one} pass {round}: `updated:>=` {start}, expected {expected}"
                    );
                }
            }
            previous = Some((with_key.verified_at, without.verified_at));
        }
        let ledger = keyed_github.ledger();
        for (issue, open) in [("I_1", true), ("I_2", true), ("I_3", false), ("I_4", false)] {
            assert_eq!(ledger.item(issue).open, open, "{issue}");
        }
        assert!(
            unset_github.ledger().item("I_3").open,
            "unset, nothing expires"
        );
    }
}
