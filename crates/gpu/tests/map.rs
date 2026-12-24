//! The GPU map against the CPU canvas on small synthetic regions, with empty and missing
//! columns.

mod common;

use common::maps::{Lcg, open_gpu, region, shaded_region, sun};
use map::{Canvas, Empty};
use world::RegionPos;

fn check(area: [i32; 4], n: usize, p: usize, empty: Empty) {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let mut rng = Lcg(7);
    let regions = [
        region(&mut rng, 0, 0),
        region(&mut rng, 1, 0),
        region(&mut rng, 1, 1),
    ];
    let mut canvas = if p > 1 {
        Canvas::textured(area, p)
    } else {
        Canvas::new(area, n)
    }
    .with_empty(empty);
    let mut scene = gpu::MapScene::new();
    for (columns, looks) in &regions {
        let touches = {
            let (x, z) = (columns.region.x * 512, columns.region.z * 512);
            x < area[2] && x + 512 > area[0] && z < area[3] && z + 512 > area[1]
        };
        if !touches {
            continue;
        }
        scene.add_region(columns, looks).unwrap();
        if p > 1 {
            canvas.paint_textured(columns, looks, None);
        } else {
            let tops: Vec<map::Top> = looks
                .iter()
                .map(|l| {
                    let top = l.levels.last().unwrap();
                    (top.acc[0], top.left[0])
                })
                .collect();
            canvas.paint(columns, &tops);
        }
    }
    let (cpu_rgb, cpu_alpha) = canvas.finish_alpha();
    let request = gpu::MapRequest {
        area,
        blocks_per_pixel: n,
        pixels_per_block: p,
        empty,
        shade: None,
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
}

#[test]
fn flat_map_n1_matches() {
    // Across the border of regions (0,0) and (1,0), and above them where there are none.
    check([490, -20, 540, 30], 1, 1, Empty::Grey);
}

#[test]
fn flat_map_n4_matches() {
    // Pixels straddle the region border; some have no column at all.
    check([490, -22, 535, 45], 4, 1, Empty::Transparent);
    check([490, 500, 560, 530], 4, 1, Empty::Sky);
}

#[test]
fn flat_map_n16_matches() {
    check([500, 480, 600, 600], 16, 1, Empty::Black);
}

#[test]
fn textured_map_p4_matches() {
    check([500, 500, 530, 530], 1, 4, Empty::Transparent);
}

#[test]
fn textured_map_p16_matches() {
    check([505, 505, 525, 520], 1, 16, Empty::Grey);
    check([505, 505, 525, 520], 1, 16, Empty::Sky);
}

#[test]
fn textured_map_past_the_textures_matches() {
    check([505, 505, 525, 520], 1, 32, Empty::Grey);
    check([505, 505, 525, 520], 1, 64, Empty::Transparent);
    check([505, 505, 515, 512], 1, 128, Empty::Grey);
    check([505, 505, 515, 512], 1, 256, Empty::Transparent);
}

/// The GPU's shaded map against the CPU canvas painted the same way.
fn check_shaded(area: [i32; 4], n: usize, p: usize, shade: map::ShadeOptions) {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let mut rng = Lcg(11);
    let regions = [
        shaded_region(&mut rng, 0, 0),
        shaded_region(&mut rng, 1, 0),
        shaded_region(&mut rng, 1, 1),
    ];
    let heights: std::collections::BTreeMap<RegionPos, Vec<f32>> = regions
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
    for (columns, looks) in &regions {
        let touches = {
            let (x, z) = (columns.region.x * 512, columns.region.z * 512);
            x < area[2] && x + 512 > area[0] && z < area[3] && z + 512 > area[1]
        };
        if !touches {
            continue;
        }
        let grid = map::HeightGrid::around(columns.region, &heights);
        scene.add_shaded_region(columns, looks, &grid).unwrap();
        if p > 1 {
            canvas.paint_textured_shaded(columns, looks, None, (&grid, &shade));
        } else {
            canvas.paint_shaded(columns, looks, None, (&grid, &shade));
        }
    }
    let (cpu_rgb, cpu_alpha) = canvas.finish_alpha();
    let request = gpu::MapRequest {
        area,
        blocks_per_pixel: n,
        pixels_per_block: p,
        empty: Empty::Grey,
        shade: Some(shade),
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
    // The shading did something: the shaded image is not the plain one.
    let plain = {
        let mut c = if p > 1 {
            Canvas::textured(area, p)
        } else {
            Canvas::new(area, n)
        }
        .with_empty(Empty::Grey);
        for (columns, looks) in &regions {
            let (x, z) = (columns.region.x * 512, columns.region.z * 512);
            if x < area[2] && x + 512 > area[0] && z < area[3] && z + 512 > area[1] {
                if p > 1 {
                    c.paint_textured(columns, looks, None);
                } else {
                    let tops: Vec<map::Top> = looks
                        .iter()
                        .map(|l| {
                            let t = l.levels.last().unwrap();
                            (t.acc[0], t.left[0])
                        })
                        .collect();
                    c.paint(columns, &tops);
                }
            }
        }
        c.finish_alpha().0
    };
    assert_ne!(plain, cpu_rgb, "n {n} p {p}: shading changed nothing");
}

#[test]
fn shaded_map_n1_matches() {
    // The tower's shadow runs east over the border of regions (0, 0) and (1, 0).
    check_shaded([480, 80, 560, 130], 1, 1, sun(270.0, 25.0, true));
    check_shaded([480, 80, 560, 130], 1, 1, sun(315.0, 55.0, false));
}

#[test]
fn shaded_map_n4_matches() {
    check_shaded([490, 60, 540, 140], 4, 1, sun(270.0, 25.0, true));
}

#[test]
fn shaded_textured_map_matches() {
    check_shaded([500, 95, 525, 115], 1, 4, sun(270.0, 25.0, true));
    check_shaded([505, 96, 515, 104], 1, 16, sun(120.0, 40.0, true));
    check_shaded([505, 96, 515, 104], 1, 2, sun(10.0, 90.0, true));
    check_shaded([505, 96, 515, 104], 1, 32, sun(120.0, 40.0, true));
    check_shaded([505, 96, 515, 104], 1, 64, sun(270.0, 25.0, true));
    check_shaded([505, 96, 515, 104], 1, 128, sun(120.0, 40.0, true));
    check_shaded([505, 96, 515, 104], 1, 256, sun(270.0, 25.0, true));
}

#[test]
fn shaded_map_water_strengths_match() {
    for water_depth in [0.0, 0.5, 1.0] {
        let shade = map::ShadeOptions {
            water_depth,
            ..sun(270.0, 25.0, true)
        };
        check_shaded([480, 80, 560, 130], 1, 1, shade);
        check_shaded([490, 60, 540, 140], 4, 1, shade);
        check_shaded([500, 95, 525, 115], 1, 4, shade);
    }
}

/// At a far block the card draws as the CPU does without shading, and with shading each closer
/// picture is still the 16-pixel one enlarged, on both.
#[test]
fn closer_than_the_textures_at_a_far_block() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let shade = sun(120.0, 40.0, true);
    for far in [30_000_000i32, -30_000_000] {
        let at = far.div_euclid(512);
        let area = [far, far, far + 4, far + 4];
        let (columns, looks) = shaded_region(&mut Lcg(11), at, at);
        let heights = [(columns.region, map::region_heights(&columns, &looks))].into();
        let grid = map::HeightGrid::around(columns.region, &heights);
        let mut scene = gpu::MapScene::new();
        scene.add_shaded_region(&columns, &looks, &grid).unwrap();
        for shade in [None, Some(shade)] {
            let pictures = |p| {
                let mut canvas = Canvas::textured(area, p).with_empty(Empty::Grey);
                match &shade {
                    Some(s) => canvas.paint_textured_shaded(&columns, &looks, None, (&grid, s)),
                    None => canvas.paint_textured(&columns, &looks, None),
                }
                let request = gpu::MapRequest {
                    area,
                    blocks_per_pixel: 1,
                    pixels_per_block: p,
                    empty: Empty::Grey,
                    shade,
                };
                let drawn = gpu::draw_map(&device, &request, &scene).unwrap();
                [canvas.finish_alpha().0, drawn.rgb]
            };
            let base = pictures(16);
            for each in [8, 16] {
                let closer = pictures(16 * each);
                for (from, got) in base.iter().zip(&closer) {
                    let mut want = Vec::new();
                    for row in from.chunks(4 * 16 * 3) {
                        let px = row.as_chunks::<3>().0;
                        let wide: Vec<u8> = px.iter().flat_map(|px| px.repeat(each)).collect();
                        want.extend(wide.repeat(each));
                    }
                    assert!(got == &want, "block {far}, {each} times");
                }
                if shade.is_none() {
                    assert!(closer[0] == closer[1], "block {far}, {each} times");
                }
            }
        }
    }
}
