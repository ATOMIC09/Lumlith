//! The thread that says what the isometric view shows at a point, without anyone waiting for it.

use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use eframe::egui;
use project::{IsoBlocks, IsoHit, IsoPlane};

use crate::iso_worker::{IsoOf, REGION_FILES};
use crate::opening::World;

/// A question; only the newest of each kind is answered.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// The block under the pointer, at this point of the plane.
    Pointer(IsoOf, [f64; 2]),
    /// The block in the middle of the view.
    Middle(IsoOf, [f64; 2]),
    /// The top blocks of these columns, for the height scale.
    Tops(IsoOf, Vec<[i32; 2]>),
}

impl Ask {
    fn kind(&self) -> usize {
        match self {
            Ask::Pointer(..) => 0,
            Ask::Middle(..) => 1,
            Ask::Tops(..) => 2,
        }
    }
}

/// The answer to a question.
pub enum Answer {
    /// What the pointer question saw.
    Pointer(IsoOf, Option<IsoHit>),
    /// What the middle question saw, with the point asked.
    Middle(IsoOf, [f64; 2], Option<IsoHit>),
    /// The top blocks found.
    Tops(Vec<i32>),
}

#[derive(Default)]
struct Request {
    asks: [Option<Ask>; 3],
    stop: bool,
}

#[derive(Default)]
struct Shared {
    request: Mutex<Request>,
    changed: Condvar,
}

/// The window's end of the thread, which ends on its own when this is dropped.
pub struct Picker {
    shared: Arc<Shared>,
    answers: Receiver<Answer>,
}

impl Picker {
    /// Starts the thread for a world; `ctx` is woken for each answer.
    pub fn start(world: Arc<World>, ctx: egui::Context) -> Picker {
        let shared = Arc::new(Shared::default());
        let held = Arc::clone(&shared);
        let (send, answers) = channel();
        std::thread::spawn(move || {
            let dir = world.cache.as_ref().map(|c| c.join(REGION_FILES));
            // The blocks of the last dimension and cut asked about.
            let mut blocks: Option<(IsoOf, Option<IsoBlocks>)> = None;
            loop {
                let ask = {
                    let mut request = held.request.lock().unwrap_or_else(PoisonError::into_inner);
                    loop {
                        if request.stop {
                            return;
                        }
                        if let Some(ask) = request.asks.iter_mut().find_map(Option::take) {
                            break ask;
                        }
                        request = held
                            .changed
                            .wait(request)
                            .unwrap_or_else(PoisonError::into_inner);
                    }
                };
                let of = match &ask {
                    Ask::Pointer(of, _) | Ask::Middle(of, _) | Ask::Tops(of, _) => *of,
                };
                let same = |held: &IsoOf| (held.dim(), held.cut) == (of.dim(), of.cut);
                if !blocks.as_ref().is_some_and(|b| same(&b.0)) {
                    let new = dir
                        .as_deref()
                        .and_then(|d| IsoBlocks::new(&world.open, d, of.dim(), of.cut));
                    blocks = Some((of, new));
                }
                let found = blocks.as_mut().and_then(|b| b.1.as_mut());
                let plane = IsoPlane::new(f64::from(of.yaw));
                let answer = match ask {
                    Ask::Pointer(of, uv) => {
                        Answer::Pointer(of, found.and_then(|b| b.hit(plane, uv)))
                    }
                    Ask::Middle(of, uv) => {
                        Answer::Middle(of, uv, found.and_then(|b| b.hit(plane, uv)))
                    }
                    Ask::Tops(_, columns) => {
                        Answer::Tops(found.map_or_else(Vec::new, |b| b.tops(columns)))
                    }
                };
                if send.send(answer).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Picker { shared, answers }
    }

    /// Asks; an older question of the same kind is dropped.
    pub fn ask(&self, ask: Ask) {
        let mut request = self
            .shared
            .request
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let kind = ask.kind();
        request.asks[kind] = Some(ask);
        self.shared.changed.notify_all();
    }

    /// The next answer that has arrived.
    pub fn answer(&self) -> Option<Answer> {
        self.answers.try_recv().ok()
    }
}

impl Drop for Picker {
    fn drop(&mut self) {
        let mut request = self
            .shared
            .request
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        request.stop = true;
        self.shared.changed.notify_all();
    }
}
