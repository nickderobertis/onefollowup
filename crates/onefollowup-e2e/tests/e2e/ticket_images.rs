//! A ticket that shows images, filed to a GitHub Projects board — a hosted source whose plugin
//! uploads each image to GitHub's uploads host — over the filing loopback of `boundary_boards`,
//! which stands in for that host too and records every upload. Every verb is the built binary.
//!
//! A ticket's images are files beside its ticket file, its body referencing each as
//! `./<name>`; `check` writes the ticket to the local drafts source holding them, and
//! `publish` copies it from there, the board's plugin uploading each image and pointing the
//! filed body at the URL the upload answered. A draft carries an image with `--asset`.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::boundary_boards::{Boards, PUBLIC, PUBLIC_PROJECT, TERM, boards, outcomes};
use crate::loopback_github::Upload;
use crate::world::{Ticket, World, answer};

const BATCH: &str = "nightly-2026-12-20";
const TITLE: &str = "the layout save loses the window size";
const SLUG: &str = "layout-save-loses-size";

/// The bytes of a small image named `name`: a PNG signature and a body only it holds.
fn png(name: &str) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(format!("image data of {name}").as_bytes());
    bytes
}

/// A body showing the two images, `before.png` and `after.png`.
fn showing(text: &str) -> String {
    format!(
        "{text}\n\n![The layout before the save](./before.png)\n\n![The layout after it](./after.png)"
    )
}

/// Write `name`'s image under `directory`, answering where.
fn image(directory: &Path, name: &str) -> PathBuf {
    std::fs::create_dir_all(directory).expect("the directory");
    let path = directory.join(name);
    std::fs::write(&path, png(name)).expect("the image");
    path
}

/// The directory the batch's ticket files live in.
fn tickets(world: &World) -> PathBuf {
    world.work().join(format!("tasks/{BATCH}/tickets"))
}

/// Record a draft about the public repository, `extra` its further arguments.
fn draft(world: &mut World, body: &str, extra: &[&str]) -> Value {
    let mut args = vec![
        "draft",
        "--batch",
        BATCH,
        "--title",
        TITLE,
        "--repository",
        PUBLIC,
        "--path",
        "src/layout.rs",
    ];
    args.extend_from_slice(extra);
    world.ok("draft", &args, body)
}

/// The one ticket staged with `ticket copy` and its draft answered, then checked and published:
/// the publish's document.
fn file(boards: &mut Boards, drafted: &str, ticket: &Ticket) -> Value {
    boards.stage(BATCH, ticket);
    boards.world.answer(
        BATCH,
        &[answer(drafted, "root-cause", "filed", &[SLUG], "Verified.")],
    );
    let checked = boards.world.ok("check", &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], true, "{checked}");
    boards
        .world
        .ok("publish", &["publish", "--batch", BATCH], "")
}

/// The ticket's images reached the uploads host with their exact bytes, and the one issue
/// filed shows each by the URL its upload answered, no `./` reference left.
fn shown_uploaded(boards: &Boards, published: &Value) {
    assert_eq!(
        outcomes(published),
        [("copy".to_owned(), "created".to_owned())],
        "{published}"
    );
    let uploads = boards.github.uploads();
    let names: Vec<&str> = uploads.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(names, ["before.png", "after.png"], "{uploads:?}");
    for Upload {
        name,
        content_type,
        repository_id,
        bytes,
        ..
    } in &uploads
    {
        assert_eq!(*bytes, png(name), "{name} uploaded with its exact bytes");
        assert_eq!(content_type, "image/png", "{name}");
        assert_eq!(repository_id, "4242", "{name}: in the board's repository");
    }
    let creates = boards.creates();
    assert_eq!(creates.len(), 1, "{creates:?}");
    let (title, body) = &creates[0];
    assert!(title.contains(TITLE), "{title}");
    for upload in &uploads {
        assert!(
            body.contains(&format!("]({})", upload.url)),
            "the body shows {} by its upload's URL {}: {body}",
            upload.name,
            upload.url
        );
    }
    assert!(!body.contains("](./"), "no `./` reference is filed: {body}");
    assert_eq!(
        boards.created_on(PUBLIC_PROJECT).len(),
        1,
        "one issue filed on the board"
    );
}

#[test]
fn a_drafts_images_reach_the_board_through_publish_uploaded_and_shown() {
    let mut boards = boards(BATCH, &[TERM]);
    let world = &mut boards.world;
    let given = world.root.join("screenshots");
    let (before, after) = (image(&given, "before.png"), image(&given, "after.png"));
    let drafted = draft(
        world,
        &showing("Seen while saving a layout."),
        &[
            "--asset",
            &before.display().to_string(),
            "--asset",
            &after.display().to_string(),
        ],
    );
    let id = drafted["draft"].as_str().expect("a draft id").to_owned();
    // The draft holds both images in its drafts source, beside its own file.
    let path = world.root.join(drafted["path"].as_str().expect("its file"));
    let held = path.with_extension("assets");
    for name in ["before.png", "after.png"] {
        assert_eq!(
            std::fs::read(held.join(name)).expect("the draft holds it"),
            png(name),
            "{drafted}"
        );
    }
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    // The scripted agent carries the draft's images on to its ticket, beside the ticket's file.
    let beside = tickets(world);
    std::fs::create_dir_all(&beside).expect("the tickets directory");
    for name in ["before.png", "after.png"] {
        std::fs::copy(held.join(name), beside.join(name)).expect("the image");
    }
    let mut ticket = Ticket::new(SLUG, TITLE, &[&id]);
    ticket.repository = PUBLIC.to_owned();
    ticket.evidence = showing("The run's screenshots show the size lost.");
    let published = file(&mut boards, &id, &ticket);
    shown_uploaded(&boards, &published);
}

#[test]
fn a_tickets_images_beside_it_reach_the_board_through_ticket_copy() {
    let mut boards = boards(BATCH, &[TERM]);
    let world = &mut boards.world;
    let id = draft(world, "Seen while saving a layout.\n", &[])["draft"]
        .as_str()
        .expect("a draft id")
        .to_owned();
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    let beside = tickets(world);
    image(&beside, "before.png");
    image(&beside, "after.png");
    let mut ticket = Ticket::new(SLUG, TITLE, &[&id]);
    ticket.repository = PUBLIC.to_owned();
    ticket.evidence = showing("The run's screenshots show the size lost.");
    let published = file(&mut boards, &id, &ticket);
    shown_uploaded(&boards, &published);
}

#[test]
fn a_reference_to_a_file_not_held_is_refused_naming_it_and_nothing_is_filed() {
    let mut boards = boards(BATCH, &[TERM]);
    let world = &mut boards.world;
    // A draft's body referencing a file it is not given is refused, naming the file.
    let stderr = world.fails(
        2,
        &[
            "draft",
            "--batch",
            BATCH,
            "--title",
            TITLE,
            "--repository",
            PUBLIC,
        ],
        &showing("Seen."),
    );
    assert!(stderr.contains("./before.png"), "{stderr}");
    let id = draft(world, "Seen while saving a layout.\n", &[])["draft"]
        .as_str()
        .expect("a draft id")
        .to_owned();
    world.ok("prepare", &["prepare", "--batch", BATCH], "");
    // Only one of the two images the ticket shows is beside it.
    image(&tickets(world), "before.png");
    let mut ticket = Ticket::new(SLUG, TITLE, &[&id]);
    ticket.repository = PUBLIC.to_owned();
    ticket.evidence = showing("The run's screenshots show the size lost.");
    world.ticket(BATCH, &ticket);
    let before = boards.requests();
    let stderr = boards
        .world
        .fails(2, &["ticket", "copy", "--batch", BATCH, SLUG], "");
    assert!(
        stderr.contains("./after.png") && stderr.contains("does not hold"),
        "{stderr}"
    );
    assert!(!stderr.contains("./before.png"), "{stderr}");
    assert_eq!(
        boards.requests(),
        before,
        "ticket copy asked the board nothing"
    );
    let outbox = boards.world.work().join(format!("outbox/{BATCH}.json"));
    let staged: Value = std::fs::read_to_string(&outbox)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    assert!(
        staged["writes"].as_array().is_none_or(Vec::is_empty),
        "nothing was staged: {staged}"
    );
    // Staged once both are beside it, the ticket is held to the rule again by `check`: the
    // image gone before it, the batch is not sound and no `publish` sends anything.
    let after = image(&tickets(&boards.world), "after.png");
    boards
        .world
        .ok("agent", &["ticket", "copy", "--batch", BATCH, SLUG], "");
    std::fs::remove_file(after).expect("the image is removed");
    boards.world.answer(
        BATCH,
        &[answer(&id, "root-cause", "filed", &[SLUG], "Verified.")],
    );
    let (checked, _) = boards
        .world
        .fails_printing(1, &["check", "--batch", BATCH], "");
    assert_eq!(checked["sound"], false, "{checked}");
    assert!(checked.to_string().contains("./after.png"), "{checked}");
    let stderr = boards.world.fails(2, &["publish", "--batch", BATCH], "");
    assert!(stderr.contains("check"), "{stderr}");
    assert!(boards.github.uploads().is_empty(), "nothing was uploaded");
    assert!(boards.creates().is_empty(), "nothing was filed");
}
