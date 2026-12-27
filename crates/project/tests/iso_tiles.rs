//! Isometric tiles on the synthetic world (needs `LUMLITH_PACKS`) and on the town (needs
//! `LUMLITH_DATA` too).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use map::{MapLevel, TILE_PIXELS, TileKey};
use project::Tints;
use project::{
    Folders, ISO_BUDGET, IsoSettings, IsoTile, IsoTiles, OpenWorld, Packs, with_iso_tiles,
};
use world::Dimension;

const STEP: Duration = Duration::from_millis(30);

/// A world with the game's packs and tints.
struct Setup {
    opened: OpenWorld,
    packs: Packs,
    tints: Tints,
}

impl Setup {
    /// `None` when the packs, or the folder a test world is in, are not given.
    fn new(world: Option<&str>) -> Option<Setup> {
        let Some(dir) = std::env::var_os("LUMLITH_PACKS") else {
            eprintln!("LUMLITH_PACKS is not set; skipping");
            return None;
        };
        let folders = Folders {
            packs_dir: Some(PathBuf::from(dir)),
            ..Folders::default()
        };
        let spec = match world {
            None => "synthetic:demo".to_string(),
            Some(name) => {
                let Some(data) = std::env::var_os("LUMLITH_DATA") else {
                    eprintln!("LUMLITH_DATA is not set; skipping");
                    return None;
                };
                PathBuf::from(data).join(name).display().to_string()
            }
        };
        let packs = folders.open_packs().unwrap();
        let tints = packs.load_tints().unwrap();
        Some(Setup {
            opened: folders.open_world(&spec).unwrap(),
            packs,
            tints,
        })
    }

    fn with<R>(
        &self,
        gpu: &gpu::Gpu,
        settings: &IsoSettings,
        work: impl FnOnce(&mut IsoTiles) -> R,
    ) -> R {
        with_iso_tiles(&self.opened, &self.packs, &self.tints, gpu, settings, work).unwrap()
    }
}

fn settings(samples: u32) -> IsoSettings {
    IsoSettings {
        dim: Dimension::Overworld,
        cut: None,
        yaw: 45.0,
        light: trace::PathSettings::default(),
        samples,
        clean: true,
        cache_dir: None,
        sun_turn: 0,
        flat: false,
        fancy: false,
        budget: ISO_BUDGET,
        threads: None,
    }
}

fn key(blocks_per_pixel: usize, pixels_per_block: usize, x: i32, z: i32) -> TileKey {
    let level = MapLevel::new(blocks_per_pixel, pixels_per_block).unwrap();
    TileKey { level, x, z }
}

/// The four tiles around the plane's origin.
fn four(blocks_per_pixel: usize, pixels_per_block: usize) -> Vec<TileKey> {
    [(-1, -1), (0, -1), (-1, 0), (0, 0)]
        .map(|(x, z)| key(blocks_per_pixel, pixels_per_block, x, z))
        .to_vec()
}

/// Steps until every tile is finished or too large.
fn finish(tiles: &mut IsoTiles, wanted: &[TileKey]) {
    let started = Instant::now();
    while tiles.step(wanted, STEP).unwrap().unfinished > 0 {
        assert!(started.elapsed() < Duration::from_secs(300), "no progress");
    }
}

/// The bytes of each tile; `None` for one without regions.
fn bytes(tiles: &IsoTiles, wanted: &[TileKey]) -> Vec<Option<Vec<u8>>> {
    wanted
        .iter()
        .map(|&k| tiles.read_tile(k).unwrap())
        .collect()
}

/// The pixels that differ between two lists of tiles.
fn differing(a: &[Option<Vec<u8>>], b: &[Option<Vec<u8>>]) -> usize {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|pair| match pair {
            (Some(a), Some(b)) => a.chunks(4).zip(b.chunks(4)).filter(|p| p.0 != p.1).count(),
            (None, None) => 0,
            _ => TILE_PIXELS * TILE_PIXELS,
        })
        .sum()
}

/// The device, or `None` when there is none to test with.
fn device() -> Option<gpu::Gpu> {
    match gpu::Gpu::open(None) {
        Ok(gpu) => Some(gpu),
        Err(e) if e.contains("no graphics card") => {
            eprintln!("no GPU adapter; skipping");
            None
        }
        Err(e) => panic!("{e}"),
    }
}

/// The tiles `wanted` drawn twice by new tile makers, the second time asked for backwards and
/// after `before`: the pixels that differ.
fn order_matters(
    setup: &Setup,
    gpu: &gpu::Gpu,
    settings: &IsoSettings,
    wanted: &[TileKey],
    before: &[TileKey],
) -> usize {
    let first = setup.with(gpu, settings, |tiles| {
        finish(tiles, wanted);
        bytes(tiles, wanted)
    });
    assert!(first.iter().flatten().count() > 0, "nothing to see");
    let second = setup.with(gpu, settings, |tiles| {
        finish(tiles, before);
        let backwards: Vec<TileKey> = wanted.iter().rev().copied().collect();
        finish(tiles, &backwards);
        bytes(tiles, wanted)
    });
    differing(&first, &second)
}

#[test]
fn a_tile_does_not_depend_on_what_was_loaded_before() {
    let _guard = gpu::test_lock();
    let (Some(setup), Some(gpu)) = (Setup::new(None), device()) else {
        return;
    };
    let off = order_matters(&setup, &gpu, &settings(8), &four(1, 4), &four(1, 1));
    // A driver may round a last digit differently now and then.
    assert!(off < 50, "{off} pixels differ");
}

#[test]
fn tiles_go_from_quick_to_finished() {
    let _guard = gpu::test_lock();
    let (Some(setup), Some(gpu)) = (Setup::new(None), device()) else {
        return;
    };
    let wanted = four(1, 1);
    let far = key(1, 1, 1000, 1000);
    setup.with(&gpu, &settings(6), |tiles| {
        let all: Vec<TileKey> = wanted.iter().copied().chain([far]).collect();
        let mut quick = vec![false; wanted.len()];
        let mut sampled = false;
        while tiles.step(&all, Duration::ZERO).unwrap().unfinished > 0 {
            for (i, &k) in wanted.iter().enumerate() {
                match tiles.tile(k) {
                    IsoTile::Quick(_) => quick[i] = true,
                    // No tile is sampled before all have their quick picture.
                    IsoTile::Sampled(..) if !sampled => {
                        sampled = true;
                        assert!(
                            wanted
                                .iter()
                                .all(|&w| !matches!(tiles.tile(w), IsoTile::Waiting))
                        );
                    }
                    _ => {}
                }
            }
        }
        assert!(quick.iter().any(|&q| q));
        assert!(matches!(tiles.tile(far), IsoTile::Finished(None)));
        assert!(matches!(tiles.take(wanted[0]), IsoTile::Finished(_)));
        assert!(matches!(tiles.tile(wanted[0]), IsoTile::Waiting));

        // Another side draws again from the regions that are there.
        let before = tiles.stats();
        tiles.set_side(225.0);
        assert!(matches!(tiles.tile(wanted[1]), IsoTile::Waiting));
        finish(tiles, &wanted);
        let after = tiles.stats();
        assert_eq!((after.read, after.scanned), (before.read, before.scanned));
    });
}

#[test]
fn a_far_tile_is_made_of_four() {
    let _guard = gpu::test_lock();
    let (Some(setup), Some(gpu)) = (Setup::new(None), device()) else {
        return;
    };
    setup.with(&gpu, &settings(2), |tiles| {
        let wanted = four(16, 1);
        finish(tiles, &wanted);
        let drawn = bytes(tiles, &wanted);
        // The world is far smaller than the four tiles: the rest is sky, opaque.
        let [r, g, b] = tiles.sky();
        let sky = [r, g, b, 255];
        let pixels = || drawn.iter().flatten().flat_map(|t| t.chunks(4));
        assert!(pixels().all(|p| p[3] == 255));
        assert!(pixels().any(|p| p == sky) && pixels().any(|p| p != sky));
    });
}

#[test]
fn a_budget_too_small_for_one_tile_is_told() {
    let _guard = gpu::test_lock();
    let (Some(setup), Some(gpu)) = (Setup::new(None), device()) else {
        return;
    };
    let small = IsoSettings {
        budget: 4 << 20,
        ..settings(0)
    };
    setup.with(&gpu, &small, |tiles| {
        let wanted = [key(1, 1, 0, 0)];
        finish(tiles, &wanted);
        assert!(matches!(tiles.tile(wanted[0]), IsoTile::TooLarge));
    });
}

#[test]
fn a_town_tile_does_not_depend_on_what_was_loaded_before() {
    let _guard = gpu::test_lock();
    let (Some(setup), Some(gpu)) = (Setup::new(Some("big-town")), device()) else {
        return;
    };
    let town = IsoSettings {
        cache_dir: Some(std::env::temp_dir().join("lumlith-iso-tiles-test")),
        ..settings(4)
    };
    // The town's middle, about (150, 64, 200), at 1 pixel per block.
    let [u, v] = project::IsoPlane::new(45.0).to_plane([150.0, 64.0, 200.0]);
    let at = |p: f64| (p / 512.0).floor() as i32;
    let wanted = [key(1, 1, at(u), at(v)), key(1, 1, at(u) + 1, at(v))];
    let elsewhere = [key(1, 1, at(u), at(v) + 2)];
    // At night too: the lamps of regions held for other tiles must not count, and at 15500 the
    // moon stands low enough to throw shadows from the regions around.
    for time in [9000.0, 15500.0, 18000.0] {
        let mut lit = town.clone();
        lit.light.sun = trace::sun_at_time(time);
        let off = order_matters(&setup, &gpu, &lit, &wanted, &elsewhere);
        assert!(off < 100, "time {time}: {off} pixels differ");
    }

    // Ending in the middle of the scans does not wait for them.
    let cold = IsoSettings {
        cache_dir: None,
        ..town.clone()
    };
    let started = setup.with(&gpu, &cold, |tiles| {
        let waited = Instant::now();
        while waited.elapsed() < Duration::from_secs(1) {
            tiles.step(&wanted, STEP).unwrap();
        }
        Instant::now()
    });
    let took = started.elapsed();
    eprintln!("ending in the middle of the scans took {took:?}");
    assert!(took < Duration::from_secs(1), "ending took {took:?}");
}

#[test]
fn the_games_own_light_is_the_same_when_its_levels_are_made_anew() {
    let _guard = gpu::test_lock();
    let (Some(setup), Some(gpu)) = (Setup::new(None), device()) else {
        return;
    };
    let wanted = four(1, 4);
    let fancy = IsoSettings {
        fancy: true,
        ..settings(0)
    };
    let drawn = |settings: &IsoSettings| {
        setup.with(&gpu, settings, |tiles| {
            finish(tiles, &wanted);
            bytes(tiles, &wanted)
        })
    };
    let first = drawn(&fancy);
    let quick = drawn(&settings(0));
    assert!(differing(&first, &quick) > 0);
    // After a change from quick light and back in one view.
    let again = setup.with(&gpu, &fancy, |tiles| {
        tiles.set_fancy(false);
        finish(tiles, &wanted);
        tiles.set_fancy(true);
        finish(tiles, &wanted);
        bytes(tiles, &wanted)
    });
    let off = differing(&first, &again);
    assert!(off < 50, "{off} pixels differ");
}
