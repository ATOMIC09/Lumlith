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
