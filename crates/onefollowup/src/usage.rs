//! The labels every GitHub request a verb makes is recorded under.
//!
//! onetaskgraph records each request its GitHub Projects source sends into the local usage
//! store `onevcs_usage` keeps, under the labels the calling thread carries: those inherited
//! through `ONEVCS_USAGE_LABELS`, overlaid by these. A verb's store runs on one current-thread
//! runtime, so every request it sends is recorded on the thread these are laid over.

use std::cell::Cell;

/// The label naming the verb as the command line spells it: `prepare`, `comments answer`.
const VERB_LABEL: &str = "onefollowup.verb";

/// The label naming the run whose follow-ups a verb handles: its batch id, which stands where
/// the record formats say `run`.
const RUN_LABEL: &str = "onefollowup.run";

thread_local! {
    /// Whether this thread is running a verb already, so one verb calling another — `comments
    /// answer` gathering — keeps the labels of the verb that was run.
    static IN_VERB: Cell<bool> = const { Cell::new(false) };
}

/// Run `work` with every GitHub request it makes recorded under `verb` and, for a verb over
/// one run's follow-ups, that `run`; inside another verb, under that verb's labels alone.
pub(crate) fn labelled<T>(verb: &str, run: Option<&str>, work: impl FnOnce() -> T) -> T {
    struct Outermost;
    impl Drop for Outermost {
        fn drop(&mut self) {
            IN_VERB.set(false);
        }
    }
    if IN_VERB.replace(true) {
        return work();
    }
    let _outermost = Outermost;
    let mut labels = vec![(VERB_LABEL, verb)];
    labels.extend(run.map(|run| (RUN_LABEL, run)));
    onevcs_usage::with_labels(&labels, work)
}
