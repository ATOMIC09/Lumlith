//! Saving the map or the isometric view as one picture: the sizes offered for the map and the
//! job that draws and writes either.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eframe::egui;
use map::MapLevel;
use project::{Device, ISO_SAVE_BUDGET, IsoJob, JobState, MapJob, Stage};

use crate::iso_worker::{IsoOf, REGION_FILES, settings_of};
use crate::map_worker::{MapOf, MapPacks, SharedPacks};
use crate::opening::World;
use crate::save::free_path;
use crate::view::MapView;

/// The scales offered, the sharpest first: blocks per pixel and pixels per block.
pub const SCALES: [(usize, usize); 7] = [(1, 16), (1, 4), (1, 1), (2, 1), (4, 1), (8, 1), (16, 1)];

/// Where the parts of the job end in [`MapSave::share`], in millionths. For a whole dimension of
/// 270 million pixels the regions took 13 s scanned and 1.6 s cached, the drawing, which tells
/// nothing of itself, 0.8 to 1.9 s, and the writing 2.8 s.
const REGIONS_END: u32 = 650_000;
const DRAWING_END: u32 = 750_000;
/// The most said before the file is in its place.
const ALMOST: u32 = 999_000;
/// Where the search for the edges of the land ends in an isometric picture of all of it.
const EDGES_END: u32 = 150_000;
/// Nothing is said of the time left before this much of the drawing has been seen.
const LEFT_AFTER: Duration = Duration::from_secs(10);
/// How long a step of an isometric picture draws, and how long it then leaves the card to the
/// window.
pub const ISO_STEP: Duration = Duration::from_millis(8);
pub const ISO_REST: Duration = Duration::from_millis(4);
const WHOLE: u32 = 1_000_000;

/// The least time between two wakings of the window.
const WAKE_EVERY: Duration = Duration::from_millis(100);

/// One size a map can be saved at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    /// The scale.
    pub level: MapLevel,
    /// Width and height of the picture.
    pub pixels: [u32; 2],
}

impl Size {
    /// The scale in words.
    pub fn label(&self) -> String {
        match (self.level.blocks_per_pixel(), self.level.pixels_per_block()) {
            (1, 1) => "1 pixel per block".to_string(),
            (1, p) => format!("{p} pixels per block"),
            (n, _) => format!("1 pixel per {n} blocks"),
        }
    }
}

/// The scales of `area` whose picture is drawn, the sharpest first; none for an empty area.
fn fitting(area: [i32; 4]) -> impl Iterator<Item = Size> {
    let [w, h] = [0, 1].map(|i| (i64::from(area[i + 2]) - i64::from(area[i])).max(0) as u64);
    SCALES.into_iter().filter_map(move |(n, p)| {
        // As a map job counts them.
        let [width, height] = [w, h].map(|side| (side * p as u64).div_ceil(n as u64));
        let pixels = width.checked_mul(height)?;
        (pixels > 0 && pixels <= project::MAX_PIXELS).then(|| Size {
            level: MapLevel::new(n, p).expect("a scale of the map"),
            pixels: [width as u32, height as u32],
        })
    })
}

/// The sizes for a whole dimension with these block bounds `[x0, z0, x1, z1]`, max exclusive.
pub fn whole(bounds: [i32; 4]) -> Vec<Size> {
    fitting(bounds).take(3).collect()
}

/// The blocks of the resting `view`, cut to the dimension's `bounds`; empty when they are apart.
pub fn view_area(view: &MapView, bounds: [i32; 4]) -> [i32; 4] {
    let [x0, z0, x1, z1] = view.area();
    let (x0, z0) = (x0.max(bounds[0]), z0.max(bounds[1]));
    [x0, z0, x1.min(bounds[2]).max(x0), z1.min(bounds[3]).max(z0)]
}

/// The sizes for the part in view that are sharper than the screen, which shows it at `shown`.
pub fn in_view(area: [i32; 4], shown: MapLevel) -> Vec<Size> {
    let sharper = |l: MapLevel| {
        l.pixels_per_block() * shown.blocks_per_pixel()
            > shown.pixels_per_block() * l.blocks_per_pixel()
    };
    fitting(area).filter(|s| sharper(s.level)).take(2).collect()
}

/// What to save.
pub struct Request {
    /// The opened world.
    pub world: Arc<World>,
    /// The game's packs.
    pub packs: SharedPacks,
    /// The window's graphics device.
    pub gpu: gpu::Gpu,
    /// What is saved.
    pub what: What,
    /// The path chosen.
    pub path: PathBuf,
}

/// What a picture shows and at which scale.
#[derive(Clone, Copy, Debug)]
pub enum What {
    /// The map.
    Map {
        /// What the map shows.
        of: MapOf,
        /// The blocks `[x0, z0, x1, z1]`; `None` for all of the dimension.
        area: Option<[i32; 4]>,
        /// The scale of the picture.
        level: MapLevel,
    },
    /// The isometric view.
    Iso {
        /// What the view shows.
        of: IsoOf,
        /// The pixels `[u0, v0, u1, v1]` of the view's plane at the scale; `None` for all of
        /// the land.
        area: Option<[i64; 4]>,
        /// The scale of the picture.
        level: MapLevel,
    },
}

/// How a save ended: the file written, `None` after a cancel, or what to tell.
pub type Saved = Result<Option<PathBuf>, String>;

/// A picture of the map being drawn and written on a thread of its own. Dropping it cancels the
/// job and waits until it has left nothing half done.
pub struct MapSave {
    state: Arc<JobState>,
    share: Arc<AtomicU32>,
    /// The seconds still to go of an isometric picture, once they can be told.
    left: Arc<Mutex<Option<f64>>>,
    cancelled: Arc<AtomicBool>,
    done: Receiver<Saved>,
    thread: Option<JoinHandle<()>>,
}

impl MapSave {
    /// Starts the job; `ctx` is woken as it goes on and when it ends.
    pub fn start(request: Request, ctx: egui::Context) -> MapSave {
        MapSave::watched(request, ctx, |_, _| {})
    }

    /// [`MapSave::start`] with `seen` called after each change, with the share then.
    fn watched(
        request: Request,
        ctx: egui::Context,
        seen: impl Fn(&JobState, f32) + Send + Sync + 'static,
    ) -> MapSave {
        let share = Arc::new(AtomicU32::new(0));
        let cancelled = Arc::new(AtomicBool::new(false));
        let (told, woken) = (Arc::clone(&share), ctx.clone());
        let left = Arc::new(Mutex::new(None));
        let (told_left, drawing) = (Arc::clone(&left), Mutex::new(None));
        // Where the drawing of an isometric picture begins in the share.
        let iso = match request.what {
            What::Map { .. } => None,
            What::Iso { area, .. } => Some(area.map_or(EDGES_END, |_| 0)),
        };
        let state = Arc::new(JobState::listened(Arc::default(), move |state| {
            let (stage, progress) = (state.stage(), state.progress());
            let now = match iso {
                None => share_of(stage, progress),
                Some(from) => iso_share(from, stage, progress),
            };
            if iso.is_some() && stage == Stage::Drawing {
                let mut since = drawing.lock().unwrap_or_else(PoisonError::into_inner);
                let since: &mut Instant = since.get_or_insert_with(Instant::now);
                let mut left = told_left.lock().unwrap_or_else(PoisonError::into_inner);
                *left = time_left(since.elapsed(), progress);
            }
            // Reports of several threads may arrive out of order.
            let now = now.max(told.fetch_max(now, Ordering::Relaxed));
            woken.request_repaint_after(WAKE_EVERY);
            seen(state, now as f32 / WHOLE as f32);
        }));
        let (send, done) = channel();
        let (job, stop, whole) = (
            Arc::clone(&state),
            Arc::clone(&cancelled),
            Arc::clone(&share),
        );
        let thread = std::thread::spawn(move || {
            let saved = run(request, &job, &stop);
            if matches!(saved, Ok(Some(_))) {
                whole.store(WHOLE, Ordering::Relaxed);
            }
            let _ = send.send(saved);
            ctx.request_repaint();
        });
        MapSave {
            state,
            share,
            left,
            cancelled,
            done,
            thread: Some(thread),
        }
    }

    /// How far the job is, from 0 to 1, rising only; 1 once the file is written.
    pub fn share(&self) -> f32 {
        self.share.load(Ordering::Relaxed) as f32 / WHOLE as f32
    }

    /// The seconds still to go, where the job can tell them.
    pub fn left(&self) -> Option<f64> {
        *self.left.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks the job to stop, without waiting for it.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.state.cancel();
    }

    /// How the job ended, once it has; told once.
    pub fn done(&mut self) -> Option<Saved> {
        match self.done.try_recv() {
            Ok(saved) => Some(saved),
            Err(TryRecvError::Empty) => None,
            // The thread ended without a word, unless its answer was already taken.
            Err(TryRecvError::Disconnected) => self
                .thread
                .take()
                .and_then(|t| t.join().err())
                .map(|_| Err("The map could not be saved.".to_string())),
        }
    }
}

impl Drop for MapSave {
    fn drop(&mut self) {
        self.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The share, in millionths, at `done` of `total` of a stage.
fn share_of(stage: Stage, (done, total): (u64, u64)) -> u32 {
    let part =
        |from: u32, to: u32| from + (done.min(total) * u64::from(to - from) / total.max(1)) as u32;
    match stage {
        Stage::Regions => part(0, REGIONS_END),
        Stage::Drawing => REGIONS_END,
        Stage::Writing => part(DRAWING_END, ALMOST),
        _ => 0,
    }
}

/// [`share_of`] for an isometric picture, whose drawing begins at `from`.
fn iso_share(from: u32, stage: Stage, (done, total): (u64, u64)) -> u32 {
    let part =
        |from: u32, to: u32| from + (done.min(total) * u64::from(to - from) / total.max(1)) as u32;
    match stage {
        Stage::Regions => part(0, EDGES_END),
        Stage::Drawing => part(from, ALMOST),
        _ => 0,
    }
}

/// The seconds still to go after `taken` for `done` of `total` tiles; nothing at first.
fn time_left(taken: Duration, (done, total): (u64, u64)) -> Option<f64> {
    (taken >= LEFT_AFTER && done > 0)
        .then(|| taken.as_secs_f64() * total.saturating_sub(done) as f64 / done as f64)
}

/// Draws the picture as the window shows it and writes it.
fn run(request: Request, state: &JobState, cancelled: &AtomicBool) -> Saved {
    let failed = |e: &dyn std::fmt::Display| format!("The map could not be saved. {e}");
    // The packs are read on a thread of their own and may not be there yet.
    let packs = loop {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        match request.packs.get() {
            Some(packs) => break packs.as_ref().map_err(|e| failed(e))?,
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let (of, area, level) = match request.what {
        What::Map { of, area, level } => (of, area, level),
        What::Iso { of, area, level } => {
            let cache = request.world.cache.as_ref().map(|c| c.join(REGION_FILES));
            let job = IsoJob {
                // Half of them, so that the window stays quick.
                settings: settings_of(of, cache, ISO_SAVE_BUDGET, (cores / 2).max(1)),
                level,
                area,
                step: ISO_STEP,
                rest: ISO_REST,
            };
            return save_iso(&job, &request, packs, state).map_err(|e| failed(&e));
        }
    };
    let job = MapJob {
        dim: of.dim,
        start: project::scan_start(of.dim, of.cut),
        area,
        blocks_per_pixel: level.blocks_per_pixel(),
        pixels_per_block: level.pixels_per_block(),
        shade: of.light.shade(level),
        biome_colours: false,
        empty: map::Empty::Black,
        column_tints: true,
        tint_colours: packs.tints.colours("plains").map_err(|e| failed(&e))?,
        cache_dir: request.world.cache.clone(),
        // Half of them, so that the window stays quick.
        threads: Some((cores / 2).max(1)),
        device: Device::Open(request.gpu),
    };
    let drawing = job
        .draw(&request.world.open, &packs.packs, &packs.tints, state)
        .map_err(|e| failed(&e))?;
    let Some(drawing) = drawing else {
        return Ok(None);
    };
    let path = target(&request.path).map_err(|e| failed(&e))?;
    let written = project::write_map_png_watched(&path, &drawing.image, state);
    Ok(written.map_err(|e| failed(&e))?.then_some(path))
}

/// Draws and writes an isometric picture; `None` after a cancel.
fn save_iso(
    job: &IsoJob,
    request: &Request,
    packs: &MapPacks,
    state: &JobState,
) -> Result<Option<PathBuf>, String> {
    let path = target(&request.path).map_err(|e| e.to_string())?;
    let open = &request.world.open;
    let saved = job
        .save(open, &packs.packs, &packs.tints, &request.gpu, &path, state)
        .map_err(|e| e.to_string())?;
    Ok(saved.map(|_| path))
}

/// The file for the path chosen. With the ending the "Save as" window has asked before replacing;
/// without it the ending is added, and no file is replaced.
fn target(chosen: &Path) -> std::io::Result<PathBuf> {
    let chosen = std::path::absolute(chosen)?;
    if chosen
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("png"))
    {
        return Ok(chosen);
    }
    let (Some(dir), Some(name)) = (chosen.parent(), chosen.file_name()) else {
        return Err(std::io::ErrorKind::InvalidInput.into());
    };
    Ok(free_path(dir, &format!("{}.png", name.to_string_lossy())))
}

#[cfg(test)]
mod tests;
