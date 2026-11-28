//! `comments answer` paced by the quota governor over the host state the slow follow-up run of
//! 2026-11-28 left: the readings of its two interleaved GraphQL windows (`recorded_burn`),
//! replayed through the governor itself into the host's `governor.state_dir`, then a pass
//! whose destination answers from a full window an hour from its reset. Counted window by
//! window, others' burn leaves that window's 4,000 above its floor uncovered by no reserve, so
//! the pass is admitted without a hold — where 0.14.1's burn, adding both windows' falls, read a
//! 104.9-a-minute peak and held every call. GitHub's rate-limit state and the clock are the only
//! things doubled, through the governor's own seam; the pass is the library's, over local-md.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use onefollowup::config::GovernorSettings;
use onefollowup::governor::{self, Governor, Kind, Parts};
use serde_json::json;

use crate::comments_answer::{CONFIG, answering_world};
use crate::recorded_burn::RecordedBurn;
use crate::support::{Scripted, T0, Virtual, instant, reading};

#[test]
fn a_comment_pass_after_the_recorded_runs_readings_is_admitted_on_a_full_window_without_a_hold() {
    let (mut world, _) = answering_world(&format!(
        "{CONFIG}governor:\n  floor_percent: 20\n  peak_window_seconds: 3600\n"
    ));
    let state = tempfile::tempdir().expect("a state home");
    world.variables.push((
        "XDG_STATE_HOME".to_owned(),
        state.path().display().to_string(),
    ));

    // The host state, as a process of the host refreshing every 30 s through the recorded run's
    // eight hours measured it.
    let burn = RecordedBurn { start: T0 };
    let clock = Virtual::at(instant(burn.start));
    let turn = Mutex::new(0_u64);
    let readings = Scripted::new(&clock, move |at| {
        let mut turn = turn.lock().unwrap();
        *turn += 1;
        vec![
            burn.reading(at, *turn),
            reading("core", 5000, at.timestamp() + 3600),
        ]
    });
    let host = Governor::new(
        GovernorSettings {
            state_dir: Some(state.path().join("onefollowup/governor")),
            peak_window_seconds: 3600,
            ..onefollowup::config::defaults("").governor
        },
        clock.clone(),
        readings,
        Arc::new(|_: &str| {}),
    );
    host.set_backends(BTreeMap::from([(
        crate::answering::DESTINATION.to_owned(),
        "local-md".to_owned(),
    )]));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let sources = [crate::answering::DESTINATION.to_owned()];
    while clock.now.lock().unwrap().timestamp() < burn.end() {
        runtime.block_on(host.admit_call(&sources, Kind::Read));
        host.end_call();
        clock.advance(30.0);
    }
    drop(host);

    // The pass, its destination answering from a full window an hour from its reset.
    let full = burn.end() + 3600;
    let pass_clock = Virtual::at(instant(burn.end()));
    let notices = Arc::new(Mutex::new(Vec::<String>::new()));
    let told = Arc::clone(&notices);
    let parts = Parts {
        clock: pass_clock.clone(),
        readings: Some(Scripted::new(&pass_clock, move |_| {
            vec![reading("graphql", 5000, full), reading("core", 5000, full)]
        })),
        notices: Arc::new(move |line: &str| told.lock().unwrap().push(line.to_owned())),
    };
    let answered = governor::with_parts(parts, || world.ok("answer", &["comments", "answer"], ""));
    let notices = notices.lock().unwrap().clone();
    assert!(
        !notices
            .iter()
            .any(|line| line.starts_with("onefollowup: holding")),
        "the pass was admitted without a hold: {notices:?}"
    );
    assert_eq!(
        *pass_clock.now.lock().unwrap(),
        instant(burn.end()),
        "no wait moved the clock: {notices:?}"
    );
    assert!(
        answered["settled"].is_object(),
        "the pass settled: {answered}"
    );
    assert_eq!(answered["governor"], json!({"waits": []}), "{answered}");
    assert!(
        answered["quota_reads"]
            .as_u64()
            .is_some_and(|reads| reads > 0),
        "its destination calls were admitted against the doubled readings: {answered}"
    );
}
