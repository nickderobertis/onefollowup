//! The verify loop's journeys, each driving the built `onefollowup` binary as a subprocess
//! over onetaskgraph local-md sources, with the verifying agent played by scripted steps that
//! run the agent's tools; and the budget runner every `budgets.yaml` entry names.

mod additive_dispositions;
mod adoption;
mod answering;
mod board_ownership;
mod board_record;
mod boundary_boards;
mod bounded_prepare;
mod budget;
mod budget_runner;
mod candidates_baseline;
mod comment_adoption;
mod comment_boards;
mod comment_budgets;
mod comment_forms;
mod comment_hosts;
mod comment_refusals;
mod comments;
mod comments_across_boards;
mod comments_answer;
mod configuration;
mod crowded_filing;
mod default_shape;
mod domain_drafts;
mod duplicate_boards;
mod duplicates;
mod evidence_hosts;
mod evidence_reopens;
mod examples;
mod filing_duplicates;
mod governed_publish;
mod graphql_cost;
mod hook_context;
mod hooks;
mod host_governor;
mod interrupted_publish;
#[path = "../isolated/mod.rs"]
mod isolated;
mod isolated_environment;
mod journey;
mod legacy_recovery;
mod loopback_boards;
mod loopback_comments;
mod loopback_github;
mod loopback_wire;
mod mixed_visibility;
mod outstanding;
mod pending_recovery;
mod prepare_cost;
mod private_drafts;
mod publish_cost;
mod publish_refusal;
mod real_board;
mod real_workload;
mod recorded;
#[path = "../recorded_burn/mod.rs"]
mod recorded_burn;
mod refusals;
mod refused_accounts;
mod refused_landing;
mod renamed_shape;
mod resumed_github;
mod rollups;
mod routed_duplicates;
mod safeguards;
mod snapshot;
mod snapshots;
mod stuck_batches;
mod takeover_lag;
mod takeover_writes;
mod telemetry;
mod template_data;
mod template_refusals;
mod ticket_images;
mod unchecked_resume;
mod unsettled_dispositions;
mod world;

#[path = "../groom/mod.rs"]
mod groom;
mod groom_budget;
mod groom_comments;
mod groom_expiry;
mod groom_interrupted;
mod grooming;
