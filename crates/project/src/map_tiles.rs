//! The map as tiles for a view that moves: regions are loaded and painted in short steps, and
//! the tiles are kept.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::hash::Hash;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use blocks::surface::TintColours;
use map::{
    LoadedRegion, MapLevel, MapModels, PaletteEntry, RegionCache, RegionColumns, RegionStore,
    ScanStart, ThinRegion, TileKey,
};
use rayon::prelude::*;
use world::{Dimension, RegionPos, WorldSource};

use crate::map_job::{Setup, biome_colours, pack_region, shade_options, with_models};
use crate::{Error, MapShade, OpenWorld, Packs, Tints, other, scan_start};

/// The tiles kept, over all levels; more only when more are wanted at once.
pub const TILE_CACHE: usize = 256;

/// The uploaded regions kept on the GPU, besides those of [`MapTiles::keep_uploaded`].
const UPLOADED: usize = 4;
/// The most bytes of the regions [`MapTiles::keep_uploaded`] holds on the GPU.
const KEPT_UPLOADED: u64 = 1 << 30;

/// The most regions packed and uploaded side by side, when painting stops after a time and
/// when it does not. The first is small: what is made ready and not painted is lost.
const PACKED: usize = 4;
const PACKED_ALL: usize = 16;

/// The height [`MapTiles::tops`] and [`MapTiles::floors`] give where there are no layers.
pub const NO_TOP: i16 = i16::MIN;

/// Columns along one side of a region, and along one side of a cell of [`MapTiles::floors`].
const REGION_SIDE: usize = 512;
const CELL_SIDE: usize = 8;

/// What map tiles are drawn with; the fields mean what they do in [`crate::MapJob`].
#[derive(Clone, Debug)]
pub struct TileSettings {
    /// The dimension.
    pub dim: Dimension,
    /// Where each column scan starts.
    pub start: ScanStart,
    /// `None` for the plain map.
    pub shade: Option<MapShade>,
    /// What empty columns are drawn as.
    pub empty: map::Empty,
    /// Tint each column from the world's biomes, where it has any.
    pub column_tints: bool,
    /// The tint colours used where no column tint applies.
    pub tint_colours: TintColours,
    /// Where the cache files go; `None` for no cache.
    pub cache_dir: Option<PathBuf>,
    /// The CPU threads; `None` for all cores.
    pub threads: Option<usize>,
}

/// How far one tile is.
#[derive(Clone)]
pub enum Tile {
    /// Nothing is painted, or the tile was never wanted or was dropped.
    Waiting,
    /// Some of its regions are painted; after [`MapTiles::set_cut`] the others may still show
    /// the cut before.
    Partly(Arc<gpu::MapTile>),
    /// All of its regions are painted; no tile when no region exists there.
    Finished(Option<Arc<gpu::MapTile>>),
}

/// What one [`MapTiles::step`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Step {
    /// The regions the wanted tiles still lack in their final form; 0 when all are finished.
    pub missing: usize,
    /// The regions painted, final or draft, each once.
    pub painted: Vec<RegionPos>,
    /// Of the missing regions, those some wanted tile shows nothing of yet, not even a draft of
    /// the current cut.
    pub undrawn: usize,
    /// With [`MapTiles::keep_runs`]: the regions of the wanted tiles that still lack runs and
    /// have room for them.
    pub runs_lacking: usize,
}

/// One column of blocks, as [`MapTiles::column`] gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    /// The cells shown, top first.
    pub cells: Vec<PaletteEntry>,
    /// The numeric biome id at the highest of them; `None` without cells or without a biome.
    pub biome: Option<u16>,
}

/// The column at (x, z) inside a region.
fn column_of(columns: &RegionColumns, x: usize, z: usize) -> Column {
    let layers = columns.column(x, z);
    let cells = layers
        .iter()
        .map(|l| columns.palette[l.palette as usize].clone());
    Column {
        cells: cells.collect(),
        biome: columns.biome(x, z).filter(|_| !layers.is_empty()),
    }
}

/// What [`MapTiles`] has done so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TileStats {
    /// Calls of [`MapTiles::step`].
    pub steps: u64,
    /// Region cache files read.
    pub read: u64,
    /// Regions scanned.
    pub scanned: u64,
    /// Regions cut from their runs.
    pub cut: u64,
    /// Time of those cuts.
    pub cutting: Duration,
    /// Regions uploaded to the GPU.
    pub uploaded: u64,
    /// Paints of one region into one tile.
    pub painted: u64,
    /// Time of cache reads.
    pub load: Duration,
    /// Time of the scans.
    pub scan: Duration,
    /// Time to resolve palettes and make their icons.
    pub resolve: Duration,
    /// Time to pack and upload regions.
    pub upload: Duration,
    /// Time of the paints.
    pub paint: Duration,
    /// The longest wait for paints submitted together.
    pub longest_paint: Duration,
}

impl TileStats {
    /// Counts `draws` paints that were waited for together.
    fn note_paint(&mut self, draws: usize, seconds: f64) {
        let time = Duration::from_secs_f64(seconds);
        self.painted += draws as u64;
        self.paint += time;
        self.longest_paint = self.longest_paint.max(time);
    }
}

/// A tile in the cache.
struct Entry {
    /// The existing regions of the tile that are not painted yet.
    remaining: Vec<RegionPos>,
    /// Of them, those not painted at all since the cut was set.
    undrawn: Vec<RegionPos>,
    /// Made at the first paint.
    tile: Option<Arc<gpu::MapTile>>,
}

/// Which values to keep: at most `limit`, dropping the one wanted longest ago.
struct Cache<K, V> {
    limit: usize,
    /// Each value with the time it was last wanted.
    entries: HashMap<K, (u64, V)>,
    clock: u64,
}

impl<K: Copy + Eq + Hash, V> Cache<K, V> {
    fn new(limit: usize) -> Cache<K, V> {
        Cache {
            limit,
            entries: HashMap::new(),
            clock: 0,
        }
    }

    /// Marks `wanted`, most urgent first, as wanted now, making the missing values; then drops
    /// others down to the limit. Nothing of `wanted` is dropped.
    fn want(&mut self, wanted: &[K], mut make: impl FnMut(K) -> V) {
        let before = self.clock;
        // Backwards, so that the least urgent of a call is the oldest of it.
        for &key in wanted.iter().rev() {
            self.clock += 1;
            let entry = self.entries.entry(key).or_insert_with(|| (0, make(key)));
            entry.0 = self.clock;
        }
        while self.entries.len() > self.limit {
            let oldest = self
                .entries
                .iter()
                .filter(|(_, e)| e.0 <= before)
                .min_by_key(|(_, e)| e.0)
                .map(|(&k, _)| k);
            let Some(key) = oldest else {
                break;
            };
            self.entries.remove(&key);
        }
    }

    fn get(&self, key: &K) -> Option<&V> {
        self.entries.get(key).map(|e| &e.1)
    }

    fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.entries.get_mut(key).map(|e| &mut e.1)
    }

    fn iter_mut(&mut self) -> impl Iterator<Item = (K, &mut V)> {
        self.entries.iter_mut().map(|(&k, e)| (k, &mut e.1))
    }

    fn remove(&mut self, key: &K) {
        self.entries.remove(key);
    }
}

/// The tiles of one map of one world, made step by step; see [`with_map_tiles`].
pub struct MapTiles<'a> {
    store: RegionStore<'a>,
    painter: gpu::MapPainter,
    tinted: bool,
    tiles: Cache<TileKey, Entry>,
    /// The regions on the GPU by position and pixels per block, the oldest first.
    uploaded: VecDeque<((RegionPos, usize), gpu::MapRegion)>,
    stats: TileStats,
    /// The shading of the paints to come.
    shade: Option<MapShade>,
    /// The regions, with their texels per block, that stay on the GPU.
    kept_uploaded: HashSet<(RegionPos, usize)>,
    dim: Dimension,
    start: ScanStart,
    /// The folder and world stamp of the cache files.
    cache: Option<(PathBuf, Vec<u8>)>,
    /// Set by [`MapTiles::keep_runs`].
    runs: bool,
    /// Set by [`MapTiles::keep_runs_of`].
    runs_of: Vec<TileKey>,
    dragging: bool,
    /// The region [`MapTiles::column`] looked at last, for the columns around it.
    looked: Option<Arc<RegionColumns>>,
}

/// Sets up the models and caches of a map as a map job does, calls `work` with the tiles on the
/// device `gpu`, and saves the icon cache afterwards.
pub fn with_map_tiles<R: Send>(
    opened: &OpenWorld,
    packs: &Packs,
    biome_tints: &Tints,
    gpu: &gpu::Gpu,
    settings: &TileSettings,
    work: impl FnOnce(&mut MapTiles<'_>) -> R + Send,
) -> Result<R, Error> {
    let tinted = settings.column_tints && opened.biomes().is_some();
    let view = opened.view_source(packs);
    let source: &dyn WorldSource = &*view;
    // As the models set up their cache: none for a source without a stamp.
    let cache_files = settings.cache_dir.clone().zip(packs.cache_stamp(source));
    let setup = Setup {
        start: settings.start,
        column_tints: settings.column_tints,
        tint_colours: settings.tint_colours,
        cache_dir: settings.cache_dir.as_deref(),
        threads: settings.threads,
    };
    let (done, _) = with_models(opened, packs, biome_tints, &setup, |models, cache| {
        let store = RegionStore::new(
            source,
            models,
            cache,
            settings.dim,
            settings.start,
            settings.shade.is_some(),
            tinted,
        )
        .map_err(other)?;
        let shade = settings.shade.map(shade_options);
        let mut tiles = MapTiles {
            store,
            painter: gpu::MapPainter::new(gpu, shade, settings.empty),
            tinted,
            tiles: Cache::new(TILE_CACHE),
            uploaded: VecDeque::new(),
            stats: TileStats::default(),
            shade: settings.shade,
            kept_uploaded: HashSet::new(),
            dim: settings.dim,
            start: settings.start,
            cache: cache_files,
            runs: false,
            runs_of: Vec::new(),
            dragging: false,
            looked: None,
        };
        let done = work(&mut tiles);
        tiles.store.flush().map_err(other)?;
        Ok(done)
    })?;
    done
}

impl MapTiles<'_> {
    /// Changes the height cut ([`None`] for none): every tile is unfinished again and keeps its
    /// old picture until it is painted over. The runs stay.
    pub fn set_cut(&mut self, cut: Option<i32>) {
        let start = scan_start(self.dim, cut);
        if start == self.start {
            return;
        }
        self.start = start;
        self.looked = None;
        let cache = self
            .cache
            .as_ref()
            .map(|(dir, stamp)| RegionCache::new(dir, stamp.clone(), start));
        self.store.set_start(start, cache);
        self.uploaded.clear();
        let store = &self.store;
        for (key, entry) in self.tiles.iter_mut() {
            entry.remaining = existing(store, key);
            entry.undrawn.clone_from(&entry.remaining);
        }
    }

    /// Changes the light ([`None`] for the plain map): every tile is unfinished again and keeps
    /// its old picture until it is painted over. Regions on the GPU are only painted again.
    pub fn set_shade(&mut self, shade: Option<MapShade>) -> Result<(), Error> {
        if shade == self.shade {
            return Ok(());
        }
        self.shade = shade;
        if shade.is_some() && !self.store.shaded() {
            // What was uploaded so far has no heights.
            self.store.shade().map_err(other)?;
            self.uploaded.clear();
        }
        self.painter.set_shade(shade.map(shade_options));
        let painter = &self.painter;
        self.uploaded
            .retain_mut(|(_, region)| painter.relight(region));
        let store = &self.store;
        for (key, entry) in self.tiles.iter_mut() {
            entry.remaining = existing(store, key);
            entry.undrawn.clone_from(&entry.remaining);
        }
        Ok(())
    }

    /// Keeps the regions of these tiles on the GPU once they are uploaded, as many as fit in
    /// 1 GB, so that a new light only paints; empty to give them up.
    pub fn keep_uploaded(&mut self, tiles: &[TileKey]) {
        self.kept_uploaded = tiles
            .iter()
            .flat_map(|k| k.regions().into_iter().map(|r| (r, k.level.texels())))
            .collect();
        self.trim_uploaded();
    }

    /// Drops uploaded regions, the oldest first: all but those kept and [`UPLOADED`] others.
    fn trim_uploaded(&mut self) {
        let (mut bytes, mut others) = (0, 0);
        let mut stays: Vec<bool> = self
            .uploaded
            .iter()
            .rev()
            .map(|(key, region)| {
                if self.kept_uploaded.contains(key) && bytes + region.bytes() <= KEPT_UPLOADED {
                    bytes += region.bytes();
                    true
                } else {
                    others += 1;
                    others <= UPLOADED
                }
            })
            .collect();
        // Asked from the oldest on, answered from the back.
        self.uploaded
            .retain(|_| stays.pop().expect("one answer for each"));
    }

    /// With a limit in bytes, keeps the runs of the wanted regions, from which a new cut is
    /// painted without reading the world: a [`MapTiles::step`] with nothing to paint builds
    /// those of one region. `None` frees them.
    pub fn keep_runs(&mut self, limit: Option<usize>) {
        self.runs = limit.is_some();
        match limit {
            Some(bytes) => self.store.keep_runs(bytes),
            None => self.store.drop_runs(),
        }
    }

    /// The tiles whose regions' runs are kept, most urgent first; empty for those of the tiles
    /// each step wants.
    pub fn keep_runs_of(&mut self, tiles: &[TileKey]) {
        self.runs_of.clear();
        self.runs_of.extend_from_slice(tiles);
    }

    /// The blocks without files that a painted region shows, with the columns that show each.
    pub fn missing_blocks(&self, region: RegionPos) -> &[(String, u64)] {
        self.store.missing_blocks(region)
    }

    /// The bytes of the runs held.
    pub fn runs_bytes(&self) -> usize {
        self.store.runs_bytes()
    }

    /// While set (the height is being dragged) a step scans nothing and paints all that the runs
    /// and the cache give at once, as drafts where neighbours are missing. Zoomed out, with
    /// [`MapTiles::keep_runs`], it paints from the runs alone and takes one column per pixel.
    pub fn set_dragging(&mut self, dragging: bool) {
        self.dragging = dragging;
    }

    /// One short round towards the tiles `wanted`, most urgent first. Painting stops after the
    /// region that uses up `paint_for`; at least one is painted when one is ready. While
    /// dragging, `paint_for` is not used (see [`MapTiles::set_dragging`]). Another list may be
    /// given each time: the tiles left out keep what they have.
    pub fn step(&mut self, wanted: &[TileKey], paint_for: Duration) -> Result<Step, Error> {
        self.stats.steps += 1;
        let store = &self.store;
        self.tiles.want(wanted, |key| {
            let remaining = existing(store, key);
            Entry {
                undrawn: remaining.clone(),
                remaining,
                tile: None,
            }
        });
        // One column per pixel is for the level of the view.
        if let Some(key) = wanted.first() {
            self.store.set_thin(key.level.blocks_per_pixel());
        }
        if self.runs {
            let of = if self.runs_of.is_empty() {
                wanted
            } else {
                &self.runs_of
            };
            let regions: Vec<RegionPos> = of.iter().flat_map(|k| k.regions()).collect();
            self.store.want_runs(&regions);
        }
        let scanned = self.store.stats().scanned;
        let mut painting = Painting {
            painted: Vec::new(),
            spent: Duration::ZERO,
            limit: if self.dragging {
                Duration::MAX
            } else {
                paint_for
            },
        };
        // Regions still on the GPU need no load.
        self.paint_uploaded(wanted, &mut painting)?;
        if self.dragging {
            // Zoomed out, the tiles of the view's level get one column per pixel.
            let thin = self.runs && self.store.can_thin();
            let level = wanted.first().map(|k| k.level);
            if let Some(level) = level.filter(|_| thin) {
                let (thinned, others): (Vec<TileKey>, Vec<TileKey>) =
                    wanted.iter().partition(|k| k.level == level);
                self.drag_thinned(&thinned, &mut painting)?;
                self.drag(&others, &mut painting)?;
            } else {
                self.drag(wanted, &mut painting)?;
            }
        } else {
            let lacked = self.lacked(wanted);
            if !lacked.is_empty() && !painting.used_up() {
                let round = self.store.advance(&lacked, true).map_err(other)?;
                let ready = round.ready.into_iter().map(|r| (r, false));
                let regions: Vec<_> = ready
                    .chain(round.drafts.into_iter().map(|r| (r, true)))
                    .collect();
                self.upload_and_paint(&regions, wanted, &mut painting)?;
            }
        }
        // A step with nothing to paint has time for the runs of one region.
        let idle = painting.painted.is_empty() && self.store.stats().scanned == scanned;
        // While dragging, what shows nothing for want of runs does not wait for a rest.
        let starved = self.dragging && !self.undrawn(wanted).is_empty();
        if self.runs && (idle || starved) {
            if let Some(region) = self.store.next_runs() {
                self.store.build_runs(region).map_err(other)?;
            } else if let Some(region) = self.store.next_thin() {
                self.store.build_thin(region).map_err(other)?;
            }
        }
        Ok(Step {
            missing: self.lacked(wanted).len(),
            painted: painting.painted,
            undrawn: self.undrawn(wanted).len(),
            runs_lacking: if self.runs {
                self.store.runs_lacking()
            } else {
                0
            },
        })
    }

    /// The painting of a step while dragging zoomed out: one column per pixel from the runs, a
    /// tile at a time as one region at one block per pixel. Only the parts of regions that are
    /// not final and have runs are written; they count as drawn, never as finished.
    fn drag_thinned(&mut self, wanted: &[TileKey], painting: &mut Painting) -> Result<(), Error> {
        let store = &self.store;
        // A tile is painted again only when it can show something new.
        let keys: Vec<TileKey> = wanted
            .iter()
            .copied()
            .filter(|k| {
                self.tiles
                    .get(k)
                    .is_some_and(|e| e.undrawn.iter().any(|&r| store.thin_ready(r)))
            })
            .collect();
        for chunk in keys.chunks(PACKED_ALL) {
            let at: Vec<(i32, i32)> = chunk.iter().map(|k| (k.x, k.z)).collect();
            let thinned = self.store.thinned(&at).map_err(other)?;
            let started = Instant::now();
            let uploaded = self.upload_thinned(&thinned)?;
            self.stats.upload += started.elapsed();
            self.stats.uploaded += uploaded.len() as u64;
            let mut draws = Vec::new();
            for ((&key, thin), region) in chunk.iter().zip(&thinned).zip(&uploaded) {
                let Some(entry) = self.tiles.get_mut(&key) else {
                    continue;
                };
                let n = key.level.blocks_per_pixel() as i32;
                let side = REGION_SIDE / n as usize;
                let mut parts = Vec::new();
                for &r in entry.remaining.iter().filter(|r| thin.parts.contains(r)) {
                    let (x, z) = ((r.x - key.x * n) as usize, (r.z - key.z * n) as usize);
                    parts.push([x * side, z * side, side, side]);
                    entry.undrawn.retain(|&u| u != r);
                    if !painting.painted.contains(&r) {
                        painting.painted.push(r);
                    }
                }
                let tile = entry
                    .tile
                    .get_or_insert_with(|| Arc::new(self.painter.new_tile()));
                let one = TileKey {
                    level: MapLevel::ONE,
                    ..key
                };
                draws.push((region, one, tile.clone(), parts));
            }
            let list: Vec<_> = draws
                .iter()
                .map(|d| (d.0, d.1, &*d.2, d.3.as_slice()))
                .collect();
            let seconds = self.painter.paint_parts(&list).map_err(Error::Other)?;
            self.stats.note_paint(list.len(), seconds);
        }
        Ok(())
    }

    /// Packs and uploads thinned regions, side by side.
    fn upload_thinned(&self, thinned: &[ThinRegion]) -> Result<Vec<gpu::MapRegion>, Error> {
        let models = self.store.models();
        let tinted = self.tinted;
        let ids = thinned.iter().flat_map(|t| t.biome_ids.iter().copied());
        let colours = colours_of(models, ids);
        let default = biome_colours(&models.default_colours());
        let painter = &self.painter;
        let none = BTreeMap::new();
        let uploaded: Result<Vec<_>, String> = thinned
            .par_iter()
            .map(|thin| {
                let of = |id: u16| colours.get(&id).copied().flatten();
                let tint = tinted.then(|| {
                    let ids = thin.biome_ids.as_slice();
                    (gpu::TintInput { ids, colours: &of }, default)
                });
                let loaded = LoadedRegion {
                    columns: &thin.columns,
                    looks: &thin.looks,
                    grid: thin.grid.as_ref(),
                    biome_ids: &none,
                };
                let mut scene = gpu::MapScene::new();
                pack_region(&mut scene, &loaded, tint)?;
                painter.upload(&scene, MapLevel::ONE)
            })
            .collect();
        uploaded.map_err(Error::Other)
    }

    /// The painting of a step while dragging: round after round without scans, until every
    /// region the tiles lack was tried.
    fn drag(&mut self, wanted: &[TileKey], painting: &mut Painting) -> Result<(), Error> {
        // What shows nothing yet comes first; a region that shows a draft is taken up again
        // only when that needs no load.
        let undrawn = self.undrawn(wanted);
        let mut left = undrawn.clone();
        left.extend(
            self.lacked(wanted)
                .into_iter()
                .filter(|r| !undrawn.contains(r) && self.store.complete(*r)),
        );
        while !left.is_empty() {
            let round = self.store.advance(&left, false).map_err(other)?;
            if round.considered.is_empty() {
                break;
            }
            let mut regions: Vec<(RegionPos, bool)> =
                round.ready.iter().map(|&r| (r, false)).collect();
            for &r in round.considered.iter().chain(&round.drafts) {
                if !regions.iter().any(|x| x.0 == r) && self.store.draft(r).map_err(other)? {
                    regions.push((r, true));
                }
            }
            self.upload_and_paint(&regions, wanted, painting)?;
            left.retain(|r| !round.considered.contains(r));
        }
        Ok(())
    }

    /// [`MapTiles::tile`] of `key`; a finished tile is dropped, as the caller now has it.
    pub fn take(&mut self, key: TileKey) -> Tile {
        let tile = self.tile(key);
        if matches!(tile, Tile::Finished(_)) {
            self.tiles.remove(&key);
        }
        tile
    }

    /// True when the tile shows every one of its regions at the cut set, if only as a draft;
    /// also for a tile not held, as after [`MapTiles::take`] of a finished one.
    pub fn whole(&self, key: TileKey) -> bool {
        self.tiles.get(&key).is_none_or(|e| e.undrawn.is_empty())
    }

    /// Takes a region into memory from its runs or the cache, without a scan, so that
    /// [`MapTiles::tops`] has it again.
    pub fn recall(&mut self, region: RegionPos) -> Result<(), Error> {
        self.store.advance(&[region], false).map_err(other)?;
        Ok(())
    }

    /// For a held region the y of the top layer of each column (512 x 512, x fastest, then z),
    /// [`NO_TOP`] for a column without layers; `None` when the region is not held.
    pub fn tops(&self, region: RegionPos) -> Option<Arc<[i16]>> {
        let tops = self.store.tops(region)?;
        Some(tops.map(|y| y.map_or(NO_TOP, |y| y as i16)).collect())
    }

    /// For a held region the lowest of the columns' last layers in each cell of 8 x 8 columns
    /// (64 x 64 cells, x fastest, then z), [`NO_TOP`] for a cell without layers; `None` when the
    /// region is not held.
    pub fn floors(&self, region: RegionPos) -> Option<Arc<[i16]>> {
        Some(cell_floors(self.store.bottoms(region)?))
    }

    /// The column at block (x, z) at the cut set; `None` when its region is not at hand
    /// without a scan.
    pub fn column(&mut self, x: i32, z: i32) -> Option<Column> {
        let side = REGION_SIDE as i32;
        let region = RegionPos {
            x: x.div_euclid(side),
            z: z.div_euclid(side),
        };
        if self.looked.as_ref().is_none_or(|c| c.region != region) {
            self.looked = Some(self.store.peek(region)?);
        }
        let columns = self.looked.as_ref()?;
        let inside = [x, z].map(|n| n.rem_euclid(side) as usize);
        Some(column_of(columns, inside[0], inside[1]))
    }

    /// How far the tile `key` is.
    pub fn tile(&self, key: TileKey) -> Tile {
        match self.tiles.get(&key) {
            None => Tile::Waiting,
            Some(e) if e.remaining.is_empty() => Tile::Finished(e.tile.clone()),
            Some(e) => e.tile.clone().map_or(Tile::Waiting, Tile::Partly),
        }
    }

    /// Starts writing the icons made since the last time to their file, without waiting for it.
    pub fn save_icons_aside(&mut self) {
        self.store.save_models_aside();
    }

    /// Writes the last region file and the icons and waits for both, while the tiles still hold
    /// all they have: a program that is ending need not wait for them to be let go of.
    pub fn save(&mut self) -> Result<(), Error> {
        self.store.flush().map_err(other)?;
        self.store
            .save_models()
            .map_err(|e| Error::Other(format!("icon cache: {e}")))
    }

    /// The RGBA bytes of a tile, row by row; alpha is 0 where nothing is drawn.
    pub fn read_tile(&self, tile: &gpu::MapTile) -> Result<Vec<u8>, Error> {
        self.painter.read_tile(tile).map_err(Error::Other)
    }

    /// The counts and times so far.
    pub fn stats(&self) -> TileStats {
        let store = self.store.stats();
        TileStats {
            read: store.read,
            scanned: store.scanned,
            cut: store.cut,
            cutting: store.cutting,
            load: store.load,
            scan: store.scan,
            resolve: store.resolve,
            ..self.stats
        }
    }

    /// The regions the unfinished tiles of `wanted` lack, in their order, each once.
    fn lacked(&self, wanted: &[TileKey]) -> Vec<RegionPos> {
        let mut seen = HashSet::new();
        wanted
            .iter()
            .filter_map(|key| self.tiles.get(key))
            .flat_map(|e| e.remaining.iter().copied())
            .filter(|&r| seen.insert(r))
            .collect()
    }

    /// Like [`MapTiles::lacked`], those a tile shows nothing of yet.
    fn undrawn(&self, wanted: &[TileKey]) -> Vec<RegionPos> {
        let mut seen = HashSet::new();
        wanted
            .iter()
            .filter_map(|key| self.tiles.get(key))
            .flat_map(|e| e.undrawn.iter().copied())
            .filter(|&r| seen.insert(r))
            .collect()
    }

    /// Paints the uploaded regions the wanted tiles lack: one by one until the time is used up,
    /// or all at once while regions are kept, so that a new light is on screen together.
    fn paint_uploaded(&mut self, wanted: &[TileKey], painting: &mut Painting) -> Result<(), Error> {
        let together = !self.kept_uploaded.is_empty();
        let mut draws = Vec::new();
        let mut started = Instant::now();
        for region in self.lacked(wanted) {
            if !together && painting.used_up() {
                break;
            }
            let before = draws.len();
            for ((position, texels), uploaded) in &self.uploaded {
                if *position != region {
                    continue;
                }
                let what = (region, *texels, uploaded);
                queue(
                    &self.painter,
                    &mut self.tiles,
                    what,
                    wanted,
                    false,
                    &mut draws,
                );
            }
            if draws.len() == before {
                continue;
            }
            painting.painted.push(region);
            if !together {
                paint(&self.painter, &mut self.stats, &draws)?;
                draws.clear();
                painting.spent += started.elapsed();
                started = Instant::now();
            }
        }
        if together && !draws.is_empty() {
            paint(&self.painter, &mut self.stats, &draws)?;
            painting.spent += started.elapsed();
        }
        Ok(())
    }

    /// The levels, one of each texel size, at which the wanted tiles lack a region; for a
    /// draft, only the tiles that show nothing of it.
    fn levels(&self, region: RegionPos, wanted: &[TileKey], draft: bool) -> Vec<MapLevel> {
        let mut levels: Vec<MapLevel> = Vec::new();
        for key in wanted {
            let lacks = self.tiles.get(key).is_some_and(|e| {
                let list = if draft { &e.undrawn } else { &e.remaining };
                list.contains(&region)
            });
            let size = key.level.texels();
            if lacks && levels.iter().all(|l| l.texels() != size) {
                levels.push(key.level);
            }
        }
        levels
    }

    /// Packs each region and uploads it at each of its levels, the regions side by side.
    fn prepare(
        &self,
        regions: &[(RegionPos, bool, Vec<MapLevel>)],
    ) -> Result<Vec<Vec<(usize, gpu::MapRegion)>>, Error> {
        let positions: Vec<RegionPos> = regions.iter().map(|r| r.0).collect();
        let painter = &self.painter;
        let tinted = self.tinted;
        let mut ready = None;
        self.store.visit_drafts(&positions, &mut |loaded, models| {
            let ids: Vec<Option<Vec<u16>>> = loaded
                .par_iter()
                .map(|l| tinted.then(|| map::region_biome_ids(l.columns.region, l.biome_ids)))
                .collect();
            let colours = colours_of(models, ids.iter().flatten().flatten().copied());
            let default = biome_colours(&models.default_colours());
            let uploaded: Result<Vec<_>, String> = loaded
                .par_iter()
                .zip(&ids)
                .zip(regions)
                .map(|((loaded, ids), (_, _, levels))| {
                    let of = |id: u16| colours.get(&id).copied().flatten();
                    let tint = ids
                        .as_deref()
                        .map(|ids| (gpu::TintInput { ids, colours: &of }, default));
                    let mut scene = gpu::MapScene::new();
                    pack_region(&mut scene, loaded, tint)?;
                    levels
                        .iter()
                        .map(|&l| Ok((l.texels(), painter.upload(&scene, l)?)))
                        .collect::<Result<Vec<_>, String>>()
                })
                .collect();
            ready = Some(uploaded);
        });
        ready
            .ok_or_else(|| Error::Other("a ready region cannot be visited".to_string()))?
            .map_err(Error::Other)
    }

    /// Uploads regions at each texel size the wanted tiles lack them at, and paints them, until
    /// the time is used up. A draft, of a region whose neighbours are not all there, is painted
    /// again later and not kept.
    fn upload_and_paint(
        &mut self,
        regions: &[(RegionPos, bool)],
        wanted: &[TileKey],
        painting: &mut Painting,
    ) -> Result<(), Error> {
        let lacking: Vec<(RegionPos, bool, Vec<MapLevel>)> = regions
            .iter()
            .map(|&(r, draft)| (r, draft, self.levels(r, wanted, draft)))
            .filter(|(_, _, levels)| !levels.is_empty())
            .collect();
        let group = if painting.limit == Duration::MAX {
            PACKED_ALL
        } else {
            PACKED
        };
        // With a time limit the regions are painted one by one; without, a group at once.
        let together = painting.limit == Duration::MAX;
        for chunk in lacking.chunks(group) {
            if painting.used_up() {
                break;
            }
            let started = Instant::now();
            let prepared = self.prepare(chunk)?;
            let time = started.elapsed();
            painting.spent += time;
            self.stats.upload += time;
            let mut draws = Vec::new();
            for (&(region, draft, _), uploads) in chunk.iter().zip(&prepared) {
                if painting.used_up() {
                    break;
                }
                let started = Instant::now();
                for (size, uploaded) in uploads {
                    self.stats.uploaded += 1;
                    let what = (region, *size, uploaded);
                    queue(
                        &self.painter,
                        &mut self.tiles,
                        what,
                        wanted,
                        draft,
                        &mut draws,
                    );
                }
                if !together {
                    paint(&self.painter, &mut self.stats, &draws)?;
                    draws.clear();
                }
                painting.spent += started.elapsed();
                if !painting.painted.contains(&region) {
                    painting.painted.push(region);
                }
            }
            paint(&self.painter, &mut self.stats, &draws)?;
            drop(draws);
            // The regions that are final stay on the GPU for the tiles to come.
            for (&(region, draft, _), uploads) in chunk.iter().zip(prepared) {
                if draft || !painting.painted.contains(&region) {
                    continue;
                }
                for (size, uploaded) in uploads {
                    self.uploaded.retain(|u| u.0 != (region, size));
                    self.uploaded.push_back(((region, size), uploaded));
                }
                self.trim_uploaded();
            }
        }
        Ok(())
    }
}

/// What a step has painted, and how long it may go on.
struct Painting {
    painted: Vec<RegionPos>,
    spent: Duration,
    limit: Duration,
}

impl Painting {
    /// True when something is painted and the time is over.
    fn used_up(&self) -> bool {
        !self.painted.is_empty() && self.spent >= self.limit
    }
}

/// The colours of each biome id among `ids`. The models are not shared between threads, so this
/// is done before the regions are packed side by side.
fn colours_of(
    models: &dyn MapModels,
    ids: impl Iterator<Item = u16>,
) -> HashMap<u16, Option<gpu::BiomeColours>> {
    let mut seen = vec![false; 1 << 16];
    ids.filter(|&id| !std::mem::replace(&mut seen[usize::from(id)], true))
        .map(|id| (id, models.biome_colours(id).map(|c| biome_colours(&c))))
        .collect()
}

/// The regions of a tile that exist.
fn existing(store: &RegionStore<'_>, key: TileKey) -> Vec<RegionPos> {
    key.regions()
        .into_iter()
        .filter(|&r| store.exists(r))
        .collect()
}

/// The lowest height in each cell of the columns of a region, given x fastest, then z.
fn cell_floors(bottoms: impl Iterator<Item = Option<i32>>) -> Arc<[i16]> {
    let cells = REGION_SIDE / CELL_SIDE;
    let mut floors = vec![None::<i16>; cells * cells];
    for (i, y) in bottoms.enumerate() {
        let Some(y) = y else { continue };
        let cell = (i / REGION_SIDE / CELL_SIDE) * cells + (i % REGION_SIDE) / CELL_SIDE;
        let floor = &mut floors[cell];
        *floor = Some(floor.map_or(y as i16, |f| f.min(y as i16)));
    }
    floors.into_iter().map(|f| f.unwrap_or(NO_TOP)).collect()
}

/// One paint of an uploaded region into a tile.
type Draw<'a> = (&'a gpu::MapRegion, TileKey, Arc<gpu::MapTile>);

/// Adds to `draws` the paints of a region, uploaded for a texel size, into the wanted tiles of
/// that size that lack it, and notes them as done; the tiles go on lacking it after a draft,
/// which is painted only where nothing shows yet. The caller paints them ([`paint`]).
fn queue<'a>(
    painter: &gpu::MapPainter,
    tiles: &mut Cache<TileKey, Entry>,
    (region, texels, uploaded): (RegionPos, usize, &'a gpu::MapRegion),
    wanted: &[TileKey],
    draft: bool,
    draws: &mut Vec<Draw<'a>>,
) {
    for &key in wanted {
        if key.level.texels() != texels {
            continue;
        }
        let Some(entry) = tiles.get_mut(&key) else {
            continue;
        };
        let list = if draft {
            &entry.undrawn
        } else {
            &entry.remaining
        };
        if !list.contains(&region) {
            continue;
        }
        let tile = entry
            .tile
            .get_or_insert_with(|| Arc::new(painter.new_tile()));
        draws.push((uploaded, key, tile.clone()));
        entry.undrawn.retain(|&r| r != region);
        if !draft {
            entry.remaining.retain(|&r| r != region);
        }
    }
}

/// Paints the draws, waiting once for all of them.
fn paint(
    painter: &gpu::MapPainter,
    stats: &mut TileStats,
    draws: &[Draw<'_>],
) -> Result<(), Error> {
    if draws.is_empty() {
        return Ok(());
    }
    let list: Vec<_> = draws.iter().map(|d| (d.0, d.1, &*d.2)).collect();
    let seconds = painter.paint_all(&list).map_err(Error::Other)?;
    stats.note_paint(draws.len(), seconds);
    Ok(())
}

#[cfg(test)]
mod tests {
    use blocks::Context;
    use map::{Class, Layer, NO_BIOME};
    use world::BlockState;

    use super::*;

    /// The keys kept, sorted.
    fn keys(cache: &Cache<u32, u32>) -> Vec<u32> {
        let mut keys: Vec<u32> = cache.entries.keys().copied().collect();
        keys.sort_unstable();
        keys
    }

    #[test]
    fn the_one_wanted_longest_ago_is_dropped() {
        let mut cache = Cache::new(3);
        cache.want(&[1, 2, 3], |k| k);
        assert_eq!(keys(&cache), [1, 2, 3]);
        cache.want(&[1], |k| k);
        // Of 2 and 3, wanted together, the less urgent 3 goes first.
        cache.want(&[4], |k| k);
        assert_eq!(keys(&cache), [1, 2, 4]);
        cache.want(&[5], |k| k);
        assert_eq!(keys(&cache), [1, 4, 5]);
    }

    #[test]
    fn a_value_is_made_once_while_it_stays() {
        let mut cache = Cache::new(2);
        let mut made = Vec::new();
        for wanted in [[1, 2], [2, 1], [1, 1]] {
            cache.want(&wanted, |k| {
                made.push(k);
                k
            });
        }
        made.sort_unstable();
        assert_eq!(made, [1, 2]);
    }

    #[test]
    fn a_floor_is_the_lowest_of_its_cell() {
        // Columns (8, 0), (15, 7) and (7, 8), in cells 1, 1 and 64; -70 is below zero.
        let columns = [(8, 40), (7 * 512 + 15, -70), (8 * 512 + 7, 5)];
        let floors =
            cell_floors((0..512 * 512).map(|i| columns.iter().find(|c| c.0 == i).map(|c| c.1)));
        assert_eq!(floors.len(), 64 * 64);
        assert_eq!((floors[0], floors[1], floors[64]), (NO_TOP, -70, 5));
        assert_eq!(floors.iter().filter(|&&f| f != NO_TOP).count(), 2);
    }

    #[test]
    fn a_column_has_its_cells_and_its_biome() {
        let size = REGION_SIDE * REGION_SIDE;
        // Columns 0 and 1 have one cell each, column 2 none.
        let mut counts = vec![0; size];
        (counts[0], counts[1]) = (1, 1);
        let mut biomes = vec![NO_BIOME; size];
        (biomes[0], biomes[2]) = (7, 7);
        let entry = PaletteEntry {
            layer0: BlockState::new("minecraft:stone", vec![]),
            layer1: None,
            ctx: Context::default(),
            class: Class::Floor,
        };
        let columns = RegionColumns::from_parts(
            RegionPos { x: 0, z: 0 },
            vec![entry.clone()],
            counts,
            vec![false; size],
            vec![Layer { palette: 0, y: 60 }; 2],
            biomes,
            Default::default(),
        )
        .unwrap();
        let cells = vec![entry];
        let with = Column {
            cells: cells.clone(),
            biome: Some(7),
        };
        assert_eq!(column_of(&columns, 0, 0), with);
        let without = Column { cells, biome: None };
        assert_eq!(column_of(&columns, 1, 0), without);
        // An empty column has no biome, whatever is stored for it.
        let empty = Column {
            cells: Vec::new(),
            biome: None,
        };
        assert_eq!(column_of(&columns, 2, 0), empty);
    }

    #[test]
    fn what_is_wanted_is_never_dropped() {
        let mut cache = Cache::new(2);
        cache.want(&[1], |k| k);
        cache.want(&[2, 3, 4, 5], |k| k);
        assert_eq!(keys(&cache), [2, 3, 4, 5]);
        cache.want(&[6], |k| k);
        assert_eq!(keys(&cache), [2, 6]);
    }
}
