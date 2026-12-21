//! Every GitHub request a verb sends is recorded, once, under the verb and the run it handles.
//!
//! The built binary runs the follow-up loop against the loopback GitHub Projects board
//! (`e2e/loopback_github.rs`), with `ONEVCS_USAGE_DIR` naming a scratch store and
//! `ONEVCS_USAGE_LABELS` the labels a launcher hands down: a batch files a ticket, a person
//! comments on it and the comment pass answers, then `comments answer` runs over the board;
//! and, under kinds that match duplicates by field, the verifying agent's tools search the
//! board for what the batch's reads do not yet cover.
//! For each verb that sends GitHub a request, the store holds exactly one record per request
//! the board received while it ran — of the same API — each labelled with `onefollowup.verb`,
//! `onefollowup.run` where the verb handles one run's follow-ups, onetaskgraph's source labels
//! and the inherited labels; a verb that sends nothing is recorded under nothing.

#[path = "e2e/answering.rs"]
#[allow(
    dead_code,
    reason = "shared with the e2e suite; this journey uses part of it"
)]
mod answering;
#[path = "e2e/boundary_boards.rs"]
#[allow(
    dead_code,
    reason = "shared with the e2e suite; this journey uses part of it"
)]
mod boundary_boards;
#[path = "e2e/comment_boards.rs"]
#[allow(
    dead_code,
    reason = "shared with the e2e suite; this journey uses part of it"
)]
mod comment_boards;
#[path = "e2e/duplicate_boards.rs"]
#[allow(
    dead_code,
    reason = "shared with the e2e suite; this journey uses part of it"
)]
mod duplicate_boards;
#[path = "e2e/graphql_cost.rs"]
#[allow(
    dead_code,
    reason = "shared with the e2e suite; this journey uses part of it"
)]
mod graphql_cost;
mod groom {
    #[allow(
        dead_code,
        reason = "shared with the e2e suite; this journey uses part of it"
    )]
    pub mod world;
}
#[path = "e2e/hooks.rs"]
mod hooks;
#[path = "isolated/mod.rs"]
mod isolated;
/// What `boundary_boards` takes of the e2e suite's main journey, without its journeys.
mod journey {
    pub use crate::hooks::{HOOKED, hooks, inputs};
}
#[path = "e2e/loopback_boards.rs"]
#[allow(
    dead_code,
    reason = "shared with the e2e suite; this journey uses part of it"
)]
mod loopback_boards;
#[path = "e2e/loopback_comments.rs"]
#[allow(
    dead_code,
    reason = "shared with the e2e suite; this journey uses part of it"
)]
mod loopback_comments;
#[path = "e2e/loopback_github.rs"]
#[allow(
    dead_code,
    reason = "shared with the e2e suite; this journey uses part of it"
)]
mod loopback_github;
#[path = "e2e/loopback_wire.rs"]
#[allow(
    dead_code,
    reason = "shared with the e2e suite; this journey uses part of it"
)]
mod loopback_wire;
#[path = "e2e/recorded.rs"]
#[allow(
    dead_code,
    reason = "shared with the e2e suite; this journey uses part of it"
)]
mod recorded;
#[path = "e2e/world.rs"]
#[allow(
    dead_code,
    reason = "shared with the e2e suite; this journey uses part of it"
)]
mod world;

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::answering::{account, launches, quoted, response};
use crate::comment_boards::{THIS_HOST, ago, board, commented, mark, post, ticket};
use crate::loopback_comments::Item;
use crate::loopback_github::LoopbackGitHub;
use crate::world::{Ticket, World, answer};

/// The run whose follow-ups the journey files: its batch.
const RUN: &str = "nightly-2026-11-20";
const SLUG: &str = "layout-save-reads-size-twice";
const TITLE: &str = "a layout save reads one window size";
/// The ticket the batch files: the board's second issue, after the run's project issue.
const ITEM: &str = "followups:I_2";

/// The labels the process starting onefollowup hands down.
const INHERITED: &[(&str, &str)] = &[
    ("onepipeline.run_id", "run-usage-journey"),
    ("orchestrator.node", "follow-up"),
];

/// This host's configuration: the comment pass launches a dispatch that answers nothing.
const CONFIG: &str =
    "host_label: build-host-1\ncomments:\n  launch_command: [answer-batch, '{batch}']\n";

/// `run`'s project issue on the board, its origin naming the drafts project: a copy files the
/// run's ticket under it.
fn project_of(run: &str) -> Item {
    let mut project = ticket(1, "unused", THIS_HOST, &[run], ago(900));
    project.title = run.to_owned();
    project.body = format!(
        "\n\n<!-- onetaskgraph.metadata\n{}\n-->",
        json!({"onetaskgraph.item_kind": "project"})
    );
    project.host = None;
    project.runs = None;
    project.origin = Some(format!("drafts:{run}"));
    project
}

/// The journey's run's project issue.
fn project() -> Item {
    project_of(RUN)
}

/// Every record the store at `root` holds, in the order written.
fn records(root: &Path) -> Vec<Value> {
    fn files(directory: &Path, into: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(directory) else {
            return;
        };
        for entry in entries {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                files(&path, into);
            } else {
                into.push(path);
            }
        }
    }
    let mut paths = Vec::new();
    files(&root.join("records"), &mut paths);
    paths.sort();
    paths
        .iter()
        .flat_map(|path| {
            std::fs::read_to_string(path)
                .expect("a plain record file")
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).expect("a JSON record"))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// How many of `requests` went to each API: `(rest, graphql)`.
fn by_api(requests: &[loopback_github::Charged]) -> (usize, usize) {
    let rest = requests
        .iter()
        .filter(|one| one.document == "rate_limit" || one.document == "repository")
        .count();
    (rest, requests.len() - rest)
}

/// The journey's world, the board it files to, and the scratch store its verbs record into.
struct Journey {
    github: LoopbackGitHub,
    /// Every further stand-in the world's store names.
    others: Vec<LoopbackGitHub>,
    /// The GitHub sources a record may name.
    sources: &'static [&'static str],
    world: World,
    store: tempfile::TempDir,
    _state: Option<tempfile::TempDir>,
}

impl Journey {
    fn new() -> Self {
        Self::over(vec![project()], CONFIG)
    }

    /// A journey whose board holds `items`, configured by `config`.
    fn over(items: Vec<Item>, config: &str) -> Self {
        let github = LoopbackGitHub::commenting(board(items));
        let (world, state) = comment_boards::world(&github, config);
        Self::adopt(github, world, Some(state), &["followups"])
    }

    /// A journey over `github` and `world`, whose records name one of `sources`: the world's
    /// verbs record into a scratch store under the inherited labels.
    fn adopt(
        github: LoopbackGitHub,
        mut world: World,
        state: Option<tempfile::TempDir>,
        sources: &'static [&'static str],
    ) -> Self {
        let store = tempfile::tempdir().expect("a usage store");
        let inherited: serde_json::Map<String, Value> = INHERITED
            .iter()
            .map(|(key, value)| ((*key).to_owned(), json!(value)))
            .collect();
        world.variables.extend([
            (
                "ONEVCS_USAGE_DIR".to_owned(),
                store.path().display().to_string(),
            ),
            (
                "ONEVCS_USAGE_LABELS".to_owned(),
                Value::Object(inherited).to_string(),
            ),
        ]);
        // The dispatch `comments answer` launches; this journey's pass has nothing left for it.
        world.script("answer-batch", "exit 0");
        Self {
            github,
            others: Vec::new(),
            sources,
            world,
            store,
            _state: state,
        }
    }

    /// Every stand-in, the board first.
    fn stand_ins(&self) -> impl Iterator<Item = &LoopbackGitHub> {
        std::iter::once(&self.github).chain(&self.others)
    }

    /// How many requests each stand-in has answered so far.
    fn answered(&self) -> Vec<usize> {
        self.stand_ins().map(|one| one.charged().len()).collect()
    }

    /// Run `args` as the verb `verb`, handling `run`'s follow-ups where it names one, and hold
    /// what the store recorded meanwhile to what the board received: at least one request
    /// where `sends`, none otherwise, and exactly one record of the same API for each, under
    /// the verb's labels. Answers what it printed.
    fn verb(
        &mut self,
        verb: &str,
        run: Option<&str>,
        sends: bool,
        args: &[&str],
        stdin: &str,
    ) -> Value {
        self.verb_exiting(verb, run, sends, args, stdin, 0)
    }

    /// [`Self::verb`], the verb required to exit `code`.
    fn verb_exiting(
        &mut self,
        verb: &str,
        run: Option<&str>,
        sends: bool,
        args: &[&str],
        stdin: &str,
        code: i32,
    ) -> Value {
        let (received, recorded) = (self.answered(), records(self.store.path()).len());
        let printed = if code == 0 {
            self.world.ok(verb, args, stdin)
        } else {
            self.world.fails_printing(code, args, stdin).0
        };
        let requests: Vec<loopback_github::Charged> = self
            .stand_ins()
            .zip(received)
            .flat_map(|(one, before)| one.charged()[before..].to_vec())
            .collect();
        let new = records(self.store.path())[recorded..].to_vec();
        assert_eq!(
            !requests.is_empty(),
            sends,
            "`onefollowup {}` sent {} requests",
            args.join(" "),
            requests.len()
        );
        let kinds = |kind: &str| new.iter().filter(|record| record["kind"] == kind).count();
        assert_eq!(
            (kinds("rest"), kinds("graphql")),
            by_api(&requests),
            "`onefollowup {}`: one record of each request the board received, of its API: {new:#?}",
            args.join(" ")
        );
        assert_eq!(new.len(), requests.len(), "{new:#?}");
        for record in &new {
            let labels = &record["labels"];
            assert_eq!(record["tool"], "onetaskgraph", "{record:#}");
            assert_eq!(labels["onefollowup.verb"], verb, "{record:#}");
            match run {
                Some(run) => assert_eq!(labels["onefollowup.run"], run, "{record:#}"),
                None => assert!(labels.get("onefollowup.run").is_none(), "{record:#}"),
            }
            assert!(
                labels["onetaskgraph.source"]
                    .as_str()
                    .is_some_and(|source| self.sources.contains(&source)),
                "{record:#}"
            );
            assert!(labels["onetaskgraph.verb"].is_string(), "{record:#}");
            for (key, value) in INHERITED {
                assert_eq!(labels[*key], *value, "{record:#}");
            }
        }
        printed
    }
}

#[test]
fn every_request_a_verb_sends_is_recorded_once_under_its_verb_and_run() {
    let mut journey = Journey::new();
    mark(&journey.world, ago(120));

    // The run files its ticket.
    let draft = journey
        .world
        .draft(RUN, TITLE, &["src/layout.rs"], "Lost.\n");
    journey.verb("prepare", Some(RUN), true, &["prepare", "--batch", RUN], "");
    journey
        .world
        .ticket(RUN, &Ticket::new(SLUG, TITLE, &[&draft]));
    journey.verb(
        "ticket copy",
        Some(RUN),
        false,
        &["ticket", "copy", "--batch", RUN, SLUG],
        "",
    );
    journey.world.answer(
        RUN,
        &[answer(&draft, "root-cause", "filed", &[SLUG], "Verified.")],
    );
    let checked = journey.verb("check", Some(RUN), false, &["check", "--batch", RUN], "");
    assert_eq!(checked["sound"], true, "{checked}");
    let published = journey.verb("publish", Some(RUN), true, &["publish", "--batch", RUN], "");
    assert_eq!(
        published["outcomes"],
        json!([{"index": 0, "op": "copy", "item": ITEM, "outcome": "created"}]),
        "{published}"
    );
    journey.verb("settle", Some(RUN), true, &["settle", "--batch", RUN], "");

    // A person comments on it, and the comment pass answers.
    let comment = journey.github.edit_ledger(|ledger| {
        commented(
            ledger.item_mut("I_2"),
            "alice",
            ago(10),
            "Is this still seen?",
        )
    });
    let gathered = journey.verb(
        "comments gather",
        Some(RUN),
        true,
        &["comments", "gather", "--batch", RUN],
        "",
    );
    let snapshot = gathered["snapshot"]
        .as_str()
        .expect("a snapshot")
        .to_owned();
    let launched = launches(&journey.verb(
        "comments launches",
        None,
        false,
        &["comments", "launches", "--snapshot", &snapshot],
        "",
    ));
    assert_eq!(launched.len(), 1, "{launched:?}");
    for (batch, feedback) in &launched {
        let mut responses = Vec::new();
        for one in quoted(feedback) {
            assert_eq!(one.comment, comment);
            let issue = one.issue.split_once(':').map_or("", |(_, id)| id);
            let reply = post(
                &journey.github,
                issue,
                &format!(
                    "{}\n\nThe ticket stands as written.\n\n{}",
                    one.opening, one.does_not_confirm
                ),
            );
            responses.push(response(&one, &reply, "does-not-confirm", "Read it."));
        }
        account(feedback, batch, &responses);
        let checked = journey.verb(
            "comments check",
            None,
            false,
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
    let settled = journey.verb(
        "comments settle",
        None,
        true,
        &["comments", "settle", "--snapshot", &snapshot],
        "",
    );
    assert_eq!(settled["settled"][0]["verified"], 1, "{settled}");

    // The whole pass in one verb, over a board with nothing new to answer.
    let answered = journey.verb("comments answer", None, true, &["comments", "answer"], "");
    assert_eq!(
        answered["failed"].as_array().map_or(0, Vec::len),
        0,
        "{answered}"
    );

    // Grooming lists the board's open tickets, cloning the repository they name from a local
    // one `https://` is pointed at.
    let repositories = groom::world::World::new();
    repositories.repository(
        "github.com/example/widgets",
        &[("src/layout.rs", "fn save() {}\n")],
    );
    std::fs::copy(
        repositories.root.join("home/.gitconfig"),
        journey.world.root.join("home/.gitconfig"),
    )
    .expect("the git configuration");
    std::fs::create_dir_all(journey.world.root.join("tmp")).expect("a temporary directory");
    journey.world.variables.extend([
        ("GIT_CONFIG_NOSYSTEM".to_owned(), "1".to_owned()),
        (
            "TMPDIR".to_owned(),
            journey.world.root.join("tmp").display().to_string(),
        ),
    ]);
    let groomed = journey.verb(
        "groom prepare",
        None,
        true,
        &["groom", "prepare", "--dry-run"],
        "",
    );
    assert_eq!(groomed["selected"], 1, "{groomed}");
    let prepared = journey.verb("groom prepare", None, true, &["groom", "prepare"], "");
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    let shard = &prepared["shards"][0];
    // The verifying agent keeps the ticket.
    let kept = json!({
        "schema_version": 2,
        "ticket": ITEM,
        "verdict": "keep",
        "confidence": "high",
        "evidence": "src/layout.rs still reads the window size twice at main",
        "deciding_commit": null,
        "evidence_paths": ["src/layout.rs"],
        "duplicate_of": null,
        "root_cause": null,
        "seam_repository": null,
        "caused_by": null,
        "new_evidence": null,
    });
    std::fs::write(
        shard["verdicts"].as_str().expect("its verdicts file"),
        format!("{kept}\n"),
    )
    .expect("the verdicts");
    let checked = journey.verb(
        "groom check",
        None,
        false,
        &["groom", "check", "--batch", &batch],
        "",
    );
    assert_eq!(checked["problems"], json!([]), "{checked}");
    let published = journey.verb(
        "groom publish",
        None,
        true,
        &["groom", "publish", "--batch", &batch],
        "",
    );
    assert_eq!(published["confirmed"], 1, "{published}");
}

/// A host whose kinds find duplicates by exact field values, a client's error the more
/// specific ticket of its error.
const TRIAGE: &str = "host_label: build-host-1
fields:
  error_code:
    description: The error's code, as the log prints it.
  client:
    description: The client that saw it.
kinds:
  - name: root-cause
    description: One root cause.
  - name: error
    description: One error, whoever saw it.
    duplicates: {same: [error_code]}
  - name: client-error
    description: One client's error.
    duplicates: {same: [error_code, client]}
relations:
  - name: of-error
    from: client-error
    to: error
    cardinality: many-to-one
    decided_by: {match: [error_code]}
    store: parent
";

/// An earlier run, whose filed ticket the journey's run reads and comments on.
const EARLIER: &str = "nightly-2026-11-19";
const EARLIER_CAUSE: &str = "layout-resets-on-resize";

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "an earlier run's filing, then each agent tool that searches, verb by verb"
)]
fn the_agents_tools_record_each_search_they_send_under_their_verb_and_run() {
    let mut journey = Journey::over(vec![project_of(EARLIER)], TRIAGE);
    mark(&journey.world, ago(120));

    // An earlier run files its ticket, the board's second issue.
    let earlier = journey.world.draft(
        EARLIER,
        "a layout resets on resize",
        &["src/layout.rs"],
        "Reset.\n",
    );
    journey
        .world
        .ok("earlier", &["prepare", "--batch", EARLIER], "");
    journey.world.ticket(
        EARLIER,
        &Ticket::new(EARLIER_CAUSE, "a layout resets on resize", &[&earlier]),
    );
    journey.world.ok(
        "earlier",
        &["ticket", "copy", "--batch", EARLIER, EARLIER_CAUSE],
        "",
    );
    journey.world.answer(
        EARLIER,
        &[answer(
            &earlier,
            "root-cause",
            "filed",
            &[EARLIER_CAUSE],
            "Verified.",
        )],
    );
    journey
        .world
        .ok("earlier", &["check", "--batch", EARLIER], "");
    journey
        .world
        .ok("earlier", &["publish", "--batch", EARLIER], "");
    journey
        .world
        .ok("earlier", &["settle", "--batch", EARLIER], "");

    // The journey's run writes a client's error.
    let draft = journey
        .world
        .draft(RUN, TITLE, &["src/layout.rs"], "Lost.\n");
    journey.verb("prepare", Some(RUN), true, &["prepare", "--batch", RUN], "");
    let mut written = Ticket::new(SLUG, TITLE, &[&draft]);
    written.kind = Some("client-error".to_owned());
    written.fields = vec![
        ("error_code".to_owned(), "E42".to_owned()),
        ("client".to_owned(), "acme".to_owned()),
    ];
    journey.world.ticket(RUN, &written);

    // Validating asks the board for the error the ticket's `error_code` names.
    let validated = journey.verb(
        "ticket validate",
        Some(RUN),
        true,
        &["ticket", "validate", "--batch", RUN, SLUG],
        "",
    );
    assert_eq!(validated["sound"], true, "{validated}");
    // Copying asks for a ticket of both values: the `client` value no search covered yet.
    journey.verb(
        "ticket copy",
        Some(RUN),
        true,
        &["ticket", "copy", "--batch", RUN, SLUG],
        "",
    );
    // Asked again, every value is covered: nothing is sent.
    journey.verb(
        "ticket validate",
        Some(RUN),
        false,
        &["ticket", "validate", "--batch", RUN, SLUG],
        "",
    );
    // A search of the board, which finds the earlier run's ticket.
    let found = journey.verb(
        "ticket search",
        Some(RUN),
        true,
        &[
            "ticket",
            "search",
            "--batch",
            RUN,
            "--ticket",
            SLUG,
            "layout resets",
        ],
        "",
    );
    assert!(found.to_string().contains(ITEM), "{found}");
    // Evidence naming an `error_code` no search covered asks the board for its ticket.
    let staged = journey.verb(
        "ticket comment",
        Some(RUN),
        true,
        &[
            "ticket",
            "comment",
            "--batch",
            RUN,
            "--item",
            ITEM,
            "--root-cause",
            EARLIER_CAUSE,
            "--field",
            "error_code=E77",
        ],
        "The layout reset again after a resize.\n",
    );
    assert_eq!(staged["write"]["item"], ITEM, "{staged}");
}

/// A public ticket's evidence addressing an issue of the private repository the `vault` board
/// holds, which the public-boundary screen asks that board about.
const ADDRESSING: &str = "The ledger run in https://github.com/example-private/quillmark/issues/3 showed the layout losing its size.";

#[test]
fn checks_boundary_screen_records_what_it_asks_the_private_board() {
    let mut boards = boundary_boards::configured(RUN, &[], boundary_boards::AUTHORED);
    let github = boards.github;
    let world = std::mem::replace(&mut boards.world, World::new(&[], "{}\n"));
    let mut journey = Journey::adopt(github, world, None, &["followups", "vault"]);
    let draft = journey.world.draft_in(
        RUN,
        boundary_boards::PUBLIC,
        TITLE,
        &["src/layout.rs"],
        "Lost.\n",
    );
    journey.verb("prepare", Some(RUN), true, &["prepare", "--batch", RUN], "");
    let mut written = Ticket::new(SLUG, TITLE, &[&draft]);
    written.evidence = ADDRESSING.to_owned();
    journey.world.ticket(RUN, &written);
    journey
        .world
        .ok("agent", &["ticket", "copy", "--batch", RUN, SLUG], "");
    journey.world.answer(
        RUN,
        &[answer(&draft, "root-cause", "filed", &[SLUG], "Verified.")],
    );
    let checked = journey.verb("check", Some(RUN), true, &["check", "--batch", RUN], "");
    assert_eq!(checked["sound"], true, "{checked}");
}

/// The drafts board's owner and number, on a stand-in of its own.
const DRAFTS_OWNER: &str = "example";
const DRAFTS_NUMBER: u64 = 9;

#[test]
fn drafting_into_a_github_board_records_each_request_under_draft_and_snapshot() {
    let drafts = LoopbackGitHub::commenting(board(Vec::new()));
    drafts.edit_ledger(|ledger| {
        *ledger = loopback_comments::Ledger::new(DRAFTS_OWNER, DRAFTS_NUMBER, "example/widgets");
    });
    let github = LoopbackGitHub::commenting(board(Vec::new()));
    let (world, state) = comment_boards::world(&github, CONFIG);
    let store = world.root.join("onetaskgraph.yaml");
    let declared = std::fs::read_to_string(&store).expect("the store");
    let local = "  drafts:\n    plugin: local-md\n    config:\n      root: drafts-root\n";
    assert!(declared.contains(local), "{declared}");
    std::fs::write(
        &store,
        declared.replace(
            local,
            &format!(
                "  drafts:
    plugin: github-projects
    config:
      owner: {DRAFTS_OWNER}
      project_number: {DRAFTS_NUMBER}
      endpoint: {endpoint}
      token_env: LOOPBACK_TOKEN
      repository: example/widgets
      priority_mapping: {{}}
      pacing:
        min_mutation_interval_ms: 0
",
                endpoint = drafts.endpoint()
            ),
        ),
    )
    .expect("the store");
    let mut journey = Journey::adopt(github, world, Some(state), &["drafts"]);
    journey.others.push(drafts);

    let drafted = journey.verb(
        "draft",
        Some(RUN),
        true,
        &[
            "draft",
            "--batch",
            RUN,
            "--title",
            TITLE,
            "--repository",
            crate::world::REPOSITORY,
            "--path",
            "src/layout.rs",
        ],
        "Lost.\n",
    );
    assert!(drafted["draft"].is_string(), "{drafted}");
    let snapshotted = journey.verb(
        "snapshot",
        Some(RUN),
        true,
        &["snapshot", "--batch", RUN],
        "",
    );
    // It searches the drafts board for the run's drafts. The stand-in's search reads an issue's
    // visible text alone, not its metadata slot, so what it finds is not asserted here.
    assert_eq!(
        snapshotted["store_operations"][0]["op"], "find",
        "{snapshotted}"
    );
    assert_eq!(
        snapshotted["store_operations"][0]["source"], "drafts",
        "{snapshotted}"
    );
}

#[test]
fn a_store_that_cannot_be_written_records_nothing_and_the_verb_still_runs() {
    let mut journey = Journey::new();
    // A file where the store's directory would be: no record can be written under it.
    let blocked = journey.store.path().join("blocked");
    std::fs::write(&blocked, "not a directory\n").expect("the blocking file");
    for (name, value) in &mut journey.world.variables {
        if name == "ONEVCS_USAGE_DIR" {
            *value = blocked.display().to_string();
        }
    }
    journey
        .world
        .draft(RUN, TITLE, &["src/layout.rs"], "Lost.\n");
    let received = journey.github.charged().len();
    let prepared = journey
        .world
        .ok("prepare", &["prepare", "--batch", RUN], "");
    assert_eq!(prepared["drafts"], 1, "{prepared}");
    assert!(
        journey.github.charged().len() > received,
        "the board was read"
    );
    assert!(records(&blocked).is_empty());
    assert_eq!(
        std::fs::read_to_string(&blocked).expect("the file"),
        "not a directory\n",
        "nothing was written over it"
    );
}
