//! Following a long job and stopping it.

use std::sync::atomic::{AtomicU64, Ordering};

/// Follows a running job (a scene build, a render) and can stop it.
pub trait Watch: Sync {
    /// `done` of `total` units of work are finished. Calls may come from any thread; `done` may arrive out of order.
    fn progress(&self, done: u64, total: u64);
    /// True once the job should stop.
    fn cancelled(&self) -> bool;
}

/// A [`Watch`] that does nothing and never cancels.
#[derive(Debug, Clone, Copy, Default)]
pub struct Unwatched;

impl Watch for Unwatched {
    fn progress(&self, _done: u64, _total: u64) {}

    fn cancelled(&self) -> bool {
        false
    }
}

/// Frees `value` on a thread of its own, so that a cancelled job ends at once: giving back the
/// memory of a large box takes seconds.
pub fn drop_aside<T: Send + 'static>(value: T) {
    std::thread::spawn(move || drop(value));
}

/// All the parts of a parallel step; `None` when a cancel left one out.
pub(crate) fn whole<T: Send + 'static>(parts: Vec<Option<T>>) -> Option<Vec<T>> {
    if parts.iter().any(Option::is_none) {
        drop_aside(parts);
        return None;
    }
    Some(parts.into_iter().flatten().collect())
}

/// Counts the work of one build for its watch.
pub(crate) struct Progress<'a> {
    watch: &'a dyn Watch,
    done: AtomicU64,
    total: u64,
}

impl<'a> Progress<'a> {
    /// Nothing of `total` units done; the watch is told right away.
    pub fn new(watch: &'a dyn Watch, total: u64) -> Progress<'a> {
        watch.progress(0, total);
        Progress {
            watch,
            done: AtomicU64::new(0),
            total,
        }
    }

    /// `units` more are done.
    pub fn add(&self, units: u64) {
        let done = self.done.fetch_add(units, Ordering::Relaxed) + units;
        self.watch.progress(done, self.total);
    }

    /// `None` once the build should stop.
    pub fn go(&self) -> Option<()> {
        (!self.watch.cancelled()).then_some(())
    }
}
