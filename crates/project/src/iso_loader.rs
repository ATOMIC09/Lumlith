//! The threads that read and scan the regions of the isometric view and prepare them for the GPU.
//!
//! Several readers take the next region of a list that may change at any time; one more thread
//! packs what they read, as all regions share the model numbers.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::Scope;
use std::time::Duration;

use bedrock::packs::PackStack;
use bedrock::scene_cells::{BedrockCells, BedrockRules};
use bedrock::tints::BiomeTints;
use blocks::Registry;
use iso::{IsoCache, Region, ScanParams, Seen};
use map::BiomeSource;
use scene::CellModels;
use world::{Dimension, RegionPos, WorldSource};

use crate::{IsoLibrary, IsoPrepared};

/// The most regions read at once.
const MAX_READERS: usize = 8;
/// Regions waiting between two threads; more would only fill memory.
const WAITING: usize = 4;

/// What the readers take regions from.
#[derive(Clone, Copy)]
pub(crate) struct LoadJob<'a> {
    pub source: &'a dyn WorldSource,
    pub stack: &'a PackStack,
    pub biome_tints: &'a BiomeTints,
    pub biomes: Option<&'a dyn BiomeSource>,
    pub dim: Dimension,
    pub cut: Option<i32>,
    pub cache: Option<&'a IsoCache>,
    pub threads: Option<usize>,
}

/// The regions to load, most urgent first, and those a thread has.
#[derive(Default)]
struct Queue {
    wanted: Vec<RegionPos>,
    taken: HashSet<RegionPos>,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    changed: Condvar,
    stop: AtomicBool,
    read: AtomicU64,
    scanned: AtomicU64,
}

impl Shared {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        // The queue is never left half changed.
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next region to load; waits for one, `None` to end.
    fn next(&self) -> Option<RegionPos> {
        let mut queue = self.queue();
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return None;
            }
            let Queue { wanted, taken } = &mut *queue;
            if let Some(&pos) = wanted.iter().find(|p| !taken.contains(p)) {
                taken.insert(pos);
                return Some(pos);
            }
            queue = self
                .changed
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// The region from the cache, or scanned and then stored.
fn load(job: &LoadJob<'_>, shared: &Shared, pos: RegionPos) -> Result<Region, String> {
    if let Some((region, _)) = job.cache.and_then(|c| c.load(job.dim, pos)) {
        shared.read.fetch_add(1, Ordering::Relaxed);
        return Ok(region);
    }
    let mut registry = Registry::new();
    let mut cells = BedrockCells::new(job.stack, &mut registry);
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
    let go = || !shared.stop.load(Ordering::Relaxed);
    let (region, _) = iso::scan_region_while(
        job.source,
        &BedrockRules,
        &mut look,
        job.biomes,
        params,
        &go,
    )?;
    if let Some(cache) = job.cache {
        cache
            .store(&region)
            .map_err(|e| format!("cannot write the cache: {e}"))?;
    }
    shared.scanned.fetch_add(1, Ordering::Relaxed);
    Ok(region)
}

/// Reads regions until told to stop, with a share of the cores.
fn reader(
    job: LoadJob<'_>,
    threads: usize,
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
    while let Some(pos) = shared.next() {
        let region = pool.install(|| load(&job, shared, pos));
        if shared.stop.load(Ordering::Relaxed) || out.send(region).is_err() {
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
    let mut library = match IsoLibrary::new(job.stack, job.biome_tints) {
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
}

impl Loader {
    /// Starts the threads of `job` in `scope`.
    pub fn start<'scope, 'env: 'scope>(
        scope: &'scope Scope<'scope, 'env>,
        job: LoadJob<'env>,
    ) -> Loader {
        let shared = Arc::new(Shared::default());
        let cores = job
            .threads
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()))
            .max(1);
        let readers = cores.min(MAX_READERS);
        let (read_out, read_in) = sync_channel(WAITING);
        let (out, ready) = sync_channel(WAITING);
        for _ in 0..readers {
            let (shared, out) = (shared.clone(), read_out.clone());
            scope.spawn(move || reader(job, (cores / readers).max(1), &shared, &out));
        }
        scope.spawn(move || packer(job, &read_in, &out));
        Loader {
            shared,
            ready: Some(ready),
        }
    }

    /// What to load from now on, most urgent first. A region being loaded is finished anyway.
    pub fn want(&self, wanted: Vec<RegionPos>) {
        self.shared.queue().wanted = wanted;
        self.shared.changed.notify_all();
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
        Ok(Some(got))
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
        // The lock makes sure that no reader is between its check and its wait.
        drop(self.shared.queue());
        self.shared.changed.notify_all();
    }
}
