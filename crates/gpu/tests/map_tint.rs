//! The GPU map with tints per column against the CPU canvas, on small synthetic regions: biomes
//! that meet inside a region and across a region border, a biome with no colours, columns with no
//! biome, and a water model with two coverage variants.

use std::collections::BTreeMap;
use std::sync::Arc;

use blocks::Context;
use blocks::surface::{ColumnTint, TintColours, blend_columns};
use map::{
    Canvas, Class, Empty, Layer, Look, NO_BIOME, PaletteEntry, REGION_COLUMNS, RegionColumns,
    TINT_SIDE,
};
use trace::{Icon, IconLevel, IconTerm, SplitIcon, Vary};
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

const SIZES: [usize; 5] = [16, 8, 4, 2, 1];

/// The regions of the test; the one at (0, 1) is absent.
const REGIONS: [(i32, i32); 3] = [(0, 0), (1, 0), (1, 1)];

/// The colours of a biome id the test knows: 1, 2 and 4. Id 3 has none.
fn colours_of(id: u16) -> Option<TintColours> {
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
fn default_colours() -> TintColours {
    TintColours::default()
}

fn to_gpu(c: &TintColours) -> gpu::BiomeColours {
    gpu::BiomeColours {
        grass: c.grass,
        foliage: c.foliage,
        dry_foliage: c.dry_foliage,
        water: c.water,
        water_coverage: c.water_coverage,
    }
}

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

/// A look with random texels at every level, `left` of the light let through.
fn levels(rng: &mut Lcg, left: f32, scale: f32) -> Vec<IconLevel> {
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

fn icon(levels: Vec<IconLevel>) -> Icon {
    Icon {
        levels,
        empty: false,
        floor: false,
        fallback: false,
        tilted: false,
        top: 1.0,
        cover: 1.0,
    }
}

/// A term: per level, per texel, what the kind adds when white.
fn term(rng: &mut Lcg, kind: Vary, left: f32) -> IconTerm {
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
fn split_look(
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

/// A region: columns of terrain with grass, stone, leaves and water of depth 1 to 10, biomes from
/// [`biome_at`].
fn region(rng: &mut Lcg, x: i32, z: i32) -> (RegionColumns, Vec<Arc<Look>>) {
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
        biomes[i] = biome_at(wx, wz).unwrap_or(NO_BIOME);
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
        .map(|&(x, z)| region(&mut rng, x, z))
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
