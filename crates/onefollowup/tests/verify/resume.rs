//! A batch an earlier release (0.13.x–0.15.1) settled with writes it never sent, recovered by
//! the ordinary pass — through a destination read that fails part way. (`crates/onefollowup-e2e`
//! builds the same shape from a publish really stopped part way.)
//!
//! The fixture is a whole publish then taken back to the shape that release left a stopped
//! one in: no receipts, the publish marked settled, the working files retired, an `unknown`
//! entry in `pending.json` for each write its settle could not find. Of those, one copy and one
//! re-estimate are on the destination; one copy, the other re-estimate and both comments are
//! not. This release's own stop before any receipt — its record left open — is taken back to in
//! the same way, through a destination that cannot be read and a ticket changed since its check.

use serde_json::{Value, json};

use crate::journey::{HOOKED, comments, hooks, inputs, record};
use crate::world::{Ticket, World, answer, filed_body, filed_item};

const BATCH: &str = "nightly-2026-11-26";
const EXISTING: [(&str, &str, &str); 2] = [
    (
        "export-older",
        "export-dialog-drops-unicode",
        "the export dialog drops unicode titles",
    ),
    (
        "print-older",
        "print-preview-crops-margins",
        "the print preview crops its margins",
    ),
];
const NEW: [(&str, &str); 2] = [
    (
        "layout-save-reads-size-twice",
        "a layout save reads the window size twice",
    ),
    (
        "theme-resets-after-update",
        "the theme resets after an update",
    ),
];
const STALE: &str = "\"priority_estimate\":\"low\"";

fn json_file(world: &World, path: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(world.work().join(path)).expect(path))
        .expect("JSON")
}

fn card_of(world: &World, slug: &str) -> String {
    world
        .filed("followups")
        .into_iter()
        .find(|(_, text)| record(text)["root_cause"] == slug)
        .map(|(id, _)| id)
        .unwrap_or_else(|| panic!("{slug} is on the destination"))
}

fn evidence(world: &World, id: &str) -> usize {
    comments(&world.read_item("followups", id))
        .matches(&format!("follow-up-comment run=\"{BATCH}\""))
        .count()
}

/// The batch staged — a copy of each new ticket, a comment on and a re-estimate of each
/// existing item — and published whole.
fn published() -> World {
    let mut world = World::new(&["followups"], HOOKED);
    hooks(&world);
    inputs(&world, &json!([]));
    for (id, root_cause, title) in EXISTING {
        world.item(
            "followups",
            id,
            &filed_item(
                &format!("widgets: {title}"),
                "nightly-2026-10-01",
                root_cause,
                &json!({"priority_estimate": "low"}),
                "medium",
            ),
            &filed_body(&format!("{title}.")),
        );
    }
    let fresh: Vec<String> = NEW
        .iter()
        .map(|(_, title)| world.draft(BATCH, title, &["src/a.rs"], "Seen.\n"))
        .collect();
    let recurring: Vec<String> = EXISTING
        .iter()
        .map(|(_, _, title)| world.draft(BATCH, title, &["src/b.rs"], "Seen again.\n"))
        .collect();
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let mut answers = Vec::new();
    for ((slug, title), draft) in NEW.iter().zip(&fresh) {
        world.ticket(BATCH, &Ticket::new(slug, title, &[draft]));
        world.ok("agent", &["ticket", "copy", "--batch", BATCH, slug], "");
        answers.push(answer(draft, "root-cause", "filed", &[slug], "Verified."));
    }
    for ((id, root_cause, _), draft) in EXISTING.iter().zip(&recurring) {
        let item = format!("followups:{id}");
        world.ok(
            "agent",
            &[
                "ticket",
                "comment",
                "--batch",
                BATCH,
                "--item",
                &item,
                "--root-cause",
                root_cause,
            ],
            "Host build-host-1: seen again.\n",
        );
        world.ok(
            "agent",
            &["ticket", "re-estimate", "--batch", BATCH, &item],
            "",
        );
        answers.push(answer(
            draft,
            "root-cause",
            "filed",
            &[root_cause],
            "Evidence.",
        ));
    }
    world.answer(BATCH, &answers);
    world.ok("check", &["check", "--batch", BATCH], "");
    world.ok("publish", &["publish", "--batch", BATCH], "");
    world
}

/// Undo on the destination the copy of the ticket `slug`: its card gone, and its drafts-source
/// item holding no record of the copy.
fn unsend_copy(world: &World, state: &Value, slug: &str) {
    let missing = card_of(world, slug);
    std::fs::remove_file(
        world
            .root
            .join(format!("followups-root/tasks/{missing}.md")),
    )
    .expect("removed");
    let drafted = world.root.join(format!(
        "drafts-root/tasks/{}.md",
        state["tickets"][slug]
            .as_str()
            .and_then(|item| item.split_once(':'))
            .map(|(_, id)| id)
            .expect("its drafts-source item")
    ));
    let text = std::fs::read_to_string(&drafted).expect("the drafts-source item");
    let uncopied: String = text
        .lines()
        .filter(|line| {
            !line.starts_with("  \"onetaskgraph.copies\"")
                && !line.starts_with("  \"onetaskgraph.copy_locations\"")
        })
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(&drafted, uncopied).expect("written");
}

/// Take the published batch back to what the earlier release left; answers the landed copy's
/// card.
fn left_by_an_earlier_release(world: &World) -> String {
    let mut state = json_file(world, &format!("state/{BATCH}.json"));
    let receipts = world.work().join(format!("receipts/{BATCH}.jsonl"));
    std::fs::remove_file(&receipts).expect("the answers were never recorded");
    // Undo on the destination what never left: the second copy, the second re-estimate and
    // both comments.
    unsend_copy(world, &state, NEW[1].0);
    for (id, _, _) in EXISTING {
        let path = world.root.join(format!("followups-root/tasks/{id}.md"));
        let text = std::fs::read_to_string(&path).expect("the item");
        let kept = text
            .split("\n## Comments")
            .next()
            .unwrap_or_default()
            .to_owned();
        std::fs::write(&path, kept).expect("written");
    }
    let print = EXISTING[1].0;
    let text = world.read_item("followups", print);
    let reverted = text
        .replace("priority_estimate: medium", "priority_estimate: low")
        .replace("\"priority_estimate\":\"medium\"", STALE);
    assert_ne!(reverted, text, "{text}");
    std::fs::write(
        world.root.join(format!("followups-root/tasks/{print}.md")),
        reverted,
    )
    .expect("written");
    assert_eq!(
        record(&world.read_item("followups", print))["priority_estimate"],
        "low"
    );

    let path = world.work().join(format!("receipts/{BATCH}.jsonl"));
    let mut entries = Vec::new();
    for write in state["publishes"][0]["writes"].as_array().expect("writes") {
        let (item, kind, intended) = match write["op"].as_str().unwrap_or_default() {
            "copy" => {
                let ticket = write["ticket"].as_str().unwrap_or_default();
                let slug = ticket.rsplit('/').next().unwrap_or_default();
                (
                    state["tickets"][slug].clone(),
                    "ticket-copy",
                    json!({"ticket": ticket, "destination": write["destination"]}),
                )
            }
            "comment" => (
                write["item"].clone(),
                "comment",
                json!({"root_cause": write["root_cause"], "body": write["body"]}),
            ),
            "re-estimate" if write["item"] == format!("followups:{print}") => (
                write["item"].clone(),
                "priority",
                json!({"priority_estimate": write["priority_estimate"]}),
            ),
            _ => continue,
        };
        entries.push(json!({
            "snapshot": path.display().to_string(),
            "run": BATCH,
            "item": item,
            "write": kind,
            "state": "unknown",
            "snapshot_version": null,
            "seen_version": null,
            "intended": intended,
            "parts": [],
            "error": "the store's answer was not recorded, and reading the item back did not find the write",
            "recorded_at": "2026-11-26T09:30:00Z",
        }));
    }
    assert_eq!(entries.len(), 5);
    std::fs::create_dir_all(world.work().join("feedback")).expect("feedback");
    std::fs::write(
        world.work().join("feedback/pending.json"),
        serde_json::to_string_pretty(&json!({"schema": 1, "entries": entries})).expect("JSON"),
    )
    .expect("pending.json");
    state["publishes"][0]["settled"] = json!(true);
    state["checked"] = json!([]);
    std::fs::write(
        world.work().join(format!("state/{BATCH}.json")),
        serde_json::to_string_pretty(&state).expect("JSON"),
    )
    .expect("the state");
    for retired in [
        format!("outbox/{BATCH}.json"),
        format!("tasks/{BATCH}/task.md"),
        format!("tasks/{BATCH}/existing-tickets.json"),
    ] {
        std::fs::remove_file(world.work().join(retired)).expect("retired");
    }
    card_of(world, NEW[0].0)
}

fn unknown(world: &World) -> usize {
    json_file(world, "feedback/pending.json")["entries"]
        .as_array()
        .map_or(0, |entries| {
            entries
                .iter()
                .filter(|entry| entry["run"] == BATCH && entry["state"] == "unknown")
                .count()
        })
}

#[test]
fn a_batch_left_settled_with_writes_unsent_waits_out_a_failing_read_then_recovers_each_once() {
    let mut world = published();
    let landed = left_by_an_earlier_release(&world);

    let snapshotted = world.ok("snapshot", &["snapshot", "--batch", BATCH], "");
    assert_eq!(snapshotted["empty"], false, "{snapshotted}");
    let hooked = std::fs::read_to_string(world.root.join("preparing.log")).unwrap_or_default();
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    assert_eq!(
        std::fs::read_to_string(world.root.join("preparing.log")).unwrap_or_default(),
        hooked,
        "the pass is continued, not opened afresh"
    );
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");

    // A person's edit leaves the landed copy's file unreadable: no read of the destination can
    // say whether the copies landed, so publish sends nothing and settle closes out nothing.
    let path = world.root.join(format!("followups-root/tasks/{landed}.md"));
    let readable = std::fs::read_to_string(&path).expect("the landed copy");
    world.edit_item(
        "followups",
        &landed,
        "a layout save reads the window size twice",
        "a layout save reads the window size twice, a person's wording",
    );
    let refused = world.fails(1, &["publish", "--batch", BATCH], "");
    assert!(
        refused.contains("could not tell whether")
            && refused.contains(&format!("the copy of drafts:{BATCH}/tickets/{}", NEW[0].0)),
        "{refused}"
    );
    let (settled, stderr) = world.fails_printing(1, &["settle", "--batch", BATCH], "");
    let standings: Vec<&str> = settled["unresolved"]
        .as_array()
        .expect("unresolved")
        .iter()
        .filter(|one| one["op"] == "copy")
        .map(|one| one["standing"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(standings, ["unconfirmed", "unconfirmed"], "{settled}");
    assert!(stderr.contains("(unconfirmed: "), "{stderr}");
    assert_eq!(unknown(&world), 5, "nothing marks a write resolved");
    assert!(!world.root.join("settled.log").exists(), "no hook ran");

    // Readable again — the person's edit in place — publish sends exactly what never left.
    std::fs::write(
        &path,
        readable.replace(
            "a layout save reads the window size twice",
            "a layout save reads the window size twice, as a person reworded it",
        ),
    )
    .expect("edited");
    let edited = world.read_item("followups", &landed);
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(published["resumed"], 4, "{published}");
    let mut sent: Vec<(String, String)> = published["outcomes"]
        .as_array()
        .expect("outcomes")
        .iter()
        .map(|one| {
            (
                one["op"].as_str().unwrap_or_default().to_owned(),
                one["outcome"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    sent.sort();
    assert_eq!(
        sent,
        [
            ("comment".to_owned(), "written".to_owned()),
            ("comment".to_owned(), "written".to_owned()),
            ("copy".to_owned(), "created".to_owned()),
            ("re-estimate".to_owned(), "written".to_owned()),
        ],
        "{published}"
    );
    assert_eq!(
        world.read_item("followups", &landed),
        edited,
        "the edit stands"
    );
    assert_eq!(world.filed("followups").len(), 4, "each ticket filed once");
    for (id, _, _) in EXISTING {
        assert_eq!(evidence(&world, id), 1, "{id}'s comment once");
        assert_eq!(
            record(&world.read_item("followups", id))["priority_estimate"],
            "medium"
        );
    }

    let settled = world.ok("settle", &["settle", "--batch", BATCH], "");
    assert!(settled.get("needs_attention").is_none(), "{settled}");
    assert!(world.root.join("settled.log").is_file(), "the hook ran");
    assert_eq!(unknown(&world), 0, "every resolved entry is gone");
    assert!(
        json_file(&world, &format!("state/{BATCH}.json"))["publishes"]
            .as_array()
            .expect("publishes")
            .iter()
            .all(|publish| publish["settled"] == true)
    );
}

#[cfg(unix)]
#[test]
fn a_refused_copy_whose_ticket_changed_since_its_check_is_withheld_until_checked_again() {
    use std::os::unix::fs::PermissionsExt as _;

    let mut world = World::new(&["followups"], "host_label: build-host-1\n");
    let (slug, title) = NEW[0];
    let draft = world.draft(BATCH, title, &["src/a.rs"], "Seen.\n");
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    world.ticket(BATCH, &Ticket::new(slug, title, &[&draft]));
    world.ok("agent", &["ticket", "copy", "--batch", BATCH, slug], "");
    world.answer(
        BATCH,
        &[answer(&draft, "root-cause", "filed", &[slug], "Verified.")],
    );
    world.ok("check", &["check", "--batch", BATCH], "");

    // The destination refuses every write, so the copy is to be resumed.
    let tasks = world.root.join("followups-root/tasks");
    std::fs::set_permissions(&tasks, std::fs::Permissions::from_mode(0o555)).expect("read-only");
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    std::fs::set_permissions(&tasks, std::fs::Permissions::from_mode(0o755)).expect("writable");
    assert_eq!(
        published["outcomes"][0]["outcome"], "store-refused",
        "{published}"
    );

    // Its ticket is edited, with no check since: the resend sends none of the edit.
    let path = world
        .work()
        .join(format!("tasks/{BATCH}/tickets/{slug}.md"));
    let checked = std::fs::read_to_string(&path).expect("the ticket");
    let edit = "An edit no check held.";
    std::fs::write(&path, format!("{checked}\n{edit}\n")).expect("edited");
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(
        published["outcomes"][0]["outcome"], "unchecked",
        "{published}"
    );
    assert!(world.filed("followups").is_empty(), "nothing was copied");

    // Withheld, it is resumed no more; taken back and staged again, a passing check holds it.
    assert_eq!(
        world.ok("publish", &["publish", "--batch", BATCH], "")["outcomes"],
        json!([]),
        "nothing is resent unchecked"
    );
    std::fs::write(&path, &checked).expect("restored");
    world.ok("agent", &["ticket", "copy", "--batch", BATCH, slug], "");
    world.ok("check", &["check", "--batch", BATCH], "");
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(
        published["outcomes"][0]["outcome"], "created",
        "{published}"
    );
    let filed = world.filed("followups");
    assert_eq!(filed.len(), 1, "filed once");
    assert!(!filed[0].1.contains(edit), "{}", filed[0].1);
}

/// A legacy record holds no check's digest of a copy, only what was sent; a ticket edited since
/// renders otherwise, so its copy is withheld rather than sent unchecked, while the batch's
/// other unsent writes still go — and staged and checked again, it is filed once.
#[test]
fn a_legacy_copy_whose_ticket_was_edited_since_it_was_sent_is_withheld_until_checked_again() {
    let mut world = published();
    left_by_an_earlier_release(&world);
    // An earlier release recorded no check's digests at all.
    let at = format!("state/{BATCH}.json");
    let mut state = json_file(&world, &at);
    state["publishes"][0]
        .as_object_mut()
        .expect("the publish")
        .remove("checked")
        .expect("this release's check digests");
    std::fs::write(
        world.work().join(&at),
        serde_json::to_string_pretty(&state).expect("JSON"),
    )
    .expect("the state");
    let (slug, _) = NEW[1];
    let path = world
        .work()
        .join(format!("tasks/{BATCH}/tickets/{slug}.md"));
    let sent = std::fs::read_to_string(&path).expect("the ticket");
    let edit = "An edit no check held.";
    std::fs::write(&path, format!("{sent}\n{edit}\n")).expect("edited");

    world.ok("snapshot", &["snapshot", "--batch", BATCH], "");
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    world.ok("check", &["check", "--batch", BATCH], "");
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    let outcomes: Vec<(&str, &str)> = published["outcomes"]
        .as_array()
        .expect("outcomes")
        .iter()
        .map(|one| {
            (
                one["op"].as_str().unwrap_or_default(),
                one["outcome"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        outcomes,
        [
            ("copy", "unchecked"),
            ("comment", "written"),
            ("comment", "written"),
            ("re-estimate", "written"),
        ],
        "{published}"
    );
    let withheld = published["outcomes"][0]["error"]
        .as_str()
        .unwrap_or_default();
    assert!(
        withheld.contains(&format!("onefollowup ticket copy --batch {BATCH} {slug}")),
        "{withheld}"
    );
    assert_eq!(
        world.filed("followups").len(),
        3,
        "the edited copy was not sent"
    );

    world.ok("agent", &["ticket", "copy", "--batch", BATCH, slug], "");
    world.ok("check", &["check", "--batch", BATCH], "");
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(
        published["outcomes"].as_array().map(Vec::len),
        Some(1),
        "{published}"
    );
    assert_eq!(
        published["outcomes"][0]["outcome"], "created",
        "{published}"
    );
    let filed = world.filed("followups");
    assert_eq!(filed.len(), 4, "each ticket filed once");
    assert!(
        filed.iter().any(|(_, text)| text.contains(edit)),
        "the checked edit is what was filed"
    );
    for (id, _, _) in EXISTING {
        assert_eq!(evidence(&world, id), 1, "{id}'s comment once");
    }

    let settled = world.ok("settle", &["settle", "--batch", BATCH], "");
    assert!(settled.get("needs_attention").is_none(), "{settled}");
    assert!(world.root.join("settled.log").is_file(), "the hook ran");
    assert_eq!(unknown(&world), 0, "every resolved entry is gone");
}

/// An update to two filed tickets stopped after the first landed and before any receipt was
/// recorded: its record open, its outbox emptied. The next publish reads each copy back by the
/// card its ticket is bound to, holds off while that card cannot be read, and then sends only
/// the update the card does not hold — once, though the same update is staged again.
#[test]
fn an_update_stopped_before_its_receipts_resends_only_what_its_card_does_not_hold() {
    let mut world = World::new(&["followups"], "host_label: build-host-1\n");
    let tickets: Vec<Ticket> = NEW
        .iter()
        .map(|(slug, title)| {
            let draft = world.draft(BATCH, title, &["src/a.rs"], "Seen.\n");
            Ticket::new(slug, title, &[&draft])
        })
        .collect();
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let mut answers = Vec::new();
    for ticket in &tickets {
        world.ticket(BATCH, ticket);
        world.ok(
            "agent",
            &["ticket", "copy", "--batch", BATCH, &ticket.slug],
            "",
        );
        answers.push(answer(
            &ticket.drafts[0],
            "root-cause",
            "filed",
            &[&ticket.slug],
            "Verified.",
        ));
    }
    world.answer(BATCH, &answers);
    world.ok("check", &["check", "--batch", BATCH], "");
    world.ok("publish", &["publish", "--batch", BATCH], "");
    let receipted = std::fs::read_to_string(world.work().join(format!("receipts/{BATCH}.jsonl")))
        .expect("the first publish's receipts");
    let cards: Vec<String> = NEW.iter().map(|(slug, _)| card_of(&world, slug)).collect();
    let filed: Vec<String> = cards
        .iter()
        .map(|card| world.read_item("followups", card))
        .collect();

    // Both tickets gain evidence and are staged, checked and published again.
    let more = "A second run shows it again.";
    let edited: Vec<Ticket> = tickets
        .iter()
        .map(|ticket| {
            let mut ticket = ticket.clone();
            ticket.evidence = format!("{}\n\n{more}", ticket.evidence);
            ticket
        })
        .collect();
    for ticket in &edited {
        world.ticket(BATCH, ticket);
        world.ok(
            "agent",
            &["ticket", "copy", "--batch", BATCH, &ticket.slug],
            "",
        );
    }
    world.ok("check", &["check", "--batch", BATCH], "");
    let updated = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(updated["outcomes"][1]["outcome"], "updated", "{updated}");

    // Stopped before its receipts, with only the first card updated.
    std::fs::write(
        world.work().join(format!("receipts/{BATCH}.jsonl")),
        &receipted,
    )
    .expect("the second publish's answers were never recorded");
    let second = world
        .root
        .join(format!("followups-root/tasks/{}.md", cards[1]));
    std::fs::write(&second, &filed[1]).expect("its update never left");
    let (settled, stderr) = world.fails_printing(1, &["settle", "--batch", BATCH], "");
    assert_eq!(
        settled["unresolved"].as_array().map(Vec::len),
        Some(1),
        "{settled}"
    );
    assert!(
        stderr.contains(&format!("the copy of drafts:{BATCH}/tickets/{}", NEW[1].0)),
        "{stderr}"
    );

    // A card that cannot be read leaves its update's landing unknown: nothing is sent.
    let unreadable = world
        .root
        .join(format!("followups-root/tasks/{}.md", cards[0]));
    let held = std::fs::read_to_string(&unreadable).expect("the first card");
    std::fs::write(&unreadable, format!("---\ntitle: [\n{held}")).expect("broken");
    let refused = world.fails(1, &["publish", "--batch", BATCH], "");
    assert!(
        refused.contains("could not tell whether an earlier write")
            && refused.contains(&format!("the copy of drafts:{BATCH}/tickets/{}", NEW[0].0)),
        "{refused}"
    );
    std::fs::write(&unreadable, &held).expect("readable again");

    // Staged again as it was, the update not on its card is sent once with what is staged.
    world.ok(
        "agent",
        &["ticket", "copy", "--batch", BATCH, &edited[1].slug],
        "",
    );
    world.ok("check", &["check", "--batch", BATCH], "");
    let resumed = world.ok("publish", &["publish", "--batch", BATCH], "");
    let outcomes = resumed["outcomes"].as_array().expect("outcomes");
    assert_eq!(outcomes.len(), 1, "{resumed}");
    assert_eq!(outcomes[0]["outcome"], "updated", "{resumed}");
    assert_eq!(world.filed("followups").len(), 2, "no second item");
    for card in &cards {
        let text = world.read_item("followups", card);
        assert_eq!(text.matches(more).count(), 1, "{card}: {text}");
    }
    let settled = world.ok("settle", &["settle", "--batch", BATCH], "");
    assert!(settled.get("needs_attention").is_none(), "{settled}");
}

/// A whole publish stopped before it recorded any receipt, with one copy not landed: its record
/// open, its outbox emptied. An item that cannot be read leaves its comment and re-estimate
/// unknown, so nothing is sent; and the unlanded copy, its ticket changed since its check, is
/// withheld until staged and checked again — then filed once, and nothing else is resent.
#[test]
fn a_publish_stopped_before_its_receipts_holds_off_on_an_unread_item_and_an_unchecked_copy() {
    let mut world = published();
    let state = json_file(&world, &format!("state/{BATCH}.json"));
    std::fs::remove_file(world.work().join(format!("receipts/{BATCH}.jsonl")))
        .expect("the answers were never recorded");
    let (slug, _) = NEW[1];
    unsend_copy(&world, &state, slug);

    let (id, _, _) = EXISTING[0];
    let unreadable = world.root.join(format!("followups-root/tasks/{id}.md"));
    let held = std::fs::read_to_string(&unreadable).expect("the item");
    std::fs::write(&unreadable, format!("---\ntitle: [\n{held}")).expect("broken");
    let refused = world.fails(1, &["publish", "--batch", BATCH], "");
    for write in [
        format!("the comment on followups:{id} ("),
        format!("the re-estimate of followups:{id} ("),
    ] {
        assert!(
            refused.contains("could not tell whether earlier writes") && refused.contains(&write),
            "{write}: {refused}"
        );
    }
    std::fs::write(&unreadable, &held).expect("readable again");

    let path = world
        .work()
        .join(format!("tasks/{BATCH}/tickets/{slug}.md"));
    let checked = std::fs::read_to_string(&path).expect("the ticket");
    let edit = "An edit no check held.";
    std::fs::write(&path, format!("{checked}\n{edit}\n")).expect("edited");
    let withheld = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(
        withheld["outcomes"].as_array().map(|outcomes| outcomes
            .iter()
            .map(|one| (one["op"].clone(), one["outcome"].clone()))
            .collect::<Vec<_>>()),
        Some(vec![(json!("copy"), json!("unchecked"))]),
        "{withheld}"
    );
    assert_eq!(world.filed("followups").len(), 3, "the edit was not sent");

    std::fs::write(&path, &checked).expect("restored");
    world.ok("agent", &["ticket", "copy", "--batch", BATCH, slug], "");
    world.ok("check", &["check", "--batch", BATCH], "");
    let published = world.ok("publish", &["publish", "--batch", BATCH], "");
    assert_eq!(
        published["outcomes"].as_array().map(Vec::len),
        Some(1),
        "{published}"
    );
    assert_eq!(
        published["outcomes"][0]["outcome"], "created",
        "{published}"
    );
    assert_eq!(world.filed("followups").len(), 4, "each ticket filed once");
    for (id, _, _) in EXISTING {
        assert_eq!(evidence(&world, id), 1, "{id}'s comment once");
    }
    let settled = world.ok("settle", &["settle", "--batch", BATCH], "");
    assert!(settled.get("needs_attention").is_none(), "{settled}");
    assert!(world.root.join("settled.log").is_file(), "the hook ran");
}

#[test]
fn a_batch_state_and_receipts_in_a_released_builds_form_still_settle() {
    let mut world = published();
    let path = world.work().join(format!("state/{BATCH}.json"));
    let mut state = json_file(&world, &format!("state/{BATCH}.json"));
    let saved = state["publishes"][0]["saved"]
        .as_object()
        .expect("this build records each copy's saved item")
        .clone();
    assert_eq!(saved.len(), NEW.len(), "{state}");
    // A released build's record names no saved item, and its copy receipts name either the
    // item the ticket was saved as or — before that — the ticket's batch-local key.
    state["publishes"][0]
        .as_object_mut()
        .expect("the record")
        .remove("saved");
    std::fs::write(&path, serde_json::to_string_pretty(&state).expect("JSON")).expect("the state");
    let journal = world.work().join(format!("receipts/{BATCH}.jsonl"));
    let key = format!("drafts:{BATCH}/tickets/{}", NEW[0].0);
    let named_saved = state["tickets"][NEW[0].0].clone();
    let lines: Vec<String> = std::fs::read_to_string(&journal)
        .expect("the journal")
        .lines()
        .map(|line| {
            let mut receipt: Value = serde_json::from_str(line).expect("a receipt");
            if receipt["command"] == "copy" && receipt["ticket"] == named_saved {
                receipt["ticket"] = Value::from(key.as_str());
            }
            serde_json::to_string(&receipt).expect("JSON")
        })
        .collect();
    assert!(lines.iter().any(|line| line.contains(&key)), "{lines:?}");
    std::fs::write(&journal, lines.join("\n") + "\n").expect("the journal");

    let settled = world.ok("settle", &["settle", "--batch", BATCH], "");
    assert!(settled.get("needs_attention").is_none(), "{settled}");
    assert!(settled.get("unresolved").is_none(), "{settled}");
    assert!(settled.get("pending").is_none(), "{settled}");
    assert_eq!(
        settled["read_back"], 0,
        "every receipt answered its write: {settled}"
    );
    assert!(world.root.join("settled.log").is_file(), "the hook ran");
}
