//! The last two need `LUMLITH_PACKS` and a graphics card.

use std::path::PathBuf;

use super::*;
use crate::{Folders, ISO_BUDGET};

fn level(n: usize, p: usize) -> MapLevel {
    MapLevel::new(n, p).unwrap()
}

#[test]
fn the_bounds_follow_the_side_looked_from() {
    // Two cells of 64 blocks in a row along x, 8 blocks of height.
    let chunks = IsoGround::new(&[ChunkPos { x: 0, z: 0 }, ChunkPos { x: 4, z: 0 }]);
    let areas = [45.0, 135.0, 225.0, 315.0]
        .map(|yaw| iso_planned(yaw, level(1, 16), (0, 8), &chunks, None).unwrap());
    let sizes = areas.each_ref().map(|p| iso_picture_pixels(p.area));
    // The land is 128 x 64 blocks, so it is as wide and as high on the screen from all sides.
    // Rounded outwards, a pixel more or less.
    for size in sizes {
        assert!(size[0].abs_diff(sizes[0][0]) <= 1 && size[1].abs_diff(sizes[0][1]) <= 1);
    }
    // 192 blocks of the diagonal wide; half of that and the 8 blocks of height high.
    let across = 192.0 * 0.5_f64.sqrt() * 16.0;
    let high = (192.0 * 0.5_f64.sqrt() * 0.5 + 8.0 * 0.75_f64.sqrt()) * 16.0;
    assert!((sizes[0][0] as f64 - across).abs() <= 2.0, "{sizes:?}");
    assert!((sizes[0][1] as f64 - high).abs() <= 2.0, "{sizes:?}");
    // Looked at from another side the land lies elsewhere on the plane.
    for a in 0..4 {
        for b in a + 1..4 {
            assert_ne!(areas[a].area, areas[b].area);
        }
    }
    assert!(iso_planned(45.0, level(1, 1), (0, 8), &IsoGround::default(), None).is_none());
}

#[test]
fn the_tiles_and_regions_are_those_of_the_part() {
    let chunks: Vec<ChunkPos> = (0..64).map(|x| ChunkPos { x, z: 0 }).collect();
    let ground = IsoGround::new(&chunks);
    let planned = |n, p, within| iso_planned(45.0, level(n, p), (0, 8), &ground, within).unwrap();
    let all = planned(1, 4, None);
    assert_eq!(all.regions.len(), 2);
    // Around the middle of the first chunk.
    let [u, v] = IsoPlane::new(45.0)
        .to_plane([8.0, 4.0, 8.0])
        .map(|c| (c * 4.0) as i64 - 100);
    let within = [u, v, u + 200, v + 200];
    let part = planned(1, 4, Some(within));
    assert_eq!(part.area, within);
    assert!(part.tiles < all.tiles && part.regions.len() == 1);
    // Far tiles are drawn from those of 4 blocks per pixel.
    assert_eq!(planned(16, 1, None).tiles, planned(4, 1, None).tiles);
}

#[test]
fn the_time_needs_every_part_that_is_asked_of_it() {
    let planned = IsoPlanned {
        area: [0, 0, 10, 10],
        tiles: 4,
        regions: vec![RegionPos { x: 0, z: 0 }, RegionPos { x: 1, z: 0 }],
    };
    let mut pace = IsoPace {
        tile: Some(2.0),
        ..IsoPace::default()
    };
    // All kept, and nothing measured of reading: the tiles.
    assert_eq!(iso_seconds(pace, &planned, [2, 0], false), Some(8.0));
    assert_eq!(iso_seconds(pace, &planned, [1, 0], false), None);
    pace.scan = Some(3.0);
    assert_eq!(iso_seconds(pace, &planned, [1, 0], false), Some(11.0));
    assert_eq!(iso_seconds(pace, &planned, [2, 1], true), None);
    pace.lit = Some(1.0);
    assert_eq!(iso_seconds(pace, &planned, [2, 1], true), Some(9.0));
    assert_eq!(
        iso_seconds(IsoPace::default(), &planned, [2, 2], false),
        None
    );
}

struct Made {
    opened: OpenWorld,
    packs: Packs,
    tints: Tints,
    gpu: gpu::Gpu,
    dir: PathBuf,
}

/// The synthetic world and what draws it; `None` without packs or a card.
fn made(name: &str) -> Option<Made> {
    let Some(packs) = std::env::var_os("LUMLITH_PACKS") else {
        eprintln!("LUMLITH_PACKS is not set; skipping");
        return None;
    };
    let gpu = match gpu::Gpu::open(None) {
        Ok(gpu) => gpu,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("no GPU adapter; skipping");
            return None;
        }
        Err(e) => panic!("{e}"),
    };
    let folders = Folders {
        packs_dir: Some(PathBuf::from(packs)),
        ..Folders::default()
    };
    let packs = folders.open_packs().unwrap();
    let tints = packs.load_tints().unwrap();
    let opened = folders.open_world("synthetic:demo").unwrap();
    let dir = std::env::temp_dir().join(format!("lumlith-iso-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    Some(Made {
        opened,
        packs,
        tints,
        gpu,
        dir,
    })
}

fn job(cache_dir: PathBuf) -> IsoJob {
    IsoJob {
        settings: IsoSettings {
            dim: Dimension::Overworld,
            cut: None,
            yaw: 135.0,
            light: trace::PathSettings::default(),
            sun_turn: 0,
            flat: false,
            fancy: false,
            samples: 0,
            clean: true,
            cache_dir: Some(cache_dir),
            budget: ISO_BUDGET,
            threads: None,
        },
        level: level(1, 4),
        area: None,
        step: Duration::from_millis(30),
        rest: Duration::ZERO,
    }
}

#[test]
fn the_whole_picture_is_the_tiles_put_together() {
    let Some(m) = made("whole") else {
        return;
    };
    let path = m.dir.join("whole.png");
    let job = job(m.dir.join("cache"));
    let state = JobState::default();
    let saved = job
        .save(&m.opened, &m.packs, &m.tints, &m.gpu, &path, &state)
        .unwrap()
        .unwrap();
    let got = image::open(&path).unwrap().into_rgb8();
    let [w, h] = saved.size;
    assert_eq!(got.dimensions(), (w, h));

    let side = TILE_PIXELS as i64;
    let [x0, z0, x1, z1] = tile_range(saved.area);
    let keys: Vec<TileKey> = (z0..z1)
        .flat_map(|z| (x0..x1).map(move |x| (x, z)))
        .map(|(x, z)| TileKey {
            level: job.level,
            x: x as i32,
            z: z as i32,
        })
        .collect();
    let mut want = vec![0; w as usize * h as usize * 3];
    crate::with_iso_tiles(
        &m.opened,
        &m.packs,
        &m.tints,
        &m.gpu,
        &job.settings,
        |tiles| {
            let started = Instant::now();
            while tiles.step(&keys, job.step).unwrap().unfinished > 0 || tiles.redraws() {
                assert!(started.elapsed() < Duration::from_secs(300), "no progress");
            }
            let sky = tiles.sky();
            for (i, pixel) in want.iter_mut().enumerate() {
                *pixel = sky[i % 3];
            }
            for &key in &keys {
                if let Some(rgba) = tiles.read_tile(key).unwrap() {
                    let at = [
                        i64::from(key.x) * side - saved.area[0],
                        i64::from(key.z) * side - saved.area[1],
                    ];
                    paste(&mut want, [w as usize, h as usize], at, &rgba);
                }
            }
        },
    )
    .unwrap();
    let differ = got.as_raw().iter().zip(&want).filter(|(a, b)| a != b);
    assert_eq!(differ.count(), 0);

    // No empty rim: land comes within a few pixels of every edge.
    let sky = crate::iso_sky(&job.settings.light);
    let land = |x: u32, y: u32| got.get_pixel(x, y).0 != sky;
    let near = 8.min(w).min(h);
    assert!((0..near).any(|x| (0..h).any(|y| land(x, y))), "left");
    assert!((w - near..w).any(|x| (0..h).any(|y| land(x, y))), "right");
    assert!((0..near).any(|y| (0..w).any(|x| land(x, y))), "top");
    assert!((h - near..h).any(|y| (0..w).any(|x| land(x, y))), "bottom");
    std::fs::remove_dir_all(m.dir).unwrap();
}

#[test]
fn a_cancelled_saving_leaves_no_file() {
    let Some(m) = made("cancel") else {
        return;
    };
    let out = m.dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let path = out.join("whole.png");
    // Before anything, and after the first tile.
    for after in [None, Some(Stage::Drawing)] {
        let state = std::sync::Arc::new(JobState::listened(Default::default(), move |state| {
            if after == Some(state.stage()) && state.progress().0 > 0 {
                state.cancel();
            }
        }));
        if after.is_none() {
            state.cancel();
        }
        let saved = job(m.dir.join("cache"))
            .save(&m.opened, &m.packs, &m.tints, &m.gpu, &path, &state)
            .unwrap();
        assert!(saved.is_none());
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
    }
    std::fs::remove_dir_all(m.dir).unwrap();
}

#[test]
fn a_tile_that_does_not_fit_is_drawn_in_quarters() {
    let Some(m) = made("quarters") else {
        return;
    };
    let mut job = job(m.dir.join("cache"));
    job.level = level(1, 1);
    // Around the land, which lies around the corner of four regions.
    let [u, v] = IsoPlane::new(job.settings.yaw)
        .to_plane([0.0, 64.0, 0.0])
        .map(|c| c as i64);
    let area = [u - 100, v - 100, u + 100, v + 100];
    let (all, quartered, sky) = crate::with_iso_tiles(
        &m.opened,
        &m.packs,
        &m.tints,
        &m.gpu,
        &job.settings,
        |tiles| {
            tiles.keep_whole();
            let draw = |tiles: &mut IsoTiles| {
                let mut rows = Vec::new();
                let state = JobState::default();
                assert!(job.rows(tiles, area, &state, &mut rows).unwrap());
                rows
            };
            let all = draw(tiles);
            // Also some of their quarters are quartered again.
            tiles.lack_room_for(&[level(1, 1), level(1, 2)]);
            (all, draw(tiles), tiles.sky())
        },
    )
    .unwrap();
    assert_eq!(quartered.len(), 200 * 200 * 3);
    // The same land in the same places: only edges within a pixel are mixed another way.
    let land = |rows: &[u8]| rows.chunks(3).filter(|&p| p != sky).count();
    assert!(land(&all) > 1000);
    assert!(land(&quartered).abs_diff(land(&all)) < land(&all) / 20);
    let far = all
        .iter()
        .zip(&quartered)
        .filter(|(a, b)| a.abs_diff(**b) > 64);
    assert!(far.count() < all.len() / 20);
    assert_ne!(all, quartered);
    std::fs::remove_dir_all(m.dir).unwrap();
}
