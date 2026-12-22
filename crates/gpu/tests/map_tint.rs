//! The GPU map with tints per column against the CPU canvas, on small synthetic regions: biomes
//! that meet inside a region and across a region border, a biome with no colours, columns with no
//! biome, and a water model with two coverage variants.

use std::collections::BTreeMap;

mod common;

use blocks::surface::{ColumnTint, blend_columns};
use common::maps::{Lcg, colours_of, default_colours, open_gpu, tinted_region, to_gpu};
use map::{Canvas, Empty, NO_BIOME, TINT_SIDE};
use world::RegionPos;

/// The regions of the test; the one at (0, 1) is absent.
const REGIONS: [(i32, i32); 3] = [(0, 0), (1, 0), (1, 1)];

/// The biome id at a world column; `None` in a region the test lacks. Biomes 1 and 2 meet inside
/// region (0, 0), 2 and 4 meet on its east border, 4 and 1 on the border between (1, 0) and
/// (1, 1); a strip has the id 3 (no colours) and a patch has none.
fn biome_at(wx: i32, wz: i32) -> Option<u16> {
    let r = (wx.div_euclid(512), wz.div_euclid(512));
    if !REGIONS.contains(&r) {
        return None;
    }
    if (700..712).contains(&wx) && (100..400).contains(&wz) {
        return Some(3);
    }
    if (800..830).contains(&wx) && (200..230).contains(&wz) {
        return Some(NO_BIOME);
    }
    Some(match (wx, wz) {
        (_, 512..) => 1,
        (..300, _) => 1,
        (300..512, _) => 2,
        _ => 4,
    })
}

/// The tints of a region as the CPU blends them, from [`biome_at`] directly.
fn cpu_tints(x: i32, z: i32) -> Vec<ColumnTint> {
    let m = (TINT_SIDE as i32 - 512) / 2;
    let mut grid = Vec::new();
    for gz in z * 512 - m..z * 512 + 512 + m {
        for gx in x * 512 - m..x * 512 + 512 + m {
            grid.push(
                biome_at(gx, gz).and_then(|id| if id == NO_BIOME { None } else { colours_of(id) }),
            );
        }
    }
    blend_columns(x * 512, z * 512, 512, 512, &grid, &default_colours()).columns
}

/// The GPU map with tints against the CPU canvas painted the same way.
fn check(area: [i32; 4], n: usize, p: usize, shade: Option<map::ShadeOptions>) {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let mut rng = Lcg(5);
    let regions: Vec<_> = REGIONS
        .iter()
        .map(|&(x, z)| tinted_region(&mut rng, x, z, &biome_at))
        .collect();
    let biome_ids: BTreeMap<RegionPos, Vec<u16>> = regions
        .iter()
        .map(|(c, _)| (c.region, c.biomes.clone()))
        .collect();
    let heights: BTreeMap<RegionPos, Vec<f32>> = regions
        .iter()
        .map(|(c, l)| (c.region, map::region_heights(c, l)))
        .collect();
    let mut canvas = if p > 1 {
        Canvas::textured(area, p)
    } else {
        Canvas::new(area, n)
    }
    .with_empty(Empty::Grey);
    let mut scene = gpu::MapScene::new();
    scene.set_default_colours(to_gpu(&default_colours()));
    for (columns, looks) in &regions {
        let (x, z) = (columns.region.x * 512, columns.region.z * 512);
        if !(x < area[2] && x + 512 > area[0] && z < area[3] && z + 512 > area[1]) {
            continue;
        }
        let ids = map::region_biome_ids(columns.region, &biome_ids);
        let colours = |id: u16| colours_of(id).map(|c| to_gpu(&c));
        let grid = shade
            .as_ref()
            .map(|_| map::HeightGrid::around(columns.region, &heights));
        scene
            .add_tinted_region(
                columns,
                looks,
                grid.as_ref(),
                &gpu::TintInput {
                    ids: &ids,
                    colours: &colours,
                },
            )
            .unwrap();
        let tints = cpu_tints(columns.region.x, columns.region.z);
        match (&shade, &grid) {
            (Some(s), Some(g)) if p > 1 => {
                canvas.paint_textured_shaded(columns, looks, Some(&tints), (g, s));
            }
            (Some(s), Some(g)) => canvas.paint_shaded(columns, looks, Some(&tints), (g, s)),
            _ if p > 1 => canvas.paint_textured(columns, looks, Some(&tints)),
            _ => canvas.paint_tinted(columns, looks, &tints),
        }
    }
    let (cpu_rgb, cpu_alpha) = canvas.finish_alpha();
    let request = gpu::MapRequest {
        area,
        blocks_per_pixel: n,
        pixels_per_block: p,
        empty: Empty::Grey,
        shade,
    };
    let drawn = gpu::draw_map(&device, &request, &scene).unwrap();
    assert_eq!(drawn.rgb.len(), cpu_rgb.len());
    let off: Vec<usize> = (0..cpu_rgb.len())
        .filter(|&i| cpu_rgb[i] != drawn.rgb[i])
        .collect();
    assert!(
        off.is_empty(),
        "n {n} p {p}: {} bytes differ, first at {:?}",
        off.len(),
        off.first()
    );
    assert_eq!(drawn.alpha, cpu_alpha, "n {n} p {p}");
    assert!(drawn.tint_bytes > 0);
}

fn sun(azimuth: f64, altitude: f64) -> Option<map::ShadeOptions> {
    Some(map::ShadeOptions {
        sun: trace::sun_at_angles(azimuth, altitude),
        water_depth: true,
    })
}

#[test]
fn tinted_flat_map_matches() {
    // Across the border of regions (0, 0) and (1, 0), and of (1, 0) and (1, 1).
    check([470, 480, 560, 560], 1, 1, None);
    check([280, 380, 740, 540], 4, 1, None);
    check([780, 190, 850, 240], 1, 1, None);
}

#[test]
fn tinted_textured_map_matches() {
    check([505, 500, 520, 520], 1, 4, None);
    check([296, 100, 304, 108], 1, 16, None);
}

#[test]
fn tinted_shaded_map_matches() {
    check([470, 480, 560, 560], 1, 1, sun(315.0, 55.0));
    check([280, 380, 740, 540], 8, 1, sun(270.0, 25.0));
    check([505, 500, 520, 520], 1, 8, sun(120.0, 40.0));
}
