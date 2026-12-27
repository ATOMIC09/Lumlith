//! The threads that read and scan the regions of the isometric view and prepare them for the GPU.
//!
//! Several readers take the next region of a list that may change at any time; one more thread
//! packs what they read, as all regions share the model numbers.
//!
//! A region that is not in the cache is first scanned for the view's side alone, unless it is
//! wanted with all sides. When no wanted region is missing, the readers finish such regions for all sides, write their files and hand
//! them on again.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::Scope;
use std::time::{Duration, Instant};

use blocks::Registry;
use iso::{ALL_SIDES, DIRECTIONS, Direction, IsoCache, Region, ScanParams, Seen};
use map::BiomeSource;
use scene::{CellModels, Watch};
use world::{Dimension, RegionPos, WorldSource};

use crate::iso_levels::{LevelCache, region_levels};
use crate::{IsoLibrary, IsoPace, IsoPrepared, Packs, Tints};

/// The most regions read at once.
const MAX_READERS: usize = 8;
/// Regions waiting between two threads; more would only fill memory.
const WAITING: usize = 4;

/// What the readers take regions from.
#[derive(Clone, Copy)]
pub(crate) struct LoadJob<'a> {
    pub source: &'a dyn WorldSource,
    pub packs: &'a Packs,
    pub biome_tints: &'a Tints,
    pub biomes: Option<&'a dyn BiomeSource>,
    pub dim: Dimension,
    pub cut: Option<i32>,
    pub cache: Option<&'a IsoCache>,
    pub levels: Option<&'a LevelCache>,
    pub threads: Option<usize>,
}

/// The regions to load, most urgent first, and those a thread has.
#[derive(Default)]
struct Queue {
    wanted: Vec<RegionPos>,
    taken: HashSet<RegionPos>,
    /// The direction the view looks in, as a bit of [`Direction::bit`].
    side: u8,
    /// True when the wanted regions are needed with all sides.
    whole: bool,
    /// Regions scanned for some sides only, with those sides.
    partial: HashMap<RegionPos, u8>,
    /// How many of those are being finished.
    completing: usize,
    /// No reader takes another region until more is wanted.
    paused: bool,
    /// The view follows the pointer: no region is finished for the other sides meanwhile.
    hurried: bool,
    /// The regions whose light levels are wanted, most urgent first, and those being made or
    /// waiting to be received.
    lit: Vec<RegionPos>,
    lighting: HashSet<RegionPos>,
}

/// A region for a reader to load.
#[derive(Clone, Copy)]
struct Task {
    pos: RegionPos,
    /// The sides to scan when the region is not in the cache.
    sides: u8,
    /// True when it is only finished for the other sides.
    completion: bool,
    /// True when the region was scanned before, for fewer sides.
    again: bool,
}

impl Queue {
    /// Gives a task up, so that its region can be taken again.
    fn give_up(&mut self, task: Task) {
        self.taken.remove(&task.pos);
        self.completing -= usize::from(task.completion);
    }

    /// The next region to make the levels of: one that is not still to be loaded itself.
    fn take_lit(&mut self) -> Option<RegionPos> {
        if self.paused {
            return None;
        }
        let ready = |p: &&RegionPos| !self.lighting.contains(p) && !self.wanted.contains(p);
        let pos = *self.lit.iter().find(ready)?;
        self.lighting.insert(pos);
        Some(pos)
    }

    /// The next thing to do: a wanted region, else, when none is missing, a partial one.
    /// Only `most` of those are finished at once, so that a new wanted region finds a reader.
    fn take(&mut self, most: usize) -> Option<Task> {
        if self.paused {
            return None;
        }
        let task = if let Some(&pos) = self.wanted.iter().find(|p| !self.taken.contains(p)) {
            Task {
                pos,
                // What was scanned before is kept, so that turning back costs nothing.
                sides: if self.whole {
                    ALL_SIDES
                } else {
                    self.side | self.partial.get(&pos).copied().unwrap_or(0)
                },
                completion: false,
                again: self.partial.contains_key(&pos),
            }
        } else if self.wanted.is_empty() && !self.hurried && self.completing < most {
            let &pos = self.partial.keys().find(|p| !self.taken.contains(p))?;
            self.completing += 1;
            Task {
                pos,
                sides: ALL_SIDES,
                completion: true,
                again: true,
            }
        } else {
            return None;
        };
        self.taken.insert(task.pos);
        Some(task)
    }
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    changed: Condvar,
    stop: AtomicBool,
    /// Counts the pauses: a scan that began before the last one gives up.
    pauses: AtomicU64,
    /// [`Queue::hurried`] for the scans that run, which do not take the lock.
    hurried: AtomicBool,
    read: AtomicU64,
    scanned: AtomicU64,
    /// Levels made, and the nanoseconds all scans, reads and levels took.
    lit_made: AtomicU64,
    scan_ns: AtomicU64,
    read_ns: AtomicU64,
    lit_ns: AtomicU64,
}

impl Shared {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        // The queue is never left half changed.
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next region to load, with the pauses so far; waits for one, `None` to end.
    fn next(&self, most: usize) -> Option<(Task, u64)> {
        let mut queue = self.queue();
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(task) = queue.take(most) {
                // Read under the lock, so that a pause after the take is noticed.
                return Some((task, self.pauses.load(Ordering::Relaxed)));
            }
            queue = self
                .changed
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// The `go` of a task that a pause or the end stops, as [`Levels`](trace::Levels) asks it.
struct Go<'a>(&'a (dyn Fn() -> bool + Sync));

impl Watch for Go<'_> {
    fn cancelled(&self) -> bool {
        !(self.0)()
    }

    fn progress(&self, _done: u64, _total: u64) {}
}

/// Makes the light levels of the regions asked for, one at a time and with all the cores, until
/// told to stop.
fn lighter(
    job: LoadJob<'_>,
    threads: usize,
    shared: &Shared,
    out: &SyncSender<Result<gpu::PreparedLevels, String>>,
) {
    // Made at the first task, as most views never ask for levels.
    let mut pool = None;
    loop {
        let (pos, pauses) = {
            let mut queue = shared.queue();
            loop {
                if shared.stop.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(pos) = queue.take_lit() {
                    break (pos, shared.pauses.load(Ordering::Relaxed));
                }
                queue = shared
                    .changed
                    .wait(queue)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        let go = || {
            !shared.stop.load(Ordering::Relaxed) && shared.pauses.load(Ordering::Relaxed) == pauses
        };
        if pool.is_none() {
            match rayon::ThreadPoolBuilder::new().num_threads(threads).build() {
                Ok(made) => pool = Some(made),
                Err(e) => {
                    let _ = out.send(Err(e.to_string()));
                    return;
                }
            }
        }
        let Some(pool) = &pool else {
            return;
        };
        let started = Instant::now();
        let kept = job.levels.is_some_and(|c| c.has(job.dim, pos));
        let made = pool.install(|| light(&job, pos, &go));
        if !kept && matches!(made, Ok(Some(_))) {
            shared.lit_made.fetch_add(1, Ordering::Relaxed);
            add_time(&shared.lit_ns, started);
        }
        if shared.stop.load(Ordering::Relaxed) {
            return;
        }
        match made {
            Ok(Some(levels)) => {
                if out.send(Ok(levels)).is_err() {
                    return;
                }
            }
            // A pause: it is taken again when more is wanted.
            Ok(None) => {
                shared.queue().lighting.remove(&pos);
            }
            Err(e) => {
                let _ = out.send(Err(e));
                return;
            }
        }
    }
}

/// Adds the time since `started` to a sum of nanoseconds.
fn add_time(sum: &AtomicU64, started: Instant) {
    sum.fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
}

/// The region at `pos` with all sides, from its file or scanned and stored; an error when `go`
/// says no during a scan.
pub(crate) fn whole_region(
    job: &LoadJob<'_>,
    pos: RegionPos,
    go: &(dyn Fn() -> bool + Sync),
) -> Result<Region, String> {
    let task = Task {
        pos,
        sides: ALL_SIDES,
        completion: false,
        again: false,
    };
    load(job, &Shared::default(), task, go)
}

/// The levels of a region from their file, or computed and stored; `None` when `go` says no.
fn light(
    job: &LoadJob<'_>,
    pos: RegionPos,
    go: &(dyn Fn() -> bool + Sync),
) -> Result<Option<gpu::PreparedLevels>, String> {
    if let Some(levels) = job.levels.and_then(|c| c.load(job.dim, pos)) {
        return Ok(Some(levels.prepared()));
    }
    let watch = Go(go);
    let Some(levels) = region_levels(job.source, job.packs, job.dim, job.cut, pos, &watch)? else {
        return Ok(None);
    };
    if let Some(cache) = job.levels {
        cache
            .store(job.dim, &levels)
            .map_err(|e| format!("cannot write the cache: {e}"))?;
    }
    Ok(Some(levels.prepared()))
}

/// The region from the cache, or scanned for the task's sides while `go` says yes; a complete one
/// is stored.
fn load(
    job: &LoadJob<'_>,
    shared: &Shared,
    task: Task,
    go: &(dyn Fn() -> bool + Sync),
) -> Result<Region, String> {
    let pos = task.pos;
    let started = Instant::now();
    if let Some((region, _)) = job.cache.and_then(|c| c.load(job.dim, pos)) {
        add_time(&shared.read_ns, started);
        shared.read.fetch_add(1, Ordering::Relaxed);
        return Ok(region);
    }
    let mut registry = Registry::new();
    let mut cells = job.packs.cells(&mut registry);
    let mut look = |layer0: &_, layer1: Option<&_>, ctx| {
        let model = cells.model(layer0, layer1, ctx).id;
        Seen {
            model,
            occluding: iso::is_occluding(cells.registry().get(model)),
        }
    };
    let params = ScanParams {
        dim: job.dim,
        region: pos,
        cut: job.cut,
        margin: iso::MARGIN,
    };
    let directions: Vec<Direction> = DIRECTIONS
        .into_iter()
        .filter(|d| task.sides & d.bit() != 0)
        .collect();
    let (region, _) = iso::scan_region_while(
        job.source,
        &*job.packs.rules(),
        &mut look,
        job.biomes,
        params,
        &directions,
        go,
    )?;
    if let Some(cache) = job.cache.filter(|_| region.is_complete()) {
        cache
            .store(&region)
            .map_err(|e| format!("cannot write the cache: {e}"))?;
    }
    // A region counts once, however often it is scanned on the way.
    if !task.again {
        add_time(&shared.scan_ns, started);
        shared.scanned.fetch_add(1, Ordering::Relaxed);
    }
    Ok(region)
}

/// Reads regions until told to stop, with a share of the cores.
fn reader(
    job: LoadJob<'_>,
    threads: usize,
    most: usize,
    shared: &Shared,
    out: &SyncSender<Result<Region, String>>,
) {
    // A pool of its own, so that the scans do not wait for each other's parts.
    let pool = match rayon::ThreadPoolBuilder::new().num_threads(threads).build() {
        Ok(pool) => pool,
        Err(e) => {
            let _ = out.send(Err(e.to_string()));
            return;
        }
    };
    while let Some((task, pauses)) = shared.next(most) {
        let go = || {
            !shared.stop.load(Ordering::Relaxed)
                && shared.pauses.load(Ordering::Relaxed) == pauses
                && !(task.completion && shared.hurried.load(Ordering::Relaxed))
        };
        let region = pool.install(|| load(&job, shared, task, &go));
        if shared.stop.load(Ordering::Relaxed) {
            return;
        }
        // An error after a pause or in a hurry is the scan giving up.
        if region.is_err() && !go() {
            shared.queue().give_up(task);
            shared.changed.notify_all();
            continue;
        }
        if let Ok(region) = &region {
            let mut queue = shared.queue();
            if region.is_complete() {
                queue.partial.remove(&task.pos);
            } else {
                queue.partial.insert(task.pos, region.sides());
            }
            queue.completing -= usize::from(task.completion);
        }
        // Nobody may be taking regions once the view is whole. A finished region that is in the
        // cache is then dropped, so that the readers go on to the next one; it is read from its
        // file when it is wanted.
        if task.completion && job.cache.is_some() && region.is_ok() {
            match out.try_send(region) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) => {
                    shared.queue().taken.remove(&task.pos);
                    shared.changed.notify_all();
                }
                Err(TrySendError::Disconnected(_)) => return,
            }
        } else if out.send(region).is_err() {
            return;
        }
    }
}

/// Packs the regions of the readers in the order they come.
fn packer(
    job: LoadJob<'_>,
    from: &Receiver<Result<Region, String>>,
    out: &SyncSender<Result<IsoPrepared, String>>,
) {
    let mut library = match IsoLibrary::new(job.packs, job.biome_tints) {
        Ok(library) => library,
        Err(e) => {
            let _ = out.send(Err(e));
            return;
        }
    };
    while let Ok(region) = from.recv() {
        let prepared = region.and_then(|r| library.prepare(&r));
        if out.send(prepared).is_err() {
            return;
        }
    }
}

/// The running threads; dropping it ends them.
pub(crate) struct Loader {
    shared: Arc<Shared>,
    /// `None` once stopped, which frees the threads that wait to send.
    ready: Option<Receiver<Result<IsoPrepared, String>>>,
    /// The levels made; `None` once stopped, too.
    lit: Option<Receiver<Result<gpu::PreparedLevels, String>>>,
    /// The threads that read regions.
    readers: usize,
}

impl Loader {
    /// Starts the threads of `job` in `scope`.
    pub fn start<'scope, 'env: 'scope>(
        scope: &'scope Scope<'scope, 'env>,
        job: LoadJob<'env>,
        side: u8,
    ) -> Loader {
        let shared = Arc::new(Shared::default());
        shared.queue().side = side;
        let cores = job
            .threads
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()))
            .max(1);
        let readers = cores.min(MAX_READERS);
        let (read_out, read_in) = sync_channel(WAITING);
        let (out, ready) = sync_channel(WAITING);
        for _ in 0..readers {
            let (shared, out) = (shared.clone(), read_out.clone());
            let threads = (cores / readers).max(1);
            let most = (readers / 2).max(1);
            scope.spawn(move || reader(job, threads, most, &shared, &out));
        }
        scope.spawn(move || packer(job, &read_in, &out));
        let (lit_out, lit) = sync_channel(WAITING);
        let own = shared.clone();
        scope.spawn(move || lighter(job, cores, &own, &lit_out));
        Loader {
            shared,
            ready: Some(ready),
            lit: Some(lit),
            readers,
        }
    }

    /// The direction the view looks in from now on, as a bit of [`Direction::bit`].
    pub fn set_side(&self, side: u8) {
        self.shared.queue().side = side;
    }

    /// What to load from now on, most urgent first, with all sides if `whole`. A region being
    /// loaded is finished anyway, unless `hurried` and it is only finished for the other sides:
    /// none of those is started or gone on with then. `lit` are the regions whose light levels
    /// are wanted, most urgent first.
    pub fn want(&self, wanted: Vec<RegionPos>, whole: bool, hurried: bool, lit: Vec<RegionPos>) {
        let mut queue = self.shared.queue();
        (queue.wanted, queue.whole, queue.lit) = (wanted, whole, lit);
        (queue.paused, queue.hurried) = (false, hurried);
        self.shared.hurried.store(hurried, Ordering::Relaxed);
        drop(queue);
        self.shared.changed.notify_all();
    }

    /// Leaves the CPU to others until the next [`Loader::want`]: no region is started, and
    /// running scans give up as soon as they look.
    pub fn pause(&self) {
        let mut queue = self.shared.queue();
        queue.paused = true;
        self.shared.pauses.fetch_add(1, Ordering::Relaxed);
    }

    /// The next prepared region, waiting at most `wait`; its models must be added to the scene
    /// even when the region is not.
    pub fn receive(&self, wait: Duration) -> Result<Option<IsoPrepared>, String> {
        let Some(ready) = &self.ready else {
            return Ok(None);
        };
        let got = match ready.recv_timeout(wait) {
            Ok(got) => got?,
            Err(RecvTimeoutError::Timeout) => return Ok(None),
            Err(RecvTimeoutError::Disconnected) => {
                return Err("the threads that load regions have ended".to_string());
            }
        };
        let [x, z] = got.region.pos();
        let pos = RegionPos { x, z };
        let mut queue = self.shared.queue();
        queue.taken.remove(&pos);
        queue.wanted.retain(|&p| p != pos);
        // With nothing left to wait for, the partial regions can be finished.
        if queue.wanted.is_empty() {
            self.shared.changed.notify_all();
        }
        Ok(Some(got))
    }

    /// The next levels made, without waiting.
    pub fn receive_levels(&self) -> Result<Option<gpu::PreparedLevels>, String> {
        let Some(lit) = &self.lit else {
            return Ok(None);
        };
        // Its end shows at the regions' channel.
        let Ok(got) = lit.try_recv() else {
            return Ok(None);
        };
        let got = got?;
        let [x, z] = got.pos();
        let pos = RegionPos { x, z };
        let mut queue = self.shared.queue();
        queue.lighting.remove(&pos);
        queue.lit.retain(|&p| p != pos);
        Ok(Some(got))
    }

    /// The seconds per region so far; the readers work side by side.
    pub fn pace(&self) -> IsoPace {
        let of = |ns: &AtomicU64, n: &AtomicU64, side_by_side: usize| {
            let n = n.load(Ordering::Relaxed);
            let seconds = ns.load(Ordering::Relaxed) as f64 * 1e-9;
            (n > 0).then(|| seconds / n as f64 / side_by_side as f64)
        };
        let shared = &self.shared;
        IsoPace {
            tile: None,
            scan: of(&shared.scan_ns, &shared.scanned, self.readers),
            read: of(&shared.read_ns, &shared.read, self.readers),
            lit: of(&shared.lit_ns, &shared.lit_made, 1),
        }
    }

    /// The regions read from the cache and scanned so far.
    pub fn counts(&self) -> (u64, u64) {
        (
            self.shared.read.load(Ordering::Relaxed),
            self.shared.scanned.load(Ordering::Relaxed),
        )
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.ready = None;
        self.lit = None;
        // The lock makes sure that no reader is between its check and its wait.
        drop(self.shared.queue());
        self.shared.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_region_given_up_at_a_pause_is_taken_again() {
        let a = RegionPos { x: 0, z: 0 };
        let shared = Shared::default();
        shared.queue().partial.insert(a, 1);
        let (task, pauses) = shared.next(1).unwrap();
        assert!(task.completion);
        let loader = Loader {
            shared: Arc::new(shared),
            ready: None,
            lit: None,
            readers: 1,
        };
        loader.pause();
        let shared = &loader.shared;
        assert_ne!(shared.pauses.load(Ordering::Relaxed), pauses);
        assert!(shared.queue().take(1).is_none());
        shared.queue().give_up(task);
        loader.want(Vec::new(), false, true, Vec::new());
        assert!(
            shared.queue().take(1).is_none(),
            "nothing is finished in a hurry"
        );
        loader.want(Vec::new(), false, false, Vec::new());
        assert_eq!(shared.next(1).map(|(t, _)| t.pos), Some(a));
    }

    #[test]
    fn partial_regions_are_finished_when_none_is_missing() {
        let [a, b] = [0, 1].map(|x| RegionPos { x, z: 0 });
        let mut queue = Queue {
            wanted: vec![b],
            side: 2,
            partial: HashMap::from([(a, 1), (b, 1)]),
            ..Queue::default()
        };
        // Wanted from another side: both sides, so that turning back costs nothing.
        let task = queue.take(1).unwrap();
        assert_eq!((task.pos, task.sides, task.completion), (b, 3, false));
        // It is still missing: nothing is finished yet.
        assert!(queue.take(1).is_none());
        queue.wanted.clear();
        let task = queue.take(1).unwrap();
        assert_eq!(
            (task.pos, task.sides, task.completion),
            (a, ALL_SIDES, true)
        );
        // No more than the readers set aside for it.
        queue.taken.remove(&b);
        assert!(queue.take(1).is_none());
        // Wanted for path samples: all sides at once.
        (queue.wanted, queue.whole) = (vec![b], true);
        assert_eq!(queue.take(1).unwrap().sides, ALL_SIDES);
    }
}
