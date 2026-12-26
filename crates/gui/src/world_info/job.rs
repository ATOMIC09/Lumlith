//! Reading what the panel says, on threads of their own: the window never waits for them.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use eframe::egui::Context;
use project::{Counts, JobState, OpenWorld};

/// A value that arrives from a thread.
pub struct Later<T>(Arc<OnceLock<Option<T>>>);

impl<T: Send + Sync + 'static> Later<T> {
    /// Runs `read` on a new thread and calls `done` when its answer is there.
    pub fn start(
        read: impl FnOnce() -> Option<T> + Send + 'static,
        done: impl FnOnce() + Send + 'static,
    ) -> Later<T> {
        let answer = Arc::new(OnceLock::new());
        let theirs = Arc::clone(&answer);
        std::thread::spawn(move || {
            // A thread that panics must not leave the panel waiting.
            let read = catch_unwind(AssertUnwindSafe(read)).ok().flatten();
            let _ = theirs.set(read);
            done();
        });
        Later(answer)
    }

    /// `None` until the thread has ended; `Some(None)` if it has no answer.
    pub fn get(&self) -> Option<Option<&T>> {
        self.0.get().map(Option::as_ref)
    }
}

/// What the counting threads need to wake the window.
pub struct Watching {
    ctx: Mutex<Context>,
    /// The panel is on screen.
    shown: AtomicBool,
    percent: AtomicU64,
}

impl Watching {
    fn wake(&self) {
        if self.shown.load(Ordering::Relaxed) {
            let ctx = self.ctx.lock().unwrap_or_else(PoisonError::into_inner);
            ctx.request_repaint();
        }
    }

    /// Says whether the panel is on screen, and of which window: it may have been made anew.
    pub fn show(&self, ctx: &Context, shown: bool) {
        self.shown.store(shown, Ordering::Relaxed);
        let mut held = self.ctx.lock().unwrap_or_else(PoisonError::into_inner);
        if *held != *ctx {
            *held = ctx.clone();
        }
    }
}

fn percent((done, total): (u64, u64)) -> u64 {
    (done * 100).checked_div(total).unwrap_or(0)
}

/// The counting of a world's chunks; dropping it stops the threads soon.
pub struct Count {
    pub state: Arc<JobState>,
    pub watching: Arc<Watching>,
    pub counts: Later<Counts>,
}

impl Count {
    /// Starts counting on all cores but two, at least one.
    pub fn start(world: Arc<OpenWorld>, ctx: &Context) -> Count {
        let watching = Arc::new(Watching {
            ctx: Mutex::new(ctx.clone()),
            shown: AtomicBool::new(true),
            percent: AtomicU64::new(0),
        });
        let theirs = Arc::clone(&watching);
        let state = Arc::new(JobState::listened(Arc::default(), move |state| {
            // Only a change of the number shown wakes the window.
            let now = percent(state.progress());
            if theirs.percent.swap(now, Ordering::Relaxed) != now {
                theirs.wake();
            }
        }));
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let threads = cores.saturating_sub(2).max(1);
        let job = Arc::clone(&state);
        let done = Arc::clone(&watching);
        let counts = Later::start(
            move || world.count(threads, &job).ok().flatten(),
            move || done.wake(),
        );
        Count {
            state,
            watching,
            counts,
        }
    }

    /// The finished share in per cent.
    pub fn percent(&self) -> u64 {
        percent(self.state.progress())
    }
}

impl Drop for Count {
    fn drop(&mut self) {
        self.state.cancel();
    }
}
