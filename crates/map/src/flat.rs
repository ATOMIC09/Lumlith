//! The flat map: regions loaded from the cache or scanned, then drawn.

use std::time::{Duration, Instant};

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use rayon::prelude::*;
use world::{Dimension, RegionPos, WorldError, WorldSource};

use crate::REGION_BLOCKS;
use crate::biome_map::BiomeCanvas;
use crate::cache::RegionCache;
use crate::draw::{Canvas, Empty, Top, column_is_empty, flag_columns, palette_looks};
use crate::scan::{MapModels, RegionColumns, ScanStart, ScanStats, regions_of, scan_region};
use crate::shade::{HALO, HeightGrid, ShadeOptions, region_heights};
use crate::table::{ClassTable, Look};
use crate::tint_grid::{TINT_HALO, region_tints};

/// Regions read from the cache at once.
const BATCH: usize = 16;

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
    /// Pixels per block along each side: 1, 2, 4, 8 or 16; above 1 only with one block per pixel.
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

/// The biome map: the regions are loaded or scanned as for the blocks, then drawn in biome colours.
fn draw_biomes(
    source: &dyn WorldSource,
    request: &FlatRequest,
    models: &mut dyn MapModels,
    cache: Option<&RegionCache>,
    regions: &[RegionPos],
    mut out: FlatMap,
) -> Result<FlatMap, WorldError> {
    let dim = request.dim;
    let mut classes = ClassTable::new();
    let mut canvas = BiomeCanvas::new(request.area, request.blocks_per_pixel);
    for batch in regions.chunks(BATCH) {
        let started = Instant::now();
        let loaded: Vec<Option<(RegionColumns, u64)>> = batch
            .par_iter()
            .map(|&r| cache.and_then(|c| c.load(dim, r)))
            .collect();
        out.reads += loaded.iter().flatten().count() as u64;
        out.load += started.elapsed();
        for (&r, hit) in batch.iter().zip(loaded) {
            let columns = match hit {
                Some((columns, bytes)) => {
                    out.loaded += 1;
                    out.cache_bytes += bytes;
                    columns
                }
                None => {
                    let started = Instant::now();
                    let columns =
                        scan_region(source, dim, request.start, r.x, r.z, models, &mut classes)?;
                    out.scan += started.elapsed();
                    out.scanned += 1;
                    if let Some(c) = cache {
                        out.cache_bytes += c
                            .store(dim, &columns)
                            .map_err(|e| WorldError::Unsupported(format!("cache: {e}")))?;
                    }
                    columns
                }
            };
            let started = Instant::now();
            canvas.paint(&columns);
            out.draw += started.elapsed();
            out.chunks += columns.stats.chunks;
            out.columns += columns.stats.columns;
            out.columns_checksum = fnv(out.columns_checksum, &columns.checksum().to_le_bytes());
        }
    }
    (out.width, out.height) = canvas.size();
    let started = Instant::now();
    (out.rgb, out.biome_columns) = canvas.finish();
    out.draw += started.elapsed();
    Ok(out)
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

/// Like [`draw_flat`], and calls `visit` with each region's columns once the region is drawn.
pub fn draw_flat_visit(
    source: &dyn WorldSource,
    request: &FlatRequest,
    models: &mut dyn MapModels,
    cache: Option<&RegionCache>,
    visit: &mut dyn FnMut(&RegionColumns),
) -> Result<FlatMap, WorldError> {
    let dim = request.dim;
    let regions = regions_in(source, dim, request.area)?;
    let tinted = request.column_tints && !request.biome_colours;
    let mut classes = ClassTable::with_split(tinted);
    let textured = request.pixels_per_block > 1;
    if textured && request.blocks_per_pixel > 1 {
        return Err(WorldError::Unsupported(
            "pixels per block and blocks per pixel cannot both be above 1".to_string(),
        ));
    }
    let mut out = FlatMap {
        width: 0,
        height: 0,
        rgb: Vec::new(),
        alpha: Vec::new(),
        empty_columns: 0,
        regions: regions.len(),
        scanned: 0,
        loaded: 0,
        chunks: 0,
        cache_bytes: 0,
        columns_checksum: 0xcbf2_9ce4_8422_2325,
        columns: 0,
        fallback_columns: 0,
        tilted_columns: 0,
        scan: Duration::ZERO,
        load: Duration::ZERO,
        reads: 0,
        resolve: Duration::ZERO,
        draw: Duration::ZERO,
        shade: Duration::ZERO,
        biome_columns: Vec::new(),
    };
    if request.biome_colours {
        if textured || request.shade.is_some() {
            return Err(WorldError::Unsupported(
                "biome colours go with neither textures nor shading".to_string(),
            ));
        }
        return draw_biomes(source, request, models, cache, &regions, out);
    }
    let canvas = if textured {
        Canvas::textured(request.area, request.pixels_per_block)
    } else {
        Canvas::new(request.area, request.blocks_per_pixel)
    };
    let mut canvas = canvas.with_empty(request.empty);
    // Columns of the area that have layers; the rest of the area is empty.
    let mut filled_columns = 0u64;
    // Heights of every region that touches the area and its halo, for slopes and shadows.
    let mut heights: BTreeMap<RegionPos, Vec<f32>> = BTreeMap::new();
    // The biome ids of every region that touches the area and its halo, for the tints.
    let mut biome_ids: BTreeMap<RegionPos, Vec<u16>> = BTreeMap::new();
    let mut known: HashMap<u16, Option<blocks::surface::TintColours>> = HashMap::new();
    // A drawn region is kept, so that it is not read or scanned twice.
    let mut kept: BTreeMap<RegionPos, (RegionColumns, Vec<Arc<Look>>)> = BTreeMap::new();
    if request.shade.is_some() || tinted {
        let started = Instant::now();
        let halo =
            if request.shade.is_some() { HALO } else { 0 }.max(if tinted { TINT_HALO } else { 0 })
                as i32;
        let [a, b, c, d] = request.area;
        let wanted = regions_in(source, dim, [a - halo, b - halo, c + halo, d + halo])?;
        for batch in wanted.chunks(BATCH) {
            let t = Instant::now();
            let loaded: Vec<Option<(RegionColumns, u64)>> = batch
                .par_iter()
                .map(|&r| cache.and_then(|c| c.load(dim, r)))
                .collect();
            out.reads += loaded.iter().flatten().count() as u64;
            out.load += t.elapsed();
            for (&r, hit) in batch.iter().zip(loaded) {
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
                        let t = Instant::now();
                        let columns = scan_region(
                            source,
                            dim,
                            request.start,
                            r.x,
                            r.z,
                            models,
                            &mut classes,
                        )?;
                        out.scan += t.elapsed();
                        if keep {
                            out.scanned += 1;
                        }
                        if let Some(c) = cache {
                            let bytes = c
                                .store(dim, &columns)
                                .map_err(|e| WorldError::Unsupported(format!("cache: {e}")))?;
                            if keep {
                                out.cache_bytes += bytes;
                            }
                        }
                        columns
                    }
                };
                if tinted {
                    biome_ids.insert(r, columns.biomes.clone());
                }
                // A neighbour that is only a halo for the tints needs no icons.
                if request.shade.is_none() && !keep {
                    continue;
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
            }
        }
        out.shade += started.elapsed();
    }
    for batch in regions.chunks(BATCH) {
        let started = Instant::now();
        let loaded: Vec<Option<(RegionColumns, u64)>> = batch
            .par_iter()
            .map(|&r| {
                // A kept region needs no second read.
                if kept.contains_key(&r) {
                    None
                } else {
                    cache.and_then(|c| c.load(dim, r))
                }
            })
            .collect();
        out.reads += loaded.iter().flatten().count() as u64;
        out.load += started.elapsed();
        for (&r, hit) in batch.iter().zip(loaded) {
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
                        let started = Instant::now();
                        let columns = scan_region(
                            source,
                            dim,
                            request.start,
                            r.x,
                            r.z,
                            models,
                            &mut classes,
                        )?;
                        out.scan += started.elapsed();
                        out.scanned += 1;
                        if let Some(c) = cache {
                            out.cache_bytes += c
                                .store(dim, &columns)
                                .map_err(|e| WorldError::Unsupported(format!("cache: {e}")))?;
                        }
                        columns
                    }
                };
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
            let tints = tinted.then(|| region_tints(&*models, r, &biome_ids, &mut known));
            let tints = tints.as_deref();
            if let Some(shade) = &request.shade {
                let grid = HeightGrid::around(r, &heights);
                if textured {
                    canvas.paint_textured_shaded(&columns, &looks, tints, (&grid, shade));
                } else {
                    canvas.paint_shaded(&columns, &looks, tints, (&grid, shade));
                }
            } else if textured {
                canvas.paint_textured(&columns, &looks, tints);
            } else if let Some(tints) = tints {
                canvas.paint_tinted(&columns, &looks, tints);
            } else {
                // The 1 x 1 level of each icon is one colour for the whole column.
                let tops: Vec<Top> = looks
                    .iter()
                    .map(|l| {
                        let top = l.levels.last().expect("an icon has levels");
                        (top.acc[0], top.left[0])
                    })
                    .collect();
                canvas.paint(&columns, &tops);
            }
            out.draw += started.elapsed();
            out.chunks += columns.stats.chunks;
            out.columns += columns.stats.columns;
            filled_columns += filled_in_area(&columns, request.area);
            let (f, t) = flag_columns(&columns, &looks, request.area);
            out.fallback_columns += f;
            out.tilted_columns += t;
            out.columns_checksum = fnv(out.columns_checksum, &columns.checksum().to_le_bytes());
            visit(&columns);
        }
    }
    (out.width, out.height) = canvas.size();
    let started = Instant::now();
    (out.rgb, out.alpha) = canvas.finish_alpha();
    let [a, b, c, d] = request.area;
    out.empty_columns = (c - a) as u64 * (d - b) as u64 - filled_columns;
    out.draw += started.elapsed();
    Ok(out)
}

/// Loads or scans the regions of the plain map (no shading, tints or biome colours) as
/// [`draw_flat_visit`] does, but draws nothing: `visit` gets each region's columns and looks, in
/// the order the CPU paints them, so that another drawer can paint them. The returned map has the
/// image size and the counts and times, and no pixels.
pub fn load_flat_regions(
    source: &dyn WorldSource,
    request: &FlatRequest,
    models: &mut dyn MapModels,
    cache: Option<&RegionCache>,
    visit: &mut dyn FnMut(&RegionColumns, &[Arc<Look>]),
) -> Result<FlatMap, WorldError> {
    if request.shade.is_some() || request.biome_colours || request.column_tints {
        return Err(WorldError::Unsupported(
            "only the plain map can be loaded for another drawer".to_string(),
        ));
    }
    let dim = request.dim;
    let regions = regions_in(source, dim, request.area)?;
    let mut classes = ClassTable::new();
    let canvas = if request.pixels_per_block > 1 {
        Canvas::textured(request.area, request.pixels_per_block)
    } else {
        Canvas::new(request.area, request.blocks_per_pixel)
    };
    let (width, height) = canvas.size();
    let mut out = FlatMap {
        width,
        height,
        rgb: Vec::new(),
        alpha: Vec::new(),
        empty_columns: 0,
        regions: regions.len(),
        scanned: 0,
        loaded: 0,
        chunks: 0,
        cache_bytes: 0,
        columns_checksum: 0xcbf2_9ce4_8422_2325,
        columns: 0,
        fallback_columns: 0,
        tilted_columns: 0,
        scan: Duration::ZERO,
        load: Duration::ZERO,
        reads: 0,
        resolve: Duration::ZERO,
        draw: Duration::ZERO,
        shade: Duration::ZERO,
        biome_columns: Vec::new(),
    };
    let mut filled_columns = 0u64;
    for batch in regions.chunks(BATCH) {
        let started = Instant::now();
        let loaded: Vec<Option<(RegionColumns, u64)>> = batch
            .par_iter()
            .map(|&r| cache.and_then(|c| c.load(dim, r)))
            .collect();
        out.reads += loaded.iter().flatten().count() as u64;
        out.load += started.elapsed();
        for (&r, hit) in batch.iter().zip(loaded) {
            let columns = match hit {
                Some((columns, bytes)) => {
                    out.loaded += 1;
                    out.cache_bytes += bytes;
                    columns
                }
                None => {
                    let started = Instant::now();
                    let columns =
                        scan_region(source, dim, request.start, r.x, r.z, models, &mut classes)?;
                    out.scan += started.elapsed();
                    out.scanned += 1;
                    if let Some(c) = cache {
                        out.cache_bytes += c
                            .store(dim, &columns)
                            .map_err(|e| WorldError::Unsupported(format!("cache: {e}")))?;
                    }
                    columns
                }
            };
            let started = Instant::now();
            let looks = palette_looks(
                &mut classes,
                models,
                &columns.palette,
                &mut ScanStats::default(),
            )?;
            out.resolve += started.elapsed();
            out.chunks += columns.stats.chunks;
            out.columns += columns.stats.columns;
            filled_columns += filled_in_area(&columns, request.area);
            let (f, t) = flag_columns(&columns, &looks, request.area);
            out.fallback_columns += f;
            out.tilted_columns += t;
            out.columns_checksum = fnv(out.columns_checksum, &columns.checksum().to_le_bytes());
            visit(&columns, &looks);
        }
    }
    let [a, b, c, d] = request.area;
    out.empty_columns = (c - a) as u64 * (d - b) as u64 - filled_columns;
    Ok(out)
}
