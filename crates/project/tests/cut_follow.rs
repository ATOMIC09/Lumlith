//! Times and checks of the tiles while the height cut is dragged over a real world (ignored; needs
//! `CHUNKRAY_DATA` and `CHUNKRAY_PACKS`, writes to `out/`).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use bedrock::tints::BiomeTints;
use map::{MapLevel, TILE_PIXELS, TileKey};
use project::{
    Folders, MapShade, MapTiles, OpenWorld, Packs, Tile, TileSettings, scan_start, with_map_tiles,
};
use world::Dimension;

/// A painting time that does not stop a step.
const ALL: Duration = Duration::MAX;
/// The view, in pixels, and the block in its middle.
const VIEW: (i32, i32) = (1280, 914);
const CENTRE: (i32, i32) = (160, 80);
/// The most bytes of runs, as the window asks for.
const RUN_LIMIT: usize = 1 << 30;

struct Setup {
    opened: OpenWorld,
    packs: Packs,
    tints: BiomeTints,
    gpu: gpu::Gpu,
}

fn out() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../out")
}

fn setup() -> Setup {
    let var = |name| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("set {name}")));
    let folders = Folders {
        packs_dir: Some(var("CHUNKRAY_PACKS")),
        ..Folders::default()
    };
    let packs = folders.open_packs().unwrap();
    let tints = packs.load_tints().unwrap();
    let world = var("CHUNKRAY_DATA").join("big-town");
    Setup {
        opened: folders.open_world(world.to_str().unwrap()).unwrap(),
        packs,
        tints,
        gpu: gpu::Gpu::open(None).unwrap(),
    }
}

/// Calls `work` with a new tile maker of the overworld cut at `cut`.
fn with<R: Send>(
    s: &Setup,
    cut: Option<i32>,
    cached: bool,
    work: impl FnOnce(&mut MapTiles<'_>) -> R + Send,
) -> R {
    let settings = TileSettings {
        dim: Dimension::Overworld,
        start: scan_start(Dimension::Overworld, cut),
        shade: Some(MapShade::default()),
        empty: map::Empty::Black,
        column_tints: true,
        tint_colours: s.tints.colours("plains").unwrap(),
        cache_dir: cached.then(|| out().join("follow-cache")),
        threads: None,
    };
    with_map_tiles(&s.opened, &s.packs, &s.tints, &s.gpu, &settings, work).unwrap()
}

/// The tiles of the view at `n` blocks per pixel, the nearest to its middle first.
fn view(n: usize) -> Vec<TileKey> {
    let level = MapLevel::new(n, 1).unwrap();
    let (x, z) = CENTRE;
    let (w, h) = (VIEW.0 * n as i32 / 2, VIEW.1 * n as i32 / 2);
    let mut keys = TileKey::touching(level, [x - w, z - h, x + w, z + h]);
    keys.sort_by_key(|k| {
        let [x0, z0, x1, z1] = k.area();
        let dx = i64::from(x0 + x1) / 2 - i64::from(x);
        let dz = i64::from(z0 + z1) / 2 - i64::from(z);
        dx * dx + dz * dz
    });
    keys
}

/// The levels to measure: `FOLLOW_LEVELS`, or all.
fn levels() -> Vec<usize> {
    let list = std::env::var("FOLLOW_LEVELS").unwrap_or_else(|_| "1 2 4 8 16".to_string());
    list.split_whitespace()
        .map(|n| n.parse().unwrap())
        .collect()
}

/// Starts a drag and steps until the runs of the view are made.
fn start_drag(tiles: &mut MapTiles<'_>, keys: &[TileKey]) {
    tiles.set_dragging(true);
    tiles.keep_runs(Some(RUN_LIMIT));
    while tiles.step(keys, ALL).unwrap().runs_lacking > 0 {}
}

fn finish(tiles: &mut MapTiles<'_>, keys: &[TileKey]) {
    while tiles.step(keys, ALL).unwrap().missing > 0 {}
}

/// The bytes of every tile as it is; `None` for one without a picture.
fn read(tiles: &MapTiles<'_>, keys: &[TileKey]) -> Vec<Option<Vec<u8>>> {
    keys.iter()
        .map(|&k| match tiles.tile(k) {
            Tile::Finished(t) => t.map(|t| tiles.read_tile(&t).unwrap()),
            Tile::Partly(t) => Some(tiles.read_tile(&t).unwrap()),
            Tile::Waiting => None,
        })
        .collect()
}

/// The pixels of the view, as RGB, from the tiles.
fn picture(n: usize, keys: &[TileKey], tiles: &[Option<Vec<u8>>]) -> Vec<u8> {
    let side = TILE_PIXELS as i32;
    let x0 = CENTRE.0.div_euclid(n as i32) - VIEW.0 / 2;
    let z0 = CENTRE.1.div_euclid(n as i32) - VIEW.1 / 2;
    let mut rgb = vec![0; (VIEW.0 * VIEW.1 * 3) as usize];
    for (key, tile) in keys.iter().zip(tiles) {
        let Some(tile) = tile else { continue };
        for tz in 0..side {
            for tx in 0..side {
                let (x, z) = (key.x * side + tx - x0, key.z * side + tz - z0);
                if x >= 0 && z >= 0 && x < VIEW.0 && z < VIEW.1 {
                    let at = ((z * VIEW.0 + x) * 3) as usize;
                    let from = ((tz * side + tx) * 4) as usize;
                    rgb[at..at + 3].copy_from_slice(&tile[from..from + 3]);
                }
            }
        }
    }
    rgb
}

/// The time from a new height to painted tiles, and the runs' memory and time.
#[test]
#[ignore]
fn follow_times() {
    let s = setup();
    for n in levels() {
        let keys = view(n);
        with(&s, None, false, |tiles| {
            let started = Instant::now();
            start_drag(tiles, &keys);
            let made = started.elapsed().as_secs_f64();
            let held = tiles.runs_bytes() as f64 / 1048576.0;
            tiles.set_cut(Some(91));
            tiles.step(&keys, ALL).unwrap();
            let before = tiles.stats();
            let mut times = Vec::new();
            let mut undrawn = 0;
            for height in 60..=90 {
                let started = Instant::now();
                tiles.set_cut(Some(height));
                let step = tiles.step(&keys, ALL).unwrap();
                times.push(started.elapsed().as_secs_f64() * 1000.0);
                undrawn = undrawn.max(step.undrawn);
            }
            let after = tiles.stats();
            let mean = |d: Duration| d.as_secs_f64() * 1000.0 / times.len() as f64;
            println!(
                "level {n}, mean ms: cut {:.1}, looks {:.1}, pack and upload {:.1}, paint {:.1}",
                mean(after.cutting - before.cutting),
                mean(after.resolve - before.resolve),
                mean(after.upload - before.upload),
                mean(after.paint - before.paint)
            );
            times.sort_by(f64::total_cmp);
            println!(
                "level {n}: {} tiles, runs {held:.0} MB in {made:.1} s; heights 60..90 median \
                 {:.1} ms, worst {:.1} ms; regions not drawn {undrawn}",
                keys.len(),
                times[times.len() / 2],
                times[times.len() - 1]
            );
        });
    }
}

/// After the release the tiles are those of a new maker.
#[test]
#[ignore]
fn follow_release() {
    let s = setup();
    for n in levels() {
        let keys = view(n);
        let heights = [66, 82];
        let got = with(&s, None, false, |tiles| {
            start_drag(tiles, &keys);
            heights.map(|height| {
                tiles.set_dragging(true);
                tiles.set_cut(Some(height));
                tiles.step(&keys, ALL).unwrap();
                tiles.set_dragging(false);
                finish(tiles, &keys);
                read(tiles, &keys)
            })
        });
        for (height, got) in heights.into_iter().zip(got) {
            let want = with(&s, Some(height), true, |tiles| {
                finish(tiles, &keys);
                read(tiles, &keys)
            });
            let different = want.iter().zip(&got).filter(|(a, b)| a != b).count();
            println!(
                "level {n}, height {height}: {different} of {} tiles differ",
                keys.len()
            );
            assert_eq!(different, 0);
        }
    }
}

/// The dragged picture beside the exact one, as PNG, and their mean difference.
#[test]
#[ignore]
fn follow_pictures() {
    let s = setup();
    let height = std::env::var("FOLLOW_HEIGHT").map_or(75, |h| h.parse().unwrap());
    for n in levels() {
        let keys = view(n);
        let (draft, exact) = with(&s, None, false, |tiles| {
            start_drag(tiles, &keys);
            tiles.set_cut(Some(height));
            tiles.step(&keys, ALL).unwrap();
            let draft = picture(n, &keys, &read(tiles, &keys));
            tiles.set_dragging(false);
            finish(tiles, &keys);
            (draft, picture(n, &keys, &read(tiles, &keys)))
        });
        let sum: u64 = draft
            .iter()
            .zip(&exact)
            .map(|(&a, &b)| u64::from(a.abs_diff(b)))
            .sum();
        let signed: i64 = draft
            .iter()
            .zip(&exact)
            .map(|(&a, &b)| i64::from(a) - i64::from(b))
            .sum();
        let bytes = draft.len() as f64;
        println!(
            "level {n}: mean difference {:.2} bytes, mean draft minus exact {:.2}",
            sum as f64 / bytes,
            signed as f64 / bytes
        );
        for (name, rgb) in [("draft", &draft), ("exact", &exact)] {
            let path = out().join(format!("follow-{n}-{height}-{name}.png"));
            image::save_buffer(
                path,
                rgb,
                VIEW.0 as u32,
                VIEW.1 as u32,
                image::ExtendedColorType::Rgb8,
            )
            .unwrap();
        }
    }
}
