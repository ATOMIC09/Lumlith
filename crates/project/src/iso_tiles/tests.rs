//! On the synthetic world; needs `CHUNKRAY_PACKS` and a graphics card.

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
    let Some(dir) = std::env::var_os("CHUNKRAY_PACKS") else {
        eprintln!("CHUNKRAY_PACKS is not set; skipping");
        return;
    };
    let gpu = match gpu::Gpu::open(None) {
        Ok(gpu) => gpu,
        Err(e) if e.contains("no GPU adapter") => {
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
        cache_dir: None,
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
/// are from tiles of 256 (needs `CHUNKRAY_DATA` too):
/// `cargo test --release -p project --lib smooth -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn print_the_smoothness_of_the_isometric_view() {
    let (Some(packs), Some(data)) = (
        std::env::var_os("CHUNKRAY_PACKS"),
        std::env::var_os("CHUNKRAY_DATA"),
    ) else {
        eprintln!("CHUNKRAY_PACKS or CHUNKRAY_DATA is not set; skipping");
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
        cache_dir: None,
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
