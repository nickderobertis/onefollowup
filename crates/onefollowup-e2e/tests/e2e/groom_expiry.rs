//! Grooming's expiry under `groom.expire_after_days`, through the built binary: the local-md
//! journeys of `tests/groom/expiry.rs` — which the `onefollowup` crate's suite runs in process
//! too — and one over onetaskgraph's real GitHub Projects source at the loopback GitHub,
//! counting the requests deciding expiry sends.

use crate::groom::expiry;
use crate::grooming::Binary;

#[test]
fn a_keyed_pass_expires_exactly_the_tickets_without_recent_evidence() {
    expiry::a_keyed_pass_expires_exactly_the_tickets_without_recent_evidence(&Binary);
}

#[test]
fn a_batch_of_only_expiries_is_written_checked_and_published_once() {
    expiry::a_batch_of_only_expiries_is_written_checked_and_published_once(&Binary);
}

#[test]
fn unset_nothing_expires_and_a_rewritten_groom_record_rewrites_its_evidence_record() {
    expiry::unset_nothing_expires_and_a_rewritten_groom_record_rewrites_its_evidence_record(
        &Binary,
    );
}

#[test]
fn an_uncovered_ticket_is_decided_from_its_whole_comment_list_at_no_further_request() {
    expiry::an_uncovered_ticket_is_decided_from_its_whole_comment_list_at_no_further_request(
        &Binary,
    );
}
