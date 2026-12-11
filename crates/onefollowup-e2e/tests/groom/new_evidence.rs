//! New evidence on a kept ticket: a `keep` verdict carrying `new_evidence` posts one comment,
//! its marker carrying the evidence's digest; a later pass with the same evidence posts none, and
//! one with changed evidence posts one more. Only a `keep` may carry new evidence.

use onefollowup::formats::groom::evidence_digest;
use serde_json::{Value, json};

use super::fix_check::{plan_md, refused_rules};
use super::world::{NAMESPACE, Runner, World, verdict};

const WIDGETS: &str = "github.com/example/widgets";

/// A `keep` on `id`, carrying `new_evidence` when given.
fn kept(id: &str, new_evidence: Option<&str>) -> Value {
    let mut line = verdict(id, "keep", "high", None, &["src/a.rs"], None);
    line["new_evidence"] = json!(new_evidence);
    line
}

/// One `--full` pass over `world` with `verdict`, checked and published: answers the batch.
fn pass(world: &World, runner: &dyn Runner, verdict: impl Fn(&str) -> Value) -> String {
    let prepared = world.json(runner, 0, &["groom", "prepare", "--full"]);
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    world.verdicts(&batch, verdict);
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    batch
}

/// The marker a new-evidence comment of `batch` carrying `evidence` ends in.
fn marker(batch: &str, evidence: &str) -> String {
    format!(
        "<!-- {NAMESPACE}:follow-up-comment run=\"{batch}\" kind=\"groom\" verdict=\"keep\" evidence=\"{}\" -->",
        evidence_digest(evidence)
    )
}

/// `new_evidence` on any verdict but `keep` is refused; a `keep` carrying it posts one comment
/// marked with its digest; the same evidence again, however spaced, posts none and plans none;
/// changed evidence posts one more.
#[allow(
    clippy::too_many_lines,
    reason = "a refusal, then three passes, each read back"
)]
pub fn new_evidence_on_a_kept_ticket_is_posted_once(runner: &dyn Runner) {
    let world = World::new();
    world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
    let fix = world.commit(WIDGETS, &[("src/a.rs", "a fixed\n")], "fix it");
    world.ticket(
        "t-keep",
        "widgets: the save drops the size",
        "backlog",
        &[WIDGETS],
        "Open.",
    );
    world.ticket(
        "t-other",
        "widgets: the load is slow",
        "backlog",
        &[WIDGETS],
        "Open.",
    );
    let first = "The nightly failed on it again: run 4182 saved 0x0.";

    // Only a `keep` may carry new evidence.
    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    for other in [
        verdict("t-other", "fixed", "high", Some(&fix), &["src/a.rs"], None),
        verdict("t-other", "unresolved", "low", None, &[], None),
    ] {
        world.verdicts(&batch, |id| {
            let mut line = if id == "t-other" {
                other.clone()
            } else {
                kept(id, None)
            };
            line["new_evidence"] = json!(first);
            line
        });
        let refused = world.json(runner, 2, &["groom", "check", "--batch", &batch]);
        assert_eq!(
            refused_rules(&refused),
            [(
                "new-evidence-keep-only".to_owned(),
                "followups:t-other".to_owned()
            )],
            "{refused:#}"
        );
    }
    world.verdicts(&batch, |id| kept(id, (id == "t-keep").then_some(first)));
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    let plan = plan_md(&world, &batch);
    let section = plan
        .split("## Post new evidence")
        .nth(1)
        .and_then(|rest| rest.split("\n## ").next())
        .expect("plan.md lists new evidence");
    assert!(
        section.contains("followups:t-keep") && section.contains(first),
        "{plan}"
    );
    world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    let comments = world.comments("t-keep");
    assert_eq!(comments.len(), 1, "{comments:#?}");
    assert!(comments[0].contains(first), "{}", comments[0]);
    assert!(
        comments[0].trim_end().ends_with(&marker(&batch, first)),
        "{}",
        comments[0]
    );
    assert_eq!(world.status("t-keep"), "backlog");
    assert!(world.comments("t-other").is_empty());

    // The same evidence again, differently spaced: nothing is planned or posted.
    std::thread::sleep(std::time::Duration::from_millis(5));
    let spaced = format!("  {first}\n");
    let prepared = world.json(runner, 0, &["groom", "prepare", "--full"]);
    let again = prepared["batch"].as_str().expect("a batch").to_owned();
    world.verdicts(&again, |id| {
        kept(id, (id == "t-keep").then_some(spaced.as_str()))
    });
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &again]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    assert!(
        checked["plan"]["kept"]
            .as_array()
            .expect("kept")
            .iter()
            .all(|one| one["new_evidence"].is_null()),
        "{checked:#}"
    );
    world.json(runner, 0, &["groom", "publish", "--batch", &again]);
    assert_eq!(world.comments("t-keep").len(), 1, "no second comment");

    // Changed evidence posts one more.
    std::thread::sleep(std::time::Duration::from_millis(5));
    let second = "Run 4190 saved 0x0 too, on the 2.4 build.";
    let third = pass(&world, runner, |id| {
        kept(id, (id == "t-keep").then_some(second))
    });
    let comments = world.comments("t-keep");
    assert_eq!(comments.len(), 2, "{comments:#?}");
    assert!(comments[1].contains(second), "{}", comments[1]);
    assert!(
        comments[1].trim_end().ends_with(&marker(&third, second)),
        "{}",
        comments[1]
    );
}
