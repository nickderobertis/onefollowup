//! The grooming journeys, written once and run by two suites: `onefollowup-e2e`'s, which drives
//! the built binary as a subprocess, and the `onefollowup` crate's, which runs the library in
//! process under its coverage. Each suite supplies a [`world::Runner`] and expands
//! [`groom_journeys!`] with it; everything else — the world, its git repositories, its local-md
//! destination and every assertion — is shared.

pub mod across_boards;
pub mod board_groups;
pub mod by_kind;
pub mod cause_recheck;
pub mod check;
pub mod expiry;
pub mod fix_check;
pub mod new_evidence;
pub mod prepare;
pub mod publish;
pub mod reopen;
pub mod selection;
pub mod selection_hook;
pub mod shared_boards;
pub mod watermark;
pub mod workload;
pub mod world;

/// One `#[test]` per grooming journey, each run with `$runner`.
macro_rules! groom_journeys {
    ($runner:expr) => {
        $crate::groom::groom_journeys!(@each $runner;
            across_boards::routed_and_moved_tickets_are_groomed_on_their_own_boards,
            across_boards::a_kinds_destination_and_its_routed_board_are_groomed_and_answered,
            across_boards::nothing_configured_lists_only_the_destination,
            across_boards::a_board_refusing_its_writes_stops_no_other_board,
            board_groups::each_private_board_is_groomed_apart,
            board_groups::each_private_boards_comments_are_answered_apart,
            shared_boards::shared_boards_groom_only_filed_tickets_and_leave_unmapped_statuses_to_people,
            prepare::shards_carry_each_agents_task,
            prepare::nothing_to_select_answers_no_shard,
            prepare::a_zero_shard_size_is_refused,
            prepare::an_unreachable_repository_fails_naming_it,
            prepare::a_configured_task_template_and_persona_shape_the_task,
            prepare::a_dry_run_writes_nothing_with_or_without_a_clone,
            prepare::a_repository_is_verified_at_its_own_default_branch,
            prepare::a_kept_clone_follows_its_origins_changed_default_branch,
            check::verdicts_are_held_to_the_rules_and_planned,
            check::malformed_verdict_records_are_refused_by_rule,
            check::a_plan_breaking_protection_is_refused_and_kept,
            check::a_batch_not_prepared_is_refused,
            check::a_passing_plan_md_lists_reopens_links_new_evidence_and_fix_checks,
            check::an_unchanged_duplicate_target_wins_by_seam_repository,
            check::ties_fall_to_the_todo_and_oldest_tiers,
            selection::nothing_changed_selects_nothing,
            selection::each_change_alone_selects_exactly_its_ticket,
            selection::after_a_published_pass_each_change_alone_selects_exactly_its_ticket,
            selection::full_selects_every_open_ticket,
            selection::overlap_comments_select_by_what_the_record_holds,
            selection::an_older_record_holds_the_comment_read_back,
            selection::a_record_this_does_not_read_selects_its_ticket,
            selection_hook::the_hook_adds_what_the_host_names_and_never_unselects,
            selection_hook::a_hook_that_fails_or_misnames_refuses_the_pass,
            selection_hook::the_hook_runs_per_board_group_and_keeps_each_reason_to_its_group,
            cause_recheck::a_cause_whose_symptoms_all_closed_is_rechecked_and_never_closed_for_it,
            cause_recheck::without_a_relation_prepare_reads_no_relations,
            by_kind::kinds_hold_duplicates_and_causes_and_publish_writes_each_edge_once,
            by_kind::without_a_relation_grooming_reads_and_writes_no_edges,
            fix_check::a_kinds_fix_check_runs_once_and_decides_what_it_can,
            fix_check::a_fix_checks_fixed_leaves_protected_tickets_to_a_person,
            cause_recheck::a_rechecked_causes_task_names_only_its_own_groups_symptoms,
            new_evidence::new_evidence_on_a_kept_ticket_is_posted_once,
            reopen::regressed_tickets_grooming_closed_are_reopened_unless_a_person_acted,
            reopen::a_ticket_grooming_did_not_close_is_reopened_only_when_configured,
            reopen::a_shared_boards_closed_ticket_without_its_record_refuses_the_pass,
            reopen::without_a_hook_nothing_is_reopened,
            reopen::fix_check_evidence_and_hook_reasons_stay_on_their_own_ticket,
            publish::publish_closes_what_its_status_read_admits_and_leaves_the_rest,
            publish::publish_refuses_a_batch_no_check_passed,
            publish::a_refused_close_is_sent_again_by_the_rerun,
            publish::a_rerun_receipts_what_landed_with_its_answer_lost,
            publish::a_ticket_under_review_is_claimed_and_never_closed_or_folded,
            watermark::a_partial_publish_leaves_the_refused_ticket_selected,
            watermark::an_abandoned_batch_moves_no_record,
            watermark::a_comment_made_during_verification_selects_its_ticket_next_pass,
            watermark::records_newer_than_every_comment_select_nothing,
            watermark::the_overlap_holds_what_was_verified_and_reads_what_was_not,
        );
    };
    (@each $runner:expr; $($module:ident :: $journey:ident),* $(,)?) => {
        $(
            #[test]
            fn $journey() {
                $crate::groom::$module::$journey(&$runner);
            }
        )*
    };
}

pub(crate) use groom_journeys;
