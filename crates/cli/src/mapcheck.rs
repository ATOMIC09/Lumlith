//! `lumlith map-check`: measures, column by column, how far the textured map is from the
//! orthographic albedo render seen from straight above.

use std::collections::HashMap;
use std::fmt::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use blocks::Registry;
use blocks::atlas::model_image_keys;
use blocks::surface::TintColours;
use map::{
    BiomeSource, Class, ClassTable, FlatRequest, REGION_BLOCKS, RegionCache, RegionColumns,
    ScanStats,
};
use project::{Packs, Tints, WorldModels};
use scene::RenderBox;
use trace::{Camera, Image, Settings, Tracer};
use world::{Dimension, WorldSource};

/// Pixels per block of both images.
const PPB: usize = 16;
/// A column with a mean difference up to this is `close`.
const CLOSE: f64 = 2.0;
/// Columns around a worst column in its review image, per side.
const CROP: i32 = 5;
/// Review images written.
const REVIEWS: usize = 10;

/// What to check.
pub struct Request {
    pub dim: Dimension,
    /// The highest block y compared; `None` for the whole height.
    pub top: Option<i32>,
    /// The block area (x0, z0, x1, z1), max exclusive; `None` for every region of the dimension.
    pub area: Option<[i32; 4]>,
    pub threads: Option<usize>,
    /// How many off columns to list.
    pub worst: usize,
    /// Where the review images go.
    pub out_dir: Option<PathBuf>,
    /// The region cache folder.
    pub cache_dir: PathBuf,
}

/// A column far from the reference.
struct Worst {
    x: i32,
    z: i32,
    mean: f64,
    layers: Vec<String>,
    /// Map and reference side by side.
    review: Image,
}

/// Counts and times, summed over the areas.
#[derive(Default)]
struct Tally {
    compared: u64,
    identical: u64,
    close: u64,
    off: u64,
    tilted_identical: u64,
    tilted_close: u64,
    tilted_off: u64,
    scene: Duration,
    render: Duration,
    map: Duration,
    compare: Duration,
    worst: Vec<Worst>,
    /// Icons found in the icon cache and icons made.
    icons: (usize, usize),
}

impl Tally {
    fn tilted(&self) -> u64 {
        self.tilted_identical + self.tilted_close + self.tilted_off
    }

    /// Keeps the `keep` worst columns.
    fn trim(&mut self, keep: usize) {
        self.worst.sort_by(|a, b| b.mean.total_cmp(&a.mean));
        self.worst.truncate(keep);
    }
}

fn percent(n: u64, of: u64) -> f64 {
    n as f64 * 100.0 / of.max(1) as f64
}

/// What the per-column tint of the render and the map is read from.
#[derive(Clone, Copy)]
pub struct ColumnTintSource<'a> {
    /// The world, for the cells around the box.
    pub world: &'a dyn WorldSource,
    /// Its biomes, for those under the render.
    pub biomes: &'a dyn BiomeSource,
    /// The colours of the biomes.
    pub biome_tints: &'a Tints,
}

/// Checks the area of `request` (or each region in turn) and returns the report text.
///
/// With `column`, the render and the map tint each column from the world's biomes; otherwise both
/// use `tints` alone.
pub fn run(
    source: &dyn WorldSource,
    packs: &Packs,
    tints: TintColours,
    (biomes, column): (Option<&dyn BiomeSource>, Option<ColumnTintSource<'_>>),
    request: &Request,
) -> Result<String, String> {
    let bounds = source
        .bounds(request.dim)
        .map_err(|e| e.to_string())?
        .ok_or("the dimension has no chunks")?;
    // With a top, the box ends one above it (max exclusive), so that both sides see the same cells.
    let y_range = (bounds.min_y, request.top.map_or(bounds.max_y, |y| y + 1));
    let start = request.top.map_or(map::ScanStart::Top, map::ScanStart::Cut);
    let cache = packs
        .cache_stamp(source)
        .map(|stamp| RegionCache::new(request.cache_dir.clone(), stamp, start));
    let areas: Vec<[i32; 4]> = match request.area {
        Some(a) => {
            if a[2] <= a[0] || a[3] <= a[1] {
                return Err("--area must have x1 > x0 and z1 > z0".to_string());
            }
            vec![a]
        }
        None => {
            let side = REGION_BLOCKS as i32;
            map::regions_of(source, request.dim)
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|r| {
                    // Only the part of the region that the chunks can fill.
                    [
                        (r.x * side).max(bounds.min.x * 16),
                        (r.z * side).max(bounds.min.z * 16),
                        ((r.x + 1) * side).min((bounds.max.x + 1) * 16),
                        ((r.z + 1) * side).min((bounds.max.z + 1) * 16),
                    ]
                })
                .collect()
        }
    };
    let mut total = Tally::default();
    let keep = request.worst.max(REVIEWS);
    for (i, area) in areas.iter().enumerate() {
        let t = check_area(
            source,
            packs,
            tints,
            (biomes, column),
            request,
            cache.as_ref(),
            *area,
            y_range,
            keep,
        )?;
        eprintln!(
            "area {}/{}  {} {} {} {}  compared {}  off {}  tilted {}",
            i + 1,
            areas.len(),
            area[0],
            area[1],
            area[2],
            area[3],
            t.compared,
            t.off,
            t.tilted()
        );
        total.compared += t.compared;
        total.identical += t.identical;
        total.close += t.close;
        total.off += t.off;
        total.tilted_identical += t.tilted_identical;
        total.tilted_close += t.tilted_close;
        total.tilted_off += t.tilted_off;
        total.scene += t.scene;
        total.render += t.render;
        total.map += t.map;
        total.compare += t.compare;
        total.icons.0 += t.icons.0;
        total.icons.1 += t.icons.1;
        total.worst.extend(t.worst);
        total.trim(keep);
    }

    let main = total.compared - total.tilted();
    let secs = |d: Duration| d.as_secs_f64();
    let mut text = String::new();
    writeln!(text, "areas  {}", areas.len()).unwrap();
    writeln!(text, "columns_compared  {}", total.compared).unwrap();
    writeln!(text, "icons_cached  {}", total.icons.0).unwrap();
    writeln!(text, "icons_made  {}", total.icons.1).unwrap();
    for (name, n) in [
        ("identical", total.identical),
        ("close", total.close),
        ("off", total.off),
    ] {
        writeln!(
            text,
            "{name}  {n}  ({:.3}% of {main} untilted)",
            percent(n, main)
        )
        .unwrap();
    }
    writeln!(
        text,
        "tilted  {}  identical {}  close {}  off {}",
        total.tilted(),
        total.tilted_identical,
        total.tilted_close,
        total.tilted_off
    )
    .unwrap();
    writeln!(
        text,
        "time_s  scene {:.2}  render {:.2}  map {:.2}  compare {:.2}",
        secs(total.scene),
        secs(total.render),
        secs(total.map),
        secs(total.compare)
    )
    .unwrap();
    writeln!(
        text,
        "worst_off_columns  {}",
        total.worst.len().min(request.worst)
    )
    .unwrap();
    for (i, w) in total.worst.iter().take(request.worst).enumerate() {
        writeln!(
            text,
            "worst {}  x {}  z {}  mean {:.2}",
            i + 1,
            w.x,
            w.z,
            w.mean
        )
        .unwrap();
        for l in &w.layers {
            writeln!(text, "  {l}").unwrap();
        }
    }
    if let Some(dir) = &request.out_dir {
        for (i, w) in total.worst.iter().take(REVIEWS).enumerate() {
            let path = dir.join(format!("worst-{:02}-x{}-z{}.png", i + 1, w.x, w.z));
            trace::write_png(&path, &w.review)?;
            writeln!(text, "review  {}", path.display()).unwrap();
        }
    }
    Ok(text)
}

/// Renders and draws one area and compares the two.
#[allow(clippy::too_many_arguments)]
fn check_area(
    source: &dyn WorldSource,
    packs: &Packs,
    tints: TintColours,
    (biomes, column): (Option<&dyn BiomeSource>, Option<ColumnTintSource<'_>>),
    request: &Request,
    cache: Option<&RegionCache>,
    area: [i32; 4],
    y_range: (i32, i32),
    keep: usize,
) -> Result<Tally, String> {
    let mut tally = Tally::default();
    let [x0, z0, x1, z1] = area;
    let width = (x1 - x0) as usize * PPB;
    let height = (z1 - z0) as usize * PPB;

    // The reference: the scene of the area, seen from above, one pixel per texel.
    let started = Instant::now();
    let mut registry = Registry::new();
    let mut cells = packs.map_cells(&mut registry);
    let bbox = RenderBox::new(request.dim, [x0, y_range.0, z0], [x1, y_range.1, z1])
        .map_err(|e| e.to_string())?;
    let (scene, _) = scene::build(source, bbox, &mut cells).map_err(|e| e.to_string())?;
    let keys = model_image_keys(&registry);
    let packed = packs.atlas(&keys);
    tally.scene = started.elapsed();

    let started = Instant::now();
    let mut tracer = Tracer::new(&scene, &registry, &packed.atlas, &tints);
    if let Some(c) = &column {
        let (grid, _) = project::column_tints(c.world, c.biomes, &scene, c.biome_tints, &tints)?;
        tracer = tracer.with_column_tints(grid);
    }
    let camera = Camera {
        eye: [
            f64::from(x0 + x1) / 2.0,
            f64::from(y_range.1) + 8.0,
            f64::from(z0 + z1) / 2.0,
        ],
        yaw: 180.0,
        pitch: 90.0,
        fov: 60.0,
        horizontal_fov: false,
        width: width as u32,
        height: height as u32,
        ortho: Some(f64::from(z1 - z0)),
        blur: 0.0,
        sharp: f64::INFINITY,
        panorama: false,
    };
    camera.validate()?;
    let settings = Settings {
        samples: 1,
        seed: 0,
        threads: request.threads,
    };
    let reference = trace::render(&tracer, &camera, &settings)?.image;
    tally.render = started.elapsed();
    drop(tracer);
    drop(scene);

    // The map, from the cache.
    let started = Instant::now();
    let draw = FlatRequest {
        dim: request.dim,
        start: request.top.map_or(map::ScanStart::Top, map::ScanStart::Cut),
        area,
        blocks_per_pixel: 1,
        pixels_per_block: PPB,
        shade: None,
        biome_colours: false,
        column_tints: column.is_some(),
        empty: map::Empty::Sky,
    };
    let mut regions: Vec<RegionColumns> = Vec::new();
    // Per region, which of its palette entries have an icon the usual rays do not see.
    let mut unseen: Vec<Vec<bool>> = Vec::new();
    let drawn = map::with_threads(request.threads, || {
        let mut registry = Registry::new();
        let mut models = WorldModels::new(packs, &mut registry, tints, biomes);
        if let Some(c) = &column {
            models = models.with_biome_tints(c.biome_tints);
        }
        if cache.is_some() {
            models = models.with_icon_cache(request.cache_dir.join("icons.bin"));
        }
        let drawn = map::draw_flat_visit(source, &draw, &mut models, cache, &mut |r| {
            regions.push(r.clone());
        });
        let mut classes = ClassTable::new();
        let mut stats = ScanStats::default();
        for r in &regions {
            match map::palette_looks(&mut classes, &mut models, &r.palette, &mut stats) {
                Ok(looks) => unseen.push(looks.iter().map(|l| l.tilted).collect()),
                Err(e) => return Err(e.to_string()),
            }
        }
        let saved = models.save_icons().map_err(|e| format!("icon cache: {e}"));
        Ok::<_, String>((drawn, saved, models.icon_counts()))
    })?;
    let (drawn, saved, counts) = drawn?;
    saved?;
    tally.icons = counts;
    let drawn = drawn.map_err(|e| e.to_string())?;
    tally.map = started.elapsed();
    if drawn.width != width || drawn.height != height {
        return Err("the map and the render differ in size".to_string());
    }

    let started = Instant::now();
    let index: HashMap<(i32, i32), usize> = regions
        .iter()
        .enumerate()
        .map(|(i, r)| ((r.region.x, r.region.z), i))
        .collect();
    let side = REGION_BLOCKS as i32;
    // The region and the place in it of a column; `None` when the world has no chunk there.
    let locate = |x: i32, z: i32| -> Option<(&RegionColumns, usize, usize)> {
        let i = *index.get(&(x.div_euclid(side), z.div_euclid(side)))?;
        let (lx, lz) = (x.rem_euclid(side) as usize, z.rem_euclid(side) as usize);
        let r = &regions[i];
        (!r.is_missing(lx, lz)).then_some((r, lx, lz))
    };
    let map_image = Image {
        width: width as u32,
        height: height as u32,
        rgb: drawn.rgb,
    };
    let mut candidates: Vec<(f64, i32, i32)> = Vec::new();
    for z in z0..z1 {
        for x in x0..x1 {
            let Some((region, lx, lz)) = locate(x, z) else {
                continue;
            };
            let mean = column_mean(
                &map_image.rgb,
                &reference.rgb,
                width,
                (x - x0) as usize,
                (z - z0) as usize,
            );
            // What the render's one ray per pixel is not meant to match: slanted and fine icons.
            let i = index[&(region.region.x, region.region.z)];
            let tilted = region.column(lx, lz).iter().any(|l| {
                let class = region.palette[l.palette as usize].class;
                class == Class::Tilted || (class == Class::Partial && unseen[i][l.palette as usize])
            });
            tally.compared += 1;
            let slot = match (tilted, mean) {
                (false, 0.0) => &mut tally.identical,
                (false, m) if m <= CLOSE => &mut tally.close,
                (false, _) => {
                    candidates.push((mean, x, z));
                    &mut tally.off
                }
                (true, 0.0) => &mut tally.tilted_identical,
                (true, m) if m <= CLOSE => &mut tally.tilted_close,
                (true, _) => &mut tally.tilted_off,
            };
            *slot += 1;
        }
    }
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
    candidates.truncate(keep);
    for (mean, x, z) in candidates {
        let (region, lx, lz) = locate(x, z).expect("the column was compared");
        let layers = region
            .column(lx, lz)
            .iter()
            .map(|l| {
                let e = &region.palette[l.palette as usize];
                let name = |s: &str| s.trim_start_matches("minecraft:").to_string();
                let mut n = name(&e.layer0.name);
                if let Some(s) = &e.layer1 {
                    n.push('+');
                    n.push_str(&name(&s.name));
                }
                format!("y {}  {}  {:?}", l.y, n, e.class)
            })
            .collect();
        let review = review_image(&map_image, &reference, area, x, z);
        tally.worst.push(Worst {
            x,
            z,
            mean,
            layers,
            review,
        });
    }
    tally.compare = started.elapsed();
    Ok(tally)
}

/// The mean absolute difference over the 768 channel values of one block column.
fn column_mean(a: &[u8], b: &[u8], width: usize, bx: usize, bz: usize) -> f64 {
    let mut sum = 0u64;
    for j in 0..PPB {
        let at = ((bz * PPB + j) * width + bx * PPB) * 3;
        let n = PPB * 3;
        for (p, q) in a[at..at + n].iter().zip(&b[at..at + n]) {
            sum += u64::from(p.abs_diff(*q));
        }
    }
    sum as f64 / (PPB * PPB * 3) as f64
}

/// The map and the reference side by side, for the columns around (`x`, `z`); black outside the area.
fn review_image(map: &Image, reference: &Image, area: [i32; 4], x: i32, z: i32) -> Image {
    let half = CROP / 2;
    let side = CROP as usize * PPB;
    let width = side * 2;
    let mut rgb = vec![0u8; width * side * 3];
    let w = map.width as usize;
    for (k, src) in [&map.rgb, &reference.rgb].into_iter().enumerate() {
        for bz in 0..CROP {
            for bx in 0..CROP {
                let (cx, cz) = (x - half + bx, z - half + bz);
                if cx < area[0] || cx >= area[2] || cz < area[1] || cz >= area[3] {
                    continue;
                }
                let (sx, sz) = ((cx - area[0]) as usize * PPB, (cz - area[1]) as usize * PPB);
                for j in 0..PPB {
                    let from = ((sz + j) * w + sx) * 3;
                    let to = ((bz as usize * PPB + j) * width + k * side + bx as usize * PPB) * 3;
                    rgb[to..to + PPB * 3].copy_from_slice(&src[from..from + PPB * 3]);
                }
            }
        }
    }
    Image {
        width: width as u32,
        height: side as u32,
        rgb,
    }
}
