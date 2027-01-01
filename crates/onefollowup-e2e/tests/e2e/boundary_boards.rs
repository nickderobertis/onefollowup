//! The world the public-boundary journeys share: two GitHub Projects boards on one filing
//! loopback (`loopback_github`) — the public `followups` (`public-org` project 1), whose
//! onetaskgraph route sends the invented private repository's tickets to the private `vault`
//! (`vault-org` project 2) — beside the local-md drafts source, declared private. The host's
//! write policy is doubled only as its configured commands: `repository-visibility` classifies
//! the invented repository private, `boundary-check` refuses a write to a public source naming
//! any line of the world's `private-terms`, and `boundary-terms` lists those lines. Every verb
//! is the built binary; nothing private here is real.

use serde_json::{Value, json};

use crate::duplicate_boards::record;
use crate::journey::{HOOKED, hooks, inputs};
use crate::loopback_boards::{Board, BoardIssue, Filed};
use crate::loopback_github::{LoopbackGitHub, Shared};
use crate::world::{Ticket, World, filed_body};

/// The invented private repository the route sends to `vault`.
pub const PRIVATE: &str = "github.com/example-private/quillmark";
/// The private term the policy declares from the start: the invented repository's name.
pub const TERM: &str = "quillmark";
/// The public repository every public ticket is about.
pub const PUBLIC: &str = "github.com/example/widgets";
/// The earlier public item another batch filed, which a batch's evidence comment goes to.
pub const OLDER: &str = "I_older_export";
pub const OLDER_CAUSE: &str = "export-drops-unicode";
pub const OLDER_TITLE: &str = "the export dialog drops unicode titles";
/// Two more earlier public items, as `(id, root cause, title)`, for a batch commenting on several.
pub const OLDERS: [(&str, &str, &str); 2] = [
    (
        "I_older_import",
        "import-skips-hidden-columns",
        "the import wizard skips hidden columns",
    ),
    (
        "I_older_print",
        "print-cuts-last-row",
        "the print preview cuts the last row",
    ),
];

/// The public board's project id.
pub const PUBLIC_PROJECT: &str = "PVT_public-org_1";
/// The private board's project id.
pub const PRIVATE_PROJECT: &str = "PVT_vault-org_2";

/// One journey's boards and world.
pub struct Boards {
    pub github: LoopbackGitHub,
    pub world: World,
    _state: tempfile::TempDir,
}

/// The public board: the earlier item this batch's evidence goes to, and the batch's project
/// issue an earlier publish filed — a task copy to the public board files under it.
fn public_board(batch: &str) -> (Board, Filed) {
    let older = |(id, cause, title): (&str, &str, &str), number: u64| {
        BoardIssue::new(
            id.to_owned(),
            number,
            format!("widgets: {title}"),
            format!(
                "{}\n\n<!-- onetaskgraph.metadata\n{}\n-->",
                filed_body(&format!("Widgets {title}.")),
                json!({"orchestrator.follow-up": record(PUBLIC, cause, "nightly-2026-10-01")})
            ),
            "example/widgets".to_owned(),
            true,
            None,
            "Backlog",
        )
    };
    let mut olders = vec![older((OLDER, OLDER_CAUSE, OLDER_TITLE), 7)];
    for (at, one) in OLDERS.into_iter().enumerate() {
        olders.push(older(one, 8 + at as u64));
    }
    let project = format!("I_project_{batch}");
    let marked = json!({"onetaskgraph.item_kind": "project"});
    let project_issue = BoardIssue::new(
        project.clone(),
        1,
        batch.to_owned(),
        format!("\n\n<!-- onetaskgraph.metadata\n{marked}\n-->"),
        "example/widgets".to_owned(),
        true,
        None,
        "Backlog",
    );
    let board = Board {
        owner: "public-org".to_owned(),
        number: 1,
        issues: std::iter::once(project_issue).chain(olders).collect(),
        recorded: None,
    };
    (
        board,
        Filed::holding(&[(project, format!("drafts:{batch}"))]),
    )
}

/// A configuration whose one kind writes each ticket's authored body as it stands, rendering
/// none of the shipped collapsed blocks: a body holding nothing a copy reads as a reference.
pub const AUTHORED: &str = "host_label: build-host-1
hooks:
  batch_preparing: [inputs-hook]
  batch_settled: [settled-hook]
kinds:
  - name: root-cause
    description: One root cause.
    duplicates: agent
    priority: {model: estimate}
    initial_status: proposal
    checks: [headings, title, impact, fix-units, evidence-prose, witnesses]
default_kind: root-cause
";

/// The boards, the world over them and its write policy declaring `terms`, under the shipped
/// configuration with both hooks.
pub fn boards(batch: &str, terms: &[&str]) -> Boards {
    configured(batch, terms, HOOKED)
}

/// The boards, and the world over them configured by `config`, its write policy declaring
/// `terms`.
pub fn configured(batch: &str, terms: &[&str], config: &str) -> Boards {
    let (public, filed) = public_board(batch);
    let vault = Board {
        owner: "vault-org".to_owned(),
        number: 2,
        issues: Vec::new(),
        recorded: None,
    };
    let github = LoopbackGitHub::filing(
        &Shared {
            windows: vec![(5000, chrono::Utc::now().timestamp() + 3600)],
            others_per_minute: 0.0,
        },
        vec![public, vault],
        filed,
    );
    let mut world = World::new(&[], config);
    hooks(&world);
    inputs(&world, &json!([]));
    let root = world.shell_root();
    world.script(
        "repository-visibility",
        "case \"$(cat)\" in *example-private*) echo '{\"visibility\": \"private\"}' ;; *) echo '{\"visibility\": \"public\"}' ;; esac",
    );
    world.script(
        "boundary-check",
        &format!(
            "input=$(cat)\nwhile read -r term; do\n  case \"$input\" in *\"$term\"*) echo '{{\"verdict\": \"refuse\", \"surface\": \"text\"}}'; exit 1 ;; esac\ndone < {root}/private-terms\necho '{{\"verdict\": \"pass\"}}'"
        ),
    );
    world.script(
        "boundary-terms",
        &format!(
            "cat > /dev/null\nprintf '{{\"terms\": ['\nsep=''\nwhile read -r term; do\n  printf '%s{{\"term\": \"%s\", \"mode\": \"substring\", \"case_sensitive\": false, \"action\": \"reject\"}}' \"$sep\" \"$term\"\n  sep=','\ndone < {root}/private-terms\nprintf ']}}'"
        ),
    );
    declare(&world, terms);
    let bin = format!("{root}/bin");
    let endpoint = github.endpoint();
    std::fs::write(
        world.root.join("onetaskgraph.yaml"),
        format!(
            "write_policy:
  visibility_command: [sh, {bin}/repository-visibility]
  check_command: [sh, {bin}/boundary-check]
  terms_command: [sh, {bin}/boundary-terms]
sources:
  drafts:
    plugin: local-md
    visibility: private
    config:
      root: drafts-root
  followups:
    plugin: github-projects
    visibility: public
    config:
      owner: public-org
      project_number: 1
      endpoint: {endpoint}
      token_env: LOOPBACK_TOKEN
      repository: example/widgets
      priority_mapping: {{}}
      pacing:
        min_mutation_interval_ms: 0
    routes:
      - repositories: [\"github.com/example-private/*\"]
        to: vault
  vault:
    plugin: github-projects
    visibility: private
    config:
      owner: vault-org
      project_number: 2
      endpoint: {endpoint}
      token_env: LOOPBACK_TOKEN
      repository: example-private/quillmark
      priority_mapping: {{}}
      pacing:
        min_mutation_interval_ms: 0
"
        ),
    )
    .expect("the store");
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
    Boards {
        github,
        world,
        _state: state,
    }
}

/// The terms the policy declares from now on, one a line.
pub fn declare(world: &World, terms: &[&str]) {
    std::fs::write(
        world.root.join("private-terms"),
        terms
            .iter()
            .map(|term| format!("{term}\n"))
            .collect::<String>(),
    )
    .expect("the terms");
}

impl Boards {
    /// How many requests the boards have answered, rate-limit reads included.
    pub fn requests(&self) -> usize {
        self.github.charged().len()
    }

    /// Run `args` as phase `phase`, requiring it to exit `code`: its document, its standard
    /// error and every request the boards received meanwhile, rate-limit reads included, as
    /// `(document, variables)`.
    pub fn sending(
        &mut self,
        phase: &str,
        args: &[&str],
        code: i32,
    ) -> (Value, String, Vec<(String, Value)>) {
        let before = self.requests();
        let (printed, stderr) = if code == 0 {
            (self.world.ok(phase, args, ""), String::new())
        } else {
            self.world.fails_printing(code, args, "")
        };
        let sent = self.github.charged()[before..]
            .iter()
            .map(|one| (one.document.clone(), one.variables.clone()))
            .collect();
        (printed, stderr, sent)
    }

    /// Run `args` as phase `phase`, requiring it to exit `code` and the boards to receive no
    /// request meanwhile.
    pub fn unread(&mut self, phase: &str, args: &[&str], code: i32) -> (Value, String) {
        let (printed, stderr, sent) = self.sending(phase, args, code);
        assert!(
            sent.is_empty(),
            "{phase}: `onefollowup {}` sent the boards {sent:?}",
            args.join(" ")
        );
        (printed, stderr)
    }

    /// Every GraphQL request the boards answered so far, as `(document, variables)`.
    pub fn graphql(&self) -> Vec<(String, Value)> {
        self.github
            .received()
            .iter()
            .map(|one| {
                (
                    crate::loopback_boards::name_of(&one.document),
                    one.variables.clone(),
                )
            })
            .collect()
    }

    /// Each issue created on the board of `project`, in order.
    pub fn created_on(&self, project: &str) -> Vec<String> {
        self.github
            .created()
            .into_iter()
            .filter(|(_, on)| on == project)
            .map(|(id, _)| id)
            .collect()
    }

    /// The title and body of every issue publish asked GitHub to create, in order: one
    /// `CREATE_ISSUE`'s, or each sent slot of a `CREATE_ISSUES`.
    pub fn creates(&self) -> Vec<(String, String)> {
        let mut created = Vec::new();
        for one in self.github.received() {
            let inputs: Vec<Value> = match crate::loopback_boards::name_of(&one.document).as_str() {
                "CREATE_ISSUE" => vec![one.variables["input"].clone()],
                "CREATE_ISSUES" => (0..11)
                    .filter(|slot| one.variables[format!("send{slot}")] == true)
                    .map(|slot| one.variables[format!("create{slot}")].clone())
                    .collect(),
                _ => Vec::new(),
            };
            for input in inputs {
                created.push((
                    input["title"].as_str().unwrap_or_default().to_owned(),
                    input["body"].as_str().unwrap_or_default().to_owned(),
                ));
            }
        }
        created
    }

    /// The body of every comment publish asked GitHub to add, by the issue it is on: one
    /// `ADD_COMMENT`'s, or each sent slot of an `ADD_COMMENTS`.
    pub fn comments_sent(&self) -> Vec<(String, String)> {
        let mut sent = Vec::new();
        for one in self.github.received() {
            let name = crate::loopback_boards::name_of(&one.document);
            if name == "ADD_COMMENT" {
                let input = &one.variables["input"];
                sent.push((
                    input["subjectId"].as_str().unwrap_or_default().to_owned(),
                    input["body"].as_str().unwrap_or_default().to_owned(),
                ));
                continue;
            }
            if name != "ADD_COMMENTS" {
                continue;
            }
            for slot in 0..11 {
                if one.variables[format!("send{slot}")] != true {
                    continue;
                }
                let input = &one.variables[format!("comment{slot}")];
                sent.push((
                    input["subjectId"].as_str().unwrap_or_default().to_owned(),
                    input["body"].as_str().unwrap_or_default().to_owned(),
                ));
            }
        }
        sent
    }

    /// Write and stage `ticket`.
    pub fn stage(&mut self, batch: &str, ticket: &Ticket) {
        self.world.ticket(batch, ticket);
        self.world.ok(
            "agent",
            &["ticket", "copy", "--batch", batch, &ticket.slug],
            "",
        );
    }

    /// Stage this batch's evidence comment on the earlier public item, `body` its evidence.
    pub fn comment(&mut self, batch: &str, body: &str) {
        self.comment_on(batch, OLDER, OLDER_CAUSE, body);
    }

    /// Stage this batch's evidence comment on the earlier public item `id`, for `root_cause`.
    pub fn comment_on(&mut self, batch: &str, id: &str, root_cause: &str, body: &str) {
        self.world.ok(
            "agent",
            &[
                "ticket",
                "comment",
                "--batch",
                batch,
                "--item",
                &format!("followups:{id}"),
                "--root-cause",
                root_cause,
            ],
            body,
        );
    }
}

/// The refused writes a failed `check` printed, as `(its ticket or item, lands_on, terms)`.
pub fn refused(printed: &Value) -> Vec<(String, String, Vec<String>)> {
    printed["refused"]
        .as_array()
        .expect("refused writes")
        .iter()
        .map(|one| {
            (
                one["ticket"]
                    .as_str()
                    .or_else(|| one["item"].as_str())
                    .unwrap_or_default()
                    .to_owned(),
                one["lands_on"].as_str().unwrap_or_default().to_owned(),
                one["terms"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
            )
        })
        .collect()
}

/// A publish's outcomes, as `(op, outcome)`.
pub fn outcomes(published: &Value) -> Vec<(String, String)> {
    published["outcomes"]
        .as_array()
        .expect("outcomes")
        .iter()
        .map(|one| {
            (
                one["op"].as_str().unwrap_or_default().to_owned(),
                one["outcome"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

/// The reads among `sent` that list the private board — where a listing of its projects begins,
/// `LISTED_ITEMS`, its `BOARD` pages and its `SEARCH_ISSUES` pages — each `(document, variables)` spelled once per request, sorted: what
/// a copy reads of a source declared private before it writes a public body that may address
/// one of its items.
pub fn private_locations(sent: &[(String, Value)]) -> Vec<String> {
    let mut found: Vec<String> = sent
        .iter()
        .filter(|(document, variables)| {
            (["BOARD", "LISTED_ITEMS"].contains(&document.as_str())
                && variables["owner"] == "vault-org")
                || (document == "SEARCH_ISSUES"
                    && variables["search"]
                        .as_str()
                        .is_some_and(|search| search.starts_with("project:vault-org/2 ")))
        })
        .map(|(document, variables)| format!("{document} {variables}"))
        .collect();
    found.sort();
    found
}

/// Copy the drafts-source task `item` to `followups` as `publish` copies a new ticket — one
/// create-only copy that keeps the destination's status — through onetaskgraph's own engine over
/// the world's store, alone: no screen runs before it. Answers what the copy did, by item.
pub fn copy_alone(world: &World, item: &str) -> Vec<String> {
    use onetaskgraph_core::config::{self, Layer};
    use onetaskgraph_core::{
        CopyConditions, CopyItems, CopyRequest, CopyScope, Engine, Environment, GlobalId,
        StatusPolicy,
    };
    let loaded = config::load(
        &world.root,
        &Environment::from_pairs(world.environment()),
        &Layer::new(Vec::new()),
    )
    .expect("the world's store");
    let engine = Engine::build(&loaded.config, &loaded.secrets);
    let request = CopyRequest {
        items: CopyItems::new(vec![item.parse::<GlobalId>().expect("a qualified id")])
            .expect("one task"),
        scope: CopyScope::Tasks,
        status_policy: StatusPolicy::PreserveDestination,
        destination: onetaskgraph_plugin_api::SourceName::new("followups").expect("a source"),
        match_by: None,
        target_task: None,
        into: None,
        recreate: false,
        create: true,
        dry_run: false,
        comments: false,
        no_link: false,
        expect: None,
        statuses: Vec::new(),
        conditions: CopyConditions::default(),
    };
    let report = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
        .block_on(engine.copy(&request))
        .expect("the copy");
    report
        .items
        .iter()
        .map(|outcome| format!("{:?}", outcome.action))
        .collect()
}
