//! `chunkray map`: draws a flat colour map from the region cache.

use std::fmt::Write;
use std::path::PathBuf;
use std::time::Instant;

use bedrock::packs::PackStack;
use blocks::Registry;
use blocks::surface::TintColours;
use map::{FlatRequest, RegionCache};
use trace::Image;
use world::{Dimension, WorldSource};

use crate::map_models::BedrockMap;

/// What to draw.
pub struct Request {
    pub dim: Dimension,
    /// The block area (x0, z0, x1, z1), max exclusive; `None` for the whole dimension.
    pub area: Option<[i32; 4]>,
    pub blocks_per_pixel: usize,
    /// Where the cache files go; `None` for no cache.
    pub cache_dir: Option<PathBuf>,
    pub threads: Option<usize>,
    pub out: PathBuf,
}

/// FNV-1a 64 over `bytes`, continuing from `h`.
fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Draws the map, writes the PNG and returns the report text.
pub fn run(
    source: &dyn WorldSource,
    stack: &PackStack,
    tints: TintColours,
    request: &Request,
) -> Result<String, String> {
    let started = Instant::now();
    if ![1, 2, 4, 8, 16].contains(&request.blocks_per_pixel) {
        return Err("--blocks-per-pixel must be 1, 2, 4, 8 or 16".to_string());
    }
    let area = match request.area {
        Some(a) => a,
        None => {
            let b = source
                .bounds(request.dim)
                .map_err(|e| e.to_string())?
                .ok_or("the dimension has no chunks")?;
            [
                b.min.x * 16,
                b.min.z * 16,
                (b.max.x + 1) * 16,
                (b.max.z + 1) * 16,
            ]
        }
    };
    if area[2] <= area[0] || area[3] <= area[1] {
        return Err("--area must have x1 > x0 and z1 > z0".to_string());
    }
    // A source without a stamp cannot say when its data changed: no cache.
    let cache = match (&request.cache_dir, source.stamp()) {
        (Some(dir), Some(stamp)) => Some(RegionCache::new(dir.clone(), stamp)),
        _ => None,
    };
    let draw = FlatRequest {
        dim: request.dim,
        area,
        blocks_per_pixel: request.blocks_per_pixel,
    };
    let result = map::with_threads(request.threads, || {
        let mut registry = Registry::new();
        let mut models = BedrockMap::new(stack, &mut registry, tints);
        map::draw_flat(source, &draw, &mut models, cache.as_ref())
    })?
    .map_err(|e| e.to_string())?;

    let image = Image {
        width: result.width as u32,
        height: result.height as u32,
        rgb: result.rgb,
    };
    let image_sum = fnv(
        fnv(
            fnv(0xcbf2_9ce4_8422_2325, &image.width.to_le_bytes()),
            &image.height.to_le_bytes(),
        ),
        &image.rgb,
    );
    trace::write_png(&request.out, &image)?;
    let total = started.elapsed();

    let secs = |d: std::time::Duration| d.as_secs_f64();
    let mut text = String::new();
    writeln!(
        text,
        "area  {} {} {} {}",
        area[0], area[1], area[2], area[3]
    )
    .unwrap();
    writeln!(text, "blocks_per_pixel  {}", request.blocks_per_pixel).unwrap();
    writeln!(text, "regions  {}", result.regions).unwrap();
    writeln!(text, "regions_scanned  {}", result.scanned).unwrap();
    writeln!(text, "regions_loaded  {}", result.loaded).unwrap();
    writeln!(text, "chunks  {}", result.chunks).unwrap();
    writeln!(text, "cache_bytes  {}", result.cache_bytes).unwrap();
    writeln!(
        text,
        "cache_bytes_per_chunk  {:.1}",
        result.cache_bytes as f64 / result.chunks.max(1) as f64
    )
    .unwrap();
    writeln!(text, "scan_s  {:.2}", secs(result.scan)).unwrap();
    writeln!(text, "load_s  {:.2}", secs(result.load)).unwrap();
    writeln!(text, "resolve_icons_s  {:.2}", secs(result.resolve)).unwrap();
    writeln!(text, "draw_s  {:.2}", secs(result.draw)).unwrap();
    writeln!(text, "total_s  {:.2}", secs(total)).unwrap();
    writeln!(text, "image  {}x{}", image.width, image.height).unwrap();
    writeln!(text, "image_checksum  {image_sum:016x}").unwrap();
    writeln!(text, "columns_checksum  {:016x}", result.columns_checksum).unwrap();
    writeln!(text, "out  {}", request.out.display()).unwrap();
    Ok(text)
}
