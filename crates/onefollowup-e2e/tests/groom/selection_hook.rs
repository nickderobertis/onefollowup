//! The selection hook, `groom.select_command`: run once per board group after the built-in
//! selection, it adds the tickets it names, each with `host: <reason>` in the batch and its
//! shard's task, and never unselects one. A hook naming a ticket that is not a groomable open
//! ticket of its own group, exiting non-zero or printing another document refuses the pass
//! (exit 2) with no batch written, as does one that cannot run. Each invocation is handed only its own group's tickets, and
//! a reason it gives for a private board's ticket reaches no other board's task or snapshot.

use serde_json::{Value, json};

use super::board_groups::{BOARDS, allowed, distinctive, foreign, holds_none, token};
use super::world::{Runner, World, ago, shell_path};

const WIDGETS: &str = "github.com/example/widgets";
/// The configuration running [`hook`].
pub const HOOKED: &str = "groom:\n  select_command: [select-hook]\n";

/// The selection hook as a shell script `select-hook`: it keeps each invocation's stdin under
/// `calls/`, then fails when `answers/exit` exists, else prints `answers/<board>.json` for the
/// first board whose ticket its stdin holds, else `answers/default.json`, else selects nothing.
pub fn hook(world: &World) {
    let root = shell_path(&world.root);
    let boards = BOARDS.map(|(board, _)| board).join(" ");
    world.script(
        "select-hook",
        &format!(
            r#"input=$(cat)
mkdir -p "{root}/calls"
printf '%s' "$input" > "{root}/calls/$$.json"
if [ -f "{root}/answers/exit" ]; then echo "the measurement could not run" >&2; exit 3; fi
for board in {boards}; do
  case "$input" in *"\"board\":\"$board\""*)
    if [ -f "{root}/answers/$board.json" ]; then cat "{root}/answers/$board.json"; exit 0; fi ;;
  esac
done
if [ -f "{root}/answers/default.json" ]; then cat "{root}/answers/default.json"; exit 0; fi
echo '{{"schema_version": 1, "selected": []}}'"#
        ),
    );
    std::fs::create_dir_all(world.root.join("answers")).expect("answers");
}

/// Make the hook answer `answer` for the invocation holding a ticket of `board`, or for every
/// invocation (`default`).
pub fn answer(world: &World, board: &str, answer: &Value) {
    std::fs::write(
        world.root.join(format!("answers/{board}.json")),
        answer.to_string(),
    )
    .expect("an answer");
}

/// The hook's stdin of every invocation so far, then forget them.
fn calls(world: &World) -> Vec<Value> {
    let directory = world.root.join("calls");
    let Ok(entries) = std::fs::read_dir(&directory) else {
        return Vec::new();
    };
    let calls = entries
        .map(|entry| {
            let path = entry.expect("an entry").path();
            serde_json::from_str(&std::fs::read_to_string(path).expect("a call")).expect("JSON")
        })
        .collect();
    std::fs::remove_dir_all(&directory).expect("calls forgotten");
    calls
}

/// Every batch directory written so far.
fn batches(world: &World) -> Vec<String> {
    std::fs::read_dir(world.root.join(".onefollowup/groom"))
        .map(|entries| {
            entries
                .map(|entry| {
                    entry
                        .expect("an entry")
                        .file_name()
                        .to_string_lossy()
                        .into_owned()
                })
                .filter(|name| name.starts_with("groom-"))
                .collect()
        })
        .unwrap_or_default()
}

/// The selected tickets of `batch` with their reasons.
fn selected(world: &World, batch: &str) -> Vec<(String, Vec<String>)> {
    world.batch_record(batch)["selected"]
        .as_array()
        .expect("selected")
        .iter()
        .map(|one| {
            (
                one["ticket"].as_str().expect("an id").to_owned(),
                serde_json::from_value(one["reasons"].clone()).expect("reasons"),
            )
        })
        .collect()
}

/// A world whose destination holds `wa` and `wb`, each recorded ten minutes ago against the
/// current default branch, and the closed `old`; with `config` as its configuration.
fn recorded(config: &str) -> World {
    let world = World::new();
    std::fs::write(world.root.join("onefollowup.yaml"), config).expect("the configuration");
    let commit = world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
    for id in ["wa", "wb"] {
        world.ticket(
            id,
            &format!("widgets: ticket {id}"),
            "backlog",
            &[WIDGETS],
            &format!("The body of {id}."),
        );
        let record = world.groomed(id, &ago(600), WIDGETS, &commit, &["src/a.rs"], &[]);
        world.record(id, &record.to_value());
    }
    world.ticket(
        "old",
        "widgets: a closed ticket",
        "done",
        &[WIDGETS],
        "Done.",
    );
    hook(&world);
    world
}

/// The ids `groom prepare` selects in `world`, run with `args`, and the batch it wrote.
fn prepare(world: &World, runner: &dyn Runner, args: &[&str]) -> (Option<String>, Vec<String>) {
    let mut all = vec!["groom", "prepare"];
    all.extend_from_slice(args);
    let printed = world.json(runner, 0, &all);
    if printed["shards"] == json!([]) {
        return (None, Vec::new());
    }
    let batch = printed["batch"].as_str().expect("a batch").to_owned();
    let ids = world.selected(&batch);
    (Some(batch), ids)
}

/// A hook naming the unchanged, recently recorded `wa` gets it selected with its `host:` reason
/// in the batch and its shard's task, given every groomable open ticket with its record, kind
/// and built-in reasons; a changed `wb` stays selected when the hook names nothing; and without
/// the hook the same pass selects exactly what it selects with one naming nothing.
pub fn the_hook_adds_what_the_host_names_and_never_unselects(runner: &dyn Runner) {
    let world = recorded(HOOKED);
    answer(
        &world,
        "default",
        &json!({"schema_version": 1, "selected": [{"ticket": "followups:wa", "reason": "zqhost measured wa regressed at main"}]}),
    );
    let (batch, ids) = prepare(&world, runner, &[]);
    let batch = batch.expect("a batch");
    assert_eq!(ids, ["followups:wa"]);
    assert_eq!(
        selected(&world, &batch),
        [(
            "followups:wa".to_owned(),
            vec!["host: zqhost measured wa regressed at main".to_owned()]
        )]
    );
    let shard = &world.batch_record(&batch)["shards"][0];
    let task = std::fs::read_to_string(shard["task"].as_str().expect("a task")).expect("task");
    assert!(
        task.contains("host: zqhost measured wa regressed at main"),
        "{task}"
    );
    let first = calls(&world);
    assert_eq!(
        first.len(),
        1,
        "one board group, one invocation: {first:#?}"
    );
    let call = &first[0];
    assert_eq!(call["schema_version"], 1);
    assert_eq!(call["batch"], batch.as_str());
    let tickets = call["tickets"].as_array().expect("tickets");
    let listed: Vec<&str> = tickets
        .iter()
        .map(|one| one["id"].as_str().expect("an id"))
        .collect();
    assert_eq!(
        listed,
        ["followups:wa", "followups:wb"],
        "the closed `old` is not handed"
    );
    for ticket in tickets {
        assert_eq!(ticket["board"], "followups");
        assert_eq!(ticket["kind"], "root-cause");
        assert_eq!(ticket["status"]["category"], "backlog");
        assert_eq!(ticket["repositories"], json!([WIDGETS]));
        assert_eq!(ticket["groom"]["schema_version"], 1);
        assert_eq!(ticket["selected"], json!([]));
    }
    let commit = world.git(&world.repository_path(WIDGETS), &["rev-parse", "HEAD"]);
    assert_eq!(call["commits"], json!({WIDGETS: commit}));

    // A changed `wb` is selected by its digest whatever the hook says.
    world.edit_ticket("wb", "The body of wb.", "The edited body of wb.");
    answer(
        &world,
        "default",
        &json!({"schema_version": 1, "selected": []}),
    );
    let dry = world.json(runner, 0, &["groom", "prepare", "--dry-run"]);
    assert_eq!(dry["selected"], 1, "{dry:#}");
    let calls_made = calls(&world);
    assert_eq!(calls_made.len(), 1, "a dry run runs the hook too");
    let wb = calls_made[0]["tickets"]
        .as_array()
        .expect("tickets")
        .iter()
        .find(|one| one["id"] == "followups:wb")
        .expect("wb")
        .clone();
    assert_eq!(
        wb["selected"],
        json!(["its title or content changed since its record"])
    );
    let (_, hooked) = prepare(&world, runner, &[]);
    assert_eq!(hooked, ["followups:wb"]);

    // Without the hook, the same world selects exactly the same tickets.
    let unhooked = recorded("{}\n");
    unhooked.edit_ticket("wb", "The body of wb.", "The edited body of wb.");
    let (_, ids) = prepare(&unhooked, runner, &[]);
    assert_eq!(ids, hooked);
    assert!(calls(&unhooked).is_empty(), "no hook configured, none run");
    // `--full` still selects every open ticket, the hook's names among them.
    answer(
        &world,
        "default",
        &json!({"schema_version": 1, "selected": [{"ticket": "followups:wa", "reason": "zqhost again"}]}),
    );
    let (batch, ids) = prepare(&world, runner, &["--full"]);
    assert_eq!(ids, ["followups:wa", "followups:wb"]);
    let wa = &selected(&world, &batch.expect("a batch"))[0].1;
    assert_eq!(
        wa,
        &[
            "`--full` verifies every open ticket".to_owned(),
            "host: zqhost again".to_owned()
        ]
    );
}

/// Run `groom prepare` in `world`, require it refused (exit 2) naming the hook and `problem`,
/// and require no batch written.
fn refused(world: &World, runner: &dyn Runner, problem: &str) {
    let before = batches(world);
    let ran = runner.run(world, &["groom", "prepare"]);
    assert_eq!(ran.code, 2, "{}{}", ran.stderr, ran.stdout);
    assert!(
        ran.stderr
            .contains("`groom.select_command` command `select-hook`"),
        "{}",
        ran.stderr
    );
    assert!(
        ran.stderr.contains(problem),
        "names {problem:?}: {}",
        ran.stderr
    );
    assert_eq!(batches(world), before, "no batch written");
}

/// A hook naming a ticket no board holds, exiting non-zero, or printing another document
/// refuses the pass with no batch written; corrected, the pass goes on.
pub fn a_hook_that_fails_or_misnames_refuses_the_pass(runner: &dyn Runner) {
    let world = recorded(HOOKED);
    // A closed ticket of its own group is a reopen candidate (the reopen journey), and one no
    // board holds is refused once prepare's batched read finds nothing.
    for (answered, problem) in [
        (
            json!({"schema_version": 1, "selected": [{"ticket": "followups:nowhere", "reason": "it regressed"}]}),
            "named `followups:nowhere`, which is not a groomable open ticket of the board group `shared` it was run for, nor a closed ticket of it grooming may reopen: the store holds no such ticket",
        ),
        (
            json!({"schema_version": 2, "selected": []}),
            "printed a document that is not",
        ),
        (
            json!({"schema_version": 1, "tickets": []}),
            "printed a document that is not",
        ),
        (
            json!({"schema_version": 1, "selected": [{"ticket": "followups:wa", "reason": " "}]}),
            "not one non-empty line",
        ),
    ] {
        answer(&world, "default", &answered);
        refused(&world, runner, problem);
    }
    std::fs::write(world.root.join("answers/exit"), "").expect("the hook fails");
    refused(&world, runner, "exited 3");
    refused(&world, runner, "the measurement could not run");
    std::fs::remove_file(world.root.join("answers/exit")).expect("the hook recovers");
    std::fs::write(
        world.root.join("onefollowup.yaml"),
        "groom:\n  select_command: [no-such-hook]\n",
    )
    .expect("a hook that is not there");
    let ran = runner.run(&world, &["groom", "prepare"]);
    assert_eq!(ran.code, 2, "{}{}", ran.stderr, ran.stdout);
    assert!(
        ran.stderr
            .contains("`groom.select_command` command `no-such-hook` could not run"),
        "{}",
        ran.stderr
    );
    std::fs::write(world.root.join("onefollowup.yaml"), HOOKED).expect("the hook again");
    answer(
        &world,
        "default",
        &json!({"schema_version": 1, "selected": [{"ticket": "followups:wb", "reason": "measured"}]}),
    );
    let (batch, ids) = prepare(&world, runner, &[]);
    assert!(batch.is_some());
    assert_eq!(ids, ["followups:wb"]);
}

/// With a shared destination and `accepted`, and the private `vault-a` and `vault-b`, the hook
/// runs once per board group, each invocation handed only its own group's tickets; a distinctive
/// reason it gives for `vault-a`'s ticket reaches that ticket's shard task and no other board's
/// task or snapshot; and an invocation naming another group's ticket refuses the pass.
pub fn the_hook_runs_per_board_group_and_keeps_each_reason_to_its_group(runner: &dyn Runner) {
    let world = super::board_groups::world(HOOKED);
    hook(&world);
    for repository in [
        WIDGETS,
        "github.com/example/vaulta",
        "github.com/example/vaultb",
    ] {
        world.repository(repository, &[("src/a.rs", "a\n")]);
    }
    for item in [
        "followups:f-one",
        "accepted:a-one",
        "vault-a:va-one",
        "vault-b:vb-one",
    ] {
        distinctive(&world, item, "", None);
    }
    answer(
        &world,
        "vault-a",
        &json!({"schema_version": 1, "selected": [{"ticket": "vault-a:va-one", "reason": "zqhostreason regressed"}]}),
    );

    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    let made = calls(&world);
    assert_eq!(made.len(), 3, "one invocation per board group: {made:#?}");
    for call in &made {
        let tickets = call["tickets"].as_array().expect("tickets");
        let first = tickets[0]["board"].as_str().expect("a board");
        let text = call.to_string();
        holds_none(
            &text,
            &foreign(first),
            &format!("the invocation for {first}"),
        );
        for ticket in tickets {
            let board = ticket["board"].as_str().expect("a board");
            assert!(
                allowed(first).contains(&board),
                "{first}'s call holds {board}"
            );
        }
    }
    let record = world.batch_record(&batch);
    for shard in record["shards"].as_array().expect("shards") {
        let board = shard["source"].as_str().expect("a board");
        let task = std::fs::read_to_string(shard["task"].as_str().expect("a task")).expect("task");
        let snapshot =
            std::fs::read_to_string(shard["snapshot"].as_str().expect("a snapshot")).expect("snap");
        assert!(!snapshot.contains("zqhostreason"), "{board}'s snapshot");
        assert_eq!(
            task.contains("host: zqhostreason regressed"),
            board == "vault-a",
            "{board}'s task: {task}"
        );
        holds_none(&task, &foreign(board), &format!("{board}'s task"));
        assert!(task.contains(token(board)));
    }

    answer(
        &world,
        "followups",
        &json!({"schema_version": 1, "selected": [{"ticket": "vault-a:va-one", "reason": "zqhostreason"}]}),
    );
    refused(
        &world,
        runner,
        "named `vault-a:va-one`, which is not a groomable open ticket of the board group `shared`",
    );
}
