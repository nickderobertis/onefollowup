//! Other work's GraphQL spend in the shape this host's slow follow-up run of 2026-11-28 read
//! it: one token answered from two interleaved 5,000-point windows, `A` resetting on the hour
//! of [`RecordedBurn::start`] and `B` on the half hour, each reading answered by the next
//! window in turn. Over eight hours other work spends both at 14.3 points a minute on the
//! whole, one busy hour among them at 104.9 — the figures the run's hold lines printed under
//! 0.14.1, whose burn added both windows' falls together — and each window falls by its half.
//! Counted window by window, as a reserve for one window needs, the busiest any window fell in
//! an hour is [`RecordedBurn::busiest_window_per_minute`].
//!
//! Shared by the `onefollowup` crate's governor tests and the e2e publish journey, which
//! includes this file by path.

#![allow(
    dead_code,
    reason = "each test crate including this module uses its own part of it"
)]

use chrono::{DateTime, Utc};
use onefollowup::governor::Reading;

/// A window's whole allowance.
pub const LIMIT: u64 = 5000;
/// The hours of history.
pub const HOURS: i64 = 8;
/// Other work's rate in the busy hour, both windows together, in points a minute.
pub const BUSY_PER_MINUTE: f64 = 104.9;
/// Other work's mean over the whole history, both windows together, in points a minute.
pub const MEAN_PER_MINUTE: f64 = 14.3;
/// Which hour of the history is the busy one, from 0.
const BUSY_HOUR: i64 = 3;

/// The readings of eight hours of other work's spend, beginning at `start` (seconds since the
/// epoch).
#[derive(Debug, Clone, Copy)]
pub struct RecordedBurn {
    pub start: i64,
}

impl RecordedBurn {
    /// When the history ends.
    pub const fn end(&self) -> i64 {
        self.start + HOURS * 3600
    }

    /// Other work's rate outside the busy hour, both windows together, that makes the whole
    /// history's mean [`MEAN_PER_MINUTE`].
    pub fn quiet_per_minute() -> f64 {
        let minutes = (HOURS * 60) as f64;
        (MEAN_PER_MINUTE * minutes - BUSY_PER_MINUTE * 60.0) / (minutes - 60.0)
    }

    /// The most other work spent of any one window in an hour, in points a minute: the busy
    /// hour's window, which falls by half the busy rate over its whole life.
    pub fn busiest_window_per_minute() -> f64 {
        BUSY_PER_MINUTE / 2.0
    }

    /// What other work spent of the window resetting at `reset` by `at`: half the token's
    /// spend since the window began, or since the history did.
    fn spent(&self, reset: i64, at: i64) -> u64 {
        let from = (reset - 3600).max(self.start);
        let busy = self.start + BUSY_HOUR * 3600;
        let busy_seconds = (at.min(busy + 3600) - from.max(busy)).max(0);
        let quiet_seconds = (at - from).max(0) - busy_seconds;
        let spent = (busy_seconds as f64 * BUSY_PER_MINUTE
            + quiet_seconds as f64 * Self::quiet_per_minute())
            / 60.0
            / 2.0;
        spent.floor() as u64
    }

    /// The reset of window `A` (`turn` even) or `B` (odd) live at `at`.
    fn reset(&self, at: i64, turn: u64) -> i64 {
        let offset = if turn.is_multiple_of(2) { 0 } else { 1800 };
        let since = at - self.start - offset;
        self.start + offset + (since.div_euclid(3600) + 1) * 3600
    }

    /// The reading the `turn`th read at `at` is answered with.
    pub fn reading(&self, at: DateTime<Utc>, turn: u64) -> Reading {
        let at = at.timestamp();
        let reset = self.reset(at, turn);
        Reading {
            resource: "graphql".to_owned(),
            limit: LIMIT,
            remaining: LIMIT - self.spent(reset, at).min(LIMIT),
            resets_at: DateTime::from_timestamp(reset, 0).expect("an instant"),
        }
    }
}
