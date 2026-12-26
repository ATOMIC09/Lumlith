//! The flat map: regions loaded from the cache or scanned, then drawn.

use std::time::{Duration, Instant};

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use rayon::prelude::*;
use trace::{Unwatched, Watch};
use world::{Dimension, RegionPos, WorldError, WorldSource};

use crate::REGION_BLOCKS;
use crate::biome_map::BiomeCanvas;
use crate::cache::RegionCache;
use crate::draw::{Canvas, Empty, Top, column_is_empty, flag_columns, palette_looks};
use crate::missing::{missing_blocks, most_common_first};
use crate::scan::{MapModels, RegionColumns, ScanStart, ScanStats, regions_of, scan_region};
use crate::shade::{HALO, HeightGrid, ShadeOptions, region_heights};
use crate::table::{ClassTable, Look};
use crate::tint_grid::{TINT_HALO, region_tints};

/// Regions read from the cache at once.
pub(crate) const BATCH: usize = 16;

/// The cache files of `regions`, read in parallel: `None` for a region with no usable file, and
/// for one that `skip` says is not needed.
pub(crate) fn read_cached(
    cache: Option<&RegionCache>,
    dim: Dimension,
    regions: &[RegionPos],
    skip: impl Fn(RegionPos) -> bool + Sync,
) -> Vec<Option<(RegionColumns, u64)>> {
    regions
        .par_iter()
        .map(|&r| {
            if skip(r) {
                None
            } else {
                cache.and_then(|c| c.load(dim, r))
            }
        })
        .collect()
}

/// Scans a region and stores it in the cache, when there is one. Returns the columns, the bytes
/// of the file written (0 without a cache) and the time of the scan alone.
#[allow(clippy::too_many_arguments)]
pub(crate) fn scan_and_store(
    source: &dyn WorldSource,
    dim: Dimension,
    start: ScanStart,
    r: RegionPos,
    models: &mut dyn MapModels,
    classes: &mut ClassTable,
    cache: Option<&RegionCache>,
) -> Result<(RegionColumns, u64, Duration), WorldError> {
    let started = Instant::now();
    let columns = scan_region(source, dim, start, r.x, r.z, models, classes)?;
    let scan = started.elapsed();
    let bytes = match cache {
        Some(c) => c
            .store(dim, &columns)
            .map_err(|e| WorldError::Unsupported(format!("cache: {e}")))?,
        None => 0,
    };
    Ok((columns, bytes, scan))
}

/// What to draw.
#[derive(Debug, Clone, Copy)]
pub struct FlatRequest {
    /// The dimension.
    pub dim: Dimension,
    /// Where each column scan starts; the cache must have been made with the same rule.
    pub start: ScanStart,
    /// The block area `[x0, z0, x1, z1]`, max exclusive.
    pub area: [i32; 4],
    /// Blocks per pixel along each side: 1, 2, 4, 8 or 16.
    pub blocks_per_pixel: usize,
    /// Pixels per block along each side: 1, 2, 4, 8, 16, 32, 64, 128 or 256; above 1 only with
    /// one block per pixel.
    pub pixels_per_block: usize,
    /// Slope shading, shadows and water depth; `None` for the plain map.
    pub shade: Option<ShadeOptions>,
    /// One flat colour per biome id instead of the blocks; not with shading or textures.
    pub biome_colours: bool,
    /// Tint each column from the biomes around it (the icons are split by tint); otherwise the
    /// models' own single tint is used.
    pub column_tints: bool,
    /// What columns with no layers and missing chunks are drawn as.
    pub empty: Empty,
}

/// The image and what it took.
#[derive(Debug, Clone)]
pub struct FlatMap {
    /// Image width.
    pub width: usize,
    /// Image height.
    pub height: usize,
    /// `width * height * 3` bytes.
    pub rgb: Vec<u8>,
    /// With [`Empty::Transparent`]: `width * height` alpha bytes; empty otherwise.
    pub alpha: Vec<u8>,
    /// Columns of the area that are empty: no layers, or no chunk.
    pub empty_columns: u64,
    /// Regions drawn.
    pub regions: usize,
    /// Of them, scanned.
    pub scanned: usize,
    /// Of them, loaded from the cache.
    pub loaded: usize,
    /// Chunks the drawn regions have.
    pub chunks: u64,
    /// Bytes of the cache files of the drawn regions (0 without a cache).
    pub cache_bytes: u64,
    /// The checksums of the regions' columns, folded in region order as `columns` does.
    pub columns_checksum: u64,
    /// Non-missing columns of the drawn regions.
    pub columns: u64,
    /// Columns of the area with a layer whose icon has a fallback face.
    pub fallback_columns: u64,
    /// Columns of the area with a tilted layer.
    pub tilted_columns: u64,
    /// The identifiers of the blocks without files, each with the columns of the area that show
    /// it, the most first.
    pub missing_blocks: Vec<(String, u64)>,
    /// Time of the scans.
    pub scan: Duration,
    /// Time of cache reads.
    pub load: Duration,
    /// Region cache files read (the tints and shadows read a region twice).
    pub reads: u64,
    /// Time to resolve cached palettes and make their icons.
    pub resolve: Duration,
    /// Time to draw.
    pub draw: Duration,
    /// Time to get the heights of the regions in and around the area (0 without shading); the
    /// shading itself is part of `draw`.
    pub shade: Duration,
    /// With biome colours: the columns of the area per biome id ([`crate::NO_BIOME`] for none),
    /// most columns first; empty otherwise.
    pub biome_columns: Vec<(u16, u64)>,
}

/// The regions of `dim` that have chunks and touch `area`.
fn regions_in(
    source: &dyn WorldSource,
    dim: Dimension,
    area: [i32; 4],
) -> Result<Vec<RegionPos>, WorldError> {
    let side = REGION_BLOCKS as i32;
    Ok(regions_of(source, dim)?
        .into_iter()
        .filter(|r| {
            let (x, z) = (r.x * side, r.z * side);
            x < area[2] && x + side > area[0] && z < area[3] && z + side > area[1]
        })
        .collect())
}

/// The columns of the block `area` that `region` has layers for.
fn filled_in_area(region: &RegionColumns, area: [i32; 4]) -> u64 {
    let side = REGION_BLOCKS as i32;
    let (ox, oz) = (region.region.x * side, region.region.z * side);
    let mut n = 0;
    for z in area[1].max(oz)..area[3].min(oz + side) {
        for x in area[0].max(ox)..area[2].min(ox + side) {
            n += u64::from(!column_is_empty(
                region,
                (x - ox) as usize,
                (z - oz) as usize,
            ));
        }
    }
    n
}

/// FNV-1a 64 over `bytes`, continuing from `h`.
fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Region visits done of all to make; tells the watch and asks it.
struct Steps<'a> {
    watch: &'a dyn Watch,
    done: u64,
    total: u64,
}

impl<'a> Steps<'a> {
    fn new(watch: &'a dyn Watch, total: usize) -> Steps<'a> {
        let total = total as u64;
        watch.progress(0, total);
        Steps {
            watch,
            done: 0,
            total,
        }
    }

    fn step(&mut self) {
        self.done += 1;
        self.watch.progress(self.done, self.total);
    }

    fn cancelled(&self) -> bool {
        self.watch.cancelled()
    }
}

/// The biome map: the regions are loaded or scanned as for the blocks, then drawn in biome colours.
fn draw_biomes(
    source: &dyn WorldSource,
    request: &FlatRequest,
    models: &mut dyn MapModels,
    cache: Option<&RegionCache>,
    regions: &[RegionPos],
    mut out: FlatMap,
    watch: &dyn Watch,
) -> Result<Option<FlatMap>, WorldError> {
    let dim = request.dim;
    let mut classes = ClassTable::new();
    let mut canvas = BiomeCanvas::new(request.area, request.blocks_per_pixel);
    let mut steps = Steps::new(watch, regions.len());
    for batch in regions.chunks(BATCH) {
        if steps.cancelled() {
            return Ok(None);
        }
        let started = Instant::now();
        let loaded = read_cached(cache, dim, batch, |_| false);
        out.reads += loaded.iter().flatten().count() as u64;
        out.load += started.elapsed();
        for (&r, hit) in batch.iter().zip(loaded) {
            if steps.cancelled() {
                return Ok(None);
            }
            let columns = match hit {
                Some((columns, bytes)) => {
                    out.loaded += 1;
                    out.cache_bytes += bytes;
                    columns
                }
                None => {
                    let (columns, bytes, scan) =
                        scan_and_store(source, dim, request.start, r, models, &mut classes, cache)?;
                    out.scan += scan;
                    out.scanned += 1;
                    out.cache_bytes += bytes;
                    columns
                }
            };
            let started = Instant::now();
            canvas.paint(&columns);
            out.draw += started.elapsed();
            out.chunks += columns.stats.chunks;
            out.columns += columns.stats.columns;
            out.columns_checksum = fnv(out.columns_checksum, &columns.checksum().to_le_bytes());
            steps.step();
        }
    }
    (out.width, out.height) = canvas.size();
    let started = Instant::now();
    (out.rgb, out.biome_columns) = canvas.finish();
    out.draw += started.elapsed();
    Ok(Some(out))
}

/// Draws the area of `request`. With a `cache`, a region is read from it when it can be and is
/// written to it after a scan. Call it inside [`crate::with_threads`] to choose the threads.
pub fn draw_flat(
    source: &dyn WorldSource,
    request: &FlatRequest,
    models: &mut dyn MapModels,
    cache: Option<&RegionCache>,
) -> Result<FlatMap, WorldError> {
    draw_flat_visit(source, request, models, cache, &mut |_| {})
}

/// Like [`draw_flat`], with `watch` told the regions done of all regions to visit (the regions
/// around the area first, then those of the area) and asked before each region is scanned,
/// resolved or drawn; `None` when it cancels. Cache files of finished regions stay.
pub fn draw_flat_watched(
    source: &dyn WorldSource,
    request: &FlatRequest,
    models: &mut dyn MapModels,
    cache: Option<&RegionCache>,
    watch: &dyn Watch,
) -> Result<Option<FlatMap>, WorldError> {
    draw_visit(source, request, models, cache, &mut |_| {}, watch)
}

/// A region the loader has ready to be drawn.
pub struct LoadedRegion<'a> {
    /// The region's columns.
    pub columns: &'a RegionColumns,
    /// The look of each palette entry.
    pub looks: &'a [Arc<Look>],
    /// With shading: the heights of the region and its [`HALO`] columns around it.
    pub grid: Option<&'a HeightGrid>,
    /// The biome ids of the regions in and around it (only with column tints).
    pub biome_ids: &'a BTreeMap<RegionPos, Vec<u16>>,
}

/// The size of the image of `request`, in pixels.
fn image_size(request: &FlatRequest) -> (usize, usize) {
    let w = (request.area[2] - request.area[0]).max(0) as usize;
    let h = (request.area[3] - request.area[1]).max(0) as usize;
    if request.pixels_per_block > 1 {
        (w * request.pixels_per_block, h * request.pixels_per_block)
    } else {
        (
            w.div_ceil(request.blocks_per_pixel),
            h.div_ceil(request.blocks_per_pixel),
        )
    }
}

/// A map with no pixels, no counts and no times.
fn blank_map(regions: usize, (width, height): (usize, usize)) -> FlatMap {
    FlatMap {
        width,
        height,
        rgb: Vec::new(),
        alpha: Vec::new(),
        empty_columns: 0,
        regions,
        scanned: 0,
        loaded: 0,
        chunks: 0,
        cache_bytes: 0,
        columns_checksum: 0xcbf2_9ce4_8422_2325,
        columns: 0,
        fallback_columns: 0,
        tilted_columns: 0,
        missing_blocks: Vec::new(),
        scan: Duration::ZERO,
        load: Duration::ZERO,
        reads: 0,
        resolve: Duration::ZERO,
        draw: Duration::ZERO,
        shade: Duration::ZERO,
        biome_columns: Vec::new(),
    }
}

/// Like [`draw_flat`], and calls `visit` with each region's columns once the region is drawn.
pub fn draw_flat_visit(
    source: &dyn WorldSource,
    request: &FlatRequest,
    models: &mut dyn MapModels,
    cache: Option<&RegionCache>,
    visit: &mut dyn FnMut(&RegionColumns),
) -> Result<FlatMap, WorldError> {
    draw_visit(source, request, models, cache, visit, &Unwatched).map(uncancelled)
}

/// The map of a load that cannot be cancelled.
fn uncancelled(map: Option<FlatMap>) -> FlatMap {
    map.expect("never cancelled")
}

/// The drawer behind [`draw_flat_visit`] and [`draw_flat_watched`].
fn draw_visit(
    source: &dyn WorldSource,
    request: &FlatRequest,
    models: &mut dyn MapModels,
    cache: Option<&RegionCache>,
    visit: &mut dyn FnMut(&RegionColumns),
    watch: &dyn Watch,
) -> Result<Option<FlatMap>, WorldError> {
    let dim = request.dim;
    let tinted = request.column_tints && !request.biome_colours;
    let textured = request.pixels_per_block > 1;
    if textured && request.blocks_per_pixel > 1 {
        return Err(WorldError::Unsupported(
            "pixels per block and blocks per pixel cannot both be above 1".to_string(),
        ));
    }
    if request.biome_colours {
        let regions = regions_in(source, dim, request.area)?;
        if textured || request.shade.is_some() {
            return Err(WorldError::Unsupported(
                "biome colours go with neither textures nor shading".to_string(),
            ));
        }
        let out = blank_map(regions.len(), (0, 0));
        return draw_biomes(source, request, models, cache, &regions, out, watch);
    }
    let canvas = if textured {
        Canvas::textured(request.area, request.pixels_per_block)
    } else {
        Canvas::new(request.area, request.blocks_per_pixel)
    };
    let mut canvas = canvas.with_empty(request.empty);
    let mut known: HashMap<u16, Option<blocks::surface::TintColours>> = HashMap::new();
    let mut drawn = Duration::ZERO;
    let mut paint = |loaded: &LoadedRegion<'_>, models: &dyn MapModels| {
        let started = Instant::now();
        let (columns, looks) = (loaded.columns, loaded.looks);
        let tints =
            tinted.then(|| region_tints(models, columns.region, loaded.biome_ids, &mut known));
        let tints = tints.as_deref();
        if let (Some(shade), Some(grid)) = (&request.shade, loaded.grid) {
            if textured {
                canvas.paint_textured_shaded(columns, looks, tints, (grid, shade));
            } else {
                canvas.paint_shaded(columns, looks, tints, (grid, shade));
            }
        } else if textured {
            canvas.paint_textured(columns, looks, tints);
        } else if let Some(tints) = tints {
            canvas.paint_tinted(columns, looks, tints);
        } else {
            // The 1 x 1 level of each icon is one colour for the whole column.
            let tops: Vec<Top> = looks
                .iter()
                .map(|l| {
                    let top = l.levels.last().expect("an icon has levels");
                    (top.acc[0], top.left[0])
                })
                .collect();
            canvas.paint(columns, &tops);
        }
        drawn += started.elapsed();
        visit(columns);
    };
    let Some(mut out) = load_regions(source, request, models, cache, &mut paint, watch)? else {
        return Ok(None);
    };
    out.draw += drawn;
    (out.width, out.height) = canvas.size();
    let started = Instant::now();
    (out.rgb, out.alpha) = canvas.finish_alpha();
    out.draw += started.elapsed();
    Ok(Some(out))
}

/// Loads or scans the regions of `request` exactly as [`draw_flat_visit`] does (it is the same
/// code), but draws nothing: `visit` gets each region's columns, looks and, with shading, height
/// grid, in the order the CPU paints them, so that another drawer can paint them. The returned
/// map has the image size and the counts and times, and no pixels. With `column_tints` the
/// regions carry the biome ids of their tints and the icons are split by tint; `visit` also gets
/// the models, for the biome colours. Biome colours are not loaded this way.
pub fn load_flat_regions(
    source: &dyn WorldSource,
    request: &FlatRequest,
    models: &mut dyn MapModels,
    cache: Option<&RegionCache>,
    visit: &mut dyn FnMut(&LoadedRegion<'_>, &dyn MapModels),
) -> Result<FlatMap, WorldError> {
    load_flat_regions_watched(source, request, models, cache, visit, &Unwatched).map(uncancelled)
}

/// Like [`load_flat_regions`], watched as [`draw_flat_watched`] is: `None` when `watch` cancels,
/// which it can do before each region is scanned, resolved or handed to `visit`.
pub fn load_flat_regions_watched(
    source: &dyn WorldSource,
    request: &FlatRequest,
    models: &mut dyn MapModels,
    cache: Option<&RegionCache>,
    visit: &mut dyn FnMut(&LoadedRegion<'_>, &dyn MapModels),
    watch: &dyn Watch,
) -> Result<Option<FlatMap>, WorldError> {
    if request.biome_colours {
        return Err(WorldError::Unsupported(
            "biome colours cannot be loaded for another drawer".to_string(),
        ));
    }
    load_regions(source, request, models, cache, visit, watch)
}

/// The one region loader of the flat map: with shading or tints, the regions around the area are
/// read first (for the heights and the biomes); then every region of the area is loaded, from
/// the cache or by a scan, and handed to `visit` in paint order. A kept region is not read twice.
fn load_regions(
    source: &dyn WorldSource,
    request: &FlatRequest,
    models: &mut dyn MapModels,
    cache: Option<&RegionCache>,
    visit: &mut dyn FnMut(&LoadedRegion<'_>, &dyn MapModels),
    watch: &dyn Watch,
) -> Result<Option<FlatMap>, WorldError> {
    let dim = request.dim;
    let regions = regions_in(source, dim, request.area)?;
    let tinted = request.column_tints && !request.biome_colours;
    let mut classes = ClassTable::with_split(tinted);
    if request.pixels_per_block > 1 && request.blocks_per_pixel > 1 {
        return Err(WorldError::Unsupported(
            "pixels per block and blocks per pixel cannot both be above 1".to_string(),
        ));
    }
    if request.biome_colours {
        return Err(WorldError::Unsupported(
            "biome colours are not loaded by region".to_string(),
        ));
    }
    let mut out = blank_map(regions.len(), image_size(request));
    // Columns of the area that have layers; the rest of the area is empty.
    let mut filled_columns = 0u64;
    let mut lacking: Vec<(String, u64)> = Vec::new();
    // Heights of every region that touches the area and its halo, for slopes and shadows.
    let mut heights: BTreeMap<RegionPos, Vec<f32>> = BTreeMap::new();
    // The biome ids of every region that touches the area and its halo, for the tints.
    let mut biome_ids: BTreeMap<RegionPos, Vec<u16>> = BTreeMap::new();
    // A loaded region is kept, so that it is not read or scanned twice.
    let mut kept: BTreeMap<RegionPos, (RegionColumns, Vec<Arc<Look>>)> = BTreeMap::new();
    // The regions of the first pass: those around the area, for the heights and the biomes.
    let around = if request.shade.is_some() || tinted {
        let halo =
            if request.shade.is_some() { HALO } else { 0 }.max(if tinted { TINT_HALO } else { 0 })
                as i32;
        let [a, b, c, d] = request.area;
        let wider = [a - halo, b - halo, c + halo, d + halo];
        Some(regions_in(source, dim, wider)?)
    } else {
        None
    };
    let mut steps = Steps::new(watch, around.as_ref().map_or(0, Vec::len) + regions.len());
    if let Some(wanted) = around {
        let started = Instant::now();
        for batch in wanted.chunks(BATCH) {
            if steps.cancelled() {
                return Ok(None);
            }
            let t = Instant::now();
            let loaded = read_cached(cache, dim, batch, |_| false);
            out.reads += loaded.iter().flatten().count() as u64;
            out.load += t.elapsed();
            for (&r, hit) in batch.iter().zip(loaded) {
                if steps.cancelled() {
                    return Ok(None);
                }
                let keep = regions.contains(&r);
                let columns = match hit {
                    Some((columns, bytes)) => {
                        if keep {
                            out.loaded += 1;
                            out.cache_bytes += bytes;
                        }
                        columns
                    }
                    None => {
                        let (columns, bytes, scan) = scan_and_store(
                            source,
                            dim,
                            request.start,
                            r,
                            models,
                            &mut classes,
                            cache,
                        )?;
                        out.scan += scan;
                        if keep {
                            out.scanned += 1;
                            out.cache_bytes += bytes;
                        }
                        columns
                    }
                };
                if tinted {
                    biome_ids.insert(r, columns.biomes.clone());
                }
                // A neighbour that is only a halo for the tints needs no icons.
                if request.shade.is_none() && !keep {
                    steps.step();
                    continue;
                }
                if steps.cancelled() {
                    return Ok(None);
                }
                let t = Instant::now();
                let looks = palette_looks(
                    &mut classes,
                    models,
                    &columns.palette,
                    &mut Default::default(),
                )?;
                out.resolve += t.elapsed();
                if request.shade.is_some() {
                    heights.insert(r, region_heights(&columns, &looks));
                }
                if keep {
                    kept.insert(r, (columns, looks));
                }
                steps.step();
            }
        }
        out.shade += started.elapsed();
    }
    for batch in regions.chunks(BATCH) {
        if steps.cancelled() {
            return Ok(None);
        }
        let started = Instant::now();
        // A kept region needs no second read.
        let loaded = read_cached(cache, dim, batch, |r| kept.contains_key(&r));
        out.reads += loaded.iter().flatten().count() as u64;
        out.load += started.elapsed();
        for (&r, hit) in batch.iter().zip(loaded) {
            if steps.cancelled() {
                return Ok(None);
            }
            let (columns, looks) = if let Some(k) = kept.remove(&r) {
                // Got, and counted, when the heights were made.
                k
            } else {
                let columns = match hit {
                    Some((columns, bytes)) => {
                        out.loaded += 1;
                        out.cache_bytes += bytes;
                        columns
                    }
                    None => {
                        let (columns, bytes, scan) = scan_and_store(
                            source,
                            dim,
                            request.start,
                            r,
                            models,
                            &mut classes,
                            cache,
                        )?;
                        out.scan += scan;
                        out.scanned += 1;
                        out.cache_bytes += bytes;
                        columns
                    }
                };
                if steps.cancelled() {
                    return Ok(None);
                }
                let started = Instant::now();
                let looks = palette_looks(
                    &mut classes,
                    models,
                    &columns.palette,
                    &mut ScanStats::default(),
                )?;
                out.resolve += started.elapsed();
                (columns, looks)
            };
            let started = Instant::now();
            let grid = request
                .shade
                .as_ref()
                .map(|_| HeightGrid::around(r, &heights));
            out.shade += started.elapsed();
            if steps.cancelled() {
                return Ok(None);
            }
            visit(
                &LoadedRegion {
                    columns: &columns,
                    looks: &looks,
                    grid: grid.as_ref(),
                    biome_ids: &biome_ids,
                },
                &*models,
            );
            out.chunks += columns.stats.chunks;
            out.columns += columns.stats.columns;
            filled_columns += filled_in_area(&columns, request.area);
            let (f, t) = flag_columns(&columns, &looks, request.area);
            out.fallback_columns += f;
            lacking.extend(missing_blocks(&columns, &looks, models, Some(request.area)));
            out.tilted_columns += t;
            out.columns_checksum = fnv(out.columns_checksum, &columns.checksum().to_le_bytes());
            steps.step();
        }
    }
    let [a, b, c, d] = request.area;
    out.empty_columns = (c - a) as u64 * (d - b) as u64 - filled_columns;
    out.missing_blocks = most_common_first(lacking);
    Ok(Some(out))
}
