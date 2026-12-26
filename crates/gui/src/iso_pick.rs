//! The thread that says what the isometric view shows at a point, without anyone waiting for it.

use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use eframe::egui;
use project::{IsoBlocks, IsoHit, IsoPlane, IsoTops, Packs};
use world::Dimension;

use crate::block_name::Ray;
use crate::iso_worker::{IsoOf, REGION_FILES};
use crate::map_worker::SharedPacks;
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
    /// The block right clicked, at this point of the plane.
    Menu(IsoOf, [f64; 2]),
}

impl Ask {
    /// The place of its kind among the four.
    pub fn kind(&self) -> usize {
        match self {
            Ask::Pointer(..) => 0,
            Ask::Middle(..) => 1,
            Ask::Tops(..) => 2,
            Ask::Menu(..) => 3,
        }
    }
}

/// The answer to a question.
pub enum Answer {
    /// What the pointer question saw, and the words for it.
    Pointer(IsoOf, Option<IsoHit>, Option<String>),
    /// What the middle question saw, with the point asked.
    Middle(IsoOf, [f64; 2], Option<IsoHit>),
    /// The top blocks found.
    Tops(Vec<i32>),
    /// What the right click hit.
    Menu(Option<IsoHit>),
}

impl Answer {
    /// The place of the kind of question answered.
    pub fn kind(&self) -> usize {
        match self {
            Answer::Pointer(..) => 0,
            Answer::Middle(..) => 1,
            Answer::Tops(..) => 2,
            Answer::Menu(..) => 3,
        }
    }
}

/// The dimension and height cut of a set of region files.
type Files = (Dimension, Option<i32>);

/// The blocks of the files asked about last: the cut's and the uncut one's.
#[derive(Default)]
struct Held(Vec<(Files, Option<IsoBlocks>)>);

impl Held {
    fn get(
        &mut self,
        world: &World,
        packs: &SharedPacks,
        dir: Option<&Path>,
        dim: Dimension,
        cut: Option<i32>,
    ) -> Option<&mut IsoBlocks> {
        let at = match self.0.iter().position(|(files, _)| *files == (dim, cut)) {
            Some(at) => at,
            None => {
                if self.0.len() == 2 {
                    self.0.remove(0);
                }
                let new = dir.and_then(|d| {
                    // The files say which game they were made with.
                    let packs = &packs.wait().as_ref().ok()?.packs;
                    IsoBlocks::new(&world.open, packs, d, dim, cut)
                });
                self.0.push(((dim, cut), new));
                self.0.len() - 1
            }
        };
        self.0[at].1.as_mut()
    }
}

/// The words for what is seen at `uv`, through water, glass and ice too.
fn name_at(blocks: &mut IsoBlocks, packs: &Packs, of: IsoOf, uv: [f64; 2]) -> Option<String> {
    let mut ray = Ray::default();
    blocks.along(IsoPlane::new(f64::from(of.yaw)), uv, |block, second| {
        ray.take(block, second)
    });
    ray.text(packs)
}

#[derive(Default)]
struct Request {
    asks: [Option<Ask>; 4],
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
    /// Starts the thread for a world; `packs` name its blocks and `ctx` is woken for each
    /// answer.
    pub fn start(
        world: Arc<World>,
        packs: SharedPacks,
        ctx: egui::Context,
        noted: Arc<IsoTops>,
    ) -> Picker {
        let shared = Arc::new(Shared::default());
        let held = Arc::clone(&shared);
        let (send, answers) = channel();
        std::thread::spawn(move || {
            let dir = world.cache.as_ref().map(|c| c.join(REGION_FILES));
            let mut blocks = Held::default();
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
                let mut hit = |of: IsoOf, uv| {
                    let found = blocks.get(&world, &packs, dir.as_deref(), of.dim(), of.cut);
                    found.and_then(|b| b.hit(IsoPlane::new(f64::from(of.yaw)), uv))
                };
                let answer = match ask {
                    Ask::Pointer(of, uv) => {
                        let seen = hit(of, uv);
                        let found = blocks.get(&world, &packs, dir.as_deref(), of.dim(), of.cut);
                        // The packs are read by the time there is a picture to point at.
                        let name = seen.and(found).and_then(|b| {
                            let packs = &packs.wait().as_ref().ok()?.packs;
                            name_at(b, packs, of, uv)
                        });
                        Answer::Pointer(of, seen, name)
                    }
                    Ask::Middle(of, uv) => Answer::Middle(of, uv, hit(of, uv)),
                    Ask::Menu(of, uv) => Answer::Menu(hit(of, uv)),
                    // As on the map, the scale counts the blocks a cut hides too, where the
                    // view has been uncut before.
                    // The regions in memory come first: on a first visit they have no file yet.
                    Ask::Tops(of, columns) => {
                        let mut top = |cut| {
                            let (mut tops, others) = noted.split(of.dim(), cut, &columns);
                            if !others.is_empty() {
                                let found =
                                    blocks.get(&world, &packs, dir.as_deref(), of.dim(), cut);
                                tops.extend(found.into_iter().flat_map(|b| b.tops(others.clone())));
                            }
                            tops
                        };
                        let mut tops = top(None);
                        if tops.is_empty() && of.cut.is_some() {
                            tops = top(of.cut);
                        }
                        Answer::Tops(tops)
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
