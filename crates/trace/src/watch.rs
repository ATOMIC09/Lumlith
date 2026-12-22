//! Following a running render and stopping it.

/// Follows a running render and can stop it.
pub trait Watch: Sync {
    /// `done` of `total` samples are finished (all pixels together). Calls may come from any thread; `done` may arrive out of order.
    fn progress(&self, done: u64, total: u64);
    /// True once the render should stop.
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
