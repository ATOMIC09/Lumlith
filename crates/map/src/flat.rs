//! The flat map: regions loaded from the cache or scanned, then drawn.

use std::time::{Duration, Instant};

use rayon::prelude::*;
use world::{Dimension, RegionPos, WorldError, WorldSource};

use crate::REGION_BLOCKS;
use crate::cache::RegionCache;
use crate::draw::{Canvas, palette_tops};
use crate::scan::{MapModels, RegionColumns, ScanStats, regions_of, scan_region};
use crate::table::ClassTable;

/// Regions read from the cache at once.
const BATCH: usize = 16;

/// What to draw.
#[derive(Debug, Clone, Copy)]
pub struct FlatRequest {
    /// The dimension.
    pub dim: Dimension,
    /// The block area `[x0, z0, x1, z1]`, max exclusive.
    pub area: [i32; 4],
    /// Blocks per pixel along each side: 1, 2, 4, 8 or 16.
    pub blocks_per_pixel: usize,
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
    /// Time of the scans.
    pub scan: Duration,
    /// Time of cache reads.
    pub load: Duration,
    /// Time to resolve cached palettes and make their icons.
    pub resolve: Duration,
    /// Time to draw.
    pub draw: Duration,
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

/// FNV-1a 64 over `bytes`, continuing from `h`.
fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Draws the area of `request`. With a `cache`, a region is read from it when it can be and is
/// written to it after a scan. Call it inside [`crate::with_threads`] to choose the threads.
pub fn draw_flat(
    source: &dyn WorldSource,
    request: &FlatRequest,
    models: &mut dyn MapModels,
    cache: Option<&RegionCache>,
) -> Result<FlatMap, WorldError> {
    let dim = request.dim;
    let regions = regions_in(source, dim, request.area)?;
    let mut classes = ClassTable::new();
    let mut canvas = Canvas::new(request.area, request.blocks_per_pixel);
    let mut out = FlatMap {
        width: 0,
        height: 0,
        rgb: Vec::new(),
        regions: regions.len(),
        scanned: 0,
        loaded: 0,
        chunks: 0,
        cache_bytes: 0,
        columns_checksum: 0xcbf2_9ce4_8422_2325,
        scan: Duration::ZERO,
        load: Duration::ZERO,
        resolve: Duration::ZERO,
        draw: Duration::ZERO,
    };
    for batch in regions.chunks(BATCH) {
        let started = Instant::now();
        let loaded: Vec<Option<(RegionColumns, u64)>> = batch
            .par_iter()
            .map(|&r| cache.and_then(|c| c.load(dim, r)))
            .collect();
        out.load += started.elapsed();
        for (&r, hit) in batch.iter().zip(loaded) {
            let mut stats = ScanStats::default();
            let columns = match hit {
                Some((columns, bytes)) => {
                    out.loaded += 1;
                    out.cache_bytes += bytes;
                    columns
                }
                None => {
                    let started = Instant::now();
                    let columns = scan_region(source, dim, r.x, r.z, models, &mut classes)?;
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
            let tops = palette_tops(&mut classes, models, &columns.palette, &mut stats)?;
            out.resolve += started.elapsed();
            let started = Instant::now();
            canvas.paint(&columns, &tops);
            out.draw += started.elapsed();
            out.chunks += columns.stats.chunks;
            out.columns_checksum = fnv(out.columns_checksum, &columns.checksum().to_le_bytes());
        }
    }
    (out.width, out.height) = canvas.size();
    let started = Instant::now();
    out.rgb = canvas.finish();
    out.draw += started.elapsed();
    Ok(out)
}
