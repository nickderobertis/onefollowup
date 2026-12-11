//! Board groups: each listed board the store declares `visibility: private` is a group of its
//! own, and every other listed board shares one. No text of one group's tickets — titles,
//! bodies, comments, related tickets — reaches another group's grooming task or snapshot, nor
//! any file a comment-pass launch is handed or pointed to; a duplicate across boards is refused,
//! across groups or within one, and one between two tickets of one board is planned.
//!
//! Every board's text carries a token of its own (`zqfollowups`, `zqaccepted`, `zqvaulta`,
//! `zqvaultb`) that no id, path or repository name holds, so a leak is a token found where it
//! must not be.

use std::path::{Path, PathBuf};

use onefollowup::store::EdgeWrite;
use serde_json::{Value, json};

use super::across_boards::{
    FILED_BY, HOST, LAUNCH, answering_agent, filed, one_board_per_shard, sources,
};
use super::world::{DESTINATION, Runner, World, filed_body, verdict_on};

const WIDGETS: &str = "github.com/example/widgets";
const VAULT_A: &str = "github.com/example/vaulta";
const VAULT_B: &str = "github.com/example/vaultb";

/// Each listed board, with the token its text carries.
pub const BOARDS: [(&str, &str); 4] = [
    (DESTINATION, "zqfollowups"),
    ("accepted", "zqaccepted"),
    ("vault-a", "zqvaulta"),
    ("vault-b", "zqvaultb"),
];

/// The boards whose text a group may hold: the shared group's two, or a private board alone.
pub fn allowed(board: &str) -> &'static [&'static str] {
    match board {
        "vault-a" => &["vault-a"],
        "vault-b" => &["vault-b"],
        _ => &[DESTINATION, "accepted"],
    }
}

/// The tokens of every board outside `board`'s group.
pub fn foreign(board: &str) -> Vec<&'static str> {
    BOARDS
        .iter()
        .filter(|(other, _)| !allowed(board).contains(other))
        .map(|(_, token)| *token)
        .collect()
}

/// The token of `board`.
pub fn token(board: &str) -> &'static str {
    BOARDS
        .iter()
        .find(|(name, _)| *name == board)
        .map(|(_, token)| *token)
        .expect("a listed board")
}

/// A destination routing `VAULT_A`'s and `VAULT_B`'s tickets to the private boards `vault-a`
/// and `vault-b`, and the shared `accepted` named in `ticket_sources`, under `extra` config.
/// The destination and `accepted` are declared public, and the store's write policy — its
/// commands doubled as scripts — classifies the vault repositories private and passes every
/// other write.
pub fn world(extra: &str) -> World {
    let world = World::new();
    world.script(
        "repository-visibility",
        "case \"$(cat)\" in *vault*) echo '{\"visibility\": \"private\"}' ;; *) echo '{\"visibility\": \"public\"}' ;; esac",
    );
    world.script(
        "boundary-check",
        "cat > /dev/null\necho '{\"verdict\": \"pass\"}'",
    );
    world.script("boundary-terms", "cat > /dev/null\necho '{\"terms\": []}'");
    world.boards(
        "    visibility: public\n    routes:\n      - repositories: [\"github.com/example/vaulta\"]\n        to: vault-a\n      - repositories: [\"github.com/example/vaultb\"]\n        to: vault-b\n",
        "  accepted:\n    plugin: local-md\n    visibility: public\n    config:\n      root: accepted-root\n  vault-a:\n    plugin: local-md\n    visibility: private\n    config:\n      root: vault-a-root\n  vault-b:\n    plugin: local-md\n    visibility: private\n    config:\n      root: vault-b-root\n",
        &format!("host_label: {HOST}\nticket_sources: [accepted]\n{extra}"),
    );
    let bin = super::world::shell_path(&world.root.join("bin"));
    let store = world.root.join("onetaskgraph.yaml");
    let declared = std::fs::read_to_string(&store).expect("the store");
    std::fs::write(
        &store,
        format!(
            "write_policy:\n  visibility_command: [sh, {bin}/repository-visibility]\n  check_command: [sh, {bin}/boundary-check]\n  terms_command: [sh, {bin}/boundary-terms]\n{declared}"
        ),
    )
    .expect("the store's write policy");
    for (board, _) in BOARDS {
        std::fs::create_dir_all(world.root.join(format!("{board}-root/tasks"))).expect("a board");
    }
    world
}

/// The repository of `board`'s tickets.
fn repository(board: &str) -> &'static str {
    match board {
        "vault-a" => VAULT_A,
        "vault-b" => VAULT_B,
        _ => WIDGETS,
    }
}

/// File the ticket `item` on its board, its title, body and a person's comment each carrying
/// its board's token followed by `role`.
pub fn distinctive(world: &World, item: &str, role: &str, comment: Option<&str>) {
    let board = item.split_once(':').expect("a qualified id").0;
    let mark = format!("{}{role}", token(board));
    filed(
        world,
        item,
        "backlog",
        repository(board),
        &format!("the-{mark}-breaks"),
        &filed_body(&format!("The {mark} breaks."), "Seen once."),
    );
    if let Some(comment) = comment {
        world.comment_on(
            item,
            comment,
            "2026-11-01T10:00:00Z",
            &format!("Does {mark} still break on 2.3?"),
        );
    }
}

/// Fail naming `what` and the token when `text` holds any of `tokens`.
pub fn holds_none(text: &str, tokens: &[&str], what: &str) {
    for token in tokens {
        assert!(!text.contains(token), "{what} holds `{token}`: {text}");
    }
}

/// One grooming batch over a shared destination and `accepted`, and the private `vault-a` and
/// `vault-b`, each ticket's comment distinctive: every shard is one board's, each shared task
/// and its snapshot hold no private board's text, each private task and its snapshot no other
/// board's; a duplicate across boards — across groups, or between the two shared boards — is
/// refused naming both tickets, and one between two tickets of one board is planned.
#[allow(
    clippy::too_many_lines,
    reason = "four boards' tickets filed, then each shard's task and snapshot read and checked"
)]
pub fn each_private_board_is_groomed_apart(runner: &dyn Runner) {
    let world = world("");
    for (repository, file) in [
        (WIDGETS, "src/a.rs"),
        (VAULT_A, "src/a.rs"),
        (VAULT_B, "src/a.rs"),
    ] {
        world.repository(repository, &[(file, "a\n")]);
    }
    for (item, comment) in [
        ("followups:f-one", "20261101T100000Z-1"),
        ("followups:f-two", "20261101T100100Z-1"),
        ("accepted:a-one", "20261101T100200Z-1"),
        ("vault-a:va-one", "20261101T100300Z-1"),
        ("vault-b:vb-one", "20261101T100400Z-1"),
    ] {
        distinctive(&world, item, "", Some(comment));
    }

    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    assert_eq!(
        sources(&prepared),
        [
            (DESTINATION.to_owned(), 2, 0, 2),
            ("vault-a".to_owned(), 1, 0, 1),
            ("vault-b".to_owned(), 1, 0, 1),
            ("accepted".to_owned(), 1, 0, 1),
        ],
        "{prepared:#}"
    );
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    assert_eq!(
        one_board_per_shard(&world, &batch),
        [DESTINATION, "vault-a", "vault-b", "accepted"]
    );
    let record = world.batch_record(&batch);
    let mut snapshots = Vec::new();
    for shard in record["shards"].as_array().expect("shards") {
        let board = shard["source"].as_str().expect("a source");
        let task = std::fs::read_to_string(shard["task"].as_str().expect("a task")).expect("task");
        let snapshot_path = shard["snapshot"].as_str().expect("a snapshot");
        assert!(
            task.contains(snapshot_path),
            "{board}'s task names its snapshot"
        );
        let snapshot = std::fs::read_to_string(snapshot_path).expect("the snapshot");
        holds_none(&task, &foreign(board), &format!("{board}'s task"));
        holds_none(&snapshot, &foreign(board), &format!("{board}'s snapshot"));
        assert!(
            task.contains(&format!("Does {} still break", token(board))),
            "{board}'s task quotes its own ticket's comment: {task}"
        );
        for own in allowed(board) {
            assert!(
                snapshot.contains(token(own)),
                "{board}'s snapshot holds {own}'s tickets"
            );
        }
        snapshots.push(snapshot_path.to_owned());
    }
    snapshots.sort();
    snapshots.dedup();
    assert_eq!(snapshots.len(), 3, "one snapshot per group: {snapshots:?}");

    let keep = |item: &str| verdict_on(item, "keep", None, &["src/a.rs"], None);
    world.verdicts_on(&batch, |item| match item {
        "followups:f-one" => verdict_on(item, "keep", None, &["src/a.rs"], Some("vault-a:va-one")),
        _ => keep(item),
    });
    // A fold across groups, and one across two boards of the shared group: the store closes a
    // duplicate only into a ticket of its own board, so both are refused naming both tickets.
    for other in ["vault-a:va-one", "accepted:a-one"] {
        world.verdicts_on(&batch, |item| match item {
            "followups:f-one" => verdict_on(item, "keep", None, &["src/a.rs"], Some(other)),
            _ => keep(item),
        });
        let refused = world.json(runner, 2, &["groom", "check", "--batch", &batch]);
        let across: Vec<&Value> = refused["problems"]
            .as_array()
            .expect("problems")
            .iter()
            .filter(|one| one["rule"] == "duplicate-across-boards")
            .collect();
        assert_eq!(across.len(), 1, "{refused:#}");
        let named = across[0].to_string();
        assert!(
            named.contains("followups:f-one") && named.contains(other),
            "the refusal names both tickets: {named}"
        );
    }

    world.verdicts_on(&batch, |item| match item {
        "followups:f-one" => verdict_on(item, "keep", None, &["src/a.rs"], Some("followups:f-two")),
        _ => keep(item),
    });
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    let mut pair: Vec<&str> = checked["plan"]["duplicates"]
        .as_array()
        .expect("duplicates")
        .iter()
        .flat_map(|one| {
            [
                one["ticket"].as_str().expect("a ticket"),
                one["duplicate_of"].as_str().expect("a survivor"),
            ]
        })
        .collect();
    pair.sort_unstable();
    assert_eq!(
        pair,
        ["followups:f-one", "followups:f-two"],
        "a fold between two tickets of one board is planned: {checked:#}"
    );
}

/// The absolute paths under `root` that `text` names.
fn named_paths(text: &str, root: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for (at, _) in text.match_indices(root) {
        let rest = &text[at..];
        let end = rest
            .find(|c: char| c.is_whitespace() || "`\"'<>()[],".contains(c))
            .unwrap_or(rest.len());
        let path = PathBuf::from(rest[..end].trim_end_matches(['.', ':']));
        if !found.contains(&path) {
            found.push(path);
        }
    }
    found
}

/// The text of `path`: a file's, or every file's under a directory; nothing when absent.
fn text_under(path: &Path) -> String {
    if path.is_dir() {
        let mut text = String::new();
        for entry in std::fs::read_dir(path).expect("a directory") {
            text.push_str(&text_under(&entry.expect("an entry").path()));
            text.push('\n');
        }
        text
    } else {
        std::fs::read(path)
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or_default()
    }
}

/// One batch owns a commented ticket on the shared destination and on each private board, each
/// joined by a `rollup` relation to a related ticket on its board, every text distinctive:
/// `comments answer` launches once per group, and the arguments and standard input of each
/// launch, followed to every file and directory they and its feedback file name, hold its own
/// group's comment, ticket and related ticket and no other group's; every reply and ticket
/// change settles.
#[allow(
    clippy::too_many_lines,
    reason = "three boards' tickets related and commented, then each launch's inputs followed"
)]
pub fn each_private_boards_comments_are_answered_apart(runner: &dyn Runner) {
    let world = world(&format!(
        "{LAUNCH}relations:\n  - {{name: relates, from: root-cause, to: root-cause, cardinality: many-to-many, decided_by: agent, store: link, rollup: max}}\n"
    ));
    answering_agent(&world, Some(("Seen once.", "Seen once, and read again.")));
    let commented = [
        ("followups:f-one", "20261101T100000Z-1"),
        ("vault-a:va-one", "20261101T100100Z-1"),
        ("vault-b:vb-one", "20261101T100200Z-1"),
    ];
    for (item, _) in commented {
        let (board, id) = item.split_once(':').expect("a qualified id");
        let related = format!("{board}:{id}-related");
        distinctive(&world, item, "", None);
        distinctive(&world, &related, "related", None);
        // One board's link per write: the store writes a private board's items on their own.
        let linked = world
            .store()
            .add_links(&[EdgeWrite {
                from: related,
                to: item.to_owned(),
                link_type: "relates".to_owned(),
            }])
            .expect("the link lands");
        assert_eq!(linked[0].outcome, "written", "{linked:?}");
    }
    for (item, comment) in commented {
        let board = item.split_once(':').expect("a qualified id").0;
        world.comment_on(
            item,
            comment,
            "2026-11-01T10:00:00Z",
            &format!("Does {}comment still break on 2.3?", token(board)),
        );
    }

    let answered = world.json(runner, 0, &["comments", "answer"]);
    assert_eq!(
        answered["failed"].as_array().map_or(0, Vec::len),
        0,
        "{answered:#}"
    );
    assert_eq!(answered["unanswered"], json!([]), "{answered:#}");
    let settled = answered["settled"]["settled"].as_array().expect("settled");
    assert_eq!(settled.len(), 3, "one launch per group: {answered:#}");
    for one in settled {
        assert_eq!(one["batch"], FILED_BY);
        assert_eq!(one["verified"], 1, "{answered:#}");
        assert!(one["writes"].as_u64().expect("writes") >= 1, "{answered:#}");
    }

    let root = world.root.display().to_string();
    let calls: Vec<PathBuf> = std::fs::read_dir(world.root.join("calls"))
        .expect("each launch recorded its call")
        .map(|entry| entry.expect("an entry").path())
        .collect();
    assert_eq!(calls.len(), 3, "one call per group: {calls:?}");
    let mut seen = Vec::new();
    for call in calls {
        let args = std::fs::read_to_string(call.join("args")).expect("its arguments");
        let stdin = std::fs::read_to_string(call.join("stdin")).expect("its standard input");
        let feedback = PathBuf::from(args.lines().nth(1).expect("the feedback argument"));
        let stem = feedback
            .file_stem()
            .and_then(|stem| stem.to_str())
            .expect("a feedback stem");
        let board = match stem.rsplit_once('.').map(|(_, key)| key) {
            Some("private-vault-a") => "vault-a",
            Some("private-vault-b") => "vault-b",
            Some("shared") => DESTINATION,
            other => panic!("a feedback file of no group: {stem} ({other:?})"),
        };
        seen.push(board);
        let mut text = format!("{args}\n{stdin}\n");
        let mut named = named_paths(&text, &root);
        named.extend(named_paths(&text_under(&feedback), &root));
        named.sort();
        named.dedup();
        for path in &named {
            text.push_str(&text_under(path));
        }
        holds_none(&text, &foreign(board), &format!("{board}'s launch"));
        for own in ["comment", "", "related"] {
            let mark = format!("{}{own}", token(board));
            assert!(
                text.contains(&mark),
                "{board}'s launch holds its own `{mark}`: {named:?}"
            );
        }
    }
    seen.sort_unstable();
    assert_eq!(seen, [DESTINATION, "vault-a", "vault-b"]);
    for (item, _) in commented {
        let text = world.item_text(item);
        assert!(
            text.contains("Seen once, and read again."),
            "{item}'s ticket change settled: {text}"
        );
        let replies = world
            .comments_of(item)
            .into_iter()
            .filter(|body| body.contains("kind=\"reply\""))
            .count();
        assert_eq!(replies, 1, "{item}'s comment is answered once");
    }
}
