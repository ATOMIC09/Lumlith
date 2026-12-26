//! `lumlith map --gpu --tiles`: draws a map through the tiles of a view and reports it.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use map::{Empty, MapLevel, TILE_PIXELS, TileKey};
use project::{
    MapJob, MapTiles, OpenWorld, Packs, TILE_CACHE, Tile, TileSettings, TileStats, Tints,
    with_map_tiles, write_map_png,
};
use trace::Image;

use crate::flatmap::{check_options, fnv, job_error, missing_line};

/// The painting time of one step.
const PAINT_FOR: Duration = Duration::from_millis(50);

/// The joined tiles, cropped to the area, and what they took.
struct Drawn {
    image: Image,
    alpha: Vec<u8>,
    without_regions: usize,
    longest_step: Duration,
    first_paint: Duration,
    first_tile: Duration,
    all_tiles: Duration,
    stats: TileStats,
    /// The blocks without files of the painted regions, the most common first.
    missing: Vec<(String, u64)>,
}

/// Copies the part of the tile `key` that lies in `area` into the image, leaving the pixels the
/// tile has nothing in.
fn put_tile(image: &mut Image, alpha: &mut [u8], area: [i32; 4], key: TileKey, rgba: &[u8]) {
    let (n, p) = (
        key.level.blocks_per_pixel() as i64,
        key.level.pixels_per_block() as i64,
    );
    let [x0, z0, ..] = key.area();
    // Where the tile starts in the image, in pixels.
    let left = i64::from(x0 - area[0]) * p / n;
    let top = i64::from(z0 - area[1]) * p / n;
    let (width, height) = (i64::from(image.width), i64::from(image.height));
    let side = TILE_PIXELS as i64;
    for j in (-top).max(0)..(height - top).min(side) {
        for i in (-left).max(0)..(width - left).min(side) {
            let from = ((j * side + i) * 4) as usize;
            if rgba[from + 3] == 0 {
                continue;
            }
            let to = ((j + top) * width + i + left) as usize;
            image.rgb[to * 3..to * 3 + 3].copy_from_slice(&rgba[from..from + 3]);
            if let Some(a) = alpha.get_mut(to) {
                *a = 255;
            }
        }
    }
}

/// Makes all tiles of `keys` (most urgent first), in groups the cache holds, and joins them.
fn draw(
    tiles: &mut MapTiles<'_>,
    keys: &[TileKey],
    area: [i32; 4],
    (width, height): (usize, usize),
    empty: Empty,
) -> Result<Drawn, project::Error> {
    let mut image = Image {
        width: width as u32,
        height: height as u32,
        rgb: empty.colour().repeat(width * height),
    };
    let mut alpha = match empty {
        Empty::Transparent => vec![0; width * height],
        _ => Vec::new(),
    };
    let mut without_regions = 0;
    // Per region, so that one painted again counts once.
    let mut missing = BTreeMap::new();
    let mut longest_step = Duration::ZERO;
    let mut first_paint = None;
    let mut first_tile = None;
    let mut all_tiles = Duration::ZERO;
    for group in keys.chunks(TILE_CACHE) {
        let started = Instant::now();
        loop {
            let step = Instant::now();
            let done = tiles.step(group, PAINT_FOR)?;
            longest_step = longest_step.max(step.elapsed());
            for &region in &done.painted {
                missing.insert(region, tiles.missing_blocks(region).to_vec());
            }
            if first_paint.is_none() && !done.painted.is_empty() {
                first_paint = Some(all_tiles + started.elapsed());
            }
            if first_tile.is_none()
                && group
                    .iter()
                    .any(|&k| matches!(tiles.tile(k), Tile::Finished(_)))
            {
                first_tile = Some(all_tiles + started.elapsed());
            }
            if done.missing == 0 {
                break;
            }
        }
        all_tiles += started.elapsed();
        for &key in group {
            match tiles.tile(key) {
                Tile::Finished(Some(tile)) => {
                    let rgba = tiles.read_tile(&tile)?;
                    put_tile(&mut image, &mut alpha, area, key, &rgba);
                }
                Tile::Finished(None) => without_regions += 1,
                _ => {
                    return Err(project::Error::Other("a tile is not finished".to_string()));
                }
            }
        }
    }
    Ok(Drawn {
        image,
        alpha,
        without_regions,
        longest_step,
        first_paint: first_paint.unwrap_or(all_tiles),
        first_tile: first_tile.unwrap_or(all_tiles),
        all_tiles,
        stats: tiles.stats(),
        missing: map::most_common_first(missing.into_values().flatten()),
    })
}

/// Draws the map of `job` by tiles, writes the PNG to `out` and returns the report text.
pub fn run(
    opened: &OpenWorld,
    packs: &Packs,
    biome_tints: &Tints,
    job: &MapJob,
    adapter: Option<&str>,
    out: &Path,
) -> Result<String, String> {
    check_options(job)?;
    let (n, p) = (job.blocks_per_pixel, job.pixels_per_block);
    let area = job.area_of(opened).map_err(job_error)?;
    if area.iter().any(|v| v.rem_euclid(n as i32) != 0) {
        return Err(
            "--tiles needs an --area with corners that are multiples of --blocks-per-pixel"
                .to_string(),
        );
    }
    let level = MapLevel::new(n, p)?;
    let mut keys = TileKey::touching(level, area);
    // The tiles nearest to the centre first; twice the coordinates, to stay whole.
    let centre = |a: [i32; 4], i: usize| i64::from(a[i]) + i64::from(a[i + 2]);
    keys.sort_by_key(|k| {
        let dx = centre(k.area(), 0) - centre(area, 0);
        let dz = centre(k.area(), 1) - centre(area, 1);
        dx * dx + dz * dz
    });
    let size = (
        (area[2] - area[0]) as usize * p / n,
        (area[3] - area[1]) as usize * p / n,
    );
    let device = gpu::Gpu::open(adapter)?;
    let settings = TileSettings {
        dim: job.dim,
        start: job.start,
        shade: job.shade,
        empty: job.empty,
        column_tints: job.column_tints,
        tint_colours: job.tint_colours,
        cache_dir: job.cache_dir.clone(),
        threads: job.threads,
    };
    let drawn = with_map_tiles(opened, packs, biome_tints, &device, &settings, |tiles| {
        draw(tiles, &keys, area, size, job.empty)
    })
    .and_then(|d| d)
    .map_err(job_error)?;

    let image = &drawn.image;
    let image_sum = fnv(
        fnv(
            fnv(0xcbf2_9ce4_8422_2325, &image.width.to_le_bytes()),
            &image.height.to_le_bytes(),
        ),
        &image.rgb,
    );
    write_map_png(out, image, &drawn.alpha).map_err(job_error)?;

    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let s = drawn.stats;
    let mut text = String::new();
    writeln!(
        text,
        "area  {} {} {} {}",
        area[0], area[1], area[2], area[3]
    )
    .unwrap();
    writeln!(text, "blocks_per_pixel  {n}").unwrap();
    writeln!(text, "pixels_per_block  {p}").unwrap();
    writeln!(text, "tiles  {}", keys.len()).unwrap();
    writeln!(text, "tiles_without_regions  {}", drawn.without_regions).unwrap();
    writeln!(text, "regions_painted  {}", s.painted).unwrap();
    writeln!(text, "region_reads  {}", s.read).unwrap();
    writeln!(text, "regions_scanned  {}", s.scanned).unwrap();
    writeln!(text, "region_uploads  {}", s.uploaded).unwrap();
    writeln!(text, "steps  {}", s.steps).unwrap();
    writeln!(text, "longest_step_ms  {:.1}", ms(drawn.longest_step)).unwrap();
    writeln!(text, "load_ms  {:.1}", ms(s.load)).unwrap();
    writeln!(text, "upload_ms  {:.1}", ms(s.upload)).unwrap();
    writeln!(text, "paint_ms  {:.1}", ms(s.paint)).unwrap();
    writeln!(text, "longest_paint_ms  {:.1}", ms(s.longest_paint)).unwrap();
    writeln!(text, "first_paint_ms  {:.1}", ms(drawn.first_paint)).unwrap();
    writeln!(text, "first_tile_ms  {:.1}", ms(drawn.first_tile)).unwrap();
    writeln!(text, "all_tiles_ms  {:.1}", ms(drawn.all_tiles)).unwrap();
    writeln!(
        text,
        "ms_per_tile  {:.2}",
        ms(drawn.all_tiles) / keys.len().max(1) as f64
    )
    .unwrap();
    writeln!(text, "{}", missing_line(&drawn.missing)).unwrap();
    writeln!(text, "image  {}x{}", image.width, image.height).unwrap();
    writeln!(text, "image_checksum  {image_sum:016x}").unwrap();
    writeln!(text, "gpu_adapter  {}", device.adapter.get_info().name).unwrap();
    writeln!(text, "out  {}", out.display()).unwrap();
    Ok(text)
}
