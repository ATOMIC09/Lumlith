//! On the synthetic world; needs `LUMLITH_PACKS` and a graphics card.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use map::{MapLevel, TileKey};
use world::Dimension;

use super::*;
use crate::Folders;

/// Steps until every tile is finished.
fn finish(tiles: &mut IsoTiles, wanted: &[TileKey]) {
    let started = Instant::now();
    let step = Duration::from_millis(30);
    while tiles.step(wanted, step).unwrap().unfinished > 0 {
        assert!(started.elapsed() < Duration::from_secs(300), "no progress");
    }
}

fn bytes(tiles: &IsoTiles, wanted: &[TileKey]) -> Vec<Option<Vec<u8>>> {
    wanted
        .iter()
        .map(|&k| tiles.read_tile(k).unwrap())
        .collect()
}

/// The regions read, scanned and put on the card.
fn regions(tiles: &IsoTiles) -> [u64; 3] {
    let stats = tiles.stats();
    [stats.read, stats.scanned, stats.added]
}

#[test]
fn another_number_of_samples_needs_no_region_again() {
    let Some(dir) = std::env::var_os("LUMLITH_PACKS") else {
        eprintln!("LUMLITH_PACKS is not set; skipping");
        return;
    };
    let gpu = match gpu::Gpu::open(None) {
        Ok(gpu) => gpu,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("no GPU adapter; skipping");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let folders = Folders {
        packs_dir: Some(PathBuf::from(dir)),
        ..Folders::default()
    };
    let packs = folders.open_packs().unwrap();
    let tints = packs.load_tints().unwrap();
    let opened = folders.open_world("synthetic:demo").unwrap();
    let level = MapLevel::new(1, 4).unwrap();
    let wanted: Vec<TileKey> = [(-1, -1), (0, 0)]
        .map(|(x, z)| TileKey { level, x, z })
        .to_vec();
    let settings = |samples| IsoSettings {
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
    };
    let made = |samples| {
        with_iso_tiles(&opened, &packs, &tints, &gpu, &settings(samples), |tiles| {
            finish(tiles, &wanted);
            bytes(tiles, &wanted)
        })
        .unwrap()
    };
    let (quick, sampled) = (made(0), made(8));
    assert!(quick.iter().flatten().count() > 0, "nothing to see");
    assert!(quick != sampled);

    with_iso_tiles(&opened, &packs, &tints, &gpu, &settings(0), |tiles| {
        finish(tiles, &wanted);
        assert!(bytes(tiles, &wanted) == quick);
        let held = regions(tiles);
        tiles.set_samples(8);
        finish(tiles, &wanted);
        assert!(bytes(tiles, &wanted) == sampled);
        tiles.set_samples(0);
        finish(tiles, &wanted);
        assert!(bytes(tiles, &wanted) == quick);
        assert_eq!(regions(tiles), held);
    })
    .unwrap();
}

/// Prints how far the town's isometric tiles of 1, 4 and 16 rays per pixel, at 1 pixel per block,
/// are from tiles of 256 (needs `LUMLITH_DATA` too):
/// `cargo test --release -p project --lib smooth -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn print_the_smoothness_of_the_isometric_view() {
    let (Some(packs), Some(data)) = (
        std::env::var_os("LUMLITH_PACKS"),
        std::env::var_os("LUMLITH_DATA"),
    ) else {
        eprintln!("LUMLITH_PACKS or LUMLITH_DATA is not set; skipping");
        return;
    };
    let gpu = gpu::Gpu::open(None).unwrap();
    let folders = Folders {
        packs_dir: Some(PathBuf::from(packs)),
        ..Folders::default()
    };
    let packs = folders.open_packs().unwrap();
    let tints = packs.load_tints().unwrap();
    let town = PathBuf::from(data).join("big-town");
    let opened = folders.open_world(town.to_str().unwrap()).unwrap();
    let level = MapLevel::new(1, 1).unwrap();
    // The town's middle.
    let [u, v] = crate::IsoPlane::new(45.0).to_plane([150.0, 64.0, 200.0]);
    let at = |p: f64| (p / 512.0).floor() as i32;
    let wanted: Vec<TileKey> = (-1..=1)
        .flat_map(|z| {
            (-1..=1).map(move |x| TileKey {
                level,
                x: at(u) + x,
                z: at(v) + z,
            })
        })
        .collect();
    let settings = IsoSettings {
        dim: Dimension::Overworld,
        cut: None,
        yaw: 45.0,
        light: trace::PathSettings {
            sun: trace::sun_at_time(9000.0),
            ..trace::PathSettings::default()
        },
        samples: 0,
        clean: true,
        cache_dir: None,
        sun_turn: 0,
        flat: false,
        fancy: false,
        budget: ISO_BUDGET,
        threads: None,
    };
    with_iso_tiles(&opened, &packs, &tints, &gpu, &settings, |tiles| {
        let mut picture = |rays| {
            tiles.set_rays(rays);
            finish(tiles, &wanted);
            bytes(tiles, &wanted)
        };
        let reference = picture(256);
        for rays in [1, 4, 16] {
            let got = picture(rays);
            let (mut off, mut count) = (0u64, 0u64);
            for (a, b) in got.iter().zip(&reference) {
                let (Some(a), Some(b)) = (a, b) else {
                    continue;
                };
                for (a, b) in a.chunks(4).zip(b.chunks(4)) {
                    off += (0..3).map(|c| u64::from(a[c].abs_diff(b[c]))).sum::<u64>();
                    count += 3;
                }
            }
            let mean = off as f64 / count as f64;
            println!("isometric {rays} rays: mean difference to 256 rays {mean:.3}");
        }
    })
    .unwrap();
}

#[test]
fn flat_light_loads_no_region_again_and_fewer_at_first() {
    let Some(dir) = std::env::var_os("LUMLITH_PACKS") else {
        eprintln!("LUMLITH_PACKS is not set; skipping");
        return;
    };
    let gpu = match gpu::Gpu::open(None) {
        Ok(gpu) => gpu,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("no GPU adapter; skipping");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let folders = Folders {
        packs_dir: Some(PathBuf::from(dir)),
        ..Folders::default()
    };
    let packs = folders.open_packs().unwrap();
    let tints = packs.load_tints().unwrap();
    let opened = folders.open_world("synthetic:demo").unwrap();
    let level = MapLevel::new(1, 4).unwrap();
    let wanted: Vec<TileKey> = [(-1, -1), (0, 0)]
        .map(|(x, z)| TileKey { level, x, z })
        .to_vec();
    let settings = IsoSettings {
        dim: Dimension::Overworld,
        cut: None,
        yaw: 45.0,
        light: trace::PathSettings {
            sun: trace::sun_at_time(9000.0),
            ..trace::PathSettings::default()
        },
        sun_turn: 0,
        flat: false,
        fancy: false,
        samples: 0,
        clean: true,
        cache_dir: None,
        budget: ISO_BUDGET,
        threads: None,
    };
    with_iso_tiles(&opened, &packs, &tints, &gpu, &settings, |tiles| {
        finish(tiles, &wanted);
        let shaded = bytes(tiles, &wanted);
        let held = regions(tiles);
        tiles.set_flat(true);
        finish(tiles, &wanted);
        let flat = bytes(tiles, &wanted);
        assert!(flat != shaded);
        // Neither the time of day nor path samples change flat light.
        tiles.set_samples(8);
        tiles.set_light(trace::PathSettings {
            sun: trace::sun_at_time(18000.0),
            ..trace::PathSettings::default()
        });
        finish(tiles, &wanted);
        assert!(bytes(tiles, &wanted) == flat);
        assert_eq!(tiles.stats().batches, 0);
        tiles.set_samples(0);
        tiles.set_light(settings.light);
        tiles.set_flat(false);
        finish(tiles, &wanted);
        assert!(bytes(tiles, &wanted) == shaded);
        tiles.set_sun_turn(360);
        finish(tiles, &wanted);
        assert!(bytes(tiles, &wanted) == shaded);
        tiles.set_sun_turn(90);
        finish(tiles, &wanted);
        assert!(bytes(tiles, &wanted) != shaded);
        assert_eq!(regions(tiles), held);
    })
    .unwrap();

    // Opened in flat light, only the regions that show are read.
    let flat = IsoSettings {
        flat: true,
        ..settings.clone()
    };
    let read = |settings: &IsoSettings| {
        with_iso_tiles(&opened, &packs, &tints, &gpu, settings, |tiles| {
            finish(tiles, &wanted);
            regions(tiles)[2]
        })
        .unwrap()
    };
    let (few, many) = (read(&flat), read(&settings));
    println!("regions put on the card: {few} flat, {many} shaded");
    assert!(few <= many);
}

#[test]
fn a_turn_of_the_sun_keeps_its_height() {
    let east = [0.6, 0.8, 0.0];
    assert_eq!(turn_sun(east, 0), east);
    assert_eq!(turn_sun(east, 360), east);
    // Clockwise seen from above: east goes to south.
    let south = turn_sun(east, 90);
    assert!(south[0].abs() < 1e-12 && south[1] == 0.8 && (south[2] - 0.6).abs() < 1e-12);
}

#[test]
fn what_shows_is_asked_for_first_and_nearest_the_middle() {
    let region = |x| RegionPos { x, z: 0 };
    // As the tiles list them: 1 and 4 only shade, the others show, the higher the nearer.
    let mut wanted = [1, 0, 2, 4, 3].map(region);
    plan::view_first(&mut wanted, |r| {
        [0, 2, 3].contains(&r.x).then(|| 10 - r.x as u64)
    });
    assert_eq!(wanted, [3, 2, 0, 1, 4].map(region));
}

#[test]
fn a_draft_has_holes_until_all_regions_are_there() {
    let Some(dir) = std::env::var_os("LUMLITH_PACKS") else {
        eprintln!("LUMLITH_PACKS is not set; skipping");
        return;
    };
    let gpu = match gpu::Gpu::open(None) {
        Ok(gpu) => gpu,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("no GPU adapter; skipping");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let folders = Folders {
        packs_dir: Some(PathBuf::from(dir)),
        ..Folders::default()
    };
    let packs = folders.open_packs().unwrap();
    let tints = packs.load_tints().unwrap();
    let opened = folders.open_world("synthetic:demo").unwrap();
    let level = MapLevel::new(1, 1).unwrap();
    let wanted = [TileKey { level, x: 0, z: 0 }];
    let key = wanted[0];
    let settings = IsoSettings {
        dim: Dimension::Overworld,
        cut: None,
        yaw: 45.0,
        light: trace::PathSettings::default(),
        sun_turn: 0,
        flat: false,
        fancy: false,
        samples: 0,
        clean: true,
        cache_dir: None,
        budget: ISO_BUDGET,
        threads: None,
    };
    with_iso_tiles(&opened, &packs, &tints, &gpu, &settings, |tiles| {
        finish(tiles, &wanted);
        let done = bytes(tiles, &wanted);
        // All is drawn again, with one of the regions that show off the card.
        tiles.set_rays(gpu::QUICK_RAYS);
        let (leaves, _) = tiles.want(&wanted);
        let needs = tiles.plan(&leaves);
        assert!(needs[0].view.len() > 1, "a tile over two regions");
        tiles.scene.remove(needs[0].view[0]);
        let soon = || Instant::now() + Duration::from_secs(60);
        assert!(tiles.draft(&needs, soon()).unwrap());
        assert!(matches!(tiles.tile(key), IsoTile::Draft(_)));
        // It is no picture yet.
        assert!(tiles.read_tile(key).unwrap().is_none());
        let draft = tiles.entries[&key].image.as_ref().unwrap().read().unwrap();
        let alpha = |a: u8| draft.chunks(4).filter(|p| p[3] == a).count();
        let (holes, there) = (alpha(0), alpha(255));
        assert!(holes > 0 && there > 0, "{holes} holes, {there} there");
        assert_eq!(holes + there, draft.len() / 4);
        // Nothing new has come: no other draft.
        assert!(!tiles.draft(&needs, soon()).unwrap());
        finish(tiles, &wanted);
        assert!(bytes(tiles, &wanted) == done);
        // A finished tile gets no draft, whatever is missing later.
        tiles.scene.remove(needs[0].view[0]);
        assert!(!tiles.draft(&needs, soon()).unwrap());
        assert!(matches!(tiles.tile(key), IsoTile::Finished(_)));
    })
    .unwrap();
}

#[test]
fn a_tile_of_one_side_regions_is_drawn_once_more() {
    let Some(dir) = std::env::var_os("LUMLITH_PACKS") else {
        eprintln!("LUMLITH_PACKS is not set; skipping");
        return;
    };
    let gpu = match gpu::Gpu::open(None) {
        Ok(gpu) => gpu,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("no GPU adapter; skipping");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let folders = Folders {
        packs_dir: Some(PathBuf::from(dir)),
        ..Folders::default()
    };
    let packs = folders.open_packs().unwrap();
    let tints = packs.load_tints().unwrap();
    let opened = folders.open_world("synthetic:demo").unwrap();
    // A near tile and a far one, which is made of parts.
    let near = TileKey {
        level: MapLevel::new(1, 4).unwrap(),
        x: 0,
        z: 0,
    };
    let far = TileKey {
        level: MapLevel::new(2, 1).unwrap(),
        x: -1,
        z: -1,
    };
    let settings = IsoSettings {
        dim: Dimension::Overworld,
        cut: None,
        yaw: 45.0,
        light: trace::PathSettings {
            sun: trace::sun_at_time(9000.0),
            ..trace::PathSettings::default()
        },
        sun_turn: 0,
        flat: false,
        fancy: false,
        samples: 0,
        clean: true,
        cache_dir: None,
        budget: ISO_BUDGET,
        threads: None,
    };
    for wanted in [[near], [far]] {
        // Path samples ask for complete regions, so these are made from them.
        let complete = with_iso_tiles(&opened, &packs, &tints, &gpu, &settings, |tiles| {
            tiles.set_samples(1);
            finish(tiles, &wanted);
            tiles.set_samples(0);
            finish(tiles, &wanted);
            assert!(!tiles.redraws());
            bytes(tiles, &wanted)
        })
        .unwrap();
        with_iso_tiles(&opened, &packs, &tints, &gpu, &settings, |tiles| {
            finish(tiles, &wanted);
            assert!(tiles.redraws(), "the regions were complete at once");
            // As the window does, which has the tile from now on.
            tiles.take(wanted[0]);
            let started = Instant::now();
            let step = Duration::from_millis(30);
            loop {
                let done = tiles.step(&[], step).unwrap();
                assert_eq!(done.missing, 0);
                if !done.redone.is_empty() {
                    assert_eq!(done.redone, wanted);
                    break;
                }
                // Nothing of it shows before it is finished.
                assert!(matches!(tiles.tile(wanted[0]), IsoTile::Waiting));
                assert!(started.elapsed() < Duration::from_secs(300), "no progress");
            }
            assert!(bytes(tiles, &wanted) == complete);
            tiles.take(wanted[0]);
            let quick = tiles.stats().quick;
            assert!(!tiles.redraws());
            let idle = tiles.step(&[], step).unwrap();
            assert!(idle.redone.is_empty() && idle.changed.is_empty());
            assert_eq!(tiles.stats().quick, quick);
        })
        .unwrap();
    }
}

#[test]
fn the_picture_of_a_whole_view_lies_on_the_pixels_of_the_tiles() {
    let Some(dir) = std::env::var_os("LUMLITH_PACKS") else {
        eprintln!("LUMLITH_PACKS is not set; skipping");
        return;
    };
    let gpu = match gpu::Gpu::open(None) {
        Ok(gpu) => gpu,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("no GPU adapter; skipping");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let folders = Folders {
        packs_dir: Some(PathBuf::from(dir)),
        ..Folders::default()
    };
    let packs = folders.open_packs().unwrap();
    let tints = packs.load_tints().unwrap();
    let opened = folders.open_world("synthetic:demo").unwrap();
    let level = MapLevel::new(1, 4).unwrap();
    let wanted: Vec<TileKey> = [(-1, -1), (0, -1), (-1, 0), (0, 0)]
        .map(|(x, z)| TileKey { level, x, z })
        .to_vec();
    for (yaw, flat) in [(45.0, false), (315.0, true)] {
        // Samples first: they ask for every side of the regions.
        let settings = IsoSettings {
            dim: Dimension::Overworld,
            cut: None,
            yaw,
            light: trace::PathSettings::default(),
            samples: 1,
            clean: true,
            cache_dir: None,
            sun_turn: 0,
            flat: false,
            fancy: false,
            budget: ISO_BUDGET,
            threads: None,
        };
        with_iso_tiles(&opened, &packs, &tints, &gpu, &settings, |tiles| {
            finish(tiles, &wanted);
            tiles.set_flat(flat);
            tiles.set_rays(1);
            tiles.set_samples(0);
            finish(tiles, &wanted);
            let parts = bytes(tiles, &wanted);
            // The four tiles as one picture around the plane's origin.
            let tile = map::TILE_PIXELS;
            let view = IsoView {
                yaw,
                origin: [-(tile as f64); 2],
                size: [2 * tile as u32; 2],
                pixels_per_block: 4.0,
            };
            assert!(tiles.view_complete(&view));
            let mut image = tiles.view_image(view.size).unwrap();
            // The pixels of the whole picture that differ from the tiles, moved by `shift`.
            let mut differ = |shift: f64| {
                let moved = IsoView {
                    origin: [view.origin[0] + shift, view.origin[1]],
                    ..view
                };
                tiles.draw_view(&mut image, &moved).unwrap();
                let whole = image.read().unwrap();
                let mut differ = 0;
                for (i, part) in parts.iter().enumerate() {
                    let part = part.as_ref().expect("a tile without land");
                    let [x, y] = [(i % 2) * tile, (i / 2) * tile];
                    for row in 0..tile {
                        let at = ((y + row) * 2 * tile + x) * 4;
                        let these = whole[at..at + tile * 4].chunks(4);
                        let those = part[row * tile * 4..(row + 1) * tile * 4].chunks(4);
                        differ += these.zip(those).filter(|(a, b)| a != b).count();
                    }
                }
                differ
            };
            // A ray that meets the edge of a texel may round to either side of it, as the two
            // cameras count from other points: a few pixels in a hundred thousand.
            let pixels = 4 * tile * tile;
            let (same, shifted) = (differ(0.0), differ(1.0));
            assert!(same < pixels / 5000, "yaw {yaw}: {same} pixels differ");
            assert!(
                shifted > pixels / 20,
                "yaw {yaw}: {shifted} pixels, shifted"
            );
        })
        .unwrap();
    }
}
