//! The GPU map against the CPU canvas on small synthetic regions, with empty and missing
//! columns.

use std::sync::Arc;

use blocks::Context;
use map::{
    Canvas, Class, Empty, Layer, Look, NO_BIOME, PaletteEntry, REGION_COLUMNS, RegionColumns,
};
use trace::IconLevel;
use world::{BlockState, RegionPos};

fn open_gpu() -> Option<gpu::Gpu> {
    match gpu::Gpu::open(None) {
        Ok(g) => Some(g),
        Err(e) if e.contains("no GPU adapter") => {
            eprintln!("skipped: {e}");
            None
        }
        Err(e) => panic!("{e}"),
    }
}

/// A small deterministic generator.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }

    fn unit(&mut self) -> f32 {
        (self.next() % 10_000) as f32 / 10_000.0
    }
}

/// A look with random texels at every level; some are opaque, some see through.
fn look(rng: &mut Lcg, opaque: bool) -> Arc<Look> {
    let levels = [16usize, 8, 4, 2, 1]
        .iter()
        .map(|&size| {
            let mut acc = Vec::new();
            let mut left = Vec::new();
            for _ in 0..size * size {
                let l = if opaque { 0.0 } else { rng.unit() * 0.9 };
                let cover = 1.0 - l;
                acc.push([
                    rng.unit() * 255.0 * cover,
                    rng.unit() * 255.0 * cover,
                    rng.unit() * 255.0 * cover,
                ]);
                left.push(l);
            }
            IconLevel { size, acc, left }
        })
        .collect();
    Arc::new(Look {
        levels,
        fallback: false,
        tilted: false,
        top: 1.0,
        cover: 1.0,
        water: false,
        split: Vec::new(),
    })
}

/// A region whose columns have 0 to 3 layers of 5 looks; a few columns and one 16 x 16 block of
/// columns are missing.
fn region(rng: &mut Lcg, x: i32, z: i32) -> (RegionColumns, Vec<Arc<Look>>) {
    let looks: Vec<Arc<Look>> = (0..5).map(|i| look(rng, i % 2 == 0)).collect();
    let palette = (0..5)
        .map(|i| PaletteEntry {
            layer0: BlockState::new(format!("minecraft:test{i}"), vec![]),
            layer1: None,
            ctx: Context::default(),
            class: Class::Floor,
        })
        .collect();
    let mut counts = vec![0u8; REGION_COLUMNS];
    let mut missing = vec![false; REGION_COLUMNS];
    let mut layers = Vec::new();
    for i in 0..REGION_COLUMNS {
        let (cx, cz) = (i % 512, i / 512);
        if (cx / 16 + cz / 16) % 7 == 3 || rng.next().is_multiple_of(50) {
            missing[i] = true;
        } else {
            let n = (rng.next() % 4) as u8;
            counts[i] = n;
            for k in 0..n {
                layers.push(Layer {
                    palette: rng.next() % 5,
                    y: 70 - i32::from(k) * 3,
                });
            }
        }
    }
    let columns = RegionColumns::from_parts(
        RegionPos { x, z },
        palette,
        counts,
        missing,
        layers,
        vec![NO_BIOME; REGION_COLUMNS],
        Default::default(),
    )
    .expect("a valid region");
    (columns, looks)
}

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

/// A look for the shaded tests: `top` is the height of the icon's surface, `left` the share of
/// light each texel lets through, `water` marks water.
fn shaded_look(rng: &mut Lcg, top: f32, left: f32, water: bool) -> Arc<Look> {
    let levels = [16usize, 8, 4, 2, 1]
        .iter()
        .map(|&size| {
            let mut acc = Vec::new();
            let mut lefts = Vec::new();
            for _ in 0..size * size {
                // Dark texels too: their bytes sit near the ties of the sRGB rounding.
                let c = [rng.unit() * 40.0, rng.unit() * 255.0, rng.unit() * 255.0];
                acc.push(c.map(|v| v * (1.0 - left)));
                lefts.push(left);
            }
            IconLevel {
                size,
                acc,
                left: lefts,
            }
        })
        .collect();
    Arc::new(Look {
        levels,
        fallback: false,
        tilted: false,
        top,
        cover: if water { 0.6 } else { 1.0 },
        water,
        split: Vec::new(),
    })
}

/// The terrain height at a world column: steps of 1 and 2, a tower that crosses nothing but
/// casts a shadow over the border of regions (0, 0) and (1, 0), and a long wall on the border.
fn terrain(wx: i32, wz: i32) -> i32 {
    if (503..508).contains(&wx) && (98..103).contains(&wz) {
        return 80;
    }
    if (508..512).contains(&wx) && (110..112).contains(&wz) {
        return 72;
    }
    60 + (wx.div_euclid(5) + 2 * wz.div_euclid(7)).rem_euclid(4)
}

/// A region of the shaded tests: columns of terrain, with water of depth 1 to 10 on part of it
/// (a water layer over a floor), water with no layer under it, a few missing columns.
fn shaded_region(rng: &mut Lcg, x: i32, z: i32) -> (RegionColumns, Vec<Arc<Look>>) {
    let looks = vec![
        shaded_look(rng, 1.0, 0.0, false),
        shaded_look(rng, 0.5, 0.0, false),
        shaded_look(rng, 0.875, 0.5, true),
        shaded_look(rng, 0.0625, 0.0, false),
    ];
    let palette = (0..4)
        .map(|i| PaletteEntry {
            layer0: BlockState::new(format!("minecraft:shaded{i}"), vec![]),
            layer1: None,
            ctx: Context::default(),
            class: Class::Floor,
        })
        .collect();
    let mut counts = vec![0u8; REGION_COLUMNS];
    let mut missing = vec![false; REGION_COLUMNS];
    let mut layers = Vec::new();
    for i in 0..REGION_COLUMNS {
        let (wx, wz) = (x * 512 + (i % 512) as i32, z * 512 + (i / 512) as i32);
        if rng.next().is_multiple_of(400) {
            missing[i] = true;
            continue;
        }
        let h = terrain(wx, wz);
        let floor = (rng.next() % 2) * 3;
        if (wx.div_euclid(16) + wz.div_euclid(16)).rem_euclid(3) == 0 {
            // Water: depth cycles 1 to 10; some columns have no floor, so the water is the last layer.
            let depth = (wx + wz).rem_euclid(10) + 1;
            layers.push(Layer { palette: 2, y: h });
            if (wx / 3 + wz / 5).rem_euclid(7) != 0 {
                layers.push(Layer {
                    palette: floor,
                    y: h - depth,
                });
                counts[i] = 2;
            } else {
                counts[i] = 1;
            }
        } else {
            layers.push(Layer {
                palette: if (wx + wz).rem_euclid(11) == 0 {
                    1
                } else {
                    floor
                },
                y: h,
            });
            counts[i] = 1;
        }
    }
    let columns = RegionColumns::from_parts(
        RegionPos { x, z },
        palette,
        counts,
        missing,
        layers,
        vec![NO_BIOME; REGION_COLUMNS],
        Default::default(),
    )
    .expect("a valid region");
    (columns, looks)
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

fn sun(azimuth: f64, altitude: f64, water_depth: bool) -> map::ShadeOptions {
    map::ShadeOptions {
        sun: trace::sun_at_angles(azimuth, altitude),
        water_depth,
    }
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
}
