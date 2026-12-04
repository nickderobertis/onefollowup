//! A batch's evidence comments published to a GitHub Projects board whose publish did not run
//! to its end — held by the quota governor and killed, killed after GitHub took a write and
//! before it answered, or refused by GitHub as a whole call — then carried on by `settle` and
//! the next `publish`. GitHub is the loopback of `loopback_github`, going wrong only at its
//! HTTP boundary; every step is the built binary.
//!
//! Each world's batch is prepared, staged and checked over a local-md `followups`, then its
//! store names `followups` as the GitHub board, as `host_governor` does.

use std::io::BufRead as _;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::journey::{HOOKED, hooks, inputs};
use crate::loopback_github::{Faults, LoopbackGitHub, Quota};
use crate::world::{World, answer, filed_body, filed_item};

const BATCH: &str = "nightly-2026-11-25";

/// A world whose batch has one evidence comment staged and checked on each of `items`, its
/// destination `followups` then the GitHub Projects board of `github`, its governor state in
/// `state_home`; `settled.log` records each run of its `batch_settled` hook.
fn staged(github: &LoopbackGitHub, items: &[&str], state_home: &Path) -> World {
    let mut world = World::new(&["followups"], HOOKED);
    hooks(&world);
    inputs(&world, &json!([]));
    let mut answers = Vec::new();
    let mut stage = Vec::new();
    for (at, item) in items.iter().enumerate() {
        let root_cause = format!("export-cause-{at}");
        let title = format!("the export dialog drops unicode titles, case {at}");
        world.item(
            "followups",
            item,
            &filed_item(
                &format!("widgets: {title}"),
                "nightly-2026-10-01",
                &root_cause,
                &json!({}),
                "medium",
            ),
            &filed_body(&format!("{title}.")),
        );
        let draft = world.draft(BATCH, &title, &["src/export.rs"], "café became caf.\n");
        stage.push((format!("followups:{item}"), root_cause.clone()));
        answers.push(answer(
            &draft,
            "root-cause",
            "filed",
            &[root_cause.as_str()],
            "Evidence.",
        ));
    }
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    for (item, root_cause) in &stage {
        world.ok(
            "agent",
            &[
                "ticket",
                "comment",
                "--batch",
                BATCH,
                "--item",
                item,
                "--root-cause",
                root_cause,
            ],
            "Host build-host-1: café exported as caf again.\n",
        );
    }
    world.answer(BATCH, &answers);
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    // The board this host filed the tickets on holds them.
    github.hold("resume-org", items);
    std::fs::write(
        world.root.join("onetaskgraph.yaml"),
        format!(
            "sources:\n  drafts:\n    plugin: local-md\n    config:\n      root: drafts-root\n  followups:\n    plugin: github-projects\n    config:\n      owner: resume-org\n      project_number: 7\n      endpoint: {}\n      token_env: LOOPBACK_TOKEN\n",
            github.endpoint()
        ),
    )
    .expect("the store");
    world.variables.extend(
        [
            // A loopback board's token: it reaches nothing but this test's server.
            ("LOOPBACK_TOKEN", "loopback"),
            ("XDG_STATE_HOME", &*state_home.display().to_string()),
            ("DBUS_SESSION_BUS_ADDRESS", "disabled:"),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned())),
    );
    world
}

fn ample() -> Quota {
    Quota {
        remaining: 5000,
        reset: chrono::Utc::now().timestamp() + 3600,
        charge: 0,
    }
}

/// Start `world`'s publish as a process of its own, standard error piped.
fn spawn_publish(world: &World) -> (Child, mpsc::Receiver<String>) {
    let mut child =
        crate::isolated::command(crate::isolated::binary(), &world.root, world.environment())
            .args(["publish", "--batch", BATCH])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the binary starts");
    let stderr = child.stderr.take().expect("its standard error");
    let (lines, read) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stderr)
            .lines()
            .map_while(Result::ok)
        {
            if lines.send(line).is_err() {
                return;
            }
        }
    });
    (child, read)
}

/// Kill `child` (started here, by its own handle) and wait for it.
fn kill(mut child: Child) {
    child.kill().expect("the publish is killed");
    child.wait().expect("it ends");
}

/// How many comments GitHub was asked to add, in all.
fn adds(github: &LoopbackGitHub) -> usize {
    github
        .received()
        .iter()
        .filter(|received| received.adds_comment())
        .map(|received| {
            if received.document.contains("comment0:addComment(") {
                (0..onetaskgraph_github_projects::COMMENT_BATCH)
                    .filter(|slot| received.variables[format!("send{slot}")] == true)
                    .count()
            } else {
                1
            }
        })
        .sum()
}

/// The batch state.
fn state(world: &World) -> Value {
    serde_json::from_str(
        &std::fs::read_to_string(world.work().join(format!("state/{BATCH}.json")))
            .expect("the batch state"),
    )
    .expect("JSON")
}

/// `settle` refused with its document, the batch left open for the next `publish`: no hook,
/// every working file and the open publish record kept, nothing pending. Answers the one
/// unresolved write's standing and the error output.
fn refused_settle(world: &World) -> (Value, String) {
    let (settled, stderr) = world.fails_printing(1, &["settle", "--batch", BATCH], "");
    assert_eq!(settled["needs_attention"], true, "{settled}");
    assert_eq!(
        settled["unresolved"].as_array().map(Vec::len),
        Some(1),
        "{settled}"
    );
    assert!(
        stderr.contains(&format!("onefollowup publish --batch {BATCH}")),
        "{stderr}"
    );
    assert!(!world.root.join("settled.log").exists(), "no hook ran");
    for kept in [
        format!("outbox/{BATCH}.json"),
        format!("tasks/{BATCH}/task.md"),
        format!("tasks/{BATCH}/existing-tickets.json"),
    ] {
        assert!(world.work().join(&kept).is_file(), "{kept} was retired");
    }
    let state = state(world);
    assert_eq!(
        state["publishes"].as_array().map(Vec::len),
        Some(1),
        "{state}"
    );
    assert_eq!(
        state["publishes"][0]["settled"], false,
        "the publish stays open"
    );
    assert!(
        !world.work().join("feedback/pending.json").exists(),
        "no pending entry marks the write resolved"
    );
    (settled["unresolved"][0].clone(), stderr)
}

/// `settle` closes the batch out, its hook run.
fn settled_clean(world: &mut World) {
    let settled = world.ok("settle", &["settle", "--batch", BATCH], "");
    assert!(settled.get("needs_attention").is_none(), "{settled}");
    assert!(settled.get("unresolved").is_none(), "{settled}");
    assert!(world.root.join("settled.log").is_file(), "the hook ran");
    assert_eq!(state(world)["publishes"][0]["settled"], true);
}

#[test]
fn a_publish_the_governor_held_and_a_kill_stopped_is_sent_whole_by_the_next() {
    let home = tempfile::tempdir().expect("a state home");
    // Under the floor (a fifth of 5,000): the governor holds every request until the reset.
    let github = LoopbackGitHub::start(Quota {
        remaining: 900,
        reset: chrono::Utc::now().timestamp() + 600,
        charge: 0,
    });
    let items = ["alpha-ticket", "beta-ticket"];
    let mut world = staged(&github, &items, home.path());

    let (child, lines) = spawn_publish(&world);
    let mut seen = Vec::new();
    loop {
        match lines.recv_timeout(Duration::from_secs(60)) {
            Ok(line) if line.contains("holding requests to followups on graphql") => break,
            Ok(line) => seen.push(line),
            Err(error) => {
                kill(child);
                panic!("the governor never held the publish ({error}): {seen:?}");
            }
        }
    }
    kill(child);
    assert_eq!(adds(&github), 0, "nothing was sent before the hold");
    assert!(world.receipts(BATCH).is_empty());

    // The window resets; a fresh process sends every one of the batch's writes, each once.
    github.set_quota(ample());
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(published["resumed"], 2, "{published}");
    let outcomes: Vec<&str> = published["outcomes"]
        .as_array()
        .expect("outcomes")
        .iter()
        .map(|one| one["outcome"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(outcomes, ["written", "written"], "{published}");
    assert_eq!(adds(&github), 2);
    for item in items {
        assert_eq!(
            github.comments_added(item).len(),
            1,
            "{item}'s comment once"
        );
    }
    settled_clean(&mut world);
    assert_eq!(adds(&github), 2, "settle wrote nothing");
}

#[test]
fn a_write_whose_answer_was_lost_is_unconfirmed_while_the_board_cannot_be_read_and_never_sent_twice()
 {
    let home = tempfile::tempdir().expect("a state home");
    let github = LoopbackGitHub::start(ample());
    let mut world = staged(&github, &["gamma-ticket"], home.path());

    // GitHub takes the comment and never answers; the publish is killed waiting.
    github.set_faults(Faults {
        stall_writes: true,
        ..Faults::default()
    });
    let (child, _lines) = spawn_publish(&world);
    let deadline = Instant::now() + Duration::from_secs(50);
    while github.comments_added("gamma-ticket").is_empty() {
        assert!(
            Instant::now() < deadline,
            "the comment never reached GitHub"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    kill(child);
    assert!(world.receipts(BATCH).is_empty(), "no answer was receipted");

    // GitHub refuses every read of the item: settle cannot tell, and refuses to close out.
    github.set_faults(Faults {
        refuse_reads: true,
        ..Faults::default()
    });
    let (unresolved, stderr) = refused_settle(&world);
    assert_eq!(unresolved["standing"], "unconfirmed", "{unresolved}");
    assert_eq!(unresolved["item"], "followups:gamma-ticket", "{unresolved}");
    assert!(
        stderr.contains("the comment on followups:gamma-ticket (unconfirmed"),
        "{stderr}"
    );
    // Nor will publish send what it cannot tell has landed.
    let refused = world.fails(1, &["publish", "--batch", BATCH], "");
    assert!(
        refused.contains("could not tell whether")
            && refused.contains("the comment on followups:gamma-ticket"),
        "{refused}"
    );
    assert_eq!(adds(&github), 1, "nothing was sent again");

    // GitHub answers reads again: the comment is found, so nothing is sent.
    github.set_faults(Faults::default());
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(published["outcomes"], json!([]), "{published}");
    settled_clean(&mut world);
    assert_eq!(github.comments_added("gamma-ticket").len(), 1);
    assert_eq!(adds(&github), 1, "the comment was added exactly once");
}

#[test]
fn a_write_the_board_refused_as_a_whole_call_keeps_the_batch_open_until_a_publish_lands_it() {
    let home = tempfile::tempdir().expect("a state home");
    let github = LoopbackGitHub::start(ample());
    let mut world = staged(&github, &["delta-ticket"], home.path());

    github.set_faults(Faults {
        refuse_writes: true,
        ..Faults::default()
    });
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(
        published["outcomes"][0]["outcome"], "store-refused",
        "{published}"
    );
    assert!(github.comments_added("delta-ticket").is_empty());

    let (unresolved, stderr) = refused_settle(&world);
    assert_eq!(unresolved["standing"], "store-refused", "{unresolved}");
    assert!(
        stderr.contains("the comment on followups:delta-ticket (store-refused"),
        "{stderr}"
    );

    github.set_faults(Faults::default());
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(published["resumed"], 1, "{published}");
    assert_eq!(
        published["outcomes"][0]["outcome"], "written",
        "{published}"
    );
    settled_clean(&mut world);
    assert_eq!(github.comments_added("delta-ticket").len(), 1, "added once");
}
