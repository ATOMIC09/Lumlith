//! The map tiles on the GPU: tiles painted one region at a time, joined, against `draw_map` of the
//! same area with all the regions in one scene.

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use common::maps::{
    Lcg, colours_of, default_colours, open_gpu, region, shaded_region, sun, tinted_region, to_gpu,
};
use map::{Empty, Look, MapLevel, RegionColumns, ShadeOptions, TILE_PIXELS, TileKey};
use world::RegionPos;

type Regions = Vec<(RegionColumns, Vec<Arc<Look>>)>;

/// Regions around block (0, 0); (-1, 0) is left out, and (-2, 1) is in wide tiles only.
const AT: [(i32, i32); 4] = [(-1, -1), (0, -1), (0, 0), (-2, 1)];

/// The pixels along a side of the 2 x 2 tiles around block (0, 0).
const WIDTH: usize = 2 * TILE_PIXELS;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Plain,
    Shaded,
    Tinted,
}

/// Biomes that change every few hundred blocks, at negative positions too.
fn biome_at(wx: i32, wz: i32) -> Option<u16> {
    if !AT.contains(&(wx.div_euclid(512), wz.div_euclid(512))) {
        return None;
    }
    Some([1, 2, 3, 4][(wx.div_euclid(200) + 2 * wz.div_euclid(150)).rem_euclid(4) as usize])
}

fn regions(kind: Kind) -> Regions {
    let mut rng = Lcg(13);
    AT.iter()
        .map(|&(x, z)| match kind {
            Kind::Plain => region(&mut rng, x, z),
            Kind::Shaded => shaded_region(&mut rng, x, z),
            Kind::Tinted => tinted_region(&mut rng, x, z, &biome_at),
        })
        .collect()
}

/// A scene of the regions `members`, with the grids and biome ids of all regions around them.
fn scene(all: &Regions, members: &[usize], kind: Kind, shaded: bool) -> gpu::MapScene {
    let biome_ids: BTreeMap<RegionPos, Vec<u16>> = all
        .iter()
        .map(|(c, _)| (c.region, c.biomes.clone()))
        .collect();
    let heights: BTreeMap<RegionPos, Vec<f32>> = if shaded {
        all.iter()
            .map(|(c, l)| (c.region, map::region_heights(c, l)))
            .collect()
    } else {
        BTreeMap::new()
    };
    let mut scene = gpu::MapScene::new();
    scene.set_default_colours(to_gpu(&default_colours()));
    for &i in members {
        let (columns, looks) = &all[i];
        let grid = shaded.then(|| map::HeightGrid::around(columns.region, &heights));
        if kind == Kind::Tinted {
            let ids = map::region_biome_ids(columns.region, &biome_ids);
            let colours = |id: u16| colours_of(id).map(|c| to_gpu(&c));
            let tint = gpu::TintInput {
                ids: &ids,
                colours: &colours,
            };
            scene
                .add_tinted_region(columns, looks, grid.as_ref(), &tint)
                .unwrap();
        } else if let Some(g) = &grid {
            scene.add_shaded_region(columns, looks, g).unwrap();
        } else {
            scene.add_region(columns, looks).unwrap();
        }
    }
    scene
}

/// The 2 x 2 tiles of a level around block (0, 0).
fn keys(level: MapLevel) -> Vec<TileKey> {
    TileKey::touching(level, [-1, -1, 1, 1])
}

/// The area those tiles cover.
fn area(level: MapLevel) -> [i32; 4] {
    let side = level.tile_blocks();
    [-side, -side, side, side]
}

/// The tiles of `keys(level)` joined into one RGBA image.
fn join(painter: &gpu::MapPainter, tiles: &[gpu::MapTile]) -> Vec<u8> {
    let row = TILE_PIXELS * 4;
    let mut all = vec![0u8; WIDTH * WIDTH * 4];
    for (i, tile) in tiles.iter().enumerate() {
        let bytes = painter.read_tile(tile).unwrap();
        for y in 0..TILE_PIXELS {
            let at = ((i / 2 * TILE_PIXELS + y) * WIDTH + i % 2 * TILE_PIXELS) * 4;
            all[at..at + row].copy_from_slice(&bytes[y * row..(y + 1) * row]);
        }
    }
    all
}

/// Uploads each region once per texel size, paints the tiles of every level (regions in reverse
/// order) and gives each level's joined image to `check`; prints the times.
fn paint_all(
    device: &gpu::Gpu,
    all: &Regions,
    kind: Kind,
    shade: Option<ShadeOptions>,
    empty: Empty,
    levels: &[MapLevel],
    check: &mut dyn FnMut(MapLevel, &[u8]),
) {
    let painter = gpu::MapPainter::new(device, shade, empty);
    let mut uploaded: BTreeMap<usize, Vec<gpu::MapRegion>> = BTreeMap::new();
    for &level in levels {
        let p = level.pixels_per_block();
        let mut upload = 0.0;
        let held = uploaded.entry(level.texels()).or_insert_with(|| {
            (0..all.len())
                .map(|i| {
                    let one = scene(all, &[i], kind, shade.is_some());
                    let started = Instant::now();
                    let region = painter.upload(&one, level).unwrap();
                    upload += started.elapsed().as_secs_f64();
                    assert_eq!(region.position(), AT[i]);
                    assert!(region.bytes() > 0);
                    region
                })
                .collect()
        });
        // The upload's transfer goes with the next submission; it is waited for here, so that no
        // paint carries it.
        device.queue.submit([]);
        device
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        let keys = keys(level);
        let tiles: Vec<gpu::MapTile> = keys.iter().map(|_| painter.new_tile()).collect();
        let (mut seconds, mut paints, mut longest) = (0.0, 0, 0f64);
        for (key, tile) in keys.iter().zip(&tiles).rev() {
            let inside = key.regions();
            for region in held.iter().rev() {
                let (x, z) = region.position();
                if inside.contains(&RegionPos { x, z }) {
                    let taken = painter.paint(region, *key, tile).unwrap();
                    seconds += taken;
                    longest = longest.max(taken);
                    paints += 1;
                }
            }
        }
        println!(
            "{kind:?} shade {} {empty:?} n {:2} p {p:2}: paint {seconds:.4} s in {paints} calls, \
             longest {:.1} ms, upload {upload:.4} s",
            shade.is_some(),
            level.blocks_per_pixel(),
            longest * 1000.0,
        );
        check(level, &join(&painter, &tiles));
    }
}

/// The GPU's own map of the level's area, all regions in one scene.
fn drawn(
    device: &gpu::Gpu,
    all: &Regions,
    kind: Kind,
    shade: Option<ShadeOptions>,
    empty: Empty,
    level: MapLevel,
) -> gpu::MapImage {
    let members: Vec<usize> = (0..all.len()).collect();
    let request = gpu::MapRequest {
        area: area(level),
        blocks_per_pixel: level.blocks_per_pixel(),
        pixels_per_block: level.pixels_per_block(),
        empty,
        shade,
    };
    let full = scene(all, &members, kind, shade.is_some());
    let image = gpu::draw_map(device, &request, &full).unwrap();
    assert_eq!((image.width, image.height), (WIDTH, WIDTH));
    image
}

/// Shaded or tinted tiles: every byte, alpha included, is that of `draw_map`.
fn check_exact(kind: Kind, shade: Option<ShadeOptions>) {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let all = regions(kind);
    let empty = Empty::Transparent;
    paint_all(
        &device,
        &all,
        kind,
        shade,
        empty,
        &MapLevel::ALL,
        &mut |level, tiles| {
            let image = drawn(&device, &all, kind, shade, empty, level);
            let expected: Vec<u8> = image
                .rgb
                .as_chunks::<3>()
                .0
                .iter()
                .zip(&image.alpha)
                .flat_map(|(c, &a)| [c[0], c[1], c[2], a])
                .collect();
            assert_eq!(expected.len(), tiles.len());
            let off = expected.iter().zip(tiles).filter(|(a, b)| a != b).count();
            assert_eq!(off, 0, "{kind:?} {level:?}: bytes differ");
            assert!(image.alpha.contains(&255), "{level:?}: nothing was drawn");
        },
    );
}

#[test]
fn shaded_tiles_match() {
    check_exact(Kind::Shaded, Some(sun(270.0, 25.0, true)));
}

#[test]
fn tinted_tiles_match() {
    check_exact(Kind::Tinted, None);
}

#[test]
fn tinted_shaded_tiles_match() {
    check_exact(Kind::Tinted, Some(sun(315.0, 55.0, true)));
}

#[test]
fn plain_tiles_match_for_every_empty() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let all = regions(Kind::Plain);
    let levels = [(1, 16), (1, 1), (4, 1)].map(|(n, p)| MapLevel::new(n, p).unwrap());
    for empty in [Empty::Sky, Empty::Black, Empty::Grey, Empty::Transparent] {
        paint_all(
            &device,
            &all,
            Kind::Plain,
            None,
            empty,
            &levels,
            &mut |level, tiles| {
                let image = drawn(&device, &all, Kind::Plain, None, empty, level);
                let (n, p) = (level.blocks_per_pixel(), level.pixels_per_block());
                let [ax, az, ..] = area(level);
                let (mut outside, mut off) = (0, 0);
                for (i, px) in tiles.as_chunks::<4>().0.iter().enumerate() {
                    let wx = ax + ((i % WIDTH) * n / p) as i32;
                    let wz = az + ((i / WIDTH) * n / p) as i32;
                    let at = (wx.div_euclid(512), wz.div_euclid(512));
                    let rgb = &image.rgb[i * 3..i * 3 + 3];
                    let Some(k) = AT.iter().position(|&r| r == at) else {
                        // No region: nothing in the tile, the empty colour in the drawn map.
                        outside += 1;
                        off += usize::from(*px != [0; 4] || rgb != empty.colour());
                        continue;
                    };
                    // Alpha is 0 where the pixel has no column that is drawn.
                    let columns = &all[k].0;
                    let (lx, lz) = (wx.rem_euclid(512) as usize, wz.rem_euclid(512) as usize);
                    let any = (lz..lz + n).any(|z| {
                        (lx..lx + n).any(|x| match empty {
                            Empty::Sky => !columns.is_missing(x, z),
                            _ => !map::column_is_empty(columns, x, z),
                        })
                    });
                    let alpha = if any { 255 } else { 0 };
                    off += usize::from(px[..3] != *rgb || px[3] != alpha);
                    if empty == Empty::Transparent {
                        off += usize::from(image.alpha[i] != alpha);
                    }
                }
                assert_eq!(off, 0, "{empty:?} {level:?}: pixels differ");
                assert!(outside > 0, "{level:?}: every pixel has a region");
            },
        );
    }
}

#[test]
fn a_region_serves_many_tiles_and_errors_are_named() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let all = regions(Kind::Plain);
    let painter = gpu::MapPainter::new(&device, None, Empty::Grey);
    // The region (0, 0).
    let one = scene(&all, &[2], Kind::Plain, false);
    let level = |n, p| MapLevel::new(n, p).unwrap();
    let held = painter.upload(&one, level(1, 4)).unwrap();
    let key = |level, x, z| TileKey { level, x, z };
    let request = |key: TileKey| gpu::MapRequest {
        area: key.area(),
        blocks_per_pixel: key.level.blocks_per_pixel(),
        pixels_per_block: key.level.pixels_per_block(),
        empty: Empty::Grey,
        shade: None,
    };
    let same = |held: &gpu::MapRegion, key: TileKey| {
        let tile = painter.new_tile();
        painter.paint(held, key, &tile).unwrap();
        let bytes = painter.read_tile(&tile).unwrap();
        let image = gpu::draw_map(&device, &request(key), &one).unwrap();
        // The part of the tile the region covers, from its top left corner.
        let part = TILE_PIXELS / key.level.blocks_per_pixel();
        for y in 0..part {
            for x in 0..part {
                let at = y * TILE_PIXELS + x;
                assert_eq!(
                    bytes[at * 4..at * 4 + 3],
                    image.rgb[at * 3..at * 3 + 3],
                    "{key:?} at {x} {y}"
                );
            }
        }
    };
    for k in [
        key(level(1, 4), 0, 0),
        key(level(1, 4), 3, 2),
        key(level(1, 4), 1, 3),
    ] {
        same(&held, k);
    }
    let flat = painter.upload(&one, level(1, 1)).unwrap();
    for n in [1, 2, 16] {
        same(&flat, key(level(n, 1), 0, 0));
    }

    let tile = painter.new_tile();
    for k in [key(level(1, 4), 4, 0), key(level(1, 4), -1, 0)] {
        let e = painter.paint(&held, k, &tile).unwrap_err();
        assert!(e.contains("not in the tile"), "{e}");
    }
    let e = painter
        .paint(&held, key(level(1, 8), 0, 0), &tile)
        .unwrap_err();
    assert!(e.contains("texels per block"), "{e}");
    assert!(painter.read_tile(&tile).unwrap().iter().all(|&b| b == 0));
    for members in [&[][..], &[1, 2][..]] {
        let e = painter
            .upload(&scene(&all, members, Kind::Plain, false), level(1, 1))
            .err()
            .expect("an error");
        assert!(e.contains("one region"), "{e}");
    }
    let shading = gpu::MapPainter::new(&device, Some(sun(270.0, 25.0, true)), Empty::Grey);
    let e = shading.upload(&one, level(1, 1)).err().expect("an error");
    assert!(e.contains("height grid"), "{e}");
}
