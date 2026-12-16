//! `chunkray map`: draws a flat colour map from the region cache.

use std::fmt::Write;
use std::path::PathBuf;
use std::time::Instant;

use bedrock::packs::PackStack;
use bedrock::tints::BiomeTints;
use blocks::Registry;
use blocks::surface::TintColours;
use map::{BiomeSource, FlatRequest, RegionCache};
use trace::Image;
use world::{Dimension, WorldSource};

use crate::map_models::BedrockMap;

/// The sun and water of a shaded map.
pub struct Shade {
    /// Compass degrees: 0 north, 90 east.
    pub azimuth: f64,
    /// Degrees above the horizon, above 0 and at most 90.
    pub altitude: f64,
    pub water_depth: bool,
}

/// What to draw.
pub struct Request {
    /// `None` for the plain map.
    pub shade: Option<Shade>,
    /// One flat colour per biome id.
    pub biome_colours: bool,
    pub dim: Dimension,
    /// Where each column scan starts.
    pub start: map::ScanStart,
    /// The block area (x0, z0, x1, z1), max exclusive; `None` for the whole dimension.
    pub area: Option<[i32; 4]>,
    pub blocks_per_pixel: usize,
    pub pixels_per_block: usize,
    /// Where the cache files go; `None` for no cache.
    pub cache_dir: Option<PathBuf>,
    pub threads: Option<usize>,
    pub out: PathBuf,
}

/// The largest image drawn, in pixels.
const MAX_PIXELS: u64 = 400_000_000;

/// FNV-1a 64 over `bytes`, continuing from `h`.
fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Draws the map, writes the PNG and returns the report text. With `column_tints`, each column
/// is tinted from the biomes around it; otherwise every column uses `tints`.
pub fn run(
    source: &dyn WorldSource,
    stack: &PackStack,
    tints: TintColours,
    (biomes, column_tints): (Option<&dyn BiomeSource>, Option<&BiomeTints>),
    request: &Request,
) -> Result<String, String> {
    let started = Instant::now();
    if ![1, 2, 4, 8, 16].contains(&request.pixels_per_block) {
        return Err("--pixels-per-block must be 1, 2, 4, 8 or 16".to_string());
    }
    if request.pixels_per_block > 1 && request.blocks_per_pixel > 1 {
        return Err("--pixels-per-block and --blocks-per-pixel cannot both be above 1".to_string());
    }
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
    let image_pixels = {
        let (w, h) = (
            (area[2] - area[0]) as u64 * request.pixels_per_block as u64,
            (area[3] - area[1]) as u64 * request.pixels_per_block as u64,
        );
        w.div_ceil(request.blocks_per_pixel as u64) * h.div_ceil(request.blocks_per_pixel as u64)
    };
    if image_pixels > MAX_PIXELS {
        return Err(format!(
            "the image would have {image_pixels} pixels; the limit is {MAX_PIXELS}. Use a smaller --area, fewer --pixels-per-block or more --blocks-per-pixel"
        ));
    }
    // A source without a stamp cannot say when its data changed: no cache.
    let cache = match (&request.cache_dir, source.stamp()) {
        (Some(dir), Some(stamp)) => Some(RegionCache::new(dir.clone(), stamp, request.start)),
        _ => None,
    };
    let draw = FlatRequest {
        dim: request.dim,
        start: request.start,
        area,
        blocks_per_pixel: request.blocks_per_pixel,
        pixels_per_block: request.pixels_per_block,
        shade: request.shade.as_ref().map(|s| map::ShadeOptions {
            sun: trace::sun_at_angles(s.azimuth, s.altitude),
            water_depth: s.water_depth,
        }),
        biome_colours: request.biome_colours,
        column_tints: column_tints.is_some() && biomes.is_some(),
    };
    let result = map::with_threads(request.threads, || {
        let mut registry = Registry::new();
        let mut models = BedrockMap::new(stack, &mut registry, tints, biomes);
        if let Some(b) = column_tints {
            models = models.with_biome_tints(b);
        }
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
    writeln!(text, "pixels_per_block  {}", request.pixels_per_block).unwrap();
    if let Some(s) = &request.shade {
        writeln!(
            text,
            "sun  azimuth {} altitude {}  water_depth {}",
            s.azimuth, s.altitude, s.water_depth
        )
        .unwrap();
        writeln!(text, "shade_s  {:.2}", secs(result.shade)).unwrap();
    }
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
    writeln!(text, "columns  {}", result.columns).unwrap();
    writeln!(text, "fallback_columns  {}", result.fallback_columns).unwrap();
    writeln!(text, "tilted_columns  {}", result.tilted_columns).unwrap();
    writeln!(
        text,
        "draw_s_per_million_columns  {:.3}",
        secs(result.draw) / (result.columns.max(1) as f64 / 1e6)
    )
    .unwrap();
    writeln!(text, "total_s  {:.2}", secs(total)).unwrap();
    writeln!(text, "image  {}x{}", image.width, image.height).unwrap();
    writeln!(text, "image_checksum  {image_sum:016x}").unwrap();
    writeln!(text, "columns_checksum  {:016x}", result.columns_checksum).unwrap();
    writeln!(text, "out  {}", request.out.display()).unwrap();
    if request.biome_colours {
        writeln!(text, "biome  name  columns").unwrap();
        for &(id, n) in &result.biome_columns {
            let label = if id == map::NO_BIOME {
                "none".to_string()
            } else {
                id.to_string()
            };
            let name = bedrock::biome_names::biome_name(i32::from(id)).unwrap_or("unknown");
            let name = if id == map::NO_BIOME { "-" } else { name };
            writeln!(text, "{label}  {name}  {n}").unwrap();
        }
    }
    Ok(text)
}
