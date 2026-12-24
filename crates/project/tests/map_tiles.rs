//! Map tiles on the synthetic world (needs `CHUNKRAY_PACKS`).

use std::path::PathBuf;
use std::time::Duration;

use bedrock::tints::BiomeTints;
use map::{MapLevel, TILE_PIXELS, TileKey};
use project::{
    Device, Folders, JobState, MapJob, MapShade, MapTiles, NO_TOP, OpenWorld, Packs, Step,
    TILE_CACHE, Tile, TileSettings, scan_start, with_map_tiles,
};
use world::{Dimension, RegionPos};

/// A painting time that does not stop a step.
const ALL: Duration = Duration::MAX;

/// The synthetic world with the game's packs and tints.
struct Setup {
    opened: OpenWorld,
    packs: Packs,
    tints: BiomeTints,
}

impl Setup {
    /// `None` when `CHUNKRAY_PACKS` is not set.
    fn new() -> Option<Setup> {
        let Some(dir) = std::env::var_os("CHUNKRAY_PACKS") else {
            eprintln!("CHUNKRAY_PACKS is not set; skipping");
            return None;
        };
        let folders = Folders {
            packs_dir: Some(PathBuf::from(dir)),
            ..Folders::default()
        };
        let packs = folders.open_packs().unwrap();
        let tints = packs.load_tints().unwrap();
        Some(Setup {
            opened: folders.open_world("synthetic:demo").unwrap(),
            packs,
            tints,
        })
    }

    fn settings(&self) -> TileSettings {
        TileSettings {
            dim: Dimension::Overworld,
            start: scan_start(Dimension::Overworld, None),
            shade: Some(MapShade {
                azimuth: 315.0,
                altitude: 55.0,
                water_depth: 1.0,
            }),
            empty: map::Empty::Transparent,
            column_tints: true,
            tint_colours: self.tints.colours("plains").unwrap(),
            cache_dir: None,
            threads: None,
        }
    }

    /// The RGBA bytes a GPU map job with the same settings draws of the area of `tiles`.
    fn job_rgba(&self, level: MapLevel, area: [i32; 4]) -> Vec<u8> {
        let s = self.settings();
        let job = MapJob {
            dim: s.dim,
            start: s.start,
            area: Some(area),
            blocks_per_pixel: level.blocks_per_pixel(),
            pixels_per_block: level.pixels_per_block(),
            shade: s.shade,
            biome_colours: false,
            empty: s.empty,
            column_tints: s.column_tints,
            tint_colours: s.tint_colours,
            cache_dir: None,
            threads: None,
            device: Device::Gpu { adapter: None },
        };
        let drawing = job
            .draw(&self.opened, &self.packs, &self.tints, &JobState::default())
            .unwrap()
            .unwrap();
        drawing
            .image
            .rgb
            .chunks(3)
            .zip(&drawing.alpha)
            .flat_map(|(c, &a)| [c[0], c[1], c[2], a])
            .collect()
    }
}

/// Four tiles of a level around block (0, 0), which hold the whole synthetic world.
fn four(blocks_per_pixel: usize, pixels_per_block: usize) -> Vec<TileKey> {
    let level = MapLevel::new(blocks_per_pixel, pixels_per_block).unwrap();
    TileKey::touching(level, [-1, -1, 1, 1])
}

/// Steps until the tiles are finished.
fn finish(tiles: &mut MapTiles<'_>, wanted: &[TileKey]) {
    let mut steps = 0;
    while tiles.step(wanted, ALL).unwrap().missing > 0 {
        steps += 1;
        assert!(steps < 100, "no progress");
    }
}

/// The finished tiles of [`four`], joined row by row; a tile without regions is transparent.
fn joined(tiles: &MapTiles<'_>, keys: &[TileKey]) -> Vec<u8> {
    let row = TILE_PIXELS * 4;
    let mut out = vec![0; keys.len() * TILE_PIXELS * row];
    for (i, &key) in keys.iter().enumerate() {
        let Tile::Finished(tile) = tiles.tile(key) else {
            panic!("{key:?} is not finished");
        };
        let Some(tile) = tile else { continue };
        let rgba = tiles.read_tile(&tile).unwrap();
        for (y, line) in rgba.chunks(row).enumerate() {
            let at = ((i / 2) * TILE_PIXELS + y) * 2 * row + (i % 2) * row;
            out[at..at + row].copy_from_slice(line);
        }
    }
    out
}

/// The area of the tiles of [`four`].
fn area_of(keys: &[TileKey]) -> [i32; 4] {
    let [x0, z0, ..] = keys[0].area();
    let [.., x1, z1] = keys[3].area();
    [x0, z0, x1, z1]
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

#[test]
fn joined_tiles_are_the_image_of_a_job() {
    let _guard = gpu::test_lock();
    let (Some(setup), Some(gpu)) = (Setup::new(), device()) else {
        return;
    };
    let views = [four(1, 16), four(1, 1), four(4, 1)];
    let expected: Vec<Vec<u8>> = views
        .iter()
        .map(|v| setup.job_rgba(v[0].level, area_of(v)))
        .collect();
    with_map_tiles(
        &setup.opened,
        &setup.packs,
        &setup.tints,
        &gpu,
        &setup.settings(),
        |tiles| {
            for (view, expected) in views.iter().zip(&expected) {
                assert!(expected.iter().any(|&b| b != 0));
                finish(tiles, view);
                assert!(joined(tiles, view) == *expected, "{:?}", view[0].level);
            }
        },
    )
    .unwrap();
}

#[test]
fn a_view_may_change_between_steps() {
    let _guard = gpu::test_lock();
    let (Some(setup), Some(gpu)) = (Setup::new(), device()) else {
        return;
    };
    let (first, second) = (four(1, 1), four(2, 1));
    let expected_first = setup.job_rgba(first[0].level, area_of(&first));
    let expected_second = setup.job_rgba(second[0].level, area_of(&second));
    with_map_tiles(
        &setup.opened,
        &setup.packs,
        &setup.tints,
        &gpu,
        &setup.settings(),
        |tiles| {
            // One scan per step, so one step does not finish the first view.
            assert!(tiles.step(&first, ALL).unwrap().missing > 0);
            assert!(!matches!(tiles.tile(first[0]), Tile::Waiting));
            finish(tiles, &second);
            assert!(joined(tiles, &second) == expected_second);
            finish(tiles, &first);
            assert!(joined(tiles, &first) == expected_first);

            let done = tiles.stats();
            let nothing = Step::default();
            assert_eq!(tiles.step(&first, ALL).unwrap(), nothing);
            assert_eq!(tiles.step(&second, ALL).unwrap(), nothing);
            let after = tiles.stats();
            assert_eq!(
                (after.read, after.scanned, after.uploaded, after.painted),
                (done.read, done.scanned, done.uploaded, done.painted)
            );
            assert_eq!(after.steps, done.steps + 2);
        },
    )
    .unwrap();
}

#[test]
fn empty_tiles_have_no_texture_and_old_tiles_are_dropped() {
    let _guard = gpu::test_lock();
    let (Some(setup), Some(gpu)) = (Setup::new(), device()) else {
        return;
    };
    let level = MapLevel::new(1, 1).unwrap();
    // Tiles far east of the world.
    let far: Vec<TileKey> = (0..TILE_CACHE as i32)
        .map(|i| TileKey {
            level,
            x: 100 + i,
            z: 0,
        })
        .collect();
    let near = TileKey { level, x: 0, z: 0 };
    with_map_tiles(
        &setup.opened,
        &setup.packs,
        &setup.tints,
        &gpu,
        &setup.settings(),
        |tiles| {
            assert!(matches!(tiles.tile(near), Tile::Waiting));
            finish(tiles, &[near]);
            assert!(matches!(tiles.tile(near), Tile::Finished(Some(_))));
            assert_eq!(tiles.step(&far[1..], ALL).unwrap().missing, 0);
            assert!(matches!(tiles.tile(far[1]), Tile::Finished(None)));
            // 256 tiles are kept: the near one is still one of them.
            assert!(matches!(tiles.tile(near), Tile::Finished(Some(_))));
            assert_eq!(tiles.step(&far[..1], ALL).unwrap().missing, 0);
            assert!(matches!(tiles.tile(near), Tile::Waiting));
        },
    )
    .unwrap();
}

#[test]
fn a_step_paints_one_region_without_paint_time_and_a_tile_is_taken_once() {
    let _guard = gpu::test_lock();
    let (Some(setup), Some(gpu)) = (Setup::new(), device()) else {
        return;
    };
    // One tile for each of the four regions of the world.
    let view = four(1, 1);
    let expected = setup.job_rgba(view[0].level, area_of(&view));
    with_map_tiles(
        &setup.opened,
        &setup.packs,
        &setup.tints,
        &gpu,
        &setup.settings(),
        |tiles| {
            assert!(tiles.tops(RegionPos { x: 0, z: 0 }).is_none());
            let mut missing = Vec::new();
            let mut painted = Vec::new();
            loop {
                let step = tiles.step(&view, Duration::ZERO).unwrap();
                assert_eq!(step.painted.len(), 1);
                if missing.is_empty() {
                    assert!(matches!(tiles.tile(view[0]), Tile::Partly(_)));
                    assert!(matches!(tiles.take(view[0]), Tile::Partly(_)));
                    assert!(matches!(tiles.tile(view[0]), Tile::Partly(_)));
                }
                missing.push(step.missing);
                painted.extend(step.painted);
                if step.missing == 0 {
                    break;
                }
                assert!(missing.len() < 100, "no progress");
            }
            // Three drafts while neighbours are missing, then the four regions one by one.
            assert_eq!(missing, [4, 4, 4, 3, 2, 1, 0]);
            let mut last = painted.split_off(3);
            last.sort_by_key(|r| (r.x, r.z));
            last.dedup();
            assert_eq!(last.len(), 4);
            let done = tiles.stats();
            assert_eq!((done.scanned, done.read), (4, 0));
            assert!(joined(tiles, &view) == expected);

            // The surface is at 62 + (x + z) mod 8; water fills it up to 64.
            let tops = tiles.tops(RegionPos { x: 0, z: 0 }).unwrap();
            assert_eq!(tops.len(), 512 * 512);
            // (1, 0) has water over its surface at 63, (2, 0) and (2, 5) are land.
            assert_eq!((tops[1], tops[2], tops[5 * 512 + 2]), (64, 64, 69));
            // No chunk there.
            assert_eq!(tops[100], NO_TOP);
            assert!(tiles.tops(RegionPos { x: 5, z: 5 }).is_none());

            // Column (0, 0) has a fence and water at 63 over its grass at 62, the lowest surface
            // there is; the other columns of its cell are at 62 or higher.
            let floors = tiles.floors(RegionPos { x: 0, z: 0 }).unwrap();
            assert_eq!(floors.len(), 64 * 64);
            assert_eq!((floors[0], floors[3 * 64 + 3]), (62, 62));
            // The chunks end at block 32, so cell 4 has none.
            assert_eq!((floors[4], floors[4 * 64]), (NO_TOP, NO_TOP));
            assert!(tiles.floors(RegionPos { x: 5, z: 5 }).is_none());

            assert!(matches!(tiles.take(view[0]), Tile::Finished(Some(_))));
            assert!(matches!(tiles.take(view[0]), Tile::Waiting));
        },
    )
    .unwrap();
}

/// The finished tiles of [`four`] of a map made for the height `cut`.
fn new_tiles(setup: &Setup, gpu: &gpu::Gpu, view: &[TileKey], cut: Option<i32>) -> Vec<u8> {
    let settings = TileSettings {
        start: scan_start(Dimension::Overworld, cut),
        ..setup.settings()
    };
    with_map_tiles(
        &setup.opened,
        &setup.packs,
        &setup.tints,
        gpu,
        &settings,
        |tiles| {
            finish(tiles, view);
            joined(tiles, view)
        },
    )
    .unwrap()
}

#[test]
fn tiles_after_a_new_cut_are_those_of_a_new_map() {
    let _guard = gpu::test_lock();
    let (Some(setup), Some(gpu)) = (Setup::new(), device()) else {
        return;
    };
    let cuts = [Some(63), Some(62), Some(66), None];
    for view in [four(1, 1), four(4, 1), four(1, 16)] {
        let expected: Vec<Vec<u8>> = cuts
            .iter()
            .map(|&c| new_tiles(&setup, &gpu, &view, c))
            .collect();
        assert!(expected[0] != expected[3]);
        with_map_tiles(
            &setup.opened,
            &setup.packs,
            &setup.tints,
            &gpu,
            &setup.settings(),
            |tiles| {
                finish(tiles, &view);
                for runs in [None, Some(1 << 30)] {
                    tiles.keep_runs(runs);
                    for (&cut, expected) in cuts.iter().zip(&expected) {
                        tiles.set_cut(cut);
                        assert!(!matches!(tiles.tile(view[0]), Tile::Finished(_)));
                        finish(tiles, &view);
                        assert!(joined(tiles, &view) == *expected, "{cut:?} {runs:?}");
                    }
                }
            },
        )
        .unwrap();
    }
}

#[test]
fn a_dragging_step_scans_nothing_and_paints_from_the_runs() {
    let _guard = gpu::test_lock();
    let (Some(setup), Some(gpu)) = (Setup::new(), device()) else {
        return;
    };
    let view = four(1, 1);
    let expected = new_tiles(&setup, &gpu, &view, Some(63));
    // The synthetic world has no stamp, so there are no cache files here: that a drag writes
    // none is checked on the store (`map`).
    with_map_tiles(
        &setup.opened,
        &setup.packs,
        &setup.tints,
        &gpu,
        &setup.settings(),
        |tiles| {
            finish(tiles, &view);
            tiles.set_dragging(true);
            tiles.set_cut(Some(63));
            let before = tiles.stats();
            let step = tiles.step(&view, ALL).unwrap();
            assert_eq!((step.painted.len(), step.undrawn, step.missing), (0, 4, 4));
            // The steps with nothing to paint build the runs; then one step paints.
            tiles.keep_runs(Some(1 << 30));
            let mut steps = 0;
            loop {
                let step = tiles.step(&view, ALL).unwrap();
                if step.missing == 0 && step.runs_lacking == 0 {
                    break;
                }
                steps += 1;
                assert!(steps < 100, "no progress");
            }
            assert!(joined(tiles, &view) == expected);
            // Another height is painted in one step.
            tiles.set_cut(Some(62));
            let step = tiles.step(&view, Duration::ZERO).unwrap();
            assert_eq!((step.painted.len(), step.undrawn, step.missing), (4, 0, 0));
            assert!(tiles.tops(RegionPos { x: 0, z: 0 }).is_some());
            assert_eq!(tiles.stats().scanned, before.scanned);
        },
    )
    .unwrap();
}

/// The finished tiles of [`four`] of a map made for the light `shade`.
fn new_light(setup: &Setup, gpu: &gpu::Gpu, view: &[TileKey], shade: Option<MapShade>) -> Vec<u8> {
    let settings = TileSettings {
        shade,
        ..setup.settings()
    };
    with_map_tiles(
        &setup.opened,
        &setup.packs,
        &setup.tints,
        gpu,
        &settings,
        |tiles| {
            finish(tiles, view);
            joined(tiles, view)
        },
    )
    .unwrap()
}

#[test]
fn tiles_after_a_new_light_are_those_of_a_new_map() {
    let _guard = gpu::test_lock();
    let (Some(setup), Some(gpu)) = (Setup::new(), device()) else {
        return;
    };
    let usual = setup.settings().shade.unwrap();
    let lights = [
        Some(usual),
        None,
        Some(MapShade {
            azimuth: 135.0,
            altitude: 20.0,
            ..usual
        }),
        Some(MapShade {
            water_depth: 0.0,
            ..usual
        }),
        Some(MapShade {
            water_depth: 0.5,
            ..usual
        }),
        Some(usual),
    ];
    for view in [four(1, 1), four(4, 1), four(1, 16)] {
        let expected: Vec<Vec<u8>> = lights
            .iter()
            .map(|&l| new_light(&setup, &gpu, &view, l))
            .collect();
        assert!(expected[0] != expected[1] && expected[0] != expected[2]);
        // From a map made with shading and from a plain one, with the regions kept and not.
        for (start, kept) in [(lights[0], true), (lights[1], true), (lights[0], false)] {
            let settings = TileSettings {
                shade: start,
                ..setup.settings()
            };
            with_map_tiles(
                &setup.opened,
                &setup.packs,
                &setup.tints,
                &gpu,
                &settings,
                |tiles| {
                    finish(tiles, &view);
                    if kept {
                        tiles.keep_uploaded(&view);
                    }
                    for (&light, expected) in lights.iter().zip(&expected) {
                        tiles.set_shade(light).unwrap();
                        finish(tiles, &view);
                        assert!(joined(tiles, &view) == *expected, "{light:?} {kept}");
                    }
                    if kept {
                        // Once the regions are on the card, a new light only paints.
                        let before = tiles.stats();
                        for &light in &lights {
                            tiles.set_shade(light).unwrap();
                            let step = tiles.step(&view, Duration::ZERO).unwrap();
                            assert_eq!(step.missing, 0, "{light:?}");
                        }
                        let after = tiles.stats();
                        assert_eq!(
                            (after.uploaded, after.read, after.scanned),
                            (before.uploaded, before.read, before.scanned)
                        );
                    }
                },
            )
            .unwrap();
        }
    }
}

#[test]
fn a_drag_zoomed_out_is_a_draft_and_the_release_is_exact() {
    let _guard = gpu::test_lock();
    let (Some(setup), Some(gpu)) = (Setup::new(), device()) else {
        return;
    };
    for view in [four(2, 1), four(4, 1)] {
        let expected = new_tiles(&setup, &gpu, &view, Some(63));
        with_map_tiles(
            &setup.opened,
            &setup.packs,
            &setup.tints,
            &gpu,
            &setup.settings(),
            |tiles| {
                finish(tiles, &view);
                tiles.set_dragging(true);
                tiles.keep_runs(Some(1 << 30));
                while tiles.step(&view, ALL).unwrap().runs_lacking > 0 {}
                tiles.set_cut(Some(63));
                let step = tiles.step(&view, ALL).unwrap();
                assert_eq!((step.painted.len(), step.undrawn, step.missing), (4, 0, 4));
                assert!(matches!(tiles.tile(view[0]), Tile::Partly(_)));
                // Nothing new to show: nothing is painted again.
                assert!(tiles.step(&view, ALL).unwrap().painted.is_empty());
                tiles.set_dragging(false);
                finish(tiles, &view);
                assert!(joined(tiles, &view) == expected);
            },
        )
        .unwrap();
    }
}
