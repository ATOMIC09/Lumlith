//! Regions kept in memory for a drawer that asks for them again and again, in short rounds.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rayon::prelude::*;
use world::{Dimension, RegionPos, WorldError, WorldSource};

use crate::REGION_BLOCKS;
use crate::cache::RegionCache;
use crate::cuts::{CutRuns, CutStore};
use crate::draw::palette_looks;
use crate::flat::{BATCH, LoadedRegion, read_cached};
use crate::scan::{MapModels, RegionColumns, ScanStart, ScanStats, regions_of, scan_region};
use crate::shade::{HeightGrid, region_heights};
use crate::table::{ClassTable, Look};

/// The most regions kept in memory.
const KEPT: usize = 64;

/// What a store has done so far.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StoreStats {
    /// Region cache files read.
    pub read: u64,
    /// Regions scanned.
    pub scanned: u64,
    /// Regions whose columns were cut from their runs.
    pub cut: u64,
    /// Time of those cuts.
    pub cutting: Duration,
    /// Time of cache reads.
    pub load: Duration,
    /// Time of the scans.
    pub scan: Duration,
    /// Time to resolve palettes and make their icons.
    pub resolve: Duration,
}

/// What a round of [`RegionStore::advance`] gives.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Round {
    /// The wanted regions of the round that can be visited.
    pub ready: Vec<RegionPos>,
    /// Wanted regions taken in by this round (cut from runs, or scanned) that still lack
    /// neighbours.
    pub drafts: Vec<RegionPos>,
    /// The wanted regions this round was about, ready or not.
    pub considered: Vec<RegionPos>,
}

/// The runs of a region.
struct KeptRuns {
    runs: CutRuns,
    /// The last time the region was wanted.
    used: u64,
}

/// A region in memory.
struct Held {
    /// Shared with the thread that writes its cache file.
    columns: Arc<RegionColumns>,
    /// Made when first needed: at once with shading, for the heights.
    looks: Option<Vec<Arc<Look>>>,
    /// The last round that needed the region.
    used: u64,
}

/// The regions of one dimension, scanned from one start, loaded as they are asked for and kept.
pub struct RegionStore<'a> {
    source: &'a dyn WorldSource,
    models: &'a mut dyn MapModels,
    cache: Option<RegionCache>,
    dim: Dimension,
    start: ScanStart,
    shaded: bool,
    tinted: bool,
    classes: ClassTable,
    existing: BTreeSet<RegionPos>,
    held: BTreeMap<RegionPos, Held>,
    /// With shading: the heights of the held regions.
    heights: BTreeMap<RegionPos, Vec<f32>>,
    /// With tints: the biome ids of the held regions.
    biome_ids: BTreeMap<RegionPos, Vec<u16>>,
    round: u64,
    runs: BTreeMap<RegionPos, KeptRuns>,
    /// The bytes of every region whose runs were ever built, kept or not.
    run_sizes: BTreeMap<RegionPos, usize>,
    /// The most bytes of runs held.
    run_limit: usize,
    /// The regions whose runs are wanted now, most urgent first.
    run_wanted: Vec<RegionPos>,
    run_clock: u64,
    stats: StoreStats,
    /// The thread writing the cache file of the region scanned last, so that nothing waits for
    /// the compression.
    writer: Option<JoinHandle<std::io::Result<u64>>>,
}

impl<'a> RegionStore<'a> {
    /// A store of the regions of `dim`; with `shaded` they carry height grids, with `tinted`
    /// biome ids and icons split by tint. A `cache` must have been made with `start`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        source: &'a dyn WorldSource,
        models: &'a mut dyn MapModels,
        cache: Option<RegionCache>,
        dim: Dimension,
        start: ScanStart,
        shaded: bool,
        tinted: bool,
    ) -> Result<RegionStore<'a>, WorldError> {
        let existing = regions_of(source, dim)?.into_iter().collect();
        Ok(RegionStore {
            source,
            models,
            cache,
            dim,
            start,
            shaded,
            tinted,
            classes: ClassTable::with_split(tinted),
            existing,
            held: BTreeMap::new(),
            heights: BTreeMap::new(),
            biome_ids: BTreeMap::new(),
            round: 0,
            runs: BTreeMap::new(),
            run_sizes: BTreeMap::new(),
            run_limit: 0,
            run_wanted: Vec::new(),
            run_clock: 0,
            stats: StoreStats::default(),
            writer: None,
        })
    }

    /// Changes where the scans start; `cache` must have been made with `start`. The held
    /// columns, heights and biome ids are dropped; the classes, icons and runs stay.
    pub fn set_start(&mut self, start: ScanStart, cache: Option<RegionCache>) {
        self.start = start;
        self.cache = cache;
        self.held.clear();
        self.heights.clear();
        self.biome_ids.clear();
    }

    /// Sets the most bytes of runs held, and drops those above it.
    pub fn keep_runs(&mut self, limit: usize) {
        self.run_limit = limit;
        self.shrink_runs(0, None);
    }

    /// Frees all runs.
    pub fn drop_runs(&mut self) {
        self.run_limit = 0;
        self.runs.clear();
        self.run_wanted.clear();
    }

    /// The regions whose runs are wanted now, most urgent first; they are not dropped for
    /// others.
    pub fn want_runs(&mut self, wanted: &[RegionPos]) {
        self.run_clock += 1;
        let mut seen = BTreeSet::new();
        self.run_wanted.clear();
        for &r in wanted {
            if !self.exists(r) || !seen.insert(r) {
                continue;
            }
            self.run_wanted.push(r);
            if let Some(kept) = self.runs.get_mut(&r) {
                kept.used = self.run_clock;
            }
        }
    }

    /// True when the runs of `region` are held.
    pub fn has_runs(&self, region: RegionPos) -> bool {
        self.runs.contains_key(&region)
    }

    /// The bytes of the runs held.
    pub fn runs_bytes(&self) -> usize {
        self.runs.values().map(|k| k.runs.bytes()).sum()
    }

    /// The wanted regions without runs that have room for them, most urgent first.
    fn lacking_runs(&self) -> impl Iterator<Item = RegionPos> + '_ {
        // The bytes the runs of the wanted regions before the one looked at take, or will.
        let mut before = 0;
        // A region never built is taken to be as large as the others were.
        let known = self.run_sizes.values().sum::<usize>() / self.run_sizes.len().max(1);
        let guess = known.max(1);
        self.run_wanted.iter().filter_map(move |&r| {
            if let Some(kept) = self.runs.get(&r) {
                before += kept.runs.bytes();
                return None;
            }
            let size = self.run_sizes.get(&r).copied().unwrap_or(guess);
            (before + size <= self.run_limit).then(|| {
                before += size;
                r
            })
        })
    }

    /// The wanted region whose runs should be built next.
    pub fn next_runs(&self) -> Option<RegionPos> {
        self.lacking_runs().next()
    }

    /// The number of wanted regions that lack runs and have room for them.
    pub fn runs_lacking(&self) -> usize {
        self.lacking_runs().count()
    }

    /// Reads `region` from the world and keeps its runs; false when the region does not exist
    /// or the limit has no room for them beside the more urgent ones.
    pub fn build_runs(&mut self, region: RegionPos) -> Result<bool, WorldError> {
        if !self.exists(region) {
            return Ok(false);
        }
        if self.runs.contains_key(&region) {
            return Ok(true);
        }
        let kept = CutStore::read(
            self.source,
            self.dim,
            (region.x, region.z),
            &*self.models,
            &mut self.classes,
        )?;
        let runs = CutRuns::build(&kept, &mut *self.models, &mut self.classes)?;
        let bytes = runs.bytes();
        self.run_sizes.insert(region, bytes);
        if !self.shrink_runs(bytes, Some(region)) {
            return Ok(false);
        }
        let used = self.run_clock;
        self.runs.insert(region, KeptRuns { runs, used });
        Ok(true)
    }

    /// Drops runs until `more` bytes fit beside the rest: first those not wanted now, the one
    /// wanted longest ago first, then the least urgent of the wanted ones behind `coming`.
    /// False, with nothing dropped, when that cannot make room.
    fn shrink_runs(&mut self, more: usize, coming: Option<RegionPos>) -> bool {
        let rank = |r: RegionPos| self.run_wanted.iter().position(|&w| w == r);
        let first = coming.and_then(rank);
        // The more urgent wanted ones stay.
        let stays: usize = first.map_or(0, |n| {
            self.run_wanted[..n]
                .iter()
                .filter_map(|r| self.runs.get(r))
                .map(|k| k.runs.bytes())
                .sum()
        });
        if coming.is_some() && stays + more > self.run_limit {
            return false;
        }
        // The order of going: not wanted by age, then wanted from the back.
        let mut order: Vec<(bool, u64, RegionPos)> = self
            .runs
            .iter()
            .map(|(&r, k)| match rank(r) {
                None => (false, k.used, r),
                Some(n) => (true, (self.run_wanted.len() - n) as u64, r),
            })
            .collect();
        order.sort_unstable();
        let mut total = self.runs_bytes();
        for (_, _, r) in order {
            if total + more <= self.run_limit {
                break;
            }
            if let Some(kept) = self.runs.remove(&r) {
                total -= kept.runs.bytes();
            }
        }
        total + more <= self.run_limit
    }

    /// Starts writing what the models made, see [`MapModels::save_aside`].
    pub fn save_models_aside(&mut self) {
        self.models.save_aside();
    }

    /// True when the dimension has chunks in `region`.
    pub fn exists(&self, region: RegionPos) -> bool {
        self.existing.contains(&region)
    }

    /// The counts and times so far.
    pub fn stats(&self) -> StoreStats {
        self.stats
    }

    /// The number of regions in memory.
    pub fn held(&self) -> usize {
        self.held.len()
    }

    /// For a held region the y of the top layer of each column (x fastest, then z), `None` for a
    /// column without layers.
    pub fn tops(&self, region: RegionPos) -> Option<impl Iterator<Item = Option<i32>> + '_> {
        let columns = &self.held.get(&region)?.columns;
        Some((0..REGION_BLOCKS * REGION_BLOCKS).map(move |i| {
            let column = columns.column(i % REGION_BLOCKS, i / REGION_BLOCKS);
            column.first().map(|layer| layer.y)
        }))
    }

    /// The columns of a region for a look at single columns: the held ones, else those of its
    /// runs or its cache file, never a scan. What is held does not change.
    pub fn peek(&self, region: RegionPos) -> Option<Arc<RegionColumns>> {
        if let Some(held) = self.held.get(&region) {
            return Some(Arc::clone(&held.columns));
        }
        let cut = match self.start {
            ScanStart::Top => Some(i32::MAX),
            ScanStart::Cut(y) => Some(y),
            ScanStart::UnderRoof => None,
        };
        if let Some((cut, kept)) = cut.zip(self.runs.get(&region)) {
            return Some(Arc::new(kept.runs.columns(cut)));
        }
        let (columns, _) = self.cache.as_ref()?.load(self.dim, region)?;
        Some(Arc::new(columns))
    }

    /// Like [`RegionStore::tops`], the y of the last layer of each column: its floor, unless the
    /// column is bottomless.
    pub fn bottoms(&self, region: RegionPos) -> Option<impl Iterator<Item = Option<i32>> + '_> {
        let columns = &self.held.get(&region)?.columns;
        Some((0..REGION_BLOCKS * REGION_BLOCKS).map(move |i| {
            let column = columns.column(i % REGION_BLOCKS, i / REGION_BLOCKS);
            column.last().map(|layer| layer.y)
        }))
    }

    /// The regions `region` needs in memory to be drawn: itself first, then, with shading or
    /// tints, the existing ones around it.
    fn needs(&self, region: RegionPos) -> impl Iterator<Item = RegionPos> + '_ {
        let around = i32::from(self.shaded || self.tinted);
        let near = (-around..=around)
            .flat_map(move |dz| (-around..=around).map(move |dx| (dx, dz)))
            .filter(|&d| d != (0, 0))
            .map(move |(dx, dz)| RegionPos {
                x: region.x + dx,
                z: region.z + dz,
            })
            .filter(|&r| self.exists(r));
        std::iter::once(region).chain(near)
    }

    /// One short round towards `wanted`, most urgent first. The first regions of the list and
    /// what they need are taken from their runs, else from the cache; then, only when `scans` is
    /// set and none of them is ready, one region is scanned. Regions that do not exist are left
    /// out. Columns made from runs are not written to the cache.
    pub fn advance(&mut self, wanted: &[RegionPos], scans: bool) -> Result<Round, WorldError> {
        // The wanted regions of this round, and all they need, most urgent first.
        let mut round: Vec<RegionPos> = Vec::new();
        let mut needed: Vec<RegionPos> = Vec::new();
        let mut seen = BTreeSet::new();
        for &w in wanted {
            if round.len() == BATCH {
                break;
            }
            if !self.exists(w) || round.contains(&w) {
                continue;
            }
            let more: Vec<RegionPos> = self.needs(w).filter(|r| !seen.contains(r)).collect();
            if !round.is_empty() && needed.len() + more.len() > KEPT {
                break;
            }
            seen.extend(more.iter().copied());
            needed.extend(more);
            round.push(w);
        }
        self.round += 1;
        let mut missing = Vec::new();
        for &r in &needed {
            match self.held.get_mut(&r) {
                Some(h) => h.used = self.round,
                None => missing.push(r),
            }
        }

        // Runs first; they do not cover a start under a roof.
        let cut = match self.start {
            ScanStart::Top => Some(i32::MAX),
            ScanStart::Cut(y) => Some(y),
            ScanStart::UnderRoof => None,
        };
        let mut new = Vec::new();
        if let Some(cut) = cut {
            let started = Instant::now();
            let kept: Vec<&CutRuns> = missing
                .iter()
                .filter_map(|r| self.runs.get(r).map(|k| &k.runs))
                .collect();
            new = kept.par_iter().map(|k| Arc::new(k.columns(cut))).collect();
            self.stats.cut += new.len() as u64;
            self.stats.cutting += started.elapsed();
            missing.retain(|r| !self.runs.contains_key(r));
        }
        // What is new and may be drawn as a draft.
        let mut fresh: Vec<RegionPos> = new.iter().map(|c| c.region).collect();

        let started = Instant::now();
        let hits = read_cached(self.cache.as_ref(), self.dim, &missing, |_| false);
        self.stats.load += started.elapsed();
        let mut scan = None;
        for (&r, hit) in missing.iter().zip(hits) {
            match hit {
                Some((columns, _)) => {
                    self.stats.read += 1;
                    new.push(Arc::new(columns));
                }
                None => scan = scan.or(Some(r)),
            }
        }
        self.make_room(new.len());
        self.hold(new)?;

        // Regions that are ready now are drawn first; they do not wait for a scan.
        let wait = |_: &RegionPos| scans && !round.iter().any(|&w| self.complete(w));
        if let Some(r) = scan.filter(wait) {
            let started = Instant::now();
            let columns = Arc::new(scan_region(
                self.source,
                self.dim,
                self.start,
                r.x,
                r.z,
                &mut *self.models,
                &mut self.classes,
            )?);
            self.stats.scanned += 1;
            self.stats.scan += started.elapsed();
            self.write(columns.clone())?;
            self.make_room(1);
            self.hold(vec![columns])?;
            fresh.push(r);
        }

        let mut drafts = Vec::new();
        for r in fresh {
            if wanted.contains(&r) && !self.complete(r) {
                self.resolve(r)?;
                drafts.push(r);
            }
        }
        let mut ready = Vec::new();
        for &w in &round {
            if self.complete(w) {
                self.resolve(w)?;
                ready.push(w);
            }
        }
        Ok(Round {
            ready,
            drafts,
            considered: round,
        })
    }

    /// Starts writing the cache file of `columns`, after the one before is written.
    fn write(&mut self, columns: Arc<RegionColumns>) -> Result<(), WorldError> {
        self.flush()?;
        if let Some(cache) = self.cache.clone() {
            let dim = self.dim;
            self.writer = Some(std::thread::spawn(move || cache.store(dim, &columns)));
        }
        Ok(())
    }

    /// Waits until the cache file being written is there; its error is given once, here or by
    /// the next scan.
    pub fn flush(&mut self) -> Result<(), WorldError> {
        let Some(writer) = self.writer.take() else {
            return Ok(());
        };
        writer
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            .map(|_| ())
            .map_err(|e| WorldError::Unsupported(format!("cache: {e}")))
    }

    /// True when all that `region` needs to be drawn is held.
    pub fn complete(&self, region: RegionPos) -> bool {
        self.needs(region).all(|r| self.held.contains_key(&r))
    }

    /// Drops the regions used longest ago, none of this round, until `more` fit.
    fn make_room(&mut self, more: usize) {
        while self.held.len() + more > KEPT {
            let oldest = self
                .held
                .iter()
                .filter(|(_, h)| h.used != self.round)
                .min_by_key(|(_, h)| h.used)
                .map(|(&r, _)| r);
            let Some(r) = oldest else {
                break;
            };
            self.held.remove(&r);
            self.heights.remove(&r);
            self.biome_ids.remove(&r);
        }
    }

    /// Takes loaded regions in; their heights are found in parallel.
    fn hold(&mut self, loaded: Vec<Arc<RegionColumns>>) -> Result<(), WorldError> {
        let mut new = Vec::with_capacity(loaded.len());
        for columns in loaded {
            let r = columns.region;
            if self.tinted {
                self.biome_ids.insert(r, columns.biomes.clone());
            }
            let held = Held {
                columns,
                looks: None,
                used: self.round,
            };
            self.held.insert(r, held);
            new.push(r);
        }
        if self.shaded {
            self.find_heights(&new)?;
        }
        Ok(())
    }

    /// From now on the regions carry height grids, those already held too.
    pub fn shade(&mut self) -> Result<(), WorldError> {
        if !self.shaded {
            let held: Vec<RegionPos> = self.held.keys().copied().collect();
            self.find_heights(&held)?;
            self.shaded = true;
        }
        Ok(())
    }

    /// True when the regions carry height grids.
    pub fn shaded(&self) -> bool {
        self.shaded
    }

    /// Finds the heights of held regions, side by side.
    fn find_heights(&mut self, regions: &[RegionPos]) -> Result<(), WorldError> {
        for &r in regions {
            self.resolve(r)?;
        }
        let held = &self.held;
        let heights: Vec<(RegionPos, Vec<f32>)> = regions
            .par_iter()
            .map(|&r| {
                let h = &held[&r];
                let looks = h.looks.as_ref().expect("just resolved");
                (r, region_heights(&h.columns, looks))
            })
            .collect();
        self.heights.extend(heights);
        Ok(())
    }

    /// Makes a held region drawable as a draft; false when it is not held.
    pub fn draft(&mut self, region: RegionPos) -> Result<bool, WorldError> {
        if !self.held.contains_key(&region) {
            return Ok(false);
        }
        self.resolve(region)?;
        Ok(true)
    }

    /// Makes the looks of a held region, once.
    fn resolve(&mut self, region: RegionPos) -> Result<(), WorldError> {
        let held = self.held.get_mut(&region).expect("the region is held");
        if held.looks.is_some() {
            return Ok(());
        }
        let started = Instant::now();
        held.looks = Some(palette_looks(
            &mut self.classes,
            &mut *self.models,
            &held.columns.palette,
            &mut ScanStats::default(),
        )?);
        self.stats.resolve += started.elapsed();
        Ok(())
    }

    /// Hands a ready region to `visit`, as [`crate::load_flat_regions`] does; false, without a
    /// call, when the region is not ready.
    pub fn visit(
        &self,
        region: RegionPos,
        visit: &mut dyn FnMut(&LoadedRegion<'_>, &dyn MapModels),
    ) -> bool {
        self.complete(region) && self.visit_draft(region, visit)
    }

    /// Like [`RegionStore::visit`], for a held region whose neighbours may be missing: a missing
    /// neighbour counts as absent, as at the edge of the world. False, without a call, when the
    /// region is not held or its looks are not resolved.
    pub fn visit_draft(
        &self,
        region: RegionPos,
        visit: &mut dyn FnMut(&LoadedRegion<'_>, &dyn MapModels),
    ) -> bool {
        self.visit_drafts(&[region], &mut |loaded, models| visit(&loaded[0], models))
    }

    /// Hands several regions to one call of `visit`, in the order given, so that they can be
    /// worked on side by side; each as [`RegionStore::visit_draft`] has it. False, without a
    /// call, when one of them is not held or its looks are not resolved.
    pub fn visit_drafts(
        &self,
        regions: &[RegionPos],
        visit: &mut dyn FnMut(&[LoadedRegion<'_>], &dyn MapModels),
    ) -> bool {
        let found: Option<Vec<_>> = regions
            .iter()
            .map(|r| {
                let held = self.held.get(r)?;
                Some((*r, &held.columns, held.looks.as_ref()?))
            })
            .collect();
        let Some(found) = found else {
            return false;
        };
        let (shaded, heights) = (self.shaded, &self.heights);
        let grids: Vec<Option<HeightGrid>> = found
            .par_iter()
            .map(|f| shaded.then(|| HeightGrid::around(f.0, heights)))
            .collect();
        let loaded: Vec<LoadedRegion<'_>> = found
            .iter()
            .zip(&grids)
            .map(|(&(_, columns, looks), grid)| LoadedRegion {
                columns,
                looks,
                grid: grid.as_ref(),
                biome_ids: &self.biome_ids,
            })
            .collect();
        visit(&loaded, &*self.models);
        true
    }
}

impl Drop for RegionStore<'_> {
    /// Lets the last cache file be written; a failure only means it is scanned again.
    fn drop(&mut self) {
        let _ = self.flush();
    }
}
