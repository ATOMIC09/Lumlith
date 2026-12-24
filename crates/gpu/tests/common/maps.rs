//! The synthetic regions, looks, heights and biomes of the GPU map tests.

#![allow(dead_code)]

use std::sync::Arc;

use blocks::Context;
use blocks::surface::TintColours;
use map::{Class, Layer, Look, NO_BIOME, PaletteEntry, REGION_COLUMNS, RegionColumns};
use trace::{Icon, IconLevel, IconTerm, SplitIcon, Vary};
use world::{BlockState, RegionPos};

pub fn open_gpu() -> Option<gpu::Gpu> {
    match gpu::Gpu::open(None) {
        Ok(g) => Some(g),
        Err(e) if e.contains("no graphics card") => {
            eprintln!("skipped: {e}");
            None
        }
        Err(e) => panic!("{e}"),
    }
}

/// A small deterministic generator.
pub struct Lcg(pub u64);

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
pub fn look(rng: &mut Lcg, opaque: bool) -> Arc<Look> {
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
pub fn region(rng: &mut Lcg, x: i32, z: i32) -> (RegionColumns, Vec<Arc<Look>>) {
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

/// A look for the shaded tests: `top` is the height of the icon's surface, `left` the share of
/// light each texel lets through, `water` marks water.
pub fn shaded_look(rng: &mut Lcg, top: f32, left: f32, water: bool) -> Arc<Look> {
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
pub fn terrain(wx: i32, wz: i32) -> i32 {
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
pub fn shaded_region(rng: &mut Lcg, x: i32, z: i32) -> (RegionColumns, Vec<Arc<Look>>) {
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

pub fn sun(azimuth: f64, altitude: f64, water_depth: bool) -> map::ShadeOptions {
    map::ShadeOptions {
        sun: trace::sun_at_angles(azimuth, altitude),
        water_depth: f32::from(u8::from(water_depth)),
    }
}

pub const SIZES: [usize; 5] = [16, 8, 4, 2, 1];

/// The colours of a biome id the test knows: 1, 2 and 4. Id 3 has none.
pub fn colours_of(id: u16) -> Option<TintColours> {
    let base = TintColours::default();
    match id {
        1 => Some(TintColours {
            grass: [0x91, 0xbd, 0x59],
            foliage: [0x77, 0xab, 0x2f],
            dry_foliage: [0xa0, 0x84, 0x3f],
            water: [0x3f, 0x76, 0xe4],
            water_coverage: 0.2,
            ..base
        }),
        2 => Some(TintColours {
            grass: [0x6a, 0x70, 0x39],
            foliage: [0x6a, 0x70, 0x39],
            dry_foliage: [0x80, 0x60, 0x20],
            water: [0x61, 0x7b, 0x64],
            water_coverage: 0.8,
            ..base
        }),
        4 => Some(TintColours {
            grass: [0xbf, 0xb7, 0x55],
            foliage: [0xae, 0xa4, 0x2a],
            dry_foliage: [0xc0, 0x44, 0x10],
            water: [0x32, 0xa5, 0x98],
            water_coverage: 0.5,
            ..base
        }),
        _ => None,
    }
}

/// The colours of a column with no biome around it.
pub fn default_colours() -> TintColours {
    TintColours::default()
}

pub fn to_gpu(c: &TintColours) -> gpu::BiomeColours {
    gpu::BiomeColours {
        grass: c.grass,
        foliage: c.foliage,
        dry_foliage: c.dry_foliage,
        water: c.water,
        water_coverage: c.water_coverage,
    }
}

/// Levels of random texels, `left` of the light let through.
pub fn levels(rng: &mut Lcg, left: f32, scale: f32) -> Vec<IconLevel> {
    SIZES
        .iter()
        .map(|&size| IconLevel {
            size,
            acc: (0..size * size)
                .map(|_| [0; 3].map(|_| rng.unit() * scale * (1.0 - left)))
                .collect(),
            left: vec![left; size * size],
        })
        .collect()
}

pub fn icon(levels: Vec<IconLevel>) -> Icon {
    Icon {
        levels,
        empty: false,
        floor: false,
        fallback: false,
        tilted: false,
        fine: false,
        top: 1.0,
        cover: 1.0,
    }
}

/// A term: per level, per texel, what the kind adds when white.
pub fn term(rng: &mut Lcg, kind: Vary, left: f32) -> IconTerm {
    IconTerm {
        kind,
        levels: SIZES
            .iter()
            .map(|&s| {
                (0..s * s)
                    .map(|_| [0; 3].map(|_| rng.unit() * 120.0 * (1.0 - left)))
                    .collect()
            })
            .collect(),
    }
}

/// A split look: one variant per coverage in `coverages` (none: a single variant) with `kinds`.
pub fn split_look(
    rng: &mut Lcg,
    (left, top): (f32, f32),
    kinds: &[Vary],
    coverages: &[Option<f32>],
    water: bool,
) -> Arc<Look> {
    let plain = levels(rng, left, 90.0);
    let split = coverages
        .iter()
        .map(|&coverage| SplitIcon {
            icon: icon(levels(rng, left, 90.0)),
            coverage,
            terms: kinds.iter().map(|&k| term(rng, k, left)).collect(),
        })
        .collect();
    Arc::new(Look {
        levels: plain,
        fallback: false,
        tilted: false,
        top,
        cover: 1.0 - left,
        water,
        split,
    })
}

/// A region of the tint tests: columns of terrain with grass, stone, leaves and water of depth 1
/// to 10, biomes from `biome`.
pub fn tinted_region(
    rng: &mut Lcg,
    x: i32,
    z: i32,
    biome: &dyn Fn(i32, i32) -> Option<u16>,
) -> (RegionColumns, Vec<Arc<Look>>) {
    let looks = vec![
        split_look(rng, (0.0, 1.0), &[], &[None], false),
        split_look(
            rng,
            (0.0, 1.0),
            &[Vary::Foliage, Vary::Grass],
            &[None],
            false,
        ),
        split_look(
            rng,
            (0.5, 0.875),
            &[Vary::Water],
            &[Some(0.25), Some(0.75)],
            true,
        ),
        split_look(
            rng,
            (0.3, 0.5),
            &[Vary::DryFoliage, Vary::Grass],
            &[None],
            false,
        ),
    ];
    let palette = (0..4)
        .map(|i| PaletteEntry {
            layer0: BlockState::new(format!("minecraft:tint{i}"), vec![]),
            layer1: None,
            ctx: Context::default(),
            class: Class::Floor,
        })
        .collect();
    let mut counts = vec![0u8; REGION_COLUMNS];
    let mut missing = vec![false; REGION_COLUMNS];
    let mut layers = Vec::new();
    let mut biomes = vec![NO_BIOME; REGION_COLUMNS];
    for i in 0..REGION_COLUMNS {
        let (wx, wz) = (x * 512 + (i % 512) as i32, z * 512 + (i / 512) as i32);
        biomes[i] = biome(wx, wz).unwrap_or(NO_BIOME);
        if rng.next().is_multiple_of(500) {
            missing[i] = true;
            continue;
        }
        let h = 60 + (wx.div_euclid(5) + 2 * wz.div_euclid(7)).rem_euclid(4);
        if (wx.div_euclid(16) + wz.div_euclid(16)).rem_euclid(3) == 0 {
            let depth = (wx + wz).rem_euclid(10) + 1;
            layers.push(Layer { palette: 2, y: h });
            layers.push(Layer {
                palette: rng.next() % 2,
                y: h - depth,
            });
            counts[i] = 2;
        } else {
            let pick = (wx + wz).rem_euclid(5) as u32;
            layers.push(Layer {
                palette: [1, 1, 0, 3, 1][pick as usize],
                y: h,
            });
            counts[i] = 1;
            if pick == 3 {
                layers.push(Layer {
                    palette: 1,
                    y: h - 1,
                });
                counts[i] = 2;
            }
        }
    }
    let columns = RegionColumns::from_parts(
        RegionPos { x, z },
        palette,
        counts,
        missing,
        layers,
        biomes,
        Default::default(),
    )
    .expect("a valid region");
    (columns, looks)
}
