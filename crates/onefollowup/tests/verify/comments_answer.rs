//! `comments answer`: the comment pass in one verb. Two batches' tickets carry a person's
//! comment each; `comments.launch_command` is a scratch `answer-batch` script that records its
//! arguments and, playing the answering agent, posts the reply its batch's feedback file shapes
//! and writes the account. Both batches succeeding settle as `comments settle` does; one
//! failing is not settled while the other is, its comment named unanswered and the watermark
//! held at it, and a re-run lists it again and settles; `--dry-run` prints what `comments
//! gather --dry-run` prints and writes nothing; and a configuration without the key is refused
//! before anything is gathered.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Value, json};

use crate::answering::{
    DESTINATION, comment, file, item_path, item_text, pending, replies_to, watermark,
};
use crate::world::{World, filed_body, filed_item};

const A: &str = "nightly-2026-11-01";
const B: &str = "nightly-2026-11-02";
const C: &str = "nightly-2026-11-03";
/// A batch whose only record of its ticket is the board's: no receipt, state or ticket file.
const LEGACY: &str = "nightly-2026-09-01";

/// The configuration naming the scratch script, each placeholder its own argument.
pub const CONFIG: &str = "host_label: build-host-1\ncomments:\n  launch_command: [answer-batch, '{batch}', '{feedback}', '{snapshot}']\n";

/// One call the script recorded: its batch, feedback file and snapshot, and whether the
/// feedback file was there when it ran.
#[derive(Debug, PartialEq, Eq)]
struct Call {
    batch: String,
    feedback: String,
    snapshot: String,
    feedback_present: bool,
}

/// A world configured by `config`, with `answer-batch` on its `PATH`, and one ticket each of
/// `A` and `B` carrying one person's comment: `(world, [(item, comment id)])`.
pub fn answering_world(config: &str) -> (World, Vec<(String, String)>) {
    filed_and_commented(scripted(config))
}

/// A world configured by `config`, with `answer-batch` on its `PATH` and nothing filed.
fn scripted(config: &str) -> World {
    let world = World::new(&[DESTINATION], config);
    let root = world.shell_root();
    // The answering agent, as a shell script: it records the call, fails where `fail-<batch>`
    // exists, and otherwise answers the one comment its feedback file quotes as that file says
    // — writing the account but posting no reply where `noreply-<batch>` exists.
    world.script(
        "answer-batch",
        &format!(
            r#"present=absent; [ -f "$2" ] && present=present
printf '%s\t%s\t%s\t%s\n' "$1" "$2" "$3" "$present" >> {root}/calls.log
if [ -f "{root}/fail-$1" ]; then echo "the answering dispatch of $1 failed" >&2; exit 3; fi
noreply=; [ -f "{root}/noreply-$1" ] && noreply=yes
issue=$(sed -n 's/^<!-- orchestrator:follow-up-quoted issue="\([^"]*\)".*/\1/p' "$2" | head -n 1)
id=$(sed -n 's/^<!-- orchestrator:follow-up-quoted issue="[^"]*" comment="\([^"]*\)".*/\1/p' "$2" | head -n 1)
opening=$(sed -n 's/^- Reply opening: `\(.*\)`$/\1/p' "$2" | head -n 1)
marker=$(sed -n 's/^- Marker if it does not: `\(.*\)`$/\1/p' "$2" | head -n 1)
at=$(date -u +%Y-%m-%dT%H:%M:%SZ)
stem=$(basename "$2" .md)
[ -n "$noreply" ] || printf '\n<!-- onetaskgraph:comment id="%s-reply-%s" author="follow-up-agent" created_at="%s" updated_at="%s" -->\n### follow-up-agent — %s\n\n%s\n\nThe ticket stands as written.\n\n%s\n\n<!-- /onetaskgraph:comment -->\n' "$id" "$stem" "$at" "$at" "$at" "$opening" "$marker" >> "{root}/{DESTINATION}-root/tasks/${{issue#*:}}.md"
printf '{{"schema": 3, "run": "%s", "feedback": "%s.md", "responses": [{{"comment": "%s", "issue": "%s", "action": "Read the ticket against the comment.", "reply": "%s-reply-%s", "reply_url": null, "reply_fallback": null, "verdict": "does-not-confirm"}}]}}\n' "$1" "$stem" "$id" "$issue" "$id" "$stem" > "$(dirname "$2")/$stem.responses.json""#
        ),
    );
    world
}

/// `world` with one ticket each of `A` and `B` filed, each carrying one person's comment.
fn filed_and_commented(mut world: World) -> (World, Vec<(String, String)>) {
    let a = file(&mut world, A, &["layout-save-reads-size-twice"]);
    let b = file(&mut world, B, &["export-drops-unicode"]);
    let commented = vec![
        (a[0].clone(), "20261101T100000Z-1".to_owned()),
        (b[0].clone(), "20261101T102000Z-1".to_owned()),
    ];
    comment(
        &world,
        &commented[0].0,
        &commented[0].1,
        "alice",
        "2026-11-01T10:00:00Z",
        "Is this still happening after the 2.3 release?",
    );
    comment(
        &world,
        &commented[1].0,
        &commented[1].1,
        "carol",
        "2026-11-01T10:20:00Z",
        "Does this drop every non-ASCII character, or only emoji?",
    );
    world.reset_phases();
    (world, commented)
}

/// Every call the script recorded, in order.
fn calls(root: &Path) -> Vec<Call> {
    std::fs::read_to_string(root.join("calls.log"))
        .unwrap_or_default()
        .lines()
        .map(|line| {
            let parts: Vec<&str> = line.split('\t').collect();
            assert_eq!(parts.len(), 4, "{line}");
            Call {
                batch: parts[0].to_owned(),
                feedback: parts[1].to_owned(),
                snapshot: parts[2].to_owned(),
                feedback_present: parts[3] == "present",
            }
        })
        .collect()
}

/// The batches a snapshot selected comments for, in the order `comments launches` plans them.
fn launch_order(snapshot: &str) -> Vec<String> {
    let record: Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{snapshot}/snapshot.json")).expect("the record"),
    )
    .expect("JSON");
    record["selection"]
        .as_object()
        .expect("a selection")
        .keys()
        .cloned()
        .collect()
}

/// The snapshot directories gathered so far.
fn snapshots(world: &World) -> usize {
    std::fs::read_dir(world.work().join("feedback/.snapshots"))
        .map(|entries| entries.filter_map(Result::ok).count())
        .unwrap_or(0)
}

#[test]
fn every_batch_answering_settles_the_pass_as_comments_settle_does() {
    let (mut world, commented) = answering_world(CONFIG);

    let answered = world.ok("answer", &["comments", "answer"], "");
    let snapshot = answered["snapshot"]
        .as_str()
        .expect("a snapshot")
        .to_owned();
    let order = launch_order(&snapshot);
    assert_eq!(order.len(), 2, "both batches were selected: {answered}");
    let recorded = calls(&world.root);
    let expected: Vec<Call> = order
        .iter()
        .map(|batch| Call {
            batch: batch.clone(),
            feedback: world
                .work()
                .join("feedback")
                .join(batch)
                .join(format!(
                    "{}.md",
                    Path::new(&snapshot)
                        .file_name()
                        .expect("a stamp")
                        .to_string_lossy()
                ))
                .display()
                .to_string(),
            snapshot: snapshot.clone(),
            feedback_present: true,
        })
        .collect();
    assert_eq!(
        recorded, expected,
        "once per batch, in launch order, each with its own placeholders and feedback file"
    );
    let launches: Vec<(&str, &str, i64)> = answered["launches"]
        .as_array()
        .expect("launches")
        .iter()
        .map(|one| {
            (
                one["batch"].as_str().expect("a batch"),
                one["feedback"].as_str().expect("a feedback file"),
                one["exit"].as_i64().expect("an exit"),
            )
        })
        .collect();
    assert_eq!(
        launches,
        expected
            .iter()
            .map(|call| (call.batch.as_str(), call.feedback.as_str(), 0))
            .collect::<Vec<_>>(),
        "{answered}"
    );

    let settled = &answered["settled"];
    assert_eq!(settled["snapshot"], snapshot.as_str(), "{answered}");
    let verified: Vec<(&str, i64)> = settled["settled"]
        .as_array()
        .expect("settled")
        .iter()
        .map(|one| {
            (
                one["batch"].as_str().expect("a batch"),
                one["verified"].as_i64().unwrap_or(0),
            )
        })
        .collect();
    assert_eq!(verified, [(A, 1), (B, 1)], "{answered}");
    assert_eq!(settled["needs_attention"], Value::Null, "{answered}");
    assert!(pending(&world).is_empty());
    for (item, id) in &commented {
        assert_eq!(replies_to(&world, item, id), 1, "{id} has one reply");
    }
    let moved = watermark(&world, DESTINATION).expect("the watermark moved");
    assert_eq!(settled["watermark"], moved["since"], "{answered}");
    let operations: Vec<&str> = answered["store_operations"]
        .as_array()
        .expect("operations")
        .iter()
        .filter(|one| one["destination"] == true)
        .map(|one| one["op"].as_str().expect("an op"))
        .collect();
    assert_eq!(
        operations.first(),
        Some(&"list"),
        "the gathering's listings, then the settle's: {answered}"
    );
    assert!(operations.contains(&"read"), "{answered}");

    // The next pass finds nothing to answer: its empty launch list runs nothing and settles.
    let again = world.ok("answer", &["comments", "answer"], "");
    assert_eq!(again["launches"], serde_json::json!([]), "{again}");
    assert_eq!(calls(&world.root).len(), 2, "no batch was launched again");
}

#[test]
fn a_failed_batch_settles_nothing_and_a_re_run_gathers_afresh() {
    let (mut world, commented) = answering_world(CONFIG);
    std::fs::write(world.root.join(format!("fail-{B}")), "").expect("the failure");

    let (printed, refused) = world.fails_printing(1, &["comments", "answer"], "");
    let recorded = calls(&world.root);
    assert_eq!(recorded.len(), 2, "the other batch's command still ran");
    assert_eq!(
        printed["snapshot"],
        recorded[0].snapshot.as_str(),
        "the answer names the snapshot the commands were given: {printed}"
    );
    let statuses: Vec<(&str, &str, i64)> = printed["launches"]
        .as_array()
        .expect("launches")
        .iter()
        .map(|one| {
            (
                one["batch"].as_str().expect("a batch"),
                one["feedback"].as_str().expect("a feedback file"),
                one["exit"].as_i64().expect("an exit"),
            )
        })
        .collect();
    assert_eq!(
        statuses,
        recorded
            .iter()
            .map(|call| (
                call.batch.as_str(),
                call.feedback.as_str(),
                if call.batch == B { 3 } else { 0 }
            ))
            .collect::<Vec<_>>(),
        "every batch's exit status, in launch order: {printed}"
    );
    assert_eq!(printed["failed"], serde_json::json!([B]), "{printed}");
    let settled = &printed["settled"]["settled"];
    assert_eq!(
        settled[0]["batch"], A,
        "the batch that answered is settled: {printed}"
    );
    assert_eq!(settled[0]["verified"], 1, "{printed}");
    assert_eq!(
        settled.as_array().map(Vec::len),
        Some(1),
        "the failed batch is not: {printed}"
    );
    let unanswered = printed["unanswered"].as_array().expect("unanswered");
    assert_eq!(unanswered.len(), 1, "{printed}");
    assert_eq!(
        unanswered[0]["comment"],
        commented[1].1.as_str(),
        "{printed}"
    );
    assert_eq!(unanswered[0]["last_changed"], "2026-11-01T10:20:00Z");
    assert!(
        unanswered[0]["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains(&format!(
                "batch `{B}`'s answering command failed (exit 3: the answering dispatch of {B} failed)"
            ))),
        "{printed}"
    );
    assert!(
        refused.contains(&format!("unanswered: comment {}", commented[1].1)),
        "{refused}"
    );
    assert!(
        !refused.contains(&format!("`{A}`")),
        "only the failed batch is named: {refused}"
    );
    assert_eq!(
        watermark(&world, DESTINATION).expect("a watermark")["since"],
        "2026-11-01T10:20:00Z",
        "the watermark holds at the unanswered comment"
    );
    assert!(pending(&world).is_empty(), "nothing was pended");

    // The re-run lists B's comment again and answers it; A's is behind the watermark.
    std::fs::remove_file(world.root.join(format!("fail-{B}"))).expect("the fix");
    let answered = world.ok("answer", &["comments", "answer"], "");
    let relaunched: Vec<String> = calls(&world.root)[2..]
        .iter()
        .map(|call| call.batch.clone())
        .collect();
    assert_eq!(relaunched, [B], "{answered}");
    assert_ne!(
        answered["snapshot"],
        calls(&world.root)[0].snapshot.as_str(),
        "a fresh snapshot"
    );
    for (item, id) in &commented {
        assert_eq!(replies_to(&world, item, id), 1, "{id} has one reply");
    }
    let moved = watermark(&world, DESTINATION).expect("the watermark moved");
    assert_eq!(
        answered["settled"]["watermark"], moved["since"],
        "{answered}"
    );
}

#[test]
fn a_command_that_cannot_start_fails_its_batch_with_no_exit_and_names_its_comments() {
    let (world, _) = answering_world(
        "host_label: build-host-1\ncomments:\n  launch_command: [/nonexistent/answer-batch, '{batch}']\n",
    );
    let (printed, refused) = world.fails_printing(1, &["comments", "answer"], "");
    let launches = printed["launches"].as_array().expect("launches");
    assert_eq!(launches.len(), 2, "every batch was tried: {printed}");
    for launch in launches {
        assert_eq!(launch["exit"], Value::Null, "{printed}");
        assert!(
            launch["error"]
                .as_str()
                .is_some_and(|error| error.contains("could not be started")),
            "{printed}"
        );
    }
    assert_eq!(printed["failed"], serde_json::json!([A, B]), "{printed}");
    assert_eq!(
        printed["settled"]["settled"],
        serde_json::json!([]),
        "{printed}"
    );
    assert_eq!(
        printed["unanswered"].as_array().map(Vec::len),
        Some(2),
        "{printed}"
    );
    assert!(refused.contains(&format!("`{A}`")) && refused.contains(&format!("`{B}`")));
    assert_eq!(
        watermark(&world, DESTINATION).expect("a watermark")["since"],
        "2026-11-01T10:00:00Z",
        "the watermark holds at the earliest unanswered comment"
    );
}

#[test]
fn a_dry_run_prints_what_comments_gather_dry_run_prints_and_writes_nothing() {
    let (mut world, _) = answering_world(CONFIG);
    let answered = world.ok("answer", &["comments", "answer", "--dry-run"], "");
    assert_eq!(snapshots(&world), 0, "the dry run wrote no snapshot");
    assert_eq!(answered["snapshot"], Value::Null, "{answered}");
    let gathered = world.ok("gather", &["comments", "gather", "--dry-run"], "");
    // The gathering's dry run writes its launchable snapshot; the answer's prints the same.
    let theirs = gathered["snapshot"].as_str().expect("a snapshot");
    assert!(Path::new(theirs).join("snapshot.json").is_file());
    // Each document but where it was written and what it spent.
    let compared = |document: &Value| {
        let mut document = document.clone();
        if let Some(object) = document.as_object_mut() {
            for key in [
                "snapshot",
                "launch_command",
                "store_operations",
                "quota_reads",
                "governor",
            ] {
                object.remove(key);
            }
        }
        document
    };
    assert_eq!(compared(&answered), compared(&gathered), "{answered}");
    assert_eq!(answered["dry_run"], true, "{answered}");
    assert!(calls(&world.root).is_empty(), "nothing was launched");
    assert!(
        watermark(&world, DESTINATION).is_none(),
        "nothing was settled"
    );
}

#[test]
fn without_a_launch_command_it_is_refused_before_anything_is_gathered() {
    let (world, _) = answering_world("host_label: build-host-1\n");
    for args in [
        &["comments", "answer"][..],
        &["comments", "answer", "--dry-run"],
    ] {
        let refused = world.fails(2, args, "");
        assert!(
            refused.contains("`comments.launch_command` is not configured"),
            "{refused}"
        );
        assert!(refused.contains("nothing was gathered"), "{refused}");
    }
    assert_eq!(snapshots(&world), 0, "no snapshot was taken");
    assert!(calls(&world.root).is_empty());
}

/// A ticket on the destination whose record names this host and `batch` as its owning run, and
/// nothing on this host recording it — filed before onefollowup kept local records, or from
/// another clone: its qualified id.
fn board_only_ticket(world: &World, id: &str, batch: &str, cause: &str) -> String {
    world.item(
        DESTINATION,
        id,
        &filed_item(
            &format!("widgets: the {} fails", cause.replace('-', " ")),
            batch,
            cause,
            &json!({}),
            "medium",
        ),
        &filed_body(cause),
    );
    format!("{DESTINATION}:{id}")
}

/// Every unanswered comment `printed` names, by its id, with its reason.
fn unanswered(printed: &Value) -> BTreeMap<String, String> {
    printed["unanswered"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|one| {
            (
                one["comment"].as_str().unwrap_or_default().to_owned(),
                one["reason"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

/// The destination's watermark, as stored.
fn since(world: &World) -> String {
    watermark(world, DESTINATION).expect("a watermark")["since"]
        .as_str()
        .expect("an instant")
        .to_owned()
}

/// Store `since` as the destination's watermark, as an earlier pass left it.
fn store_watermark(world: &World, since: &str) {
    let path = world
        .work()
        .join(format!("feedback/.watermark-{DESTINATION}.json"));
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
    std::fs::write(
        path,
        format!(
            "{{\n  \"schema\": 1,\n  \"board\": \"{DESTINATION}\",\n  \"since\": \"{since}\",\n  \"queried_at\": \"{since}\"\n}}\n"
        ),
    )
    .expect("the watermark");
}

/// Every file and directory under `root`, each file with its bytes.
fn tree(root: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    let mut open = vec![root.to_path_buf()];
    while let Some(directory) = open.pop() {
        for entry in std::fs::read_dir(&directory)
            .expect("a directory")
            .flatten()
        {
            let path = entry.path();
            let name = path.display().to_string();
            if path.is_dir() {
                found.insert(name, None);
                open.push(path);
            } else {
                found.insert(name, std::fs::read(&path).ok());
            }
        }
    }
    found
}

#[test]
fn a_ticket_only_the_board_records_is_answered_from_its_listed_record() {
    let mut world = scripted(CONFIG);
    let item = board_only_ticket(&world, "board-only", LEGACY, "legacy-cause");
    comment(
        &world,
        &item,
        "20261101T100000Z-1",
        "alice",
        "2026-11-01T10:00:00Z",
        "Does this still fail on 2.3?",
    );
    assert!(
        !world.work().join(format!("tasks/{LEGACY}")).exists()
            && !world
                .work()
                .join(format!("receipts/{LEGACY}.jsonl"))
                .exists(),
        "nothing on this host records the batch"
    );

    let answered = world.ok("answer", &["comments", "answer"], "");
    assert!(unanswered(&answered).is_empty(), "{answered}");
    assert_eq!(
        answered["failed"].as_array().map_or(0, Vec::len),
        0,
        "{answered}"
    );
    let settled = &answered["settled"]["settled"];
    assert_eq!(settled[0]["batch"], LEGACY, "{answered}");
    assert_eq!(
        settled[0]["verified"], 1,
        "the reply was verified: {answered}"
    );
    assert_eq!(replies_to(&world, &item, "20261101T100000Z-1"), 1);
    let launched = calls(&world.root);
    assert_eq!(launched.len(), 1, "the record's owning run answered");
    assert_eq!(launched[0].batch, LEGACY);

    // The answering agent's ticket file and the snapshot's last-written file hold the listed
    // ticket: its title and its content.
    let tickets: Vec<String> =
        std::fs::read_dir(world.work().join(format!("tasks/{LEGACY}/tickets")))
            .expect("the batch's tickets")
            .flatten()
            .map(|entry| std::fs::read_to_string(entry.path()).expect("a ticket"))
            .collect();
    assert_eq!(tickets.len(), 1, "{tickets:?}");
    for text in [
        &tickets[0],
        &std::fs::read_dir(
            Path::new(answered["snapshot"].as_str().expect("a snapshot")).join("last-written"),
        )
        .expect("last-written")
        .flatten()
        .map(|entry| std::fs::read_to_string(entry.path()).expect("a file"))
        .collect::<String>(),
    ] {
        assert!(text.contains("widgets: the legacy cause fails"), "{text}");
        assert!(text.contains("## Root cause\n\nlegacy-cause"), "{text}");
    }
    assert!(
        tickets[0].contains("\"root_cause\":\"legacy-cause\""),
        "{}",
        tickets[0]
    );
}

#[test]
fn every_comment_no_verified_reply_answers_is_named_and_listed_again() {
    let (mut world, commented) = answering_world(CONFIG);
    let c = file(&mut world, C, &["toolbar-flickers"]);
    comment(
        &world,
        &c[0],
        "20261101T101000Z-1",
        "erin",
        "2026-11-01T10:10:00Z",
        "Which toolbar?",
    );
    let unowned = board_only_ticket(&world, "unowned", "not a batch!", "unowned-cause");
    comment(
        &world,
        &unowned,
        "20261101T100500Z-1",
        "frank",
        "2026-11-01T10:05:00Z",
        "Who owns this?",
    );
    // Neither a bot's comment nor one carrying a onefollowup marker is ever reported.
    let a = &commented[0].0;
    comment(
        &world,
        a,
        "20261101T103000Z-1",
        "renovate[bot]",
        "2026-11-01T10:30:00Z",
        "Bumped a dependency.",
    );
    comment(
        &world,
        a,
        "20261101T104000Z-1",
        "dave",
        "2026-11-01T10:40:00Z",
        "Additional evidence.\n\n<!-- orchestrator:follow-up-comment run=\"nightly-2026-10-01\" root_cause=\"elsewhere\" -->",
    );
    std::fs::write(world.root.join(format!("fail-{B}")), "").expect("B fails");
    std::fs::write(world.root.join(format!("noreply-{C}")), "").expect("C posts no reply");

    let (printed, refused) = world.fails_printing(1, &["comments", "answer"], "");
    let named = unanswered(&printed);
    assert_eq!(
        named.keys().cloned().collect::<Vec<_>>(),
        [
            "20261101T100500Z-1",
            "20261101T101000Z-1",
            "20261101T102000Z-1"
        ],
        "the gathering's exclusion, the failed launch and the unverified reply: {printed}"
    );
    assert!(
        named["20261101T100500Z-1"].contains("batch_id_pattern"),
        "{named:?}"
    );
    assert!(
        named["20261101T102000Z-1"].contains("answering command failed"),
        "{named:?}"
    );
    assert!(!named["20261101T101000Z-1"].is_empty(), "{named:?}");
    for id in named.keys() {
        assert!(
            refused.contains(&format!("unanswered: comment {id}")),
            "{refused}"
        );
    }
    assert_eq!(replies_to(&world, a, &commented[0].1), 1, "A answered");
    assert_eq!(
        since(&world),
        "2026-11-01T10:05:00Z",
        "held at the earliest unanswered"
    );

    // The next pass lists each again — the one changed at the stored watermark too — and
    // answers all but the one no batch owns.
    std::fs::remove_file(world.root.join(format!("fail-{B}"))).expect("B fixed");
    std::fs::remove_file(world.root.join(format!("noreply-{C}"))).expect("C fixed");
    let (again, _) = world.fails_printing(1, &["comments", "answer"], "");
    assert_eq!(
        unanswered(&again).keys().cloned().collect::<Vec<_>>(),
        ["20261101T100500Z-1"],
        "{again}"
    );
    assert_eq!(replies_to(&world, &commented[1].0, &commented[1].1), 1);
    assert_eq!(replies_to(&world, &c[0], "20261101T101000Z-1"), 1);
    assert_eq!(
        replies_to(&world, a, &commented[0].1),
        1,
        "A is not answered twice"
    );
    assert_eq!(since(&world), "2026-11-01T10:05:00Z");
}

#[test]
fn an_edited_comment_is_answered_again_and_holds_the_watermark_at_its_whole_second() {
    let (mut world, commented) = answering_world(CONFIG);
    world.ok("answer", &["comments", "answer"], "");
    let first = since(&world);
    let stored = chrono::DateTime::parse_from_rfc3339(&first).expect("an instant");
    // A person edits A's answered comment, its last change at a fractional second past the
    // stored watermark; the next pass runs once that instant is behind the listing.
    let edited = stored + chrono::TimeDelta::milliseconds(1750);
    let spelled = edited.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();
    while chrono::Utc::now() < edited + chrono::TimeDelta::seconds(1) {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let (a, id) = &commented[0];
    let path = item_path(&world, a);
    let text = std::fs::read_to_string(&path).expect("the item");
    let text = text
        .replace(
            &format!("id=\"{id}\" author=\"alice\" created_at=\"2026-11-01T10:00:00Z\" updated_at=\"2026-11-01T10:00:00Z\""),
            &format!("id=\"{id}\" author=\"alice\" created_at=\"2026-11-01T10:00:00Z\" updated_at=\"{spelled}\""),
        )
        .replace(
            "Is this still happening after the 2.3 release?",
            "Is this still happening after the 2.4 release?",
        );
    std::fs::write(&path, text).expect("edited");
    std::fs::write(world.root.join(format!("fail-{A}")), "").expect("A fails");

    let (printed, _) = world.fails_printing(1, &["comments", "answer"], "");
    let named = unanswered(&printed);
    assert_eq!(named.keys().collect::<Vec<_>>(), [id], "{printed}");
    let whole = edited.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    assert_eq!(
        since(&world),
        whole,
        "rounded down to its whole second, so it is relisted"
    );
    assert!(whole.as_str() > first.as_str(), "{whole} after {first}");

    std::fs::remove_file(world.root.join(format!("fail-{A}"))).expect("A fixed");
    let answered = world.ok("answer", &["comments", "answer"], "");
    assert!(unanswered(&answered).is_empty(), "{answered}");
    assert_eq!(replies_to(&world, a, id), 2, "the edited text was answered");
    assert!(item_text(&world, a).contains("2.4 release"));
}

#[test]
fn since_answers_comments_behind_the_watermark_and_a_failure_moves_it_back() {
    let (mut world, commented) = answering_world(CONFIG);
    store_watermark(&world, "2026-11-01T10:30:00Z");
    for args in [
        &[
            "comments",
            "gather",
            "--since",
            "2026-11-01T00:00:00Z",
            "--item",
            &commented[0].0,
        ][..],
        &[
            "comments",
            "gather",
            "--since",
            "2026-11-01T00:00:00Z",
            "--batch",
            A,
        ],
    ] {
        let refused = world.fails(2, args, "");
        assert!(
            refused.contains("give `--since` without `--item` or `--batch`"),
            "{refused}"
        );
    }
    let refused = world.fails(2, &["comments", "gather", "--since", "yesterday"], "");
    assert!(
        refused.contains("`yesterday` is not an RFC 3339 instant"),
        "{refused}"
    );
    let refused = world.fails(2, &["comments", "gather", "--item", "elsewhere:7"], "");
    assert!(
        refused.contains("`elsewhere:7` is on no destination this host's configuration names"),
        "{refused}"
    );
    assert_eq!(snapshots(&world), 0, "nothing was gathered");

    // Both comments sit behind the watermark; `--since` answers them, and the watermark moves
    // no earlier than it stood.
    let answered = world.ok(
        "answer",
        &["comments", "answer", "--since", "2026-11-01T00:00:00Z"],
        "",
    );
    assert!(unanswered(&answered).is_empty(), "{answered}");
    for (item, id) in &commented {
        assert_eq!(replies_to(&world, item, id), 1, "{id}");
    }
    assert!(
        since(&world).as_str() >= "2026-11-01T10:30:00Z",
        "{}",
        since(&world)
    );

    // A later comment behind the watermark whose batch fails moves it back to that comment.
    let (a, _) = &commented[0];
    comment(
        &world,
        a,
        "20261101T110000Z-1",
        "alice",
        "2026-11-01T11:00:00Z",
        "And on 2.4?",
    );
    std::fs::write(world.root.join(format!("fail-{A}")), "").expect("A fails");
    let (printed, _) = world.fails_printing(
        1,
        &["comments", "answer", "--since", "2026-11-01T10:50:00Z"],
        "",
    );
    assert_eq!(
        unanswered(&printed).keys().cloned().collect::<Vec<_>>(),
        ["20261101T110000Z-1"],
        "{printed}"
    );
    assert_eq!(since(&world), "2026-11-01T11:00:00Z");

    // The next ordinary pass lists it again and answers it.
    std::fs::remove_file(world.root.join(format!("fail-{A}"))).expect("A fixed");
    let answered = world.ok("answer", &["comments", "answer"], "");
    assert!(unanswered(&answered).is_empty(), "{answered}");
    assert_eq!(replies_to(&world, a, "20261101T110000Z-1"), 1);
}

#[test]
fn an_answer_dry_run_writes_no_file_and_names_what_a_pass_would_do() {
    let (mut world, commented) = answering_world(CONFIG);
    let temporary = world.root.join("tmp");
    std::fs::create_dir_all(&temporary).expect("a temporary directory");
    world
        .variables
        .push(("TMPDIR".to_owned(), temporary.display().to_string()));
    comment(
        &world,
        &commented[0].0,
        "20261101T103000Z-1",
        "renovate[bot]",
        "2026-11-01T10:30:00Z",
        "Bumped a dependency.",
    );
    let unowned = board_only_ticket(&world, "unowned", "not a batch!", "unowned-cause");
    comment(
        &world,
        &unowned,
        "20261101T100500Z-1",
        "frank",
        "2026-11-01T10:05:00Z",
        "Who owns this?",
    );

    let before = tree(&world.root);
    let printed = world.ok("answer", &["comments", "answer", "--dry-run"], "");
    assert_eq!(
        tree(&world.root),
        before,
        "no file, directory or temporary file changed"
    );
    assert_eq!(printed["snapshot"], Value::Null, "{printed}");
    assert!(calls(&world.root).is_empty(), "nothing was launched");
    for (batch, (item, id)) in [A, B].iter().zip(&commented) {
        let chosen = printed["selection"][batch]
            .as_array()
            .expect("a batch's selection");
        assert_eq!(chosen.len(), 1, "{printed}");
        assert_eq!(chosen[0]["item"], item.as_str(), "{printed}");
        assert_eq!(chosen[0]["comment"], id.as_str(), "{printed}");
    }
    // Each comment left out, with why: the bot's exempt, the unowned one unanswered too.
    let excluded: BTreeMap<String, String> = printed["excluded"]
        .as_array()
        .expect("excluded")
        .iter()
        .map(|one| {
            (
                one["comment"].as_str().unwrap_or_default().to_owned(),
                one["reason"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    assert_eq!(excluded.len(), 2, "{printed}");
    assert_eq!(excluded["20261101T103000Z-1"], "bot author renovate[bot]");
    assert!(
        excluded["20261101T100500Z-1"].contains("batch_id_pattern"),
        "{printed}"
    );
    assert_eq!(
        unanswered(&printed).keys().cloned().collect::<Vec<_>>(),
        ["20261101T100500Z-1"],
        "{printed}"
    );
}
