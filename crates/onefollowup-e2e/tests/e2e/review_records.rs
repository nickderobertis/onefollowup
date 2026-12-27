//! A review the plan store recorded on an item stays valid on the copy the follow-up tool makes
//! of it, in each record version a released plan store wrote.
//!
//! These drive the public store interface, not the binary: `publish` writes each ticket it
//! copies to the drafts source itself, in the same run, so no verb copies an item somebody
//! else reviewed. Each review below was recorded by the released `onetaskgraph` command line
//! its test names, never by the release linked here, which writes only its own version.

use onefollowup::store::{CopyBatch, Store};
use onetaskgraph_core::attestation::{AttestationKind, AttestationState};
use onetaskgraph_core::config::{self, Layer};
use onetaskgraph_core::{Engine, Environment, GlobalId};
use onetaskgraph_plugin_api::MetadataRecord;

use crate::world::World;

const REVIEW: &str = "plan-review";

/// The image the version 4 review was taken over.
const REVIEWED_IMAGE: &[u8] = b"\x89PNG\r\n\x1a\nthe reviewed layout";

/// Write the task `id` to the drafts source, holding the review `record`.
fn reviewed(world: &World, id: &str, title: &str, record: &str, body: &str) {
    world.item(
        "drafts",
        id,
        &format!(
            "title: \"{title}\"\nstatus: todo\npriority: medium\nrepositories:\n  - github.com/example/widgets\nmetadata:\n  \"onetaskgraph.attestations\": {{\"{REVIEW}\":{record}}}"
        ),
        body,
    );
}

/// Write the task `save-loses-size`, reviewed by onetaskgraph 0.22.0 while it showed
/// [`REVIEWED_IMAGE`], now showing `image`.
fn reviewed_with_its_image(world: &World, image: &[u8]) {
    reviewed(
        world,
        "save-loses-size",
        "widgets: saving loses the window size",
        r#"{"kind":"plan-review","by":"design reviewer","at":"2026-12-27T20:20:41Z","content_digest":"sha256:e9e28dfa6d171da487e73494fb75e5cfd63dc4a469f784f680ba0a3d90bc8ed0","digest_version":4,"bar":"bar-1"}"#,
        "Saving a layout loses the window size.\n\n![The layout after the save](./after.png)\n",
    );
    let assets = world.root.join("drafts-root/tasks/save-loses-size.assets");
    std::fs::create_dir_all(&assets).expect("the task's assets");
    std::fs::write(assets.join("after.png"), image).expect("the image");
}

/// Copy the drafts-source task `id` to `followups` through the follow-up tool's store, answering
/// the copy's id.
fn copied(world: &World, id: &str) -> String {
    let store = Store::open(None, &world.root, &world.environment()).expect("the store opens");
    let copied = store
        .copy(&CopyBatch {
            destination: "followups".to_owned(),
            items: vec![format!("drafts:{id}")],
            create: true,
            preserve_status: true,
            versions: Vec::new(),
        })
        .expect("the copy");
    assert_eq!(copied.len(), 1, "{copied:?}");
    assert_eq!(copied[0].action, "created", "{copied:?}");
    copied[0].item.clone().expect("the copy's id")
}

/// What onetaskgraph's own check says of the review `id` holds.
fn review_state(world: &World, id: &str) -> AttestationState {
    let loaded = config::load(
        &world.root,
        &Environment::from_pairs(world.environment()),
        &Layer::new(Vec::new()),
    )
    .expect("the world's store");
    let engine = Engine::build(&loaded.config, &loaded.secrets);
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
        .block_on(engine.check_attestation(
            MetadataRecord::Task,
            &id.parse::<GlobalId>().expect("a qualified id"),
            &AttestationKind::new(REVIEW).expect("a kind"),
            None,
        ))
        .expect("the check")
        .state
}

#[test]
fn a_version_4_review_stays_valid_on_the_copy() {
    let world = World::new(&["followups"], "");
    reviewed_with_its_image(&world, REVIEWED_IMAGE);
    let copy = copied(&world, "save-loses-size");
    assert_eq!(review_state(&world, &copy), AttestationState::Valid);
}

#[test]
fn a_version_4_review_of_another_image_is_void_on_the_copy() {
    let world = World::new(&["followups"], "");
    reviewed_with_its_image(&world, b"\x89PNG\r\n\x1a\nanother layout");
    let copy = copied(&world, "save-loses-size");
    assert_eq!(review_state(&world, &copy), AttestationState::Void);
}

#[test]
fn a_version_3_review_stays_valid_on_the_copy() {
    let world = World::new(&["followups"], "");
    // Recorded by onetaskgraph 0.21.0.
    reviewed(
        &world,
        "export-drops-unicode",
        "widgets: exporting drops unicode",
        r#"{"kind":"plan-review","by":"design reviewer","at":"2026-12-27T20:20:41Z","content_digest":"sha256:3064abfbf593e4ca6a252e120d797581aceb439394501f71cd0fc6b392cab47f","digest_version":3,"bar":"bar-1"}"#,
        "Exporting a report drops every character outside ASCII.\n",
    );
    let copy = copied(&world, "export-drops-unicode");
    assert_eq!(review_state(&world, &copy), AttestationState::Valid);
}
