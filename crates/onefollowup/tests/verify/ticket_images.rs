//! A ticket's images, over local-md sources: a draft carries a file with `--asset`, refused
//! whole — nothing written — for a file it does not reference, one given twice or unread, and
//! a reference to a file it is not given; a ticket carries the files beside its own, which the
//! copy `publish` makes carries to its destination; a ticket referencing a file it does not hold,
//! or cannot read, is refused by `ticket copy`, naming it, with nothing copied; and an image
//! changed after `check` wrote the ticket to the drafts source is refused by `publish`, naming
//! it, with nothing copied.

use std::path::{Path, PathBuf};

use crate::journey::{HOOKED, hooks, inputs};
use crate::world::{Ticket, World, answer};

const BATCH: &str = "nightly-2026-12-21";
const SLUG: &str = "layout-save-loses-size";
const TITLE: &str = "the layout save loses the window size";

/// The bytes of a small image: a PNG signature and `text`.
fn png(text: &str) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(text.as_bytes());
    bytes
}

/// Write `bytes` as `name` under `directory`, answering where.
fn file(directory: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    std::fs::create_dir_all(directory).expect("the directory");
    let path = directory.join(name);
    std::fs::write(&path, bytes).expect("the file");
    path
}

fn world() -> World {
    let world = World::new(&["followups"], HOOKED);
    hooks(&world);
    inputs(&world, &serde_json::json!([]));
    world
}

/// Every file under the drafts source's tasks.
fn drafts_held(world: &World) -> usize {
    std::fs::read_dir(world.root.join("drafts-root/tasks"))
        .map(Iterator::count)
        .unwrap_or_default()
}

#[test]
fn a_draft_refuses_a_file_it_does_not_reference_or_a_reference_it_is_not_given() {
    let world = world();
    let given = world.root.join("screenshots");
    let shot = file(&given, "shot.png", &png("shot")).display().to_string();
    let other = file(&given.join("other"), "shot.png", &png("other"))
        .display()
        .to_string();
    let unnamed = file(&given, "shot", &png("unnamed")).display().to_string();
    let missing = given.join("gone.png").display().to_string();
    let shows = "Seen.\n\n![The layout](./shot.png)\n";
    for (body, assets, says) in [
        (
            "Seen.\n",
            vec![shot.as_str()],
            "the asset shot.png is not referenced",
        ),
        (
            shows,
            vec![shot.as_str(), other.as_str()],
            "two assets are named shot.png",
        ),
        (shows, vec![missing.as_str()], "gone.png could not be read"),
        (shows, vec![unnamed.as_str()], "has no extension"),
        (
            shows,
            Vec::new(),
            "references ./shot.png, which it does not carry",
        ),
    ] {
        let mut args = vec![
            "draft",
            "--batch",
            BATCH,
            "--title",
            TITLE,
            "--repository",
            "github.com/example/widgets",
        ];
        for asset in &assets {
            args.extend(["--asset", asset]);
        }
        let stderr = world.fails(2, &args, body);
        assert!(stderr.contains(says), "{says}: {stderr}");
        assert!(stderr.contains("nothing was written"), "{stderr}");
        assert_eq!(drafts_held(&world), 0, "{says}: no draft was written");
    }
}

#[test]
fn a_tickets_image_reaches_its_destination_and_one_changed_after_it_was_filed_is_refused() {
    let mut world = world();
    let first = world.draft(BATCH, TITLE, &["src/layout.rs"], "Seen.\n");
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let beside = world.work().join(format!("tasks/{BATCH}/tickets"));
    let shot = file(&beside, "shot.png", &png("as filed"));
    let mut ticket = Ticket::new(SLUG, TITLE, &[&first]);
    ticket.evidence = "The run's screenshot shows it.\n\n![The layout](./shot.png)".to_owned();
    world.ticket(BATCH, &ticket);
    world.ok("agent", &["ticket", "copy", "--batch", BATCH, SLUG], "");
    world.answer(
        BATCH,
        &[answer(&first, "root-cause", "filed", &[SLUG], "Verified.")],
    );
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    world.ok("publish", &["publish", "--batch", BATCH], "");
    let filed = world.filed("followups");
    assert_eq!(filed.len(), 1, "{filed:?}");
    let (id, text) = filed[0].clone();
    assert!(text.contains("](./shot.png)"), "{text}");
    let held = world
        .root
        .join(format!("followups-root/tasks/{id}.assets/shot.png"));
    assert_eq!(
        std::fs::read(&held).expect("the destination holds the image"),
        png("as filed")
    );
    world.ok("settle", &["settle", "--batch", BATCH], "");

    // A later pass adds evidence to the filed ticket, its image changed meanwhile: refused,
    // naming the image, and the card is not written.
    let second = world.draft(BATCH, TITLE, &["src/layout.rs"], "Seen again.\n");
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    std::fs::write(&shot, png("changed")).expect("the image changes");
    let mut ticket = Ticket::new(SLUG, TITLE, &[&first, &second]);
    ticket.evidence = "Two runs' screenshots show it.\n\n![The layout](./shot.png)".to_owned();
    world.ticket(BATCH, &ticket);
    world.ok("agent", &["ticket", "copy", "--batch", BATCH, SLUG], "");
    world.answer(
        BATCH,
        &[answer(&second, "root-cause", "filed", &[SLUG], "Verified.")],
    );
    let checked = world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    let stderr = world.fails(2, &["publish", "--batch", BATCH], "");
    assert!(
        stderr.contains("./shot.png") && stderr.contains("nothing was copied"),
        "{stderr}"
    );
    assert_eq!(
        world.read_item("followups", &id),
        text,
        "the card is unchanged"
    );

    // Put back, the update is copied, the image as it was filed.
    std::fs::write(&shot, png("as filed")).expect("the image is put back");
    world.ok("publish", &["publish", "--batch", BATCH], "");
    let updated = world.read_item("followups", &id);
    assert!(updated.contains("Two runs' screenshots"), "{updated}");
    assert_eq!(std::fs::read(&held).expect("still held"), png("as filed"));
}

#[test]
fn a_ticket_referencing_a_file_it_does_not_hold_is_refused_naming_it_and_nothing_is_copied() {
    let mut world = world();
    let first = world.draft(BATCH, TITLE, &["src/layout.rs"], "Seen.\n");
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let beside = world.work().join(format!("tasks/{BATCH}/tickets"));
    // A directory under an image's name: there, yet not a file the ticket can read.
    std::fs::create_dir_all(beside.join("folder.png")).expect("the directory");
    let held_before = drafts_held(&world);
    let mut ticket = Ticket::new(SLUG, TITLE, &[&first]);
    ticket.evidence =
        "The run's screenshots show it.\n\n![Gone](./gone.png)\n\n![Folder](./folder.png)"
            .to_owned();
    world.ticket(BATCH, &ticket);
    let stderr = world.fails(2, &["ticket", "copy", "--batch", BATCH, SLUG], "");
    assert!(
        stderr.contains("references ./gone.png, which the ticket does not hold"),
        "{stderr}"
    );
    assert!(
        stderr.contains("references ./folder.png, and") && stderr.contains("could not be read"),
        "{stderr}"
    );
    assert_eq!(drafts_held(&world), held_before, "nothing was copied");
    assert!(world.filed("followups").is_empty(), "nothing was filed");
}
