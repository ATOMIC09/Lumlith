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
