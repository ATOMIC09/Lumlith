//! Renders that wait their turn: one at a time on a thread of its own, on an open GPU device.

mod handover;
mod one;
mod so_far;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub use handover::Handover;
pub use so_far::Watching;

use crate::{
    Error, JobState, OpenWorld, Packs, Picture, RenderFile, SceneFile, SceneMode, Stage, Tints,
};
use one::{panic_text, render, sentence};

/// What the queue needs from the program around it; called on the queue's thread only.
pub trait QueueHost: Send + Sync + 'static {
    /// Opens the world a scene names; the queue lets go of it once the scene is loaded.
    fn open_world(&self, world: &str) -> Result<Arc<OpenWorld>, Error>;

    /// The game files that draw `world` and their biome tints.
    fn packs(&self, world: &OpenWorld) -> Result<(Arc<Packs>, Arc<Tints>), Error>;

    /// The rows changed.
    fn changed(&self);

    /// Whether the GPU device is lost. A render that fails then waits for another device.
    fn device_lost(&self) -> bool {
        false
    }
}

/// Names one render of a queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RenderId(u64);

/// A render to add.
#[derive(Clone, Debug)]
pub struct RenderOrder {
    /// The view.
    pub scene: SceneFile,
    /// The name to show.
    pub name: String,
    /// The folder the file goes to; it is created.
    pub folder: PathBuf,
    /// The file's name without its extension.
    pub stem: String,
    /// Whether the noise is taken out of the picture.
    pub remove_noise: bool,
    /// The kind of file written; the scene's `image.bits` is not looked at.
    pub file: RenderFile,
    /// A picture to show until there is a result.
    pub picture: Option<Arc<Picture>>,
    /// The opened world the render reads, as it was then; `None` opens the scene's world when
    /// the render starts.
    pub world: Option<Arc<OpenWorld>>,
}

/// Where a render stands.
#[derive(Clone, Debug, PartialEq)]
pub enum RenderState {
    /// Not started.
    Waiting,
    /// Getting ready, with the share done from 0 to 1.
    Loading(f32),
    /// Adding samples.
    Rendering {
        /// Whole samples per pixel done.
        done: u32,
        /// Seconds since the rendering began.
        seconds: f64,
    },
    /// Writing the files.
    Writing,
    /// The file is written.
    Done {
        /// The file.
        file: PathBuf,
        /// Samples per pixel it has: fewer than asked for when it was finished early.
        samples: u32,
        /// Seconds the whole job took.
        seconds: f64,
        /// The longest wait for the GPU in milliseconds; `None` for albedo.
        longest_gpu_ms: Option<f64>,
    },
    /// Nothing was written; a sentence why.
    Failed(String),
}

/// One render as a window shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderRow {
    /// Its name in the queue.
    pub id: RenderId,
    /// The name to show.
    pub name: String,
    /// Width and height of the image.
    pub size: [u32; 2],
    /// Samples per pixel asked for.
    pub samples: u32,
    /// The look.
    pub mode: SceneMode,
    /// The order's picture, the picture so far of a watched render, or the result scaled down
    /// once done.
    pub picture: Option<Arc<Picture>>,
    /// Where it stands.
    pub state: RenderState,
}

/// A render that has not started.
struct Waiting {
    row: RenderRow,
    order: RenderOrder,
}

/// The render the thread works on.
struct Running {
    row: RenderRow,
    /// Kept to add it again if the device is lost.
    order: RenderOrder,
    state: Arc<JobState>,
    /// When the first samples were started.
    rendering_since: Option<Instant>,
    /// Cancelled: it is not shown any more and will write nothing.
    cancelled: bool,
    /// The large picture so far and its samples, while it is watched large.
    large: Option<(u32, Arc<Picture>)>,
}

#[derive(Default)]
struct Lists {
    waiting: Vec<Waiting>,
    running: Option<Running>,
    /// Newest first.
    finished: Vec<RenderRow>,
    next_id: u64,
    quit: bool,
    /// A running render was put back to wait for another device.
    interrupted: bool,
    /// What the window wants to see of the running render.
    watching: Watching,
}

impl Lists {
    /// Gives a render a picture, unless it has its result.
    fn set_picture(&mut self, id: RenderId, picture: Arc<Picture>) {
        let waiting = self.waiting.iter_mut().map(|w| &mut w.row);
        let running = self.running.iter_mut().map(|r| &mut r.row);
        if let Some(row) = waiting
            .chain(running)
            .chain(&mut self.finished)
            .find(|row| row.id == id)
            && !matches!(row.state, RenderState::Done { .. })
        {
            row.picture = Some(picture);
        }
    }
}

struct Shared {
    lists: Mutex<Lists>,
    /// Signalled when there is something to do or the queue ends.
    wake: Condvar,
    /// The window on the device is in use.
    in_use: Arc<AtomicBool>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Lists> {
        // Nothing that can panic halfway runs under the lock.
        self.lists.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A list of renders that run one after the other; dropping it cancels the running one.
pub struct RenderQueue {
    shared: Arc<Shared>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl RenderQueue {
    /// Starts the thread that renders on `gpu`; it sleeps while nothing waits.
    pub fn start(host: impl QueueHost, gpu: gpu::Gpu) -> RenderQueue {
        RenderQueue::resume(host, gpu, Handover::default())
    }

    /// Starts like [`RenderQueue::start`], with the rows another queue handed over.
    pub fn resume(host: impl QueueHost, gpu: gpu::Gpu, handover: Handover) -> RenderQueue {
        let shared = Arc::new(Shared {
            lists: Mutex::new(handover.lists()),
            wake: Condvar::new(),
            in_use: Arc::default(),
        });
        let theirs = Arc::clone(&shared);
        let host: Arc<dyn QueueHost> = Arc::new(host);
        let worker = std::thread::spawn(move || work(&theirs, &host, &gpu));
        RenderQueue {
            shared,
            worker: Mutex::new(Some(worker)),
        }
    }

    /// Says whether the window is in use: then the GPU gets about 10 ms of work at a time, else
    /// about 50 ms, which renders faster. It starts as not in use.
    pub fn set_in_use(&self, in_use: bool) {
        self.shared.in_use.store(in_use, Ordering::Relaxed);
    }

    /// Puts a render at the end of the waiting ones.
    pub fn add(&self, order: RenderOrder) -> RenderId {
        let mut lists = self.shared.lock();
        lists.next_id += 1;
        let id = RenderId(lists.next_id);
        let row = RenderRow {
            id,
            name: order.name.clone(),
            size: [order.scene.image.width, order.scene.image.height],
            // A preview and the game's own light have no samples to count.
            samples: match order.scene.render.mode {
                SceneMode::Preview | SceneMode::Fancy => 0,
                SceneMode::Albedo | SceneMode::Path | SceneMode::Vibrant => {
                    order.scene.render.samples
                }
            },
            mode: order.scene.render.mode,
            picture: order.picture.clone(),
            state: RenderState::Waiting,
        };
        lists.waiting.push(Waiting { row, order });
        self.shared.wake.notify_all();
        id
    }

    /// The running render, then the waiting ones in their order, then the finished ones, newest
    /// first.
    pub fn rows(&self) -> Vec<RenderRow> {
        let lists = self.shared.lock();
        let running = lists.running.as_ref().filter(|r| !r.cancelled).map(|r| {
            let mut row = r.row.clone();
            row.state = running_state(r);
            row
        });
        running
            .into_iter()
            .chain(lists.waiting.iter().map(|w| w.row.clone()))
            .chain(lists.finished.iter().cloned())
            .collect()
    }

    /// Says what the window wants to see of the running render: its row's picture then shows the
    /// samples done so far, renewed about once a second and seldom enough to cost about 3 % of
    /// the render's time. It starts as [`Watching::None`], which costs nothing, and holds for
    /// the renders that follow.
    pub fn watch(&self, want: Watching) {
        let mut lists = self.shared.lock();
        lists.watching = want;
        if !matches!(want, Watching::Large(_))
            && let Some(running) = &mut lists.running
        {
            running.large = None;
        }
    }

    /// The newest large picture of the running render: its id, the samples in it, the picture.
    pub fn large_picture(&self) -> Option<(RenderId, u32, Arc<Picture>)> {
        let lists = self.shared.lock();
        let running = lists.running.as_ref().filter(|r| !r.cancelled)?;
        let (samples, picture) = running.large.as_ref()?;
        Some((running.row.id, *samples, Arc::clone(picture)))
    }

    /// Ends the running render `id` at its next whole pass; it is then written as it is and is
    /// done. Without effect while it loads or is written, and for other rows.
    pub fn finish(&self, id: RenderId) {
        let lists = self.shared.lock();
        let running = lists.running.as_ref().filter(|r| r.row.id == id);
        if let Some(running) = running
            && matches!(running_state(running), RenderState::Rendering { .. })
        {
            running.state.ask_finish();
        }
    }

    /// The file names that renders still to be written will take in `folder`.
    pub fn names_taken(&self, folder: &Path) -> Vec<String> {
        let lists = self.shared.lock();
        let running = lists.running.iter().filter(|r| !r.cancelled);
        running
            .map(|r| &r.order)
            .chain(lists.waiting.iter().map(|w| &w.order))
            .filter(|order| order.folder == folder)
            .map(|order| format!("{}.{}", order.stem, order.file.extension()))
            .collect()
    }

    /// Shows `picture` for a render that has no result yet.
    pub fn set_picture(&self, id: RenderId, picture: Arc<Picture>) {
        self.shared.lock().set_picture(id, picture);
    }

    /// Takes a render out of the list. The running one stops at its next check, at the latest
    /// when its load stage ends, and writes nothing unless it is already naming its files; the
    /// files of a finished one stay.
    pub fn cancel(&self, id: RenderId) {
        let mut lists = self.shared.lock();
        lists.waiting.retain(|w| w.row.id != id);
        lists.finished.retain(|row| row.id != id);
        if let Some(running) = lists.running.as_mut().filter(|r| r.row.id == id) {
            running.cancelled = true;
            running.state.cancel();
        }
    }

    /// Moves a waiting render one place to the front.
    pub fn move_up(&self, id: RenderId) {
        let mut lists = self.shared.lock();
        if let Some(at) = lists.waiting.iter().position(|w| w.row.id == id)
            && at > 0
        {
            lists.waiting.swap(at - 1, at);
        }
    }

    /// Moves a waiting render one place to the back.
    pub fn move_down(&self, id: RenderId) {
        let mut lists = self.shared.lock();
        if let Some(at) = lists.waiting.iter().position(|w| w.row.id == id)
            && at + 1 < lists.waiting.len()
        {
            lists.waiting.swap(at, at + 1);
        }
    }

    /// True while a render is loading, rendering or being written.
    pub fn busy(&self) -> bool {
        self.shared.lock().running.is_some()
    }

    /// Cancels the running render and ends the thread once it has stopped, without waiting for
    /// that; dropping the queue does the same and waits.
    fn stop(&self) {
        let mut lists = self.shared.lock();
        lists.quit = true;
        if let Some(running) = &mut lists.running {
            running.cancelled = true;
            running.state.cancel();
        }
        drop(lists);
        self.shared.wake.notify_all();
    }

    /// Stops the queue and waits for its thread until `until`, longer only while files are being
    /// written. A thread still busy then, as when the driver builds a pipeline, is left to
    /// itself: the queue is for a program that is ending.
    pub fn close(&self, until: Instant) {
        self.stop();
        let mut worker = self.worker.lock().unwrap_or_else(|e| e.into_inner());
        let writing = || {
            let lists = self.shared.lock();
            let running = lists.running.as_ref();
            running.is_some_and(|r| r.state.stage() == Stage::Writing)
        };
        while worker.as_ref().is_some_and(|w| !w.is_finished())
            && (Instant::now() < until || writing())
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        if let Some(worker) = worker.take()
            && worker.is_finished()
        {
            let _ = worker.join();
        }
    }
}

impl Drop for RenderQueue {
    fn drop(&mut self) {
        self.stop();
        let worker = self.worker.get_mut().unwrap_or_else(|e| e.into_inner());
        if let Some(worker) = worker.take() {
            // Panics of renders are caught, so there is nothing to report.
            let _ = worker.join();
        }
    }
}

/// The state of the running render, read from its job.
fn running_state(running: &Running) -> RenderState {
    let (done, total) = running.state.progress();
    match running.state.stage() {
        Stage::World | Stage::Textures | Stage::Tints => {
            RenderState::Loading(running.state.share())
        }
        // The tables are packed and uploaded before the first report.
        Stage::Rendering if total == 0 => RenderState::Loading(running.state.share()),
        Stage::Rendering => RenderState::Rendering {
            done: whole_samples(done, total, running.row.samples),
            seconds: running
                .rendering_since
                .map_or(0.0, |since| since.elapsed().as_secs_f64()),
        },
        _ => RenderState::Writing,
    }
}

/// The samples per pixel that `done` of `total` pixel samples are.
fn whole_samples(done: u64, total: u64, samples: u32) -> u32 {
    (u128::from(done) * u128::from(samples) / u128::from(total.max(1))) as u32
}

/// The queue's thread: takes the first waiting render until the queue ends.
fn work(shared: &Arc<Shared>, host: &Arc<dyn QueueHost>, gpu: &gpu::Gpu) {
    loop {
        let mut lists = shared.lock();
        while !lists.quit && lists.waiting.is_empty() {
            lists = shared.wake.wait(lists).unwrap_or_else(|e| e.into_inner());
        }
        if lists.quit {
            return;
        }
        let Waiting { row, order } = lists.waiting.remove(0);
        let state = Arc::new(listened(shared, host, row.samples));
        lists.running = Some(Running {
            row,
            order: order.clone(),
            state: Arc::clone(&state),
            rendering_since: None,
            cancelled: false,
            large: None,
        });
        drop(lists);
        host.changed();

        let started = Instant::now();
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            render(shared, host.as_ref(), gpu, &order, &state)
        }))
        .unwrap_or_else(|panic| Err(Error::Other(panic_text(panic.as_ref()))));

        // Asked without the lock: it waits for the device.
        let lost = !matches!(outcome, Ok(Some(_))) && host.device_lost();

        let mut lists = shared.lock();
        let Some(running) = lists.running.take() else {
            continue;
        };
        // Stopped by a lost device or a hand-over, not by the user: it waits again.
        let stopped = lost || matches!(outcome, Ok(None));
        if stopped && !running.cancelled {
            lists.put_back(running.row, running.order);
            // The thread of a lost device has nothing more to do.
            if lost {
                drop(lists);
                return;
            }
            continue;
        }
        let mut row = running.row;
        match outcome {
            Ok(Some(written)) => {
                row.picture = Some(Arc::new(written.picture));
                row.state = RenderState::Done {
                    file: written.file,
                    samples: written.samples,
                    seconds: started.elapsed().as_secs_f64(),
                    longest_gpu_ms: written.longest_gpu_ms,
                };
            }
            Ok(None) => {}
            Err(e) => row.state = RenderState::Failed(sentence(&e.to_string())),
        }
        // A cancelled render has no row, whatever it came to.
        if !running.cancelled {
            lists.finished.insert(0, row);
        }
        drop(lists);
        host.changed();
    }
}

/// The job state of a render, which tells the host when the row shows something new.
fn listened(shared: &Arc<Shared>, host: &Arc<dyn QueueHost>, samples: u32) -> JobState {
    let in_use = Arc::clone(&shared.in_use);
    let shared = Arc::clone(shared);
    let host = Arc::clone(host);
    let shown = AtomicU64::new(u64::MAX);
    JobState::listened(in_use, move |state| {
        let (done, total) = state.progress();
        let rendering = state.stage() == Stage::Rendering && total > 0;
        if rendering && let Some(running) = &mut shared.lock().running {
            running.rendering_since.get_or_insert_with(Instant::now);
        }
        let now = (state.stage() as u64) << 40
            | u64::from(rendering) << 39
            | u64::from(whole_samples(done, total, samples));
        if shown.swap(now, Ordering::Relaxed) != now {
            host.changed();
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_never_replaces_a_result() {
        let picture = |width| {
            Arc::new(Picture {
                width,
                height: 1,
                rgba: vec![0; 4 * width as usize],
            })
        };
        let row = |id, state| RenderRow {
            id: RenderId(id),
            name: String::new(),
            size: [16, 16],
            samples: 1,
            mode: SceneMode::Path,
            picture: Some(picture(1)),
            state,
        };
        let done = RenderState::Done {
            file: PathBuf::new(),
            samples: 1,
            seconds: 0.0,
            longest_gpu_ms: None,
        };
        let mut lists = Lists {
            finished: vec![row(1, done), row(2, RenderState::Failed(String::new()))],
            ..Lists::default()
        };
        for id in [1, 2, 3] {
            lists.set_picture(RenderId(id), picture(2));
        }
        let widths: Vec<u32> = lists
            .finished
            .iter()
            .map(|r| r.picture.as_ref().unwrap().width)
            .collect();
        assert_eq!(widths, [1, 2]);
    }
}
