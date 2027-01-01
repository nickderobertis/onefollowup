//! The progress lines `prepare` and `publish` print on standard error, read back: each phase's
//! first line, its line every 20 requests and its last, held to one another — every line of a
//! phase names the same start, the last how long the phase took — whatever lines another
//! phase, running beside it, prints between them.

use chrono::{DateTime, Utc};

/// One phase as its lines told it.
#[derive(Debug, Clone)]
pub struct Phase {
    pub name: String,
    /// What its first line says it covers.
    pub covers: String,
    pub began: DateTime<Utc>,
    /// How long it took, in seconds.
    pub took: f64,
    pub requests: u64,
    pub points: u64,
    /// The requests and points each line between its first and last counted so far.
    pub ticks: Vec<(u64, u64)>,
}

impl Phase {
    /// When it ended.
    pub fn ended(&self) -> DateTime<Utc> {
        self.began + chrono::Duration::milliseconds((self.took * 1000.0).round() as i64)
    }

    /// Whether any instant of it is one of `other`'s too.
    pub fn overlaps(&self, other: &Self) -> bool {
        self.began < other.ended() && other.began < self.ended()
    }
}

/// Every phase of `verb` on `stderr`, in the order they started: each one's lines must agree,
/// and each must have ended.
pub fn phases(verb: &str, stderr: &str) -> Vec<Phase> {
    let at = r"(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z)";
    let pattern = |rest: &str| {
        regex::Regex::new(&format!("^onefollowup {verb}: (.+?): {rest}$")).expect("valid")
    };
    let started = pattern(&format!("started at {at}: (.*)"));
    let ticked = pattern(&format!(
        r"(\d+) requests, (\d+) points so far, started at {at}, (\d+\.\d{{3}}) s in"
    ));
    let finished = pattern(&format!(
        r"finished: (\d+) requests, (\d+) points, started at {at}, took (\d+\.\d{{3}}) s"
    ));
    let instant = |text: &str| {
        DateTime::parse_from_rfc3339(text)
            .expect("an instant")
            .with_timezone(&Utc)
    };
    let count = |text: &str| text.parse::<u64>().expect("a count");
    let seconds = |text: &str| text.parse::<f64>().expect("seconds");
    let mut phases: Vec<Phase> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    let prefix = format!("onefollowup {verb}: ");
    for line in stderr.lines().filter(|line| line.starts_with(&prefix)) {
        // The open phase a later line is of: named the same and started at the same instant.
        let of = |open: &[usize], phases: &[Phase], name: &str, began: &str| -> usize {
            open.iter()
                .copied()
                .find(|at| phases[*at].name == name && phases[*at].began == instant(began))
                .unwrap_or_else(|| panic!("a line of no phase that started so: {line}"))
        };
        if let Some(held) = started.captures(line) {
            open.push(phases.len());
            phases.push(Phase {
                name: held[1].to_owned(),
                covers: held[3].to_owned(),
                began: instant(&held[2]),
                took: f64::NAN,
                requests: 0,
                points: 0,
                ticks: Vec::new(),
            });
        } else if let Some(held) = ticked.captures(line) {
            let at = of(&open, &phases, &held[1], &held[4]);
            phases[at].ticks.push((count(&held[2]), count(&held[3])));
        } else if let Some(held) = finished.captures(line) {
            let at = of(&open, &phases, &held[1], &held[4]);
            phases[at].requests = count(&held[2]);
            phases[at].points = count(&held[3]);
            phases[at].took = seconds(&held[5]);
            open.retain(|one| *one != at);
        } else {
            panic!("a progress line without its phase's start or duration: {line}");
        }
    }
    assert!(open.is_empty(), "every phase that started ended: {stderr}");
    phases
}
