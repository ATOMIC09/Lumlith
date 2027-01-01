//! The thread that makes the map tiles of an opened world, and the packs it needs.

use std::cell::Cell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use eframe::egui;
use map::{MapLevel, TileKey};
use project::{Packs, Places, Tile, TileSettings, Tints};
use world::{Dimension, RegionPos};

use crate::block_name::Named;
use crate::chunk_grid::Lines;
use crate::light::Light;
use crate::opening::World;
use crate::save_picture::{self, Take};
use crate::shelf::RegionHeights;

/// Said when the game's packs cannot be opened.
pub const NO_PACKS: &str = if cfg!(target_os = "linux") {
    "Could not open Minecraft Bedrock's textures. Choose the game's resource_packs folder."
} else {
    "Minecraft for Windows was not found. Lumlith takes the textures from it."
};

/// How long one step paints.
const PAINT_FOR: Duration = Duration::from_millis(50);
/// The height-cut caches kept of a world.
const CUT_CACHES: usize = 8;
/// The most bytes of runs kept, from which a new height is painted without reading the world.
const RUN_LIMIT: usize = 1 << 30;
/// The regions whose heights are told after a drag, in one step.
const TOLD: usize = 8;

/// What is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MapOf {
    /// The dimension.
    pub dim: Dimension,
    /// Blocks above this height are left out.
    pub cut: Option<i32>,
    /// The sun and the water.
    pub light: Light,
}

impl MapOf {
    /// The same whatever the light: heights do not depend on it.
    pub fn unlit(self) -> MapOf {
        MapOf {
            light: Light::default(),
            ..self
        }
    }
}

/// The game's packs as the map uses them.
pub struct MapPacks {
    /// The packs.
    pub packs: Arc<Packs>,
    /// Their biome colours.
    pub tints: Arc<Tints>,
}

/// The packs, once they are read; or why they cannot be.
pub type SharedPacks = Arc<OnceLock<Result<MapPacks, String>>>;

/// Reads the packs on a thread of their own.
pub fn load_packs(places: impl Into<Places>, ctx: egui::Context) -> SharedPacks {
    let shared = SharedPacks::default();
    let slot = Arc::clone(&shared);
    let places = places.into();
    std::thread::spawn(move || {
        let loaded = places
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
        /// Each wanted tile; a finished one now belongs to the window. The flag says that it
        /// shows every one of its regions at this height.
        tiles: Vec<(TileKey, Tile, bool)>,
        /// The heights of painted regions; none while the height is being changed.
        tops: Vec<(RegionPos, RegionHeights)>,
        /// The blocks without files of painted regions, those that have any.
        lacking: Vec<(RegionPos, Vec<(String, u64)>)>,
        /// The regions the wanted tiles still lack.
        missing: usize,
        /// Of them, those some tile shows nothing of yet.
        undrawn: usize,
        /// The regions whose runs are still to be built.
        runs_lacking: usize,
        /// The number of the request, once nothing is left to do for it: its tiles are
        /// finished and their heights told.
        answered: Option<u64>,
    },
    /// The answer to [`MapWorker::ask_name`].
    Name {
        /// The question.
        ask: NameAsk,
        /// Block and biome; `None` for an empty column or one that is not at hand.
        named: Option<Named>,
    },
    /// The worker ended with an error.
    Failed(String),
}

/// What the window asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Want {
    /// The map.
    pub of: MapOf,
    /// The unfinished tiles, most urgent first.
    pub tiles: Vec<TileKey>,
    /// The height is being changed right now.
    pub dragging: bool,
    /// The tiles of the view, when the blocks under them are to be kept in memory.
    pub keep: Option<Vec<TileKey>>,
    /// The tiles of the view, when their regions are to be kept on the card for a new light.
    pub light_keep: Option<Vec<TileKey>>,
}

/// Which column's block is wanted by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NameAsk {
    /// The dimension.
    pub dim: Dimension,
    /// The height cut.
    pub cut: Option<i32>,
    /// The column: east and south.
    pub at: [i32; 2],
}

/// The map's picture to be made from tiles the window holds.
pub struct MapPicture {
    /// The tiles of the view.
    pub tiles: Vec<(TileKey, Arc<gpu::MapTile>)>,
    /// The view's top left corner in pixels of its level.
    pub origin: [i64; 2],
    /// The picture's size.
    pub size: [u32; 2],
    /// The view's level.
    pub level: MapLevel,
    /// The chunk grid's lines, if they are on the screen.
    pub lines: Option<Lines>,
    /// Gets the pixels.
    pub take: Take,
}

#[derive(Default)]
struct Request {
    want: Option<Want>,
    /// The number of that request.
    number: u64,
    /// The steps the window had taken over when it asked.
    seen: u64,
    new: bool,
    stop: bool,
    /// The newest question for a name not yet answered.
    name: Option<NameAsk>,
    pictures: Vec<MapPicture>,
}

#[derive(Default)]
struct Shared {
    request: Mutex<Request>,
    changed: Condvar,
    /// Something of this worker's may still have to be written: the program must not end.
    unsaved: AtomicBool,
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
    /// The number of the newest request.
    asked: Cell<u64>,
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
            // Dropped last, however the thread ends.
            let _done = Done(Arc::clone(&held));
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
        let asked = Cell::new(0);
        let worker = MapWorker {
            shared,
            asked,
            thread,
        };
        (worker, receive)
    }

    /// Asks for this; only the newest request counts.
    pub fn want(&self, want: Want, seen: u64) {
        self.asked.set(self.asked.get() + 1);
        self.shared.change(|r| {
            r.number = self.asked.get();
            r.want = Some(want);
            r.seen = seen;
            r.new = true;
        });
    }

    /// The number of the newest request for tiles.
    pub fn asked(&self) -> u64 {
        self.asked.get()
    }

    /// Asks for the name of a column's block; only the newest question counts.
    pub fn ask_name(&self, ask: NameAsk) {
        self.shared.change(|r| r.name = Some(ask));
    }

    /// Asks for a picture of the map.
    pub fn picture(&self, picture: MapPicture) {
        self.shared.change(|r| r.pictures.push(picture));
    }

    /// Tells the worker to end, without waiting for it.
    pub fn stop(&self) {
        self.shared.change(|r| r.stop = true);
    }

    /// True once all that the worker has to keep is in its files; after [`MapWorker::stop`]
    /// that stays so, though the thread may still be letting go of what it holds.
    pub fn saved(&self) -> bool {
        !self.shared.unsaved.load(Ordering::SeqCst)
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

/// Says on the thread's end that nothing more will be written.
struct Done(Arc<Shared>);

impl Drop for Done {
    fn drop(&mut self) {
        // A picture nobody will make now must not be waited for.
        self.0.change(|r| r.pictures.clear());
        self.0.unsaved.store(false, Ordering::SeqCst);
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
        let next = shared.wait_for(|r| match &r.want {
            _ if r.stop => Some(None),
            Some(w)
                if !w.tiles.is_empty()
                    || w.keep.is_some()
                    || !r.pictures.is_empty()
                    || r.name.is_some_and(|a| a.dim == w.of.dim) =>
            {
                let level = w.tiles.first().map_or(MapLevel::ONE, |k| k.level);
                Some(Some((w.of, level)))
            }
            _ => None,
        });
        let Some((first, mut level)) = next else {
            return Ok(());
        };
        let settings = TileSettings {
            dim: first.dim,
            start: project::scan_start(first.dim, first.cut),
            shade: first.light.shade(level),
            empty: map::Empty::Black,
            column_tints: true,
            tint_colours,
            cache_dir: world.cache.clone(),
            threads: Some(threads),
        };
        // One maker for every height of the dimension, so that what it holds stays.
        let last = project::with_map_tiles(
            &world.open,
            &packs.packs,
            &packs.tints,
            gpu,
            &settings,
            |tiles| {
                let mut serve = || -> Result<(MapOf, bool), project::Error> {
                    let mut of = first;
                    let mut wanted: Vec<TileKey> = Vec::new();
                    // The finished tiles sent, each with the number of its step.
                    let mut finished: Vec<(u64, TileKey)> = Vec::new();
                    let (mut dragging, mut keep) = (false, None);
                    // Regions painted at this height whose heights the window has not been told.
                    let mut untold: Vec<RegionPos> = Vec::new();
                    let mut busy = false;
                    // The number of the request being worked on.
                    let mut number = 0;
                    // The regions whose heights the window has at this height, and whether the light
                    // has changed since the view was last complete: they are painted again only.
                    let mut told: HashSet<RegionPos> = HashSet::new();
                    let mut relit = false;
                    let mut light_keep = None;
                    // The scans counted when the height was set.
                    let mut scanned = 0;
                    loop {
                        let mut heard = false;
                        let mut next = of;
                        let (mut name, mut pictures) = (None, Vec::new());
                        // False to leave this maker: stop, or another dimension is asked for.
                        let go_on = shared.wait_for(|r| {
                            let other = r.want.as_ref().is_some_and(|w| w.of.dim != of.dim);
                            if r.stop || (r.new && other) {
                                // A picture asked for just before the end is still made.
                                if r.stop {
                                    pictures = std::mem::take(&mut r.pictures);
                                }
                                return Some(false);
                            }
                            if std::mem::take(&mut r.new)
                                && let Some(w) = &r.want
                            {
                                heard = true;
                                number = r.number;
                                next = w.of;
                                if next == of {
                                    // The window may have asked before it had these.
                                    finished.retain(|f| f.0 > r.seen);
                                } else {
                                    finished.clear();
                                }
                                wanted.clone_from(&w.tiles);
                                wanted.retain(|k| finished.iter().all(|f| f.1 != *k));
                                (dragging, keep) = (w.dragging, w.keep.clone());
                                light_keep.clone_from(&w.light_keep);
                            }
                            name = r.name.take_if(|a| (a.dim, a.cut) == (next.dim, next.cut));
                            pictures = std::mem::take(&mut r.pictures);
                            let asked = name.is_some() || !pictures.is_empty();
                            (heard || busy || asked).then_some(true)
                        });
                        if !go_on {
                            for picture in pictures {
                                save_picture::compose(picture, |tile| {
                                    tiles.read_tile(tile).map_err(|e| e.to_string())
                                });
                            }
                            return Ok((of, tiles.stats().scanned > scanned));
                        }
                        if next.cut != of.cut {
                            if tiles.stats().scanned > scanned {
                                prune(world, of);
                            }
                            scanned = tiles.stats().scanned;
                            untold.clear();
                            told.clear();
                            tiles.set_cut(next.cut);
                        }
                        relit |= next.light != of.light;
                        of = next;
                        // Answered between the steps; a question alone is no reason for a step.
                        let asked = name.is_some() || !pictures.is_empty();
                        for picture in pictures {
                            save_picture::compose(picture, |tile| {
                                tiles.read_tile(tile).map_err(|e| e.to_string())
                            });
                        }
                        if let Some(ask) = name {
                            let column = tiles.column(ask.at[0], ask.at[1]);
                            let named = column.and_then(|c| Named::of_column(&packs.packs, &c));
                            if send.send(Message::Name { ask, named }).is_err() {
                                return Ok((of, false));
                            }
                            ctx.request_repaint();
                        }
                        if asked && !heard && !busy {
                            continue;
                        }
                        // The wanted tiles are all at the view's level.
                        level = wanted.first().map_or(level, |k| k.level);
                        tiles.keep_uploaded(light_keep.as_deref().unwrap_or_default());
                        tiles.set_shade(of.light.shade(level))?;
                        tiles.set_dragging(dragging);
                        tiles.keep_runs(keep.as_ref().map(|_| RUN_LIMIT));
                        tiles.keep_runs_of(keep.as_deref().unwrap_or_default());
                        let held = tiles.runs_bytes();
                        // From the first step on there may be icons and a region file to write.
                        shared.unsaved.store(true, Ordering::SeqCst);
                        let step = tiles.step(&wanted, PAINT_FOR)?;
                        let states: Vec<_> = wanted
                            .iter()
                            .map(|&k| {
                                let whole = tiles.whole(k);
                                (k, tiles.take(k), whole)
                            })
                            .collect();
                        sent += 1;
                        // A taken tile would be made again if it stayed wanted.
                        wanted.clear();
                        for (key, tile, _) in &states {
                            match tile {
                                Tile::Finished(_) => finished.push((sent, *key)),
                                _ => wanted.push(*key),
                            }
                        }
                        // Heights are not read while the height moves: it would take longer than
                        // the picture.
                        for &r in &step.painted {
                            if !(relit && light_keep.is_some() && told.contains(&r))
                                && !untold.contains(&r)
                            {
                                untold.push(r);
                            }
                        }
                        let lacking = step
                            .painted
                            .iter()
                            .map(|&r| (r, tiles.missing_blocks(r).to_vec()))
                            .filter(|(_, found)| !found.is_empty())
                            .collect();
                        let mut tops = Vec::new();
                        if !dragging {
                            let now = untold.len().min(TOLD.max(step.painted.len()));
                            for r in untold.drain(..now) {
                                if tiles.tops(r).is_none() {
                                    tiles.recall(r)?;
                                }
                                if let (Some(tops_of), Some(floors)) =
                                    (tiles.tops(r), tiles.floors(r))
                                {
                                    let heights = RegionHeights {
                                        tops: tops_of,
                                        floors,
                                    };
                                    told.insert(r);
                                    tops.push((r, heights));
                                }
                            }
                        }
                        // While dragging, only a step that got somewhere is followed by another.
                        let got_on = !step.painted.is_empty()
                            || step.runs_lacking > 0
                            || tiles.runs_bytes() != held;
                        busy = got_on || (!dragging && (!wanted.is_empty() || !untold.is_empty()));
                        relit &= step.missing > 0;
                        let done = !dragging && wanted.is_empty() && untold.is_empty();
                        let message = Message::Step {
                            of,
                            tiles: states,
                            tops,
                            lacking,
                            missing: step.missing,
                            undrawn: step.undrawn,
                            runs_lacking: step.runs_lacking,
                            answered: done.then_some(number),
                        };
                        if send.send(message).is_err() {
                            return Ok((of, false));
                        }
                        ctx.request_repaint();
                        // The view is painted: the new icons are written now, on a thread of
                        // their own, so that a program that is ended has not to make them again.
                        if done {
                            tiles.save_icons_aside();
                        }
                    }
                };
                let done = serve();
                // A save that fails is tried once more as the maker ends.
                if tiles.save().is_ok() {
                    shared.unsaved.store(false, Ordering::SeqCst);
                }
                done
            },
        )
        .and_then(|done: Result<(MapOf, bool), project::Error>| done);
        shared.unsaved.store(false, Ordering::SeqCst);
        let last = last.map_err(|e| e.to_string())?;
        if last.1 {
            prune(world, last.0);
        }
    }
}

/// Keeps the files of cut maps few, after some were written for `of`.
fn prune(world: &World, of: MapOf) {
    if let (Some(_), Some(cache)) = (of.cut, &world.cache) {
        let _ = project::prune_cut_caches(cache, CUT_CACHES);
    }
}

#[cfg(test)]
mod tests;
