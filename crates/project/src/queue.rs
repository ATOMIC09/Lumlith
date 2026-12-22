//! Renders that wait their turn: one at a time on a thread of its own, on an open GPU device.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Instant;

use bedrock::tints::BiomeTints;
use trace::Watch;

use crate::queue_files::{Parts, thumbnail};
use crate::{
    Device, Error, JobState, LoadedScene, Mode, OpenWorld, Outputs, Pace, Packs, Picture,
    RenderJob, SceneFile, Stage,
};

/// What the queue needs from the program around it; called on the queue's thread only.
pub trait QueueHost: Send + Sync + 'static {
    /// Opens the world a scene names; the queue lets go of it once the scene is loaded.
    fn open_world(&self, world: &str) -> Result<Arc<OpenWorld>, Error>;

    /// The resource packs and their biome tints.
    fn packs(&self) -> Result<(Arc<Packs>, Arc<BiomeTints>), Error>;

    /// The rows changed.
    fn changed(&self);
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
    /// The folder the files go to; it is created.
    pub folder: PathBuf,
    /// The files' name without an extension.
    pub stem: String,
    /// A picture to show until there is a result.
    pub picture: Option<Arc<Picture>>,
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
    /// The files are written.
    Done {
        /// The PNG; the scene file beside it has the same stem.
        png: PathBuf,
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
    /// The order's picture, or the result scaled down once done.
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
    state: Arc<JobState>,
    /// When the first samples were started.
    rendering_since: Option<Instant>,
    /// Cancelled: it is not shown any more and will write nothing.
    cancelled: bool,
}

#[derive(Default)]
struct Lists {
    waiting: Vec<Waiting>,
    running: Option<Running>,
    /// Newest first.
    finished: Vec<RenderRow>,
    next_id: u64,
    quit: bool,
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
    worker: Option<JoinHandle<()>>,
}

impl RenderQueue {
    /// Starts the thread that renders on `gpu`; it sleeps while nothing waits.
    pub fn start(host: impl QueueHost, gpu: gpu::Gpu) -> RenderQueue {
        let shared = Arc::new(Shared {
            lists: Mutex::default(),
            wake: Condvar::new(),
            in_use: Arc::default(),
        });
        let theirs = Arc::clone(&shared);
        let host: Arc<dyn QueueHost> = Arc::new(host);
        let worker = std::thread::spawn(move || work(&theirs, &host, &gpu));
        RenderQueue {
            shared,
            worker: Some(worker),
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
            samples: order.scene.render.samples,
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
}

impl Drop for RenderQueue {
    fn drop(&mut self) {
        let mut lists = self.shared.lock();
        lists.quit = true;
        if let Some(running) = &mut lists.running {
            running.cancelled = true;
            running.state.cancel();
        }
        drop(lists);
        self.shared.wake.notify_all();
        if let Some(worker) = self.worker.take() {
            // Panics of renders are caught, so there is nothing to report.
            let _ = worker.join();
        }
    }
}

/// The state of the running render, read from its job.
fn running_state(running: &Running) -> RenderState {
    let (done, total) = running.state.progress();
    match running.state.stage() {
        Stage::World => RenderState::Loading(0.1),
        Stage::Textures => RenderState::Loading(0.5),
        Stage::Tints => RenderState::Loading(0.65),
        // The tables are packed and uploaded before the first report.
        Stage::Rendering if total == 0 => RenderState::Loading(0.85),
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
        let id = row.id;
        let state = Arc::new(listened(shared, host, row.samples));
        lists.running = Some(Running {
            row,
            state: Arc::clone(&state),
            rendering_since: None,
            cancelled: false,
        });
        drop(lists);
        host.changed();

        let started = Instant::now();
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            render(shared, host.as_ref(), gpu, id, &order, &state)
        }))
        .unwrap_or_else(|panic| Err(Error::Other(panic_text(panic.as_ref()))));

        let mut lists = shared.lock();
        let Some(running) = lists.running.take() else {
            continue;
        };
        let mut row = running.row;
        match outcome {
            Ok(Some(written)) => {
                row.picture = Some(Arc::new(written.picture));
                row.state = RenderState::Done {
                    png: written.png,
                    seconds: started.elapsed().as_secs_f64(),
                    longest_gpu_ms: written.longest_gpu_ms,
                };
            }
            Ok(None) => {}
            Err(e) => row.state = RenderState::Failed(e.to_string()),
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

/// What a finished render left.
struct Written {
    png: PathBuf,
    picture: Picture,
    longest_gpu_ms: Option<f64>,
}

/// Renders one order and writes its files; `None` when it was cancelled.
fn render(
    shared: &Shared,
    host: &dyn QueueHost,
    gpu: &gpu::Gpu,
    id: RenderId,
    order: &RenderOrder,
    state: &JobState,
) -> Result<Option<Written>, Error> {
    let scene = &order.scene;
    scene.validate()?;
    check_size(scene, gpu)?;
    std::fs::create_dir_all(&order.folder).map_err(|e| {
        Error::Other(format!(
            "cannot make the folder {}: {e}; choose another folder",
            order.folder.display()
        ))
    })?;
    if state.cancelled() {
        return Ok(None);
    }
    let Some(loaded) = load(host, scene, state)? else {
        return Ok(None);
    };
    let parts = Parts::new(&order.folder, &order.stem, id.0);
    let job = RenderJob {
        camera: scene.camera(),
        settings: scene.settings(None),
        mode: scene.mode(),
        device: Device::Open(gpu.clone()),
        aimed: scene.render.aimed_rays,
        outputs: Outputs {
            png: parts.png.clone(),
            depth: scene.png_depth(),
            exr: None,
        },
        pace: Pace::Window,
    };
    let result = job.run(&loaded, state).map_err(|e| {
        if state.stage() == Stage::Writing {
            Error::Other(format!(
                "cannot write the picture: {e}; choose another folder"
            ))
        } else {
            e
        }
    })?;
    let Some(result) = result else {
        return Ok(None);
    };
    drop(loaded);
    // The last chance to cancel: from here on the files get their names.
    if shared.lock().running.as_ref().is_none_or(|r| r.cancelled) {
        return Ok(None);
    }
    let image = &result.image;
    let picture = thumbnail(image.width, image.height, &image.rgb);
    let png = parts.place(&order.folder, &order.stem, scene)?;
    Ok(Some(Written {
        png,
        picture,
        longest_gpu_ms: result.gpu.and_then(|g| g.longest_ms),
    }))
}

/// Refuses an image that would not fit into one buffer of the device.
fn check_size(scene: &SceneFile, gpu: &gpu::Gpu) -> Result<(), Error> {
    let limits = gpu.device.limits();
    // Path mode keeps three sums per pixel, albedo one word.
    let bytes = match scene.mode() {
        Mode::Albedo => 4,
        Mode::Path(_) => 12,
    };
    let most = limits
        .max_storage_buffer_binding_size
        .min(limits.max_buffer_size)
        / bytes;
    let (width, height) = (scene.image.width, scene.image.height);
    if u64::from(width) * u64::from(height) > most {
        return Err(Error::Other(format!(
            "the picture of {width} x {height} is too large for this GPU; \
             make it smaller, at most {most} pixels"
        )));
    }
    Ok(())
}

/// Opens the world and loads the scene, holding the world only for this long.
fn load(
    host: &dyn QueueHost,
    scene: &SceneFile,
    state: &JobState,
) -> Result<Option<LoadedScene>, Error> {
    let bbox = scene.render_box()?;
    let (packs, tints) = host.packs()?;
    let colours = tints
        .colours(scene.biome.as_deref().unwrap_or("plains"))
        .map_err(|e| Error::Other(format!("the scene's biome: {e}")))?;
    let opened = host.open_world(&scene.world).map_err(world_sentence)?;
    // Without a biome each column takes its tint from the world's own biomes.
    let world_tints = scene.biome.is_none();
    LoadedScene::load(&opened, &packs, &tints, colours, world_tints, bbox, state)
}

/// Adds what to do to the reason why a world did not open.
fn world_sentence(e: Error) -> Error {
    let advice = match e {
        Error::NotAWorld(_) => "put the world back, or open it again and add the render again",
        Error::Changed(_) | Error::InUse(_) => "close the game and add the render again",
        _ => return e,
    };
    Error::Other(format!("{e}; {advice}"))
}

/// The sentence for a render that panicked.
fn panic_text(panic: &(dyn Any + Send)) -> String {
    let text = panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("no reason given");
    format!("the render stopped with an internal error: {text}")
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
            picture: Some(picture(1)),
            state,
        };
        let done = RenderState::Done {
            png: PathBuf::new(),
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
