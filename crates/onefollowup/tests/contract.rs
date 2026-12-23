//! The verbs' result documents, held to the contract document.
//!
//! `README.md`'s "Results" section states each verb's result once, as an example JSON
//! document under a `#### \`<verb>\`` heading. This builds the same example from the
//! library's result types and requires the two to be equal, and requires the section to
//! name exactly the verbs the CLI defines (but `kinds` and `config show`, whose documents
//! the configuration section states). A field renamed, added or removed on either side
//! fails here.

use std::collections::BTreeMap;
use std::path::PathBuf;

use clap::CommandFactory as _;
use indexmap::IndexMap;
use onefollowup::api::{
    AnsweredLaunch, AnsweredPass, BoardComment, BoardStatus, Checked, CommentsAnswered,
    CommentsChecked, CommentsSettled, Drafted, DuplicateCandidate, DuplicateQuery, DuplicateSearch,
    Excluded, Gathered, Governed, GroomChecked, GroomPrepared, GroomProblem, GroomPublished,
    GroomShard, HookRun, ItemStatus, Launch, Launches, Prepared, Problem, PublishOutcome,
    Published, QueryKind, RoleStatus, SearchHit, SearchResults, SelectedComment, Settled,
    SettledLaunch, Snapshotted, Staged, StagedOp, StatusesShown, TicketValidated, Unanswered,
};
use onefollowup::cli::Cli;
use onefollowup::config::StatusRole;
use onefollowup::formats::groom::{
    Confidence, GroomPlan, GroomRule, GroomVerdict, Mismatch, PlanEntry, SourceCount, Survivor,
    SurvivorRule,
};
use onefollowup::formats::outbox::StagedWrite;
use onefollowup::formats::{HeldPriority, Level};
use onefollowup::governor::{Reason, Report, Wait};
use onefollowup::store::StoreOperation;
use serde_json::{Value, to_value};

const README: &str = include_str!("../../../README.md");
const BATCH: &str = "nightly-2026-11-01";

fn status() -> Option<ItemStatus> {
    Some(ItemStatus {
        category: "backlog".to_owned(),
        name: "Proposal".to_owned(),
    })
}

const GROOM: &str = "groom-20261121T090000000Z";

fn groomed(ticket: &str, survivor: Option<&str>, left: Option<&str>) -> PlanEntry {
    let duplicate = survivor.is_some();
    PlanEntry {
        ticket: ticket.to_owned(),
        status: if duplicate { "backlog" } else { "in-progress" }.to_owned(),
        verdict: if duplicate {
            GroomVerdict::Keep
        } else {
            GroomVerdict::Fixed
        },
        confidence: Confidence::High,
        evidence: "src/layout.rs reads the size once since the fix".to_owned(),
        deciding_commit: (!duplicate)
            .then(|| "0123456789abcdef0123456789abcdef01234567".to_owned()),
        evidence_paths: vec!["src/layout.rs".to_owned()],
        repository: Some("github.com/example/widgets".to_owned()),
        commit: Some("89abcdef0123456789abcdef0123456789abcdef".to_owned()),
        duplicate_of: survivor.map(str::to_owned),
        root_cause: duplicate.then(|| "the layout's save reads the window size twice".to_owned()),
        left_for_person: left.map(str::to_owned),
        fix_check: false,
        candidate: false,
        new_evidence: None,
    }
}

fn staged(write: StagedWrite, index: usize) -> Value {
    to_value(Staged {
        schema_version: 1,
        batch: BATCH.to_owned(),
        index,
        write,
        matched: None,
        store_operations: Vec::new(),
        governed: Governed::default(),
    })
    .expect("JSON")
}

/// Every stubbed verb's result, as the library's types build it.
fn examples() -> BTreeMap<&'static str, Value> {
    let ticket = format!("drafts:{BATCH}/tickets/layout-save-reads-size-twice");
    let snapshot = PathBuf::from("feedback/.snapshots/20261101T120000Z");
    let feedback = PathBuf::from(format!("feedback/{BATCH}/20261101T120000Z.md"));
    let json = |value: Result<Value, serde_json::Error>| value.expect("JSON");
    BTreeMap::from([
        (
            "draft",
            json(to_value(Drafted {
                schema_version: 1,
                batch: BATCH.to_owned(),
                draft: format!("drafts:{BATCH}/drafts/20261101T101500Z-layout-save-loses-resize"),
                path: PathBuf::from(format!(
                    ".follow-ups/tasks/{BATCH}/drafts/20261101T101500Z-layout-save-loses-resize.md"
                )),
            })),
        ),
        (
            "prepare",
            json(to_value(Prepared {
                schema_version: 1,
                batch: BATCH.to_owned(),
                drafts: 3,
                inputs: 1,
                answers: PathBuf::from(format!("dispositions/{BATCH}.json")),
                task_template: PathBuf::from(format!("tasks/{BATCH}/task.md")),
                absent_targets: Vec::new(),
                missing_links: Vec::new(),
                duplicate_searches: vec![DuplicateSearch {
                    input: format!(
                        "drafts:{BATCH}/drafts/20261101T101500Z-layout-save-loses-resize"
                    ),
                    stoplisted: vec!["after".to_owned()],
                    queries: vec![
                        DuplicateQuery {
                            text: "layout save loses its size after a resize".to_owned(),
                            kind: QueryKind::Title,
                            hits: 0,
                            retained: 0,
                            capped: false,
                        },
                        DuplicateQuery {
                            text: "layout".to_owned(),
                            kind: QueryKind::Term,
                            hits: 31,
                            retained: 21,
                            capped: true,
                        },
                        DuplicateQuery {
                            text: "resize".to_owned(),
                            kind: QueryKind::Term,
                            hits: 2,
                            retained: 2,
                            capped: false,
                        },
                        DuplicateQuery {
                            text: "layout.rs".to_owned(),
                            kind: QueryKind::File,
                            hits: 1,
                            retained: 1,
                            capped: false,
                        },
                    ],
                    matching: 1,
                    candidates: vec![DuplicateCandidate {
                        item: "followups:item-17".to_owned(),
                        title: "widgets: a resize must keep the saved layout".to_owned(),
                        status: onefollowup::store::ItemStatus {
                            category: "done".to_owned(),
                            name: "Done".to_owned(),
                        },
                        url: None,
                        root_cause: "resize-keeps-layout".to_owned(),
                        shared: vec!["resize".to_owned(), "layout.rs".to_owned()],
                        capped: vec!["layout".to_owned()],
                    }],
                }],
                rewrites: Vec::new(),
                store_operations: Vec::new(),
                governed: Governed::default(),
            })),
        ),
        (
            "snapshot",
            json(to_value(Snapshotted {
                schema_version: 1,
                batch: BATCH.to_owned(),
                drafts: 3,
                inputs: 1,
                empty: false,
                store_operations: vec![StoreOperation {
                    op: "find".to_owned(),
                    source: "drafts".to_owned(),
                    destination: false,
                    items: 3,
                    searches: Some(1),
                }],
                governed: Governed::default(),
            })),
        ),
        (
            "ticket validate",
            json(to_value(TicketValidated {
                schema_version: 1,
                batch: BATCH.to_owned(),
                ticket: "layout-save-reads-size-twice".to_owned(),
                sound: false,
                problems: vec![
                    "the ticket records the field `client`, which `fields` does not declare"
                        .to_owned(),
                ],
                absent_targets: Vec::new(),
                store_operations: Vec::new(),
                governed: Governed::default(),
            })),
        ),
        (
            "ticket board-status",
            json(to_value(BoardStatus {
                schema_version: 1,
                batch: BATCH.to_owned(),
                item: "followups:item-42".to_owned(),
                title: "widgets: a layout save reads one window size".to_owned(),
                status: status(),
                priority: HeldPriority::High,
                version: Some("2026-11-01T11:59:58Z".to_owned()),
                url: Some("https://github.com/example/widgets/issues/42".to_owned()),
                comments: vec![BoardComment {
                    id: "IC_kwDOA1001".to_owned(),
                    author: Some("alice".to_owned()),
                    url: Some(
                        "https://github.com/example/widgets/issues/42#issuecomment-1001".to_owned(),
                    ),
                    last_changed: "2026-11-01T11:00:00Z".to_owned(),
                    body: "Seen again after a resize.".to_owned(),
                }],
                status_role: None,
                priority_estimate: None,
                estimate_line: None,
            })),
        ),
        (
            "ticket search",
            json(to_value(SearchResults {
                schema_version: 1,
                batch: BATCH.to_owned(),
                ticket: "layout-save-reads-size-twice".to_owned(),
                query: "layout save window size".to_owned(),
                hits: vec![SearchHit {
                    item: "followups:item-42".to_owned(),
                    title: "widgets: a layout save reads one window size".to_owned(),
                    status: status(),
                    url: Some("https://github.com/example/widgets/issues/42".to_owned()),
                }],
                store_operations: Vec::new(),
                governed: Governed::default(),
            })),
        ),
        (
            "ticket copy",
            staged(
                StagedWrite::Copy {
                    ticket: ticket.clone(),
                    destination: "followups".to_owned(),
                },
                0,
            ),
        ),
        (
            "ticket comment",
            staged(
                StagedWrite::Comment {
                    item: "followups:item-13".to_owned(),
                    root_cause: "export-dialog-drops-unicode".to_owned(),
                    body: format!(
                        "Additional evidence from follow-up run `{BATCH}`.\n\nSeen again.\n\n<!-- orchestrator:follow-up-comment run=\"{BATCH}\" root_cause=\"export-dialog-drops-unicode\" -->\n"
                    ),
                },
                1,
            ),
        ),
        (
            "ticket re-estimate",
            staged(
                StagedWrite::ReEstimate {
                    item: "followups:item-13".to_owned(),
                    priority_estimate: Level::High,
                },
                2,
            ),
        ),
        (
            "ticket relate",
            staged(
                StagedWrite::Relate {
                    relation: "of-error".to_owned(),
                    from: format!("drafts:{BATCH}/tickets/client-acme-e1042"),
                    to: "followups:item-7".to_owned(),
                },
                3,
            ),
        ),
        (
            "check",
            json(to_value(Checked {
                schema_version: 1,
                batch: BATCH.to_owned(),
                sound: false,
                problems: vec![Problem {
                    subject: format!("drafts:{BATCH}/drafts/20261101T102500Z-flaky-resize-test"),
                    message: "the input has no disposition; give it exactly one".to_owned(),
                }],
                refused: Vec::new(),
            })),
        ),
        (
            "publish",
            json(to_value(Published {
                schema_version: 1,
                batch: BATCH.to_owned(),
                receipts: PathBuf::from(format!("receipts/{BATCH}.jsonl")),
                outcomes: vec![PublishOutcome {
                    index: 0,
                    op: StagedOp::Copy,
                    item: Some("followups:item-42".to_owned()),
                    outcome: "created".to_owned(),
                    error: None,
                }],
                resumed: 0,
                store_operations: Vec::new(),
                governed: Governed {
                    quota_reads: 3,
                    governor: Some(Report {
                        waits: vec![Wait {
                            source: "followups".to_owned(),
                            resource: "graphql".to_owned(),
                            seconds: 60,
                            reason: Reason::Reserve,
                        }],
                    }),
                },
            })),
        ),
        (
            "settle",
            json(to_value(Settled {
                schema_version: 1,
                batch: BATCH.to_owned(),
                read_back: 1,
                confirmed: 1,
                hook: Some(HookRun {
                    argv: vec!["notify".to_owned(), "--batch-settled".to_owned()],
                    exit: 0,
                }),
                retired: vec![PathBuf::from(format!("outbox/{BATCH}.json"))],
                pending: 0,
                needs_attention: false,
                unresolved: Vec::new(),
                unsettled: Vec::new(),
                store_operations: Vec::new(),
                governed: Governed::default(),
            })),
        ),
        (
            "comments gather",
            json(to_value(Gathered {
                schema_version: 2,
                snapshot: Some(snapshot.clone()),
                dry_run: false,
                items: 3,
                selected: IndexMap::from([(BATCH.to_owned(), 2)]),
                left: 2,
                selection: IndexMap::from([(
                    BATCH.to_owned(),
                    vec![
                        SelectedComment {
                            item: "followups:item-42".to_owned(),
                            comment: "IC_kwDOA1001".to_owned(),
                            url: Some(
                                "https://github.com/example/widgets/issues/42#issuecomment-1001"
                                    .to_owned(),
                            ),
                        },
                        SelectedComment {
                            item: "followups:item-43".to_owned(),
                            comment: "IC_kwDOA1002".to_owned(),
                            url: Some(
                                "https://github.com/example/widgets/issues/43#issuecomment-1002"
                                    .to_owned(),
                            ),
                        },
                    ],
                )]),
                excluded: vec![
                    Excluded {
                        item: "followups:item-42".to_owned(),
                        comment: "IC_kwDOA0999".to_owned(),
                        reason: format!("marked by batch {BATCH}"),
                    },
                    Excluded {
                        item: "followups:item-44".to_owned(),
                        comment: "IC_kwDOA1003".to_owned(),
                        reason: "Owning runs field shortened and disagrees with the record"
                            .to_owned(),
                    },
                ],
                unanswered: vec![Unanswered {
                    item: "followups:item-44".to_owned(),
                    comment: "IC_kwDOA1003".to_owned(),
                    url: Some(
                        "https://github.com/example/widgets/issues/44#issuecomment-1003".to_owned(),
                    ),
                    last_changed: "2026-11-01T11:10:00Z".to_owned(),
                    reason: "Owning runs field shortened and disagrees with the record".to_owned(),
                }],
                takeovers: vec!["followups:item-43".to_owned()],
                launch_command: None,
                store_operations: Vec::new(),
                governed: Governed::default(),
            })),
        ),
        (
            "comments launches",
            json(to_value(Launches {
                schema_version: 1,
                snapshot: snapshot.clone(),
                launches: vec![Launch {
                    batch: BATCH.to_owned(),
                    feedback: feedback.clone(),
                    group: None,
                    snapshot: None,
                }],
            })),
        ),
        (
            "comments answer",
            json(to_value(CommentsAnswered::Pass(AnsweredPass {
                schema_version: 2,
                snapshot: snapshot.clone(),
                launches: vec![AnsweredLaunch {
                    batch: BATCH.to_owned(),
                    feedback: feedback.clone(),
                    exit: Some(0),
                    error: None,
                }],
                failed: Vec::new(),
                settled: Some(CommentsSettled {
                    schema_version: 2,
                    snapshot: snapshot.clone(),
                    settled: vec![SettledLaunch {
                        batch: BATCH.to_owned(),
                        feedback: feedback.clone(),
                        writes: 2,
                        pending: 0,
                        verified: 2,
                        outstanding: 0,
                        problems: Vec::new(),
                    }],
                    unanswered: Vec::new(),
                    taken_over: Vec::new(),
                    pending: 0,
                    needs_attention: false,
                    watermark: Some("2026-11-01T12:00:00Z".to_owned()),
                    store_operations: Vec::new(),
                    governed: Governed::default(),
                }),
                unanswered: Vec::new(),
                store_operations: Vec::new(),
                governed: Governed::default(),
            }))),
        ),
        (
            "comments check",
            json(to_value(CommentsChecked {
                schema_version: 1,
                feedback: feedback.clone(),
                sound: true,
                problems: vec![],
            })),
        ),
        (
            "comments settle",
            json(to_value(CommentsSettled {
                schema_version: 2,
                snapshot,
                settled: vec![SettledLaunch {
                    batch: BATCH.to_owned(),
                    feedback,
                    writes: 2,
                    pending: 0,
                    verified: 1,
                    outstanding: 1,
                    problems: Vec::new(),
                }],
                unanswered: vec![Unanswered {
                    item: "followups:item-43".to_owned(),
                    comment: "IC_kwDOA1002".to_owned(),
                    url: Some(
                        "https://github.com/example/widgets/issues/43#issuecomment-1002".to_owned(),
                    ),
                    last_changed: "2026-11-01T11:05:00.250Z".to_owned(),
                    reason: format!(
                        "no reply IC_kwDOA2002 answering comment IC_kwDOA1002 under batch `{BATCH}`'s marker is on followups:item-43: the comment is answered again by the next unscoped pass"
                    ),
                }],
                taken_over: vec!["followups:item-43".to_owned()],
                pending: 1,
                needs_attention: true,
                watermark: Some("2026-11-01T11:05:00Z".to_owned()),
                store_operations: Vec::new(),
                governed: Governed::default(),
            })),
        ),
        (
            "groom prepare",
            json(to_value(GroomPrepared {
                schema_version: 3,
                batch: GROOM.to_owned(),
                destination: "followups".to_owned(),
                selected: 2,
                unchanged: 48,
                protected: 1,
                candidates: 0,
                fix_checks: Vec::new(),
                expiring: 0,
                expiry_unread: Vec::new(),
                sources: [("followups", 49, 0, 2), ("accepted", 4, 3, 0)]
                    .into_iter()
                    .map(|(source, open, not_filed, selected)| SourceCount {
                        source: source.to_owned(),
                        open,
                        not_filed,
                        selected,
                    })
                    .collect(),
                shards: vec![GroomShard {
                    shard: format!("{GROOM}-1"),
                    task: PathBuf::from(format!(
                        "/work/.onefollowup/groom/{GROOM}/{GROOM}-1/task.md"
                    )),
                    verdicts: PathBuf::from(format!(
                        "/work/.onefollowup/groom/{GROOM}/{GROOM}-1/verdicts.jsonl"
                    )),
                    tickets: 2,
                }],
                store_operations: [
                    ("list", "followups", 49),
                    ("list", "accepted", 4),
                    ("comments-since", "followups", 3),
                    ("comments-since", "accepted", 0),
                    ("read", "followups", 2),
                ]
                .into_iter()
                .map(|(op, source, items)| StoreOperation {
                    op: op.to_owned(),
                    source: source.to_owned(),
                    destination: true,
                    items,
                    searches: None,
                })
                .collect(),
                governed: Governed::default(),
            })),
        ),
        (
            "groom check",
            json(to_value(GroomChecked {
                batch: GROOM.to_owned(),
                problems: vec![GroomProblem {
                    ticket: Some("followups:item-7".to_owned()),
                    rule: GroomRule::LowConfidenceClose,
                    detail: format!(
                        "{GROOM}-1 line 2: a `fixed` verdict closes the ticket, which `low` confidence never does: raise the evidence to `medium` or `high`, or answer `keep` or `unresolved`"
                    ),
                }],
                plan: GroomPlan {
                    fixed: Vec::new(),
                    obsolete: Vec::new(),
                    duplicates: vec![groomed("followups:item-9", Some("followups:item-3"), None)],
                    survivors: vec![Survivor {
                        ticket: "followups:item-3".to_owned(),
                        members: vec!["followups:item-3".to_owned(), "followups:item-9".to_owned()],
                        chosen_by: SurvivorRule::Claimed,
                    }],
                    kept: vec![groomed(
                        "followups:item-3",
                        None,
                        Some(
                            "it is claimed (Queued, In Progress or In Review), which grooming never closes",
                        ),
                    )],
                    unresolved: Vec::new(),
                    reopened: Vec::new(),
                    edges: Vec::new(),
                    expired: Vec::new(),
                },
            })),
        ),
        (
            "groom publish",
            json(to_value(GroomPublished {
                batch: GROOM.to_owned(),
                confirmed: 3,
                mismatched: vec![Mismatch {
                    ticket: "followups:item-9".to_owned(),
                    expected: "status category `cancelled`".to_owned(),
                    found: "status category `backlog` (Backlog)".to_owned(),
                }],
                report: PathBuf::from(format!("/work/.onefollowup/groom/{GROOM}/report.md")),
                report_json: PathBuf::from(format!("/work/.onefollowup/groom/{GROOM}/report.json")),
                store_operations: ["read", "update-many", "comment-add-many", "read"]
                    .into_iter()
                    .zip([2, 4, 3, 4])
                    .map(|(op, items)| StoreOperation {
                        op: op.to_owned(),
                        source: "followups".to_owned(),
                        destination: true,
                        items,
                        searches: None,
                    })
                    .collect(),
                governed: Governed::default(),
            })),
        ),
        (
            "statuses",
            json(to_value(StatusesShown {
                schema_version: 1,
                destination: "followups".to_owned(),
                roles: vec![RoleStatus {
                    role: StatusRole::Proposal,
                    category: "backlog".to_owned(),
                    destination_names: vec!["Proposal".to_owned()],
                }],
            })),
        ),
    ])
}

/// The example under each `#### \`<verb>\`` heading of the README's "Results" section.
fn documented() -> BTreeMap<String, Value> {
    let start = README
        .find("\n### Results\n")
        .expect("README.md has a Results section");
    let section = &README[start + 1..];
    let section = &section[..section[1..]
        .find("\n## ")
        .map_or(section.len(), |end| end + 1)];
    let mut found = BTreeMap::new();
    for part in section.split("\n#### `").skip(1) {
        let verb = part.split('`').next().expect("a heading").to_owned();
        let block = part
            .split("```json\n")
            .nth(1)
            .and_then(|rest| rest.split("\n```").next());
        let block = block.unwrap_or_else(|| panic!("`{verb}` has a ```json example"));
        let value = serde_json::from_str(block)
            .unwrap_or_else(|error| panic!("`{verb}`'s example: {error}"));
        assert!(
            found.insert(verb.clone(), value).is_none(),
            "`{verb}` is documented twice"
        );
    }
    found
}

fn verbs(command: &clap::Command, path: &mut Vec<String>, into: &mut Vec<String>) {
    let subcommands: Vec<&clap::Command> = command
        .get_subcommands()
        .filter(|one| one.get_name() != "help")
        .collect();
    if subcommands.is_empty() {
        into.push(path.join(" "));
    }
    for subcommand in subcommands {
        path.push(subcommand.get_name().to_owned());
        verbs(subcommand, path, into);
        path.pop();
    }
}

#[test]
fn the_contract_document_states_every_verbs_result_as_the_library_types_it() {
    let mut defined = Vec::new();
    verbs(&Cli::command(), &mut Vec::new(), &mut defined);
    let mut expected: Vec<String> = defined
        .into_iter()
        .filter(|verb| verb != "kinds" && verb != "config show")
        .collect();
    expected.sort();
    let examples = examples();
    assert_eq!(
        examples
            .keys()
            .map(|one| (*one).to_owned())
            .collect::<Vec<_>>(),
        expected
    );

    let documented = documented();
    assert_eq!(
        documented.keys().cloned().collect::<Vec<_>>(),
        expected,
        "README.md documents every verb's result once"
    );
    for (verb, example) in &examples {
        assert_eq!(
            &documented[*verb],
            example,
            "README.md's `{verb}` result drifted from the library's type; it reads:\n{}",
            serde_json::to_string_pretty(example).expect("JSON")
        );
    }
}

#[test]
fn the_contract_document_states_every_grooming_rule_check_names() {
    let section = &README[README
        .find("**Check's rules**")
        .expect("the rules are stated")..];
    let table = &section[..section.find("\n\n**").expect("the table ends")];
    let mut stated: Vec<String> = table
        .lines()
        .filter_map(|line| line.strip_prefix("| "))
        .filter_map(|line| line.split(" |").next())
        .flat_map(|cell| {
            cell.split(", ")
                .map(|name| name.trim_matches('`').to_owned())
        })
        .filter(|name| name != "Rule" && !name.starts_with('-'))
        .collect();
    stated.sort();
    let mut rules: Vec<String> = GroomRule::ALL
        .iter()
        .map(|rule| {
            let spelled = rule.as_str().to_owned();
            assert_eq!(to_value(rule).expect("JSON"), Value::from(spelled.clone()));
            spelled
        })
        .collect();
    rules.sort();
    assert_eq!(
        stated, rules,
        "README.md's rule table names every rule `groom check` names, once"
    );
}

/// Every member name quoted in the README's code span that `opening` ends by opening: the keys
/// a document it states holds.
fn quoted_keys(opening: &str) -> std::collections::BTreeSet<String> {
    let start = README.find(opening).expect("the document is stated") + opening.len();
    let section = &README[start..];
    let sentence = &section[..section.find('`').expect("the document ends")];
    sentence
        .split('"')
        .skip(1)
        .step_by(2)
        .filter(|key| !key.starts_with('<'))
        .map(str::to_owned)
        .collect()
}

/// Every key `value` holds, its nested objects' and its lists' objects' among them.
fn keys(value: &Value, found: &mut std::collections::BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            for (key, member) in map {
                found.insert(key.clone());
                // `commits` is keyed by repository, and `groom` and `status` are records the
                // README states elsewhere: only the document's own members are compared.
                if key != "commits" && key != "groom" && key != "status" {
                    keys(member, found);
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| keys(item, found)),
        _ => {}
    }
}

#[test]
fn the_contract_document_states_the_selection_hooks_documents() {
    use onefollowup::formats::groom::{
        HeldStatus, HostSelection, SelectionAnswer, SelectionRequest, SelectionTicket,
    };
    let request = SelectionRequest {
        schema_version: 1,
        batch: GROOM.to_owned(),
        tickets: vec![SelectionTicket {
            id: "followups:1".to_owned(),
            board: "followups".to_owned(),
            title: "widgets: the save drops the size".to_owned(),
            status: HeldStatus {
                category: "backlog".to_owned(),
                name: "Backlog".to_owned(),
            },
            kind: "root-cause".to_owned(),
            repositories: vec!["github.com/example/widgets".to_owned()],
            groom: None,
            selected: Vec::new(),
        }],
        commits: BTreeMap::from([(
            "github.com/example/widgets".to_owned(),
            "0123456789abcdef0123456789abcdef01234567".to_owned(),
        )]),
    };
    assert_eq!(
        SelectionRequest::parse(&request.render()).expect("it reads back"),
        request
    );
    let mut written = std::collections::BTreeSet::new();
    keys(&to_value(&request).expect("JSON"), &mut written);
    assert_eq!(
        quoted_keys("Its stdin is `"),
        written,
        "README.md states the selection hook's stdin as `SelectionRequest` writes it"
    );
    let answer = SelectionAnswer {
        schema_version: 1,
        selected: vec![HostSelection {
            ticket: "followups:1".to_owned(),
            reason: "measured regressed".to_owned(),
        }],
    };
    assert_eq!(
        SelectionAnswer::parse(&answer.render()).expect("it reads back"),
        answer
    );
    let mut read = std::collections::BTreeSet::new();
    keys(&to_value(&answer).expect("JSON"), &mut read);
    assert_eq!(
        quoted_keys("Its stdout is `"),
        read,
        "README.md states the selection hook's stdout as `SelectionAnswer` reads it"
    );
}

#[test]
fn the_contract_document_states_the_expiry_and_evidence_records() {
    use onefollowup::formats::expiry::{EvidenceRecord, ExpiryRecord};
    let expiry = ExpiryRecord::from_value(&serde_json::json!({
        "schema_version": 1,
        "expired_at": "2026-12-01T00:00:00Z",
        "latest_evidence_at": "2026-10-01T00:00:00Z",
        "by": GROOM,
        "reopened_at": null,
    }))
    .expect("the expiry record reads");
    let mut written = std::collections::BTreeSet::new();
    keys(&expiry.to_value(), &mut written);
    for opening in [
        "may write the expiry record onto it — `",
        "metadata (Expiry, under Grooming above), keyed `schema_version`: `",
    ] {
        assert_eq!(quoted_keys(opening), written, "README.md after {opening:?}");
    }
    let evidence = EvidenceRecord::from_value(&serde_json::json!({
        "schema_version": 1,
        "latest_evidence_at": "2026-10-01T00:00:00Z",
    }))
    .expect("the evidence record reads");
    let mut written = std::collections::BTreeSet::new();
    keys(&evidence.to_value(), &mut written);
    assert_eq!(
        quoted_keys("A ticket's `<namespace>.evidence` metadata, keyed `schema_version`: `"),
        written
    );
}
