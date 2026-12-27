//! `lumlith iso --tiles`: draws a picture of the isometric view through the tiles of a view,
//! times it, and can check the tiles against a scene with all regions loaded.

use std::collections::HashMap;
use std::fmt::Write;
use std::time::{Duration, Instant};

use map::{MapLevel, TILE_PIXELS, TileKey};
use project::{
    ISO_BUDGET, IsoLibrary, IsoPlane, IsoSettings, IsoTile, IsoTiles, OpenWorld, Packs, Tints,
    iso_tile_seed, with_iso_tiles,
};
use trace::{Camera, Image, PathSettings};
use world::RegionPos;

use crate::isodraw::{self, Framing, Request};
use crate::isoscan::{self, Job};

/// The time of one step.
const STEP: Duration = Duration::from_millis(30);
/// Regions loaded at most for `--compare` beyond the picture, on each side.
const AROUND: i32 = 1;

/// What `--tiles` adds to a request.
#[derive(Clone, Copy, Default)]
pub struct Tiled {
    /// The graphics memory in MB; `None` for the usual budget.
    pub budget_mb: Option<u64>,
    /// Move the view by this many pixels, ten times.
    pub pan: Option<i64>,
    /// Draw every tile again from a scene with all regions loaded and count what differs.
    pub compare: bool,
    /// The highest block that is there.
    pub top: Option<i32>,
    /// The highest block rays meet, drawn from the regions of the uncut world.
    pub ceiling: Option<i32>,
    /// Leave the noise in the tiles of path samples.
    pub no_clean: bool,
    /// Draw in the game's own light.
    pub fancy: bool,
    /// Path traced samples in the look Vibrant.
    pub vibrant: bool,
}

/// The image on the plane: its left and top edge in pixels, and its size.
#[derive(Clone, Copy)]
struct View {
    edge: [i64; 2],
    size: [u32; 2],
}

/// The tiles the view touches, those nearest to its middle first.
fn keys(view: View, level: MapLevel) -> Vec<TileKey> {
    let side = TILE_PIXELS as i64;
    let range = |k: usize| {
        view.edge[k].div_euclid(side)
            ..=(view.edge[k] + i64::from(view.size[k]) - 1).div_euclid(side)
    };
    let mut keys: Vec<TileKey> = range(1)
        .flat_map(|z| {
            range(0).map(move |x| TileKey {
                level,
                x: x as i32,
                z: z as i32,
            })
        })
        .collect();
    // Twice the distance, to stay whole.
    let off = |at: i32, k: usize| {
        (2 * i64::from(at) + 1) * side - 2 * view.edge[k] - i64::from(view.size[k])
    };
    keys.sort_by_key(|k| off(k.x, 0).pow(2) + off(k.z, 1).pow(2));
    keys
}

/// What a finished tile gave.
enum Done {
    /// Its RGBA bytes.
    Picture(Vec<u8>),
    /// No region shows in it: all sky.
    Empty,
    TooLarge,
}

/// The finished tiles by key.
type Tiles = HashMap<TileKey, Done>;

/// When the tiles of one view came, in seconds, and what the steps took.
#[derive(Default)]
struct Times {
    /// The first tile with something to see, a draft or more.
    first_draft: Option<f64>,
    /// Every tile has a draft or more.
    all_drafts: Option<f64>,
    first_quick: Option<f64>,
    all_quick: Option<f64>,
    finished: f64,
    longest_step: f64,
    steps: u64,
    too_large: usize,
}

/// Steps until every tile of `wanted` that `done` lacks is finished, and takes them.
fn make(tiles: &mut IsoTiles, wanted: &[TileKey], done: &mut Tiles) -> Result<Times, String> {
    let started = Instant::now();
    let mut times = Times::default();
    let mut lacking: Vec<TileKey> = wanted
        .iter()
        .filter(|k| !done.contains_key(k))
        .copied()
        .collect();
    let mut shown = std::collections::HashSet::new();
    let mut drafted = std::collections::HashSet::new();
    let all = lacking.len();
    while !lacking.is_empty() {
        let step = Instant::now();
        let got = tiles.step(&lacking, STEP).map_err(|e| e.to_string())?;
        times.longest_step = times.longest_step.max(step.elapsed().as_secs_f64());
        times.steps += 1;
        let now = started.elapsed().as_secs_f64();
        for key in got.changed {
            let tile = tiles.tile(key);
            // An empty tile is done, but it is no picture.
            let picture = !matches!(tile, IsoTile::Finished(None) | IsoTile::TooLarge);
            if !matches!(tile, IsoTile::Waiting) && drafted.insert(key) {
                if picture {
                    times.first_draft.get_or_insert(now);
                }
                if drafted.len() == all {
                    times.all_drafts = Some(now);
                }
            }
            if !matches!(tile, IsoTile::Waiting | IsoTile::Draft(_)) && shown.insert(key) {
                if picture {
                    times.first_quick.get_or_insert(now);
                }
                if shown.len() == all {
                    times.all_quick = Some(now);
                }
            }
        }
        let mut failed = None;
        lacking.retain(|&key| match tiles.tile(key) {
            IsoTile::Finished(_) => {
                match tiles.read_tile(key) {
                    Ok(rgba) => {
                        done.insert(key, rgba.map_or(Done::Empty, Done::Picture));
                    }
                    Err(e) => failed = Some(e.to_string()),
                }
                tiles.take(key);
                false
            }
            IsoTile::TooLarge => {
                times.too_large += 1;
                done.insert(key, Done::TooLarge);
                false
            }
            _ => true,
        });
        if let Some(e) = failed {
            return Err(e);
        }
    }
    times.finished = started.elapsed().as_secs_f64();
    Ok(times)
}

/// The tiles of the view joined: `sky` where a tile is empty, black where it is missing.
fn join(view: View, level: MapLevel, done: &Tiles, sky: [u8; 3]) -> Image {
    let [width, height] = view.size;
    let mut rgb = vec![0; width as usize * height as usize * 3];
    let side = TILE_PIXELS as i64;
    for key in keys(view, level) {
        let tile = done.get(&key);
        let rgba = match tile {
            Some(Done::Picture(rgba)) => Some(rgba),
            Some(Done::Empty) => None,
            _ => continue,
        };
        let left = i64::from(key.x) * side - view.edge[0];
        let top = i64::from(key.z) * side - view.edge[1];
        for j in (-top).max(0)..(i64::from(height) - top).min(side) {
            for i in (-left).max(0)..(i64::from(width) - left).min(side) {
                let from = ((j * side + i) * 4) as usize;
                let to = (((j + top) * i64::from(width) + i + left) * 3) as usize;
                let pixel = rgba.map_or(&sky[..], |c| &c[from..from + 3]);
                rgb[to..to + 3].copy_from_slice(pixel);
            }
        }
    }
    Image { width, height, rgb }
}

/// The view of `request` on the plane of its side.
fn view_of(
    opened: &OpenWorld,
    packs: &Packs,
    request: &Request,
    plane: IsoPlane,
) -> Result<View, String> {
    let camera: Camera = match request.framing {
        Framing::Centre {
            x,
            z,
            width,
            height,
        } => isodraw::centre_camera(request, x, z, width, height),
        // An area is framed by its highest block, which only the regions tell.
        Framing::Area(area) => {
            let biomes = opened.biomes();
            let seen = opened.view_source(packs);
            let job = Job {
                source: &*seen,
                packs,
                biomes: biomes.as_ref().map(|b| b as &dyn map::BiomeSource),
                dim: request.dim,
                cut: None,
                margin: request.margin,
                threads: request.threads,
                side: None,
            };
            let cache = request.cache_dir.as_deref().map(|d| job.cache(d));
            let cache = cache.transpose()?;
            let at = isoscan::positions(job.source, job.dim, Some(area))?;
            let tops = isoscan::gather(&job, cache.as_ref(), &at, |got| {
                isodraw::region_top(&got.region)
            })?;
            let top = tops.into_iter().max().ok_or("no region has chunks here")?;
            isodraw::area_camera(request, area, top)?
        }
    };
    let (camera, edge) = plane.on_grid(&camera, request.pixels_per_block);
    Ok(View {
        edge,
        size: [camera.width, camera.height],
    })
}

/// Draws the picture of `request` by tiles, writes the PNG and returns the report text.
pub fn run(
    opened: &OpenWorld,
    packs: &Packs,
    biome_tints: &Tints,
    request: &Request,
    tiled: Tiled,
) -> Result<String, String> {
    let ppb = request.pixels_per_block;
    let level = if ppb >= 1.0 {
        MapLevel::new(1, ppb as usize)?
    } else {
        MapLevel::new((1.0 / ppb) as usize, 1)?
    };
    let plane = IsoPlane::new(request.yaw);
    let view = view_of(opened, packs, request, plane)?;
    let settings = IsoSettings {
        dim: request.dim,
        cut: tiled.top,
        yaw: request.yaw,
        light: PathSettings {
            sun: trace::sun_at_time(request.time),
            place: project::place_of(request.dim),
            vibrant: tiled.vibrant,
            ..PathSettings::default()
        },
        sun_turn: request.sun_turn,
        flat: request.flat,
        fancy: tiled.fancy,
        samples: request.samples,
        // The check compares with unfiltered pictures.
        clean: !(tiled.no_clean || tiled.compare),
        cache_dir: request.cache_dir.clone(),
        budget: tiled.budget_mb.map_or(ISO_BUDGET, |m| m << 20),
        threads: request.threads,
    };
    let device = gpu::Gpu::open(None)?;
    let wanted = keys(view, level);
    let mut done = Tiles::new();
    let mut text = String::new();
    writeln!(
        text,
        "image {}x{}  plane_edge {} {}  yaw {}  pixels_per_block {ppb}  samples {}  rays {}  tiles {}  budget_MB {}",
        view.size[0],
        view.size[1],
        view.edge[0],
        view.edge[1],
        request.yaw,
        request.samples,
        request.rays,
        wanted.len(),
        settings.budget >> 20
    )
    .unwrap();

    let mut dropped = Duration::ZERO;
    let started = Instant::now();
    let mut sky = [0; 3];
    with_iso_tiles(opened, packs, biome_tints, &device, &settings, |tiles| {
        sky = tiles.sky();
        tiles.set_rays(request.rays);
        tiles.set_ceiling(tiled.ceiling);
        let times = make(tiles, &wanted, &mut done)?;
        let s = tiles.stats();
        let secs = |t: Option<f64>| t.map_or("-".to_string(), |t| format!("{t:.3}"));
        writeln!(
            text,
            "first_draft_s {}  all_drafts_s {}  first_quick_s {}  all_quick_s {}  all_finished_s {:.3}  longest_step_ms {:.1}  steps {}",
            secs(times.first_draft),
            secs(times.all_drafts),
            secs(times.first_quick),
            secs(times.all_quick),
            times.finished,
            times.longest_step * 1000.0,
            times.steps
        )
        .unwrap();
        writeln!(
            text,
            "regions read {}  scanned {}  added {}  removed {}  peak_graphics_MB {}  too_large_tiles {}",
            s.read,
            s.scanned,
            s.added,
            s.removed,
            s.peak_bytes >> 20,
            times.too_large
        )
        .unwrap();
        write_png(request, &join(view, level, &done, sky))?;

        if let Some(by) = tiled.pan {
            let mut moved = view;
            for n in 1..=10 {
                moved.edge[0] += by;
                let wanted = keys(moved, level);
                let new = wanted.iter().filter(|k| !done.contains_key(k)).count();
                let before = tiles.stats();
                let times = make(tiles, &wanted, &mut done)?;
                let after = tiles.stats();
                writeln!(
                    text,
                    "pan {n}  tiles {}  new {new}  drawn_quick {}  regions_added {}  finished_s {:.3}  longest_step_ms {:.1}",
                    wanted.len(),
                    after.quick - before.quick,
                    after.added - before.added,
                    times.finished,
                    times.longest_step * 1000.0
                )
                .unwrap();
            }
        }
        let drop_started = Instant::now();
        Ok::<_, String>(drop_started)
    })
    .map_err(|e| e.to_string())?
    .map(|at| dropped = at.elapsed())?;
    writeln!(text, "end_threads_s {:.3}", dropped.as_secs_f64()).unwrap();

    if tiled.compare {
        compare(
            &mut text,
            opened,
            packs,
            biome_tints,
            request,
            &device,
            view,
            level,
            &done,
            sky,
            tiled,
        )?;
    }
    writeln!(text, "written {}", request.out.display()).unwrap();
    writeln!(text, "wall_s {:.1}", started.elapsed().as_secs_f64()).unwrap();
    Ok(text)
}

fn write_png(request: &Request, image: &Image) -> Result<(), String> {
    if let Some(dir) = request.out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    trace::write_png(&request.out, image)
}

/// The pixels two pictures of three bytes per pixel differ in.
#[derive(Default)]
struct Count {
    pixels: u64,
    different: u64,
    /// Pixels off by more than 8 in a channel.
    over8: u64,
    max: u8,
}

impl Count {
    fn add(&mut self, a: &[u8], b: &[u8]) {
        for (a, b) in a.chunks(3).zip(b.chunks(3)) {
            let off = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max();
            let off = off.unwrap_or(0);
            self.pixels += 1;
            self.different += u64::from(off > 0);
            self.over8 += u64::from(off > 8);
            self.max = self.max.max(off);
        }
    }
}

/// Draws every tile again from one scene that holds all regions near the picture, and counts the
/// pixels that differ.
#[allow(clippy::too_many_arguments)]
fn compare(
    text: &mut String,
    opened: &OpenWorld,
    packs: &Packs,
    biome_tints: &Tints,
    request: &Request,
    device: &gpu::Gpu,
    view: View,
    level: MapLevel,
    done: &Tiles,
    sky: [u8; 3],
    tiled: Tiled,
) -> Result<(), String> {
    let top = tiled.top;
    let biomes = opened.biomes();
    let seen = opened.view_source(packs);
    let job = Job {
        source: &*seen,
        packs,
        biomes: biomes.as_ref().map(|b| b as &dyn map::BiomeSource),
        dim: request.dim,
        cut: top,
        margin: request.margin,
        threads: request.threads,
        side: None,
    };
    let cache = request.cache_dir.as_deref().map(|d| job.cache(d));
    let cache = cache.transpose()?;
    let plane = IsoPlane::new(request.yaw);
    let (min_y, max_y) = iso::heights(request.dim, top)?;
    let wanted = keys(view, level);
    let all = isoscan::positions(job.source, job.dim, None)?;
    let near: Vec<RegionPos> = all
        .iter()
        .filter(|r| {
            wanted
                .iter()
                .any(|&k| plane.shows(k, 0.0, **r, min_y, max_y))
        })
        .copied()
        .collect();
    let at: Vec<RegionPos> = all
        .into_iter()
        .filter(|r| {
            near.iter()
                .any(|n| (n.x - r.x).abs() <= AROUND && (n.z - r.z).abs() <= AROUND)
        })
        .collect();
    let regions = isoscan::gather(&job, cache.as_ref(), &at, |got| got.region)?;
    let mut library = IsoLibrary::new(packs, biome_tints)?;
    let prepared = regions
        .iter()
        .map(|r| library.prepare(r))
        .collect::<Result<Vec<_>, _>>()?;
    drop(regions);
    let bytes: u64 = prepared.iter().map(|p| p.region.brick_bytes()).sum();
    let mut scene = gpu::RegionScene::new(device, min_y, max_y, bytes.max(1024))?;
    let origin = [
        at.iter().map(|r| r.x).min().unwrap_or(0),
        at.iter().map(|r| r.z).min().unwrap_or(0),
    ];
    scene.set_origin(origin);
    for p in &prepared {
        scene.add_models(&p.models, &p.images)?;
        scene.add(&p.region)?;
        scene.wait()?;
    }
    let top = scene.top();
    let path = PathSettings {
        sun: project::turn_sun(trace::sun_at_time(request.time), request.sun_turn),
        place: project::place_of(request.dim),
        vibrant: tiled.vibrant,
        ..PathSettings::default()
    };
    let draw = |scene: &gpu::RegionScene, key: TileKey, top: i32| -> Result<Vec<u8>, String> {
        let camera = plane.tile_camera(key, f64::from(top));
        let params = gpu::CameraParams::on_plane(&camera, scene.corner(), top)?;
        if request.flat {
            return gpu::render_flat_rays(scene, &params, request.rays);
        }
        if request.samples == 0 {
            return gpu::render_quick_rays(scene, &params, &path, request.rays);
        }
        let settings = trace::Settings {
            samples: request.samples,
            seed: iso_tile_seed(key),
            ..trace::Settings::default()
        };
        let sums = gpu::render_path(scene, &params, &settings, &path)?;
        let side = TILE_PIXELS as u32;
        let done = trace::finish_path(side, side, &sums.sums, sums.samples, &path)?;
        Ok(done.image.rgb)
    };
    // The reference, then the reference with its corner a region away and its rays starting a
    // brick higher, which only changes the rounding of the positions: how much two right
    // pictures differ.
    let (mut found, mut rounding) = (Count::default(), Count::default());
    let mut again = Tiles::new();
    let mut drawn = 0;
    for &key in &wanted {
        let rgba = match done.get(&key) {
            Some(Done::Picture(rgba)) => rgba,
            Some(Done::Empty) => {
                again.insert(key, Done::Empty);
                continue;
            }
            _ => continue,
        };
        scene.set_origin(origin);
        let rgb = draw(&scene, key, top)?;
        let tile: Vec<u8> = rgba.chunks(4).flat_map(|c| c[..3].to_vec()).collect();
        found.add(&rgb, &tile);
        scene.set_origin([origin[0] - 1, origin[1] - 1]);
        rounding.add(&rgb, &draw(&scene, key, top + 8)?);
        let rgba_again = rgb
            .chunks(3)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect();
        again.insert(key, Done::Picture(rgba_again));
        drawn += 1;
    }
    writeln!(
        text,
        "compare  regions {}  tiles {}  pixels {}  different {}  over8 {}  max_diff {}",
        at.len(),
        drawn,
        found.pixels,
        found.different,
        found.over8,
        found.max
    )
    .unwrap();
    writeln!(
        text,
        "rounding only  different {}  over8 {}  max_diff {}",
        rounding.different, rounding.over8, rounding.max
    )
    .unwrap();
    let stem = request
        .out
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy();
    let path = request.out.with_file_name(format!("{stem}-ref.png"));
    trace::write_png(&path, &join(view, level, &again, sky))?;
    Ok(())
}
