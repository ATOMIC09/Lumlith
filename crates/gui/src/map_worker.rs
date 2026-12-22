//! The thread that makes the map tiles of an opened world, and the packs it needs.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use bedrock::tints::BiomeTints;
use eframe::egui;
use map::TileKey;
use project::{Folders, MapShade, Packs, Tile, TileSettings};
use world::{Dimension, RegionPos};

use crate::opening::World;
use crate::shelf::RegionHeights;

/// Said when the game's packs cannot be opened.
pub const NO_PACKS: &str = "Minecraft's resource packs were not found, so the map cannot be \
     drawn. Start chunkray-app with --packs-dir <folder>.";

/// How long one step paints.
const PAINT_FOR: Duration = Duration::from_millis(50);
/// The height-cut caches kept of a world.
const CUT_CACHES: usize = 8;

/// What is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MapOf {
    /// The dimension.
    pub dim: Dimension,
    /// Blocks above this height are left out.
    pub cut: Option<i32>,
}

/// The game's packs as the map uses them.
pub struct MapPacks {
    /// The packs.
    pub packs: Arc<Packs>,
    /// Their biome colours.
    pub tints: Arc<BiomeTints>,
}

/// The packs, once they are read; or why they cannot be.
pub type SharedPacks = Arc<OnceLock<Result<MapPacks, String>>>;

/// Reads the packs on a thread of their own.
pub fn load_packs(folders: Folders, ctx: egui::Context) -> SharedPacks {
    let shared = SharedPacks::default();
    let slot = Arc::clone(&shared);
    std::thread::spawn(move || {
        let loaded = folders
            .open_packs()
            .map_err(|_| NO_PACKS.to_string())
            .and_then(|packs| {
                let tints = packs.load_tints().map_err(|e| e.to_string())?;
                Ok(MapPacks {
                    packs: Arc::new(packs),
                    tints: Arc::new(tints),
                })
            });
        let _ = slot.set(loaded);
        ctx.request_repaint();
    });
    shared
}

/// What one step of the worker gives, or why it ended.
pub enum Message {
    /// The state after a step.
    Step {
        /// What the tiles show.
        of: MapOf,
        /// Each wanted tile; a finished one now belongs to the window.
        tiles: Vec<(TileKey, Tile)>,
        /// The heights of the painted regions.
        tops: Vec<(RegionPos, RegionHeights)>,
        /// The regions the wanted tiles still lack.
        missing: usize,
    },
    /// The worker ended with an error.
    Failed(String),
}

#[derive(Default)]
struct Request {
    of: Option<MapOf>,
    tiles: Vec<TileKey>,
    /// The steps the window had taken over when it asked.
    seen: u64,
    new: bool,
    stop: bool,
}

#[derive(Default)]
struct Shared {
    request: Mutex<Request>,
    changed: Condvar,
}

impl Shared {
    fn change(&self, change: impl FnOnce(&mut Request)) {
        change(&mut self.request.lock().unwrap_or_else(PoisonError::into_inner));
        self.changed.notify_all();
    }

    /// Sleeps until `ready` gives something.
    fn wait_for<R>(&self, mut ready: impl FnMut(&mut Request) -> Option<R>) -> R {
        let mut request = self.request.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(answer) = ready(&mut request) {
                return answer;
            }
            request = self
                .changed
                .wait(request)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// The window's end of a worker.
pub struct MapWorker {
    shared: Arc<Shared>,
    thread: JoinHandle<()>,
}

impl MapWorker {
    /// Starts a worker; its messages arrive on the receiver and `ctx` is woken for each.
    pub fn start(
        world: Arc<World>,
        packs: SharedPacks,
        gpu: gpu::Gpu,
        ctx: egui::Context,
    ) -> (MapWorker, Receiver<Message>) {
        let shared = Arc::new(Shared::default());
        let (send, receive) = channel();
        let held = Arc::clone(&shared);
        let thread = std::thread::spawn(move || {
            // Dropped in reverse order: the channel closes, then the window is woken, so that
            // it notices a thread that ended without a word.
            let _wake = Wake(ctx.clone());
            let send = send;
            // Without packs the window says so itself.
            let Ok(packs) = packs.wait() else {
                return;
            };
            if let Err(e) = work(&held, &world, packs, &gpu, &send, &ctx) {
                let _ = send.send(Message::Failed(e));
                ctx.request_repaint();
            }
        });
        (MapWorker { shared, thread }, receive)
    }

    /// Asks for these tiles, most urgent first; only the newest request counts.
    pub fn want(&self, of: MapOf, tiles: Vec<TileKey>, seen: u64) {
        self.shared.change(|r| {
            r.of = Some(of);
            r.tiles = tiles;
            r.seen = seen;
            r.new = true;
        });
    }

    /// Tells the worker to end, without waiting for it.
    pub fn stop(&self) {
        self.shared.change(|r| r.stop = true);
    }

    /// True once the thread has ended.
    pub fn ended(&self) -> bool {
        self.thread.is_finished()
    }

    /// Waits for the thread.
    pub fn join(self) {
        let _ = self.thread.join();
    }
}

/// Wakes the window when dropped.
struct Wake(egui::Context);

impl Drop for Wake {
    fn drop(&mut self) {
        self.0.request_repaint();
    }
}

/// One map after the other, until told to stop.
fn work(
    shared: &Shared,
    world: &World,
    packs: &MapPacks,
    gpu: &gpu::Gpu,
    send: &Sender<Message>,
    ctx: &egui::Context,
) -> Result<(), String> {
    let tint_colours = packs.tints.colours("plains")?;
    // The window keeps two threads' worth for itself.
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let threads = cores.saturating_sub(2).max(1);
    let mut sent = 0;
    loop {
        let next = shared.wait_for(|r| match r.of {
            _ if r.stop => Some(None),
            Some(of) if !r.tiles.is_empty() => Some(Some(of)),
            _ => None,
        });
        let Some(of) = next else {
            return Ok(());
        };
        let settings = TileSettings {
            dim: of.dim,
            start: project::scan_start(of.dim, of.cut),
            shade: Some(MapShade::default()),
            empty: map::Empty::Black,
            column_tints: true,
            tint_colours,
            cache_dir: world.cache.clone(),
            threads: Some(threads),
        };
        project::with_map_tiles(
            &world.open,
            &packs.packs,
            &packs.tints,
            gpu,
            &settings,
            |tiles| {
                let mut wanted: Vec<TileKey> = Vec::new();
                // The finished tiles sent, each with the number of its step.
                let mut finished: Vec<(u64, TileKey)> = Vec::new();
                loop {
                    // False to leave this map: stop, or another one is asked for.
                    let go_on = shared.wait_for(|r| {
                        if r.stop || (r.new && r.of != Some(of)) {
                            return Some(false);
                        }
                        if std::mem::take(&mut r.new) {
                            // The window may have asked before it had these.
                            finished.retain(|f| f.0 > r.seen);
                            wanted.clone_from(&r.tiles);
                            wanted.retain(|k| finished.iter().all(|f| f.1 != *k));
                        }
                        (!wanted.is_empty()).then_some(true)
                    });
                    if !go_on {
                        return Ok(());
                    }
                    let step = tiles.step(&wanted, PAINT_FOR)?;
                    let states: Vec<_> = wanted.iter().map(|&k| (k, tiles.take(k))).collect();
                    sent += 1;
                    // A taken tile would be made again if it stayed wanted.
                    wanted.clear();
                    for (key, tile) in &states {
                        match tile {
                            Tile::Finished(_) => finished.push((sent, *key)),
                            _ => wanted.push(*key),
                        }
                    }
                    let message = Message::Step {
                        of,
                        tiles: states,
                        tops: step
                            .painted
                            .iter()
                            .filter_map(|&r| {
                                let (tops, floors) = (tiles.tops(r)?, tiles.floors(r)?);
                                Some((r, RegionHeights { tops, floors }))
                            })
                            .collect(),
                        missing: step.missing,
                    };
                    if send.send(message).is_err() {
                        return Ok(());
                    }
                    ctx.request_repaint();
                }
            },
        )
        .and_then(|done: Result<(), project::Error>| done)
        .map_err(|e| e.to_string())?;
        if let (Some(_), Some(cache)) = (of.cut, &world.cache) {
            let _ = project::prune_cut_caches(cache, CUT_CACHES);
        }
    }
}
