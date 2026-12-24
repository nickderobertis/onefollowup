//! What an unsound batch's `check` tells whoever ran it: exit 1, the document on stdout, and on
//! stderr every problem, ending with the line that survives where only a failed command's last
//! bytes are shown.

use serde_json::{Value, json};

use crate::world::{World, answer};

const BATCH: &str = "nightly-2026-12-24";

/// `check`'s problems, each as the line stderr names it on.
fn problem_lines(printed: &Value) -> Vec<String> {
    printed["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .map(|one| {
            format!(
                "- {}: {}",
                one["subject"].as_str().expect("a subject"),
                one["message"].as_str().expect("a message")
            )
        })
        .collect()
}

#[test]
fn an_unsound_batch_fails_check_naming_what_stands_until_every_input_is_answered() {
    let mut world = World::new(&["followups"], "host_label: build-host-1\n");
    let drafts: Vec<String> = ["the font resets", "the theme resets", "the zoom resets"]
        .iter()
        .map(|title| world.draft(BATCH, title, &["src/view.rs"], "Seen.\n"))
        .collect();
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let sound = |draft: &String| {
        answer(
            draft,
            "root-cause",
            "not-reproducible",
            &[],
            "It does not hold at the basis.",
        )
    };

    for (answered, stand) in [(0, "3 problems stand"), (2, "1 problem stands")] {
        let entries: Vec<Value> = drafts[..answered].iter().map(sound).collect();
        world.answer(BATCH, &entries);
        let (printed, stderr) = world.fails_printing(1, &["check", "--batch", BATCH], "");
        let unanswered: Vec<Value> = drafts[answered..]
            .iter()
            .map(|draft| {
                json!({
                    "subject": draft,
                    "message": "the input has no disposition; give it exactly one",
                })
            })
            .collect();
        assert_eq!(
            printed,
            json!({"schema_version": 1, "batch": BATCH, "sound": false, "problems": unanswered})
        );
        for line in problem_lines(&printed) {
            assert!(stderr.lines().any(|said| said == line), "{line}: {stderr}");
        }
        assert_eq!(
            stderr.lines().last(),
            Some(
                format!(
                    "batch `{BATCH}` is not sound: {stand}; `onefollowup check --batch {BATCH}` must pass"
                )
                .as_str()
            ),
            "{stderr}"
        );
    }

    world.answer(BATCH, &drafts.iter().map(sound).collect::<Vec<_>>());
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(
        checked,
        json!({"schema_version": 1, "batch": BATCH, "sound": true, "problems": []})
    );
}
