//! The verify loop and the comment pass through the library, in process: each journey calls
//! the verbs' public functions in `onefollowup::api`, as the command line's dispatch does, over
//! onetaskgraph local-md sources, with the verifying and answering agents played by scripted
//! steps. (`crates/onefollowup-e2e` runs the same journeys against the built binary.)

mod adoption;
mod answering;
mod assignees;
mod baseline;
mod board_loopback;
mod board_record;
mod boundary;
mod comment_adoption;
mod comment_forms;
mod comment_refusals;
mod comments;
mod comments_answer;
mod configuration;
mod default_shape;
mod duplicates;
mod edges;
mod governed_answering;
mod hook_context;
mod journey;
mod outstanding;
mod pending_recovery;
mod private_drafts;
mod refusals;
mod refused_accounts;
mod relations;
mod renamed_shape;
mod resume;
mod rollups;
mod routed_duplicates;
mod safeguards;
mod shapes;
mod snapshot;
mod snapshots;
mod takeover_writes;
mod template_data;
mod template_edges;
mod template_refusals;
mod ticket_images;
mod world;

#[allow(
    dead_code,
    reason = "the e2e crate's comment board, of which these journeys use their own part"
)]
#[path = "../../../onefollowup-e2e/tests/e2e/loopback_comments.rs"]
mod loopback_comments;
#[allow(
    dead_code,
    reason = "what the e2e loopback charges a request by, which the in-process board does not"
)]
#[path = "../../../onefollowup-e2e/tests/e2e/loopback_wire.rs"]
mod loopback_wire;
#[path = "../../../onefollowup-e2e/tests/recorded_burn/mod.rs"]
mod recorded_burn;
// The e2e journeys of answers over several passes, run in process against this suite's world,
// whose API is the e2e world's.
#[path = "../../../onefollowup-e2e/tests/e2e/additive_dispositions.rs"]
mod additive_dispositions;
#[path = "../support/mod.rs"]
mod support;
#[path = "../../../onefollowup-e2e/tests/e2e/unsettled_dispositions.rs"]
mod unsettled_dispositions;
// The e2e journeys of evidence reopening an expired ticket, run in process; the one stopping a
// publish part way spawns the built binary, as the e2e suite's does.
#[path = "../../../onefollowup-e2e/tests/e2e/evidence_reopens.rs"]
mod evidence_reopens;
#[path = "../../../onefollowup-e2e/tests/isolated/mod.rs"]
mod isolated;
