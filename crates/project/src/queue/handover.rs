//! What a queue leaves behind when its GPU device is lost, for the queue on the next one.

use std::time::{Duration, Instant};

use super::{Lists, RenderOrder, RenderQueue, RenderRow, Waiting};

/// The rows of a queue: those that wait, with their orders, and the finished ones.
#[derive(Default)]
pub struct Handover {
    waiting: Vec<Waiting>,
    finished: Vec<RenderRow>,
    next_id: u64,
    interrupted: bool,
}

impl Handover {
    /// Whether a running render was stopped; it is now the first that waits.
    pub fn interrupted(&self) -> bool {
        self.interrupted
    }

    /// The lists the next queue starts with.
    pub(super) fn lists(self) -> Lists {
        Lists {
            waiting: self.waiting,
            finished: self.finished,
            next_id: self.next_id,
            ..Lists::default()
        }
    }
}

impl Lists {
    /// Puts a render that was running back to the front of the waiting ones.
    pub(super) fn put_back(&mut self, row: RenderRow, order: RenderOrder) {
        self.waiting.insert(0, Waiting { row, order });
        self.interrupted = true;
    }

    /// Takes all rows out; a render still running is given up and waits again.
    fn hand_over(&mut self) -> Handover {
        if let Some(running) = self.running.take()
            && !running.cancelled
        {
            self.put_back(running.row, running.order);
        }
        Handover {
            waiting: std::mem::take(&mut self.waiting),
            finished: std::mem::take(&mut self.finished),
            next_id: self.next_id,
            interrupted: std::mem::take(&mut self.interrupted),
        }
    }
}

impl RenderQueue {
    /// Ends the queue and gives its rows. The thread is waited for no longer than `wait`; the
    /// running render waits again, unless it was already naming its files.
    pub fn hand_over(&self, wait: Duration) -> Handover {
        let mut lists = self.shared.lock();
        lists.quit = true;
        if let Some(running) = &lists.running {
            running.state.cancel();
        }
        drop(lists);
        self.shared.wake.notify_all();

        let deadline = Instant::now() + wait;
        let mut worker = self.worker.lock().unwrap_or_else(|e| e.into_inner());
        while worker.as_ref().is_some_and(|w| !w.is_finished()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        // One that hangs is left to itself; it writes nothing once its row is taken.
        if let Some(worker) = worker.take()
            && worker.is_finished()
        {
            let _ = worker.join();
        }
        self.shared.lock().hand_over()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use world::Dimension;

    use super::super::{RenderId, RenderState, Running};
    use super::*;
    use crate::{JobState, SceneBox, SceneFile};

    fn row(id: u64, state: RenderState) -> RenderRow {
        RenderRow {
            id: RenderId(id),
            name: String::new(),
            size: [16, 16],
            samples: 1,
            mode: crate::SceneMode::Path,
            picture: None,
            state,
        }
    }

    fn order() -> RenderOrder {
        let bounds = SceneBox {
            min: [0, 0, 0],
            max: [16, 16, 16],
        };
        RenderOrder {
            scene: SceneFile::for_box("w".to_string(), Dimension::Overworld, bounds),
            name: String::new(),
            folder: PathBuf::new(),
            stem: String::new(),
            remove_noise: true,
            file: Default::default(),
            picture: None,
            world: None,
        }
    }

    fn lists(cancelled: bool) -> Lists {
        Lists {
            waiting: [2, 3]
                .map(|id| Waiting {
                    row: row(id, RenderState::Waiting),
                    order: order(),
                })
                .into(),
            running: Some(Running {
                row: row(1, RenderState::Waiting),
                order: order(),
                state: Arc::new(JobState::default()),
                rendering_since: None,
                cancelled,
                large: None,
            }),
            finished: vec![row(0, RenderState::Failed(String::new()))],
            next_id: 3,
            ..Lists::default()
        }
    }

    fn ids(handover: &Handover) -> Vec<u64> {
        handover.waiting.iter().map(|w| w.row.id.0).collect()
    }

    #[test]
    fn the_running_render_waits_first_and_the_others_keep_their_order() {
        let handover = lists(false).hand_over();
        assert!(handover.interrupted());
        assert_eq!(ids(&handover), [1, 2, 3]);
        let next = handover.lists();
        assert_eq!((next.finished.len(), next.next_id), (1, 3));
        assert!(!next.quit && !next.interrupted && next.running.is_none());
    }

    #[test]
    fn a_cancelled_render_does_not_come_back() {
        let handover = lists(true).hand_over();
        assert!(!handover.interrupted());
        assert_eq!(ids(&handover), [2, 3]);
    }
}
