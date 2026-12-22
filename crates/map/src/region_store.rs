//! Regions kept in memory for a drawer that asks for them again and again, in short rounds.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use world::{Dimension, RegionPos, WorldError, WorldSource};

use crate::REGION_BLOCKS;
use crate::cache::RegionCache;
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
    /// The region scanned in this round, when it is wanted but still lacks neighbours.
    pub draft: Option<RegionPos>,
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
            stats: StoreStats::default(),
            writer: None,
        })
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

    /// One short round towards `wanted`, most urgent first: reads what the first regions of the
    /// list need from the cache and, only when none of them is ready then, scans one region.
    /// Regions that do not exist are left out.
    pub fn advance(&mut self, wanted: &[RegionPos]) -> Result<Round, WorldError> {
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

        let started = Instant::now();
        let hits = read_cached(self.cache.as_ref(), self.dim, &missing, |_| false);
        self.stats.load += started.elapsed();
        let mut new = Vec::new();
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
        for columns in new {
            self.hold(columns)?;
        }

        // Regions that are ready now are drawn first; they do not wait for a scan.
        let mut draft = None;
        if let Some(r) = scan.filter(|_| !round.iter().any(|&w| self.complete(w))) {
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
            self.hold(columns)?;
            if wanted.contains(&r) && !self.complete(r) {
                self.resolve(r)?;
                draft = Some(r);
            }
        }

        let mut ready = Vec::new();
        for w in round {
            if self.complete(w) {
                self.resolve(w)?;
                ready.push(w);
            }
        }
        Ok(Round { ready, draft })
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
    fn complete(&self, region: RegionPos) -> bool {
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

    /// Takes a loaded region in.
    fn hold(&mut self, columns: Arc<RegionColumns>) -> Result<(), WorldError> {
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
        if self.shaded {
            self.resolve(r)?;
            let held = &self.held[&r];
            let looks = held.looks.as_ref().expect("just resolved");
            self.heights.insert(r, region_heights(&held.columns, looks));
        }
        Ok(())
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
        let Some(held) = self.held.get(&region) else {
            return false;
        };
        let Some(looks) = &held.looks else {
            return false;
        };
        let grid = self
            .shaded
            .then(|| HeightGrid::around(region, &self.heights));
        visit(
            &LoadedRegion {
                columns: &held.columns,
                looks,
                grid: grid.as_ref(),
                biome_ids: &self.biome_ids,
            },
            &*self.models,
        );
        true
    }
}

impl Drop for RegionStore<'_> {
    /// Lets the last cache file be written; a failure only means it is scanned again.
    fn drop(&mut self) {
        let _ = self.flush();
    }
}
