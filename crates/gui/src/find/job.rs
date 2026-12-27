//! Work of the search on a thread of its own, so that no frame waits for it.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use eframe::egui::Context;
use project::{Error, JobState};

/// How long a job runs before its progress is said.
const PATIENCE: Duration = Duration::from_millis(300);
/// How often the progress is drawn anew.
const STEP: Duration = Duration::from_millis(100);

/// A job and, once it has ended, what became of it. Dropping it stops the work.
pub struct Job<T> {
    state: Arc<JobState>,
    from: Receiver<Result<T, String>>,
    begun: Instant,
    done: Option<Result<T, String>>,
}

impl<T: Send + 'static> Job<T> {
    /// Starts `work`, which gives `None` when it was cancelled.
    pub fn start(
        ctx: &Context,
        work: impl FnOnce(&JobState) -> Result<Option<T>, Error> + Send + 'static,
    ) -> Job<T> {
        let state = Arc::new(JobState::default());
        let (send, from) = channel();
        let (held, ctx) = (Arc::clone(&state), ctx.clone());
        std::thread::spawn(move || {
            if let Some(done) = work(&held).map_err(|e| e.to_string()).transpose() {
                let _ = send.send(done);
                ctx.request_repaint();
            }
        });
        Job {
            state,
            from,
            begun: Instant::now(),
            done: None,
        }
    }

    /// Takes over the result if it has come; true while the work goes on, and then another
    /// frame is asked for.
    pub fn poll(&mut self, ctx: &Context) -> bool {
        if self.done.is_none() {
            match self.from.try_recv() {
                Ok(done) => self.done = Some(done),
                Err(TryRecvError::Empty) => ctx.request_repaint_after(STEP),
                Err(TryRecvError::Disconnected) => {
                    self.done = Some(Err("The world could not be read.".to_string()));
                }
            }
        }
        self.done.is_none()
    }

    /// What the work gave.
    pub fn get(&self) -> Option<&Result<T, String>> {
        self.done.as_ref()
    }

    /// Whether the work has gone on long enough for its progress to be said.
    pub fn slow(&self) -> bool {
        self.done.is_none() && self.begun.elapsed() > PATIENCE
    }

    /// The row that says how far it is.
    pub fn words(&self) -> String {
        let (done, total) = self.state.progress();
        format!("Reading the world, {} %", done * 100 / total.max(1))
    }
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.state.cancel();
    }
}
