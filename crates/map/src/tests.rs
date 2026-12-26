//! Tests with a hand-made world and hand-made models.

use std::collections::{BTreeMap, HashMap};

use blocks::atlas::AtlasBuilder;
use blocks::surface::TintColours;
use blocks::{
    Context, Face, Family, Material, Medium, Model, ModelFace, ModelId, Opacity, Registry, Shape,
    cross, model_of,
};
use scene::{CellModel, CellModels, CellRules};
use world::{
    Biomes, BlockState, Bounds, Chunk, ChunkPos, Dimension, Section, SectionLayer, WorldError,
    WorldSource,
};

use crate::{
    Class, ClassTable, MapModels, REGION_BLOCKS, REGION_COLUMNS, RegionCache, RegionColumns,
    scan_region, with_threads,
};

/// A world of blocks put by name at (x, y, z, layer), all in chunk (0, 0) of the overworld.
#[derive(Default)]
struct Blocks(HashMap<(i32, i32, i32, usize), &'static str>);

impl Blocks {
    fn put(&mut self, x: i32, y: i32, z: i32, name: &'static str) {
        self.0.insert((x, y, z, 0), name);
    }

    fn put1(&mut self, x: i32, y: i32, z: i32, name: &'static str) {
        self.0.insert((x, y, z, 1), name);
    }
}

fn state(name: &str) -> BlockState {
    BlockState::new(format!("minecraft:{name}"), vec![])
}

impl WorldSource for Blocks {
    fn dimensions(&self) -> Vec<Dimension> {
        vec![Dimension::Overworld]
    }

    fn chunks(&self, _: Dimension) -> Result<Vec<ChunkPos>, WorldError> {
        Ok(vec![ChunkPos { x: 0, z: 0 }])
    }

    fn read_chunk(&self, _: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError> {
        if pos != (ChunkPos { x: 0, z: 0 }) {
            return Ok(None);
        }
        // Two sections, y 0 to 31.
        let sections = (0..2)
            .map(|sy| {
                let layers = (0..2)
                    .filter_map(|layer| {
                        let mut palette = vec![state("air")];
                        let mut indices = vec![0u16; 4096];
                        for (&(x, y, z, l), name) in &self.0 {
                            if l != layer || y / 16 != sy {
                                continue;
                            }
                            let s = state(name);
                            let p = palette.iter().position(|q| *q == s).unwrap_or_else(|| {
                                palette.push(s);
                                palette.len() - 1
                            });
                            indices[(((y % 16) << 8) | (z << 4) | x) as usize] = p as u16;
                        }
                        (palette.len() > 1).then_some(SectionLayer { palette, indices })
                    })
                    .collect();
                Section {
                    y: sy as i8,
                    layers,
                }
            })
            .collect();
        Ok(Some(Chunk {
            pos,
            dimension: Dimension::Overworld,
            sections,
            biomes: Biomes {
                palette: vec!["minecraft:plains".into()],
                columns: vec![0; 256],
            },
        }))
    }

    fn bounds(&self, _: Dimension) -> Result<Option<Bounds>, WorldError> {
        Ok(None)
    }
}

struct NoContext;

impl CellRules for NoContext {
    fn needs_context(&self, _: &BlockState) -> bool {
        false
    }

    fn context<'a>(
        &self,
        _: [i32; 3],
        _: &BlockState,
        _: Option<&BlockState>,
        _: &dyn Fn(i32, i32, i32) -> scene::Cell<'a>,
    ) -> Context {
        Context::NONE
    }
}

/// Stone and grass are floors, water and glass are see-through cubes, the plant is a cross.
struct TestModels {
    registry: Registry,
    rules: NoContext,
    biomes: Option<HeightBiomes>,
}

impl TestModels {
    fn new() -> TestModels {
        TestModels {
            registry: Registry::new(),
            rules: NoContext,
            biomes: None,
        }
    }
}

/// Biomes where the id of a cell is its height, in the chunks 0 to 15 only.
struct HeightBiomes;

struct HeightGrid;

impl crate::BiomeGrid for HeightGrid {
    fn id_at(&self, _x: usize, y: i32, _z: usize) -> Option<i32> {
        Some(y)
    }
}

impl crate::BiomeSource for HeightBiomes {
    fn chunk_biomes(
        &self,
        _dim: Dimension,
        pos: ChunkPos,
    ) -> Result<Option<Box<dyn crate::BiomeGrid>>, WorldError> {
        Ok((0..16).contains(&pos.x).then(|| Box::new(HeightGrid) as _))
    }
}

fn build(s: &BlockState) -> (Family, Model) {
    let face = |image: &str| ModelFace::new(image);
    let cube = |image: &str, material: Material| {
        (
            Family::Cube,
            Model::cube(Face::ALL.map(|_| face(image)), material),
        )
    };
    match s.name.as_str() {
        "minecraft:stone" | "minecraft:grass" => cube("solid", Material::plain(Opacity::Opaque)),
        "minecraft:water" => cube(
            "clear",
            Material {
                medium: Medium::Water,
                ..Material::plain(Opacity::Blend)
            },
        ),
        "minecraft:glass" => cube("clear", Material::plain(Opacity::Blend)),
        // Its image is in no atlas, as for a block the game has no files for.
        "minecraft:gone" => cube("nothing", Material::plain(Opacity::Opaque)),
        // A strand half a pixel wide along x, between the texel centres.
        "minecraft:strand" => {
            let corners = [
                [0.0, 3.5, 7.75],
                [16.0, 3.5, 7.75],
                [16.0, 3.5, 8.25],
                [0.0, 3.5, 8.25],
            ];
            let face = face("solid");
            (
                Family::FlatCover,
                model_of(
                    [Shape::Quad { corners, face }],
                    Material::plain(Opacity::Cutout),
                ),
            )
        }
        "minecraft:plant" => (
            Family::CrossPlant,
            model_of(
                cross(16.0, &face("solid")),
                Material::plain(Opacity::Cutout),
            ),
        ),
        other => panic!("no model for {other}"),
    }
}

impl CellModels for TestModels {
    fn rules(&self) -> &dyn CellRules {
        &self.rules
    }

    fn model(&mut self, l0: &BlockState, l1: Option<&BlockState>, ctx: Context) -> CellModel {
        let id = self.registry.cell_in(l0, l1, ctx, |s, _| build(s));
        CellModel {
            id,
            fallback: false,
        }
    }
}

impl MapModels for TestModels {
    fn registry(&self) -> &Registry {
        &self.registry
    }

    fn biome_source(&self) -> Option<&dyn crate::BiomeSource> {
        self.biomes.as_ref().map(|b| b as _)
    }

    fn icons(&mut self, models: &[ModelId]) -> Vec<trace::Icon> {
        let mut b = AtlasBuilder::new();
        b.add("solid", 16, 16, [10u8, 200, 30, 255].repeat(256))
            .unwrap();
        // Half transparent, so that a cube of it is not a floor.
        b.add("clear", 16, 16, [10u8, 30, 200, 128].repeat(256))
            .unwrap();
        let atlas = b.build(4);
        models
            .iter()
            .map(|&m| trace::make_icon(&self.registry, &atlas, &TintColours::default(), m))
            .collect()
    }
}

fn scan(world: &Blocks) -> (RegionColumns, ClassTable) {
    let mut models = TestModels::new();
    let mut table = ClassTable::new();
    let r = scan_region(
        world,
        Dimension::Overworld,
        crate::ScanStart::Top,
        0,
        0,
        &mut models,
        &mut table,
    )
    .unwrap();
    (r, table)
}

/// The (name, y) pairs of the column (x, z).
fn names(r: &RegionColumns, x: usize, z: usize) -> Vec<(String, i32)> {
    r.column(x, z)
        .iter()
        .map(|l| {
            let e = &r.palette[l.palette as usize];
            (
                e.layer0.name.trim_start_matches("minecraft:").to_string(),
                l.y,
            )
        })
        .collect()
}

fn pairs(v: &[(&str, i32)]) -> Vec<(String, i32)> {
    v.iter().map(|(n, y)| (n.to_string(), *y)).collect()
}

#[test]
fn a_floor_under_air() {
    let mut w = Blocks::default();
    w.put(1, 5, 1, "stone");
    let (r, _) = scan(&w);
    assert_eq!(names(&r, 1, 1), pairs(&[("stone", 5)]));
    assert_eq!(r.palette[0].class, Class::Floor);
    // The other columns of the chunk have nothing: bottomless. The rest has no chunk.
    assert_eq!(r.counts[0], 0);
    assert!(!r.is_missing(0, 0) && r.is_missing(16, 0) && r.is_missing(0, 16));
    assert_eq!(r.stats.columns, 256);
    assert_eq!(r.stats.chunks, 1);
    assert_eq!(r.stats.layer_counts, [255, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(r.stats.bottomless, 255);
}

#[test]
fn water_over_a_floor_skips_the_water_below() {
    let mut w = Blocks::default();
    for y in 8..=10 {
        w.put(2, y, 2, if y == 8 { "stone" } else { "water" });
    }
    let (r, _) = scan(&w);
    assert_eq!(names(&r, 2, 2), pairs(&[("water", 10), ("stone", 8)]));
}

#[test]
fn glass_under_glass_is_skipped() {
    let mut w = Blocks::default();
    w.put(2, 5, 2, "stone");
    w.put(2, 6, 2, "glass");
    w.put(2, 7, 2, "glass");
    w.put(2, 8, 2, "glass");
    let (r, _) = scan(&w);
    assert_eq!(names(&r, 2, 2), pairs(&[("glass", 8), ("stone", 5)]));
}

#[test]
fn a_plant_on_a_floor_is_kept() {
    let mut w = Blocks::default();
    w.put(3, 5, 3, "stone");
    w.put(3, 6, 3, "plant");
    let (r, _) = scan(&w);
    assert_eq!(names(&r, 3, 3), pairs(&[("plant", 6), ("stone", 5)]));
    assert_eq!(
        r.palette
            .iter()
            .filter(|e| e.class == Class::Tilted)
            .count(),
        1
    );
    assert_eq!((r.stats.tilted_kept, r.stats.tilted_dropped), (1, 0));
}

#[test]
fn a_plant_over_air_over_a_floor_is_dropped() {
    let mut w = Blocks::default();
    w.put(4, 5, 4, "stone");
    w.put(4, 7, 4, "plant");
    let (r, _) = scan(&w);
    assert_eq!(names(&r, 4, 4), pairs(&[("stone", 5)]));
    assert_eq!((r.stats.tilted_kept, r.stats.tilted_dropped), (0, 1));
}

#[test]
fn a_thin_strand_over_air_is_kept_but_is_not_ground() {
    let mut w = Blocks::default();
    w.put(4, 5, 4, "stone");
    w.put(4, 9, 4, "strand");
    let (r, table) = scan(&w);
    assert_eq!(names(&r, 4, 4), pairs(&[("strand", 9), ("stone", 5)]));
    let at = r.column(4, 4)[0].palette as usize;
    assert_eq!(r.palette[at].class, Class::Partial);
    // It throws no shade: the column is as high as the stone.
    let mut models = TestModels::new();
    let mut table = table;
    let looks = crate::palette_looks(
        &mut table,
        &mut models,
        &r.palette,
        &mut crate::ScanStats::default(),
    )
    .unwrap();
    assert!(looks[at].tilted);
    assert_eq!(crate::column_height(&r, &looks, 4, 4), 6.0);
}

#[test]
fn a_plant_under_water_with_water_in_layer_1_is_kept_alone() {
    let mut w = Blocks::default();
    w.put(5, 5, 5, "stone");
    w.put(5, 6, 5, "plant");
    w.put1(5, 6, 5, "water");
    w.put(5, 7, 5, "water");
    let (r, _) = scan(&w);
    assert_eq!(
        names(&r, 5, 5),
        pairs(&[("water", 7), ("plant", 6), ("stone", 5)])
    );
    // The plant's layer 1 was dropped.
    let plant = r.column(5, 5)[1];
    assert!(r.palette[plant.palette as usize].layer1.is_none());
}

#[test]
fn eight_partial_layers_and_the_floor_cap_a_column() {
    let mut w = Blocks::default();
    w.put(6, 5, 6, "stone");
    // Water, with a gap of air above each cell, so that none is skipped: 10 partial cells.
    let ys: Vec<i32> = (0..10).map(|i| 8 + 2 * i).collect();
    for &y in &ys {
        w.put(6, y, 6, "water");
    }
    let (r, _) = scan(&w);
    let mut want: Vec<(String, i32)> = ys
        .iter()
        .rev()
        .take(8)
        .map(|&y| ("water".to_string(), y))
        .collect();
    want.push(("stone".to_string(), 5));
    assert_eq!(names(&r, 6, 6), want);
    assert_eq!(r.stats.capped, 1);
    assert_eq!(r.stats.layer_counts[9], 1);
}

#[test]
fn the_bytes_do_not_depend_on_the_threads() {
    let mut w = Blocks::default();
    for x in 0..16 {
        for z in 0..16 {
            w.put(x, 5, z, if (x + z) % 3 == 0 { "stone" } else { "grass" });
            w.put(x, 6, z, ["water", "plant", "glass"][((x * z) % 3) as usize]);
        }
    }
    let one = with_threads(Some(1), || scan(&w).0).unwrap();
    let four = with_threads(Some(4), || scan(&w).0).unwrap();
    assert_eq!(one.checksum(), four.checksum());
    assert_eq!(one.palette, four.palette);
    assert_eq!(one.counts, four.counts);
    assert_eq!(one.layers, four.layers);
    assert!(one.stats.rounds >= 2);
}

/// A region with water over plants, grass, stone and missing chunks.
fn sample_region() -> RegionColumns {
    let mut w = Blocks::default();
    for x in 0..16 {
        for z in 0..16 {
            w.put(
                x,
                5 + (x + z) % 4,
                z,
                if (x + z) % 3 == 0 { "stone" } else { "grass" },
            );
            w.put(
                x,
                12,
                z,
                ["water", "plant", "glass"][((x * z) % 3) as usize],
            );
        }
    }
    w.put1(2, 12, 2, "water");
    scan(&w).0
}

#[test]
fn a_region_is_written_and_read_back() {
    let r = sample_region();
    let bytes = crate::encode(&r, b"stamp", crate::ScanStart::Top);
    let back = crate::decode(&bytes, b"stamp", crate::ScanStart::Top).unwrap();
    assert_eq!(back.checksum(), r.checksum());
    assert_eq!(back.palette, r.palette);
    assert_eq!(back.counts, r.counts);
    assert_eq!(back.missing, r.missing);
    assert_eq!(back.layers, r.layers);
    assert_eq!(back.column(2, 2), r.column(2, 2));
    assert!(back.is_missing(100, 100));
}

#[test]
fn properties_and_negative_heights_survive() {
    use crate::{Layer, PaletteEntry};
    use world::PropValue;
    let palette = vec![PaletteEntry {
        layer0: BlockState::new(
            "minecraft:test",
            vec![
                ("a".to_string(), PropValue::Bool(true)),
                ("b".to_string(), PropValue::Int(-3)),
                ("c".to_string(), PropValue::Str("north".to_string())),
            ],
        ),
        layer1: Some(state("water")),
        ctx: Context {
            layer0: 7,
            layer1: u32::MAX,
        },
        class: Class::Partial,
    }];
    let mut counts = vec![0u8; crate::REGION_COLUMNS];
    counts[5] = 2;
    let layers = vec![Layer { palette: 0, y: -60 }, Layer { palette: 0, y: -64 }];
    let r = RegionColumns::from_parts(
        world::RegionPos { x: -3, z: 4 },
        palette,
        counts,
        vec![false; crate::REGION_COLUMNS],
        layers,
        vec![crate::NO_BIOME; crate::REGION_COLUMNS],
        Default::default(),
    )
    .unwrap();
    let back = crate::decode(
        &crate::encode(&r, b"", crate::ScanStart::Top),
        b"",
        crate::ScanStart::Top,
    )
    .unwrap();
    assert_eq!(back.checksum(), r.checksum());
    assert_eq!(back.region, r.region);
    assert_eq!(back.palette, r.palette);
}

#[test]
fn the_reader_refuses_what_does_not_fit() {
    let r = sample_region();
    let bytes = crate::encode(&r, b"stamp", crate::ScanStart::Top);
    assert!(crate::decode(&bytes, b"other", crate::ScanStart::Top).is_err());
    let mut bad = bytes.clone();
    bad[6] ^= 1; // the version
    assert!(crate::decode(&bad, b"stamp", crate::ScanStart::Top).is_err());
    let mut bad = bytes.clone();
    bad[0] = b'X'; // the magic
    assert!(crate::decode(&bad, b"stamp", crate::ScanStart::Top).is_err());
    for at in [bytes.len() - 1, bytes.len() / 2, bytes.len() - 20] {
        let mut bad = bytes.clone();
        bad[at] ^= 0x10;
        assert!(
            crate::decode(&bad, b"stamp", crate::ScanStart::Top).is_err(),
            "byte {at}"
        );
    }
    assert!(crate::decode(&bytes[..bytes.len() - 1], b"stamp", crate::ScanStart::Top).is_err());
}

#[test]
fn two_writes_give_the_same_bytes() {
    let a = crate::encode(&sample_region(), b"stamp", crate::ScanStart::Top);
    let b = crate::encode(&sample_region(), b"stamp", crate::ScanStart::Top);
    assert_eq!(a, b);
}

#[test]
fn a_file_with_another_stamp_is_scanned_again() {
    let dir = std::env::temp_dir().join(format!("lumlith-cache-test-{}", std::process::id()));
    let r = sample_region();
    let cache = crate::RegionCache::new(&dir, b"one".to_vec(), crate::ScanStart::Top);
    cache.store(Dimension::Overworld, &r).unwrap();
    assert!(cache.load(Dimension::Overworld, r.region).is_some());
    let other = crate::RegionCache::new(&dir, b"two".to_vec(), crate::ScanStart::Top);
    assert!(other.load(Dimension::Overworld, r.region).is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_column_is_its_layers_over_the_sky() {
    let mut w = Blocks::default();
    w.put(1, 5, 1, "stone");
    let (r, mut table) = scan(&w);
    let mut models = TestModels::new();
    let tops =
        crate::palette_tops(&mut table, &mut models, &r.palette, &mut Default::default()).unwrap();
    // A floor covers all: its own colour. A column of a missing chunk is black.
    assert_eq!(crate::column_colour(&r, &tops, 1, 1), tops_colour(&tops[0]));
    assert_eq!(crate::column_colour(&r, &tops, 100, 100), [0, 0, 0]);
    // A chunk without blocks shows the sky.
    assert_eq!(crate::column_colour(&r, &tops, 3, 3), trace::SKY);
}

fn tops_colour(t: &crate::Top) -> [u8; 3] {
    t.0.map(|c| c.round() as u8)
}

#[test]
fn a_partial_layer_over_a_floor_is_drawn_texel_by_texel() {
    let mut w = Blocks::default();
    w.put(2, 5, 2, "stone");
    w.put(2, 6, 2, "glass");
    let (r, mut table) = scan(&w);
    let mut models = TestModels::new();
    let looks =
        crate::palette_looks(&mut table, &mut models, &r.palette, &mut Default::default()).unwrap();
    let tops =
        crate::palette_tops(&mut table, &mut models, &r.palette, &mut Default::default()).unwrap();
    // The look of the layers, top (glass) first.
    let layers: Vec<_> = r
        .column(2, 2)
        .iter()
        .map(|l| &looks[l.palette as usize])
        .collect();
    assert_eq!(layers.len(), 2);
    let mut out = [[0u8; 3]; 256];
    crate::column_texels(&r, &looks, (2, 2, 16), None, &mut out);
    for (t, px) in out.iter().enumerate() {
        let (mut acc, mut left) = ([0f32; 3], 1f32);
        for look in &layers {
            let level = &look.levels[0];
            assert_eq!(level.size, 16);
            for (a, v) in acc.iter_mut().zip(level.acc[t]) {
                *a += left * v;
            }
            left *= level.left[t];
        }
        for (a, s) in acc.iter_mut().zip(trace::SKY) {
            *a += left * f32::from(s);
        }
        assert_eq!(*px, acc.map(|c| c.round() as u8), "texel {t}");
    }
    // One texel per block equals the column colour.
    crate::column_texels(&r, &looks, (2, 2, 1), None, &mut out);
    assert_eq!(out[0], crate::column_colour(&r, &tops, 2, 2));
    // A missing chunk is black.
    crate::column_texels(&r, &looks, (100, 100, 4), None, &mut out);
    assert!(out[..16].iter().all(|p| *p == [0, 0, 0]));
}

/// A unit vector towards a sun at compass `azimuth` and `altitude` (degrees).
fn sun(azimuth: f64, altitude: f64) -> [f64; 3] {
    trace::sun_at_angles(azimuth, altitude)
}

/// A grid of 100 x 100 columns at height 10 with its north-west corner at (0, 0).
fn flat_grid() -> crate::HeightGrid {
    let mut g = crate::HeightGrid::new(0, 0, 100, 100);
    for z in 0..100 {
        for x in 0..100 {
            g.set(x, z, 10.0);
        }
    }
    g
}

#[test]
fn flat_ground_has_factor_one_and_no_shadow() {
    let g = flat_grid();
    for (az, alt) in [(315.0, 55.0), (90.0, 20.0), (0.0, 90.0)] {
        assert_eq!(g.factor(sun(az, alt), 50.5, 50.5), 1.0);
    }
    // A column without height is left alone.
    assert_eq!(g.factor(sun(315.0, 55.0), 500.5, 50.5), 1.0);
}

#[test]
fn a_wall_casts_a_shadow_away_from_the_sun() {
    let mut g = flat_grid();
    for z in 0..100 {
        g.set(50, z, 14.0);
    }
    // The sun is in the west at 45 degrees: the shadow falls to the east, 4 blocks long.
    let s = sun(270.0, 45.0);
    for x in [51.5, 52.5, 53.5] {
        assert_eq!(g.factor(s, x, 40.5), 0.55, "x {x}");
    }
    for x in [54.5, 60.5, 48.5, 20.5] {
        assert_eq!(g.factor(s, x, 40.5), 1.0, "x {x}");
    }
    // The sun in the east: the shadow falls to the west.
    let s = sun(90.0, 45.0);
    for x in [46.5, 48.5, 49.5] {
        assert_eq!(g.factor(s, x, 40.5), 0.55, "x {x}");
    }
    assert_eq!(g.factor(s, 45.5, 40.5), 1.0);
    assert_eq!(g.factor(s, 52.5, 40.5), 1.0);
}

#[test]
fn a_slope_toward_the_sun_is_lighter() {
    let mut g = crate::HeightGrid::new(0, 0, 10, 10);
    // Rising to the east by half a block per column.
    for z in 0..10 {
        for x in 0..10 {
            g.set(x, z, 10.0 + x as f32 * 0.5);
        }
    }
    // The slope faces west, away from an eastern sun; and toward a western one.
    let east = g.factor(sun(90.0, 55.0), 5.5, 5.5);
    let west = g.factor(sun(270.0, 55.0), 5.5, 5.5);
    assert!(west > 1.0 && east < 1.0, "{west} {east}");
    assert!((0.75..=1.25).contains(&east) && (0.75..=1.25).contains(&west));
}

#[test]
fn a_shadow_crosses_a_region_border() {
    use std::collections::BTreeMap;
    let flat = vec![10.0f32; crate::REGION_COLUMNS];
    let mut wall = flat.clone();
    // The east region's first column is a wall, 4 blocks higher.
    for z in 0..crate::REGION_BLOCKS {
        wall[z * crate::REGION_BLOCKS] = 14.0;
    }
    let at = |x, z| world::RegionPos { x, z };
    let mut heights = BTreeMap::new();
    heights.insert(at(0, 0), flat.clone());
    let alone = crate::HeightGrid::around(at(0, 0), &heights);
    heights.insert(at(1, 0), wall);
    let grid = crate::HeightGrid::around(at(0, 0), &heights);
    // The sun is in the east, at 45 degrees.
    let s = sun(90.0, 45.0);
    assert_eq!(alone.factor(s, 511.5, 100.5), 1.0);
    for x in [511.5, 510.5, 509.5] {
        assert_eq!(grid.factor(s, x, 100.5), 0.55, "x {x}");
    }
    assert_eq!(grid.factor(s, 100.5, 100.5), 1.0);
    // The neighbours across the north border are read too.
    heights.insert(at(0, -1), vec![10.0; crate::REGION_COLUMNS]);
    let grid = crate::HeightGrid::around(at(0, 0), &heights);
    assert_eq!(grid.get(10, -1), 10.0);
    assert!(!crate::has_height(grid.get(10, -40)));
}

#[test]
fn water_depth_one_is_unchanged_and_eight_is_darker() {
    let (acc, left) = ([40.0f32, 50.0, 90.0], 0.5f32);
    assert_eq!(crate::water_texel(acc, left, 1), (acc, left));
    let (deep, deep_left) = crate::water_texel(acc, left, 8);
    // Over a white background the deep water gives less light.
    let over = |a: [f32; 3], l: f32| a.map(|c| c + l * 255.0);
    for (d, s) in over(deep, deep_left).into_iter().zip(over(acc, left)) {
        assert!(d < s, "{d} {s}");
    }
    assert!((crate::water_colour_factor(8) - 0.55).abs() < 1e-6);
    assert_eq!(crate::water_colour_factor(1), 1.0);
    // Opaque water keeps its alpha and is only darker.
    let (c, l) = crate::water_texel([100.0; 3], 0.0, 8);
    assert_eq!(l, 0.0);
    assert!((c[0] - 55.0).abs() < 1e-3);
}

/// Draws chunk (0, 0): a stone floor at y 5 and a stone pillar up to y 9 at (8, 8).
fn shaded_draw(shade: Option<crate::ShadeOptions>) -> Vec<u8> {
    pillar_draw(shade, 1)
}

/// [`shaded_draw`] at `pixels_per_block`.
fn pillar_draw(shade: Option<crate::ShadeOptions>, pixels_per_block: usize) -> Vec<u8> {
    let mut w = Blocks::default();
    for z in 0..16 {
        for x in 0..16 {
            w.put(x, 5, z, "stone");
        }
    }
    for y in 6..=9 {
        w.put(8, y, 8, "stone");
    }
    let request = crate::FlatRequest {
        dim: Dimension::Overworld,
        area: [0, 0, 16, 16],
        blocks_per_pixel: 1,
        pixels_per_block,
        shade,
        biome_colours: false,
        column_tints: false,
        start: crate::ScanStart::Top,
        empty: crate::Empty::Sky,
    };
    let mut models = TestModels::new();
    crate::draw_flat(&w, &request, &mut models, None)
        .unwrap()
        .rgb
}

#[test]
fn closer_than_the_textures_is_the_16_pixel_picture_enlarged() {
    let shade = crate::ShadeOptions {
        sun: sun(270.0, 45.0),
        water_depth: 1.0,
    };
    for shade in [None, Some(shade)] {
        let base = pillar_draw(shade, 16);
        let (rows, _) = base.as_chunks::<{ 16 * 16 * 3 }>();
        assert_eq!(rows.len(), 16 * 16);
        for each in [2, 4, 8, 16] {
            let mut want = Vec::new();
            for row in rows {
                let wide: Vec<u8> = row
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .flat_map(|px| px.repeat(each))
                    .collect();
                want.extend(wide.repeat(each));
            }
            let got = pillar_draw(shade, 16 * each);
            assert!(got == want, "{each} times, shaded {}", shade.is_some());
        }
    }
}

#[test]
fn a_shaded_map_darkens_the_shadow_only() {
    let plain = shaded_draw(None);
    let shaded = shaded_draw(Some(crate::ShadeOptions {
        sun: sun(270.0, 45.0),
        water_depth: 1.0,
    }));
    let px = |img: &[u8], x: usize, z: usize| img[(z * 16 + x) * 3..(z * 16 + x) * 3 + 3].to_vec();
    // The pillar is 4 blocks above the floor: its shadow covers x 9 to 11 of its row.
    for x in [9, 10, 11] {
        assert!(px(&shaded, x, 8)[1] < px(&plain, x, 8)[1], "x {x}");
    }
    for (x, z) in [(12, 8), (7, 8), (11, 6), (0, 0), (15, 15)] {
        assert_eq!(px(&shaded, x, z), px(&plain, x, z), "({x}, {z})");
    }
}

#[test]
fn a_column_has_the_biome_of_its_highest_cell() {
    let mut w = Blocks::default();
    w.put(1, 5, 1, "stone");
    w.put(2, 5, 1, "stone");
    w.put(2, 9, 1, "plant");
    let mut models = TestModels::new();
    models.biomes = Some(HeightBiomes);
    let mut table = ClassTable::new();
    let r = scan_region(
        &w,
        Dimension::Overworld,
        crate::ScanStart::Top,
        0,
        0,
        &mut models,
        &mut table,
    )
    .unwrap();
    assert_eq!(r.biome(1, 1), Some(5));
    assert_eq!(r.biome(2, 1), Some(9));
    // No cell at all, and a chunk without biomes: none.
    assert_eq!(r.biome(3, 3), None);
    // Without a source every column has none.
    let (plain, _) = scan(&w);
    assert_eq!(plain.biome(1, 1), None);
    // The cache keeps it, and the checksum sees it.
    let back = crate::decode(
        &crate::encode(&r, b"s", crate::ScanStart::Top),
        b"s",
        crate::ScanStart::Top,
    )
    .unwrap();
    assert_eq!(back.biomes, r.biomes);
    assert_eq!(back.checksum(), r.checksum());
    assert_ne!(plain.checksum(), r.checksum());
}

/// Column (1, 1): a roof at y 20 over a floor at y 5. Column (2, 2): solid from y 0 to 31.
fn roofed() -> Blocks {
    let mut w = Blocks::default();
    w.put(1, 20, 1, "stone");
    w.put(1, 5, 1, "stone");
    for y in 0..32 {
        w.put(2, y, 2, "stone");
    }
    w
}

fn scan_from(w: &Blocks, start: crate::ScanStart) -> RegionColumns {
    let mut models = TestModels::new();
    let mut table = ClassTable::new();
    scan_region(
        w,
        Dimension::Overworld,
        start,
        0,
        0,
        &mut models,
        &mut table,
    )
    .unwrap()
}

#[test]
fn under_a_roof_the_floor_shows() {
    let w = roofed();
    let top = scan_from(&w, crate::ScanStart::Top);
    assert_eq!(names(&top, 1, 1), vec![("stone".to_string(), 20)]);
    let under = scan_from(&w, crate::ScanStart::UnderRoof);
    assert_eq!(names(&under, 1, 1), vec![("stone".to_string(), 5)]);
    // Solid to the bottom: no air below a block, so the column is empty.
    assert!(under.column(2, 2).is_empty());
    assert_eq!(names(&top, 2, 2), vec![("stone".to_string(), 31)]);
}

#[test]
fn a_cut_skips_what_is_above_it() {
    let w = roofed();
    let cut = scan_from(&w, crate::ScanStart::Cut(10));
    assert_eq!(names(&cut, 1, 1), vec![("stone".to_string(), 5)]);
    assert_eq!(names(&cut, 2, 2), vec![("stone".to_string(), 10)]);
    // The cell at the cut is kept.
    let at = scan_from(&w, crate::ScanStart::Cut(20));
    assert_eq!(names(&at, 1, 1), vec![("stone".to_string(), 20)]);
}

#[test]
fn the_cache_refuses_a_file_of_another_start_rule() {
    use crate::ScanStart::{Cut, Top, UnderRoof};
    let r = sample_region();
    let bytes = crate::encode(&r, b"s", UnderRoof);
    assert!(crate::decode(&bytes, b"s", UnderRoof).is_ok());
    assert!(crate::decode(&bytes, b"s", Top).is_err());
    let cut = crate::encode(&r, b"s", Cut(60));
    assert!(crate::decode(&cut, b"s", Cut(60)).is_ok());
    assert!(crate::decode(&cut, b"s", Cut(61)).is_err());
    // A cut has a folder of its own.
    let c = crate::RegionCache::new("x", b"s".to_vec(), Cut(60));
    let t = crate::RegionCache::new("x", b"s".to_vec(), Top);
    let region = world::RegionPos { x: 0, z: 0 };
    assert_ne!(
        c.path(Dimension::Nether, region),
        t.path(Dimension::Nether, region)
    );
    assert!(
        c.path(Dimension::Nether, region)
            .to_string_lossy()
            .contains("nether-top60")
    );
}

/// Draws area `[0, 0, 32, 16]` at `n` blocks per pixel: chunk (0, 0) has a stone floor at y 5
/// where `floor(x)` says so; chunk (1, 0) is missing. Returns the image and its alpha.
fn empty_draw(
    mode: crate::Empty,
    n: usize,
    floor: impl Fn(i32) -> bool,
) -> (Vec<u8>, Vec<u8>, u64, usize) {
    let mut w = Blocks::default();
    for z in 0..16 {
        for x in (0..16).filter(|&x| floor(x)) {
            w.put(x, 5, z, "stone");
        }
    }
    let request = crate::FlatRequest {
        dim: Dimension::Overworld,
        area: [0, 0, 32, 16],
        blocks_per_pixel: n,
        pixels_per_block: 1,
        shade: None,
        biome_colours: false,
        column_tints: false,
        start: crate::ScanStart::Top,
        empty: mode,
    };
    let mut models = TestModels::new();
    let m = crate::draw_flat(&w, &request, &mut models, None).unwrap();
    (m.rgb, m.alpha, m.empty_columns, m.width)
}

#[test]
fn empty_columns_take_the_empty_colour() {
    let floor = |x: i32| x < 8;
    let px = |img: &[u8], w: usize, x: usize, z: usize| {
        img[(z * w + x) * 3..(z * w + x) * 3 + 3].to_vec()
    };
    let (sky, _, _, w) = empty_draw(crate::Empty::Sky, 1, floor);
    assert_eq!(px(&sky, w, 10, 3), trace::SKY.to_vec());
    assert_eq!(px(&sky, w, 20, 3), vec![0, 0, 0]);
    for (mode, rgb) in [
        (crate::Empty::Black, [0u8; 3]),
        (crate::Empty::Grey, [64; 3]),
        (crate::Empty::Transparent, [0; 3]),
    ] {
        let (img, alpha, count, w) = empty_draw(mode, 1, floor);
        // Empty inside a chunk, and a missing chunk.
        assert_eq!(px(&img, w, 10, 3), rgb.to_vec());
        assert_eq!(px(&img, w, 20, 3), rgb.to_vec());
        // A column with layers is as in the sky mode.
        assert_eq!(px(&img, w, 2, 3), px(&sky, w, 2, 3));
        assert_eq!(count, 24 * 16);
        if mode == crate::Empty::Transparent {
            assert_eq!(alpha.len(), 32 * 16);
            assert_eq!(alpha[3 * w + 2], 255);
            assert_eq!(alpha[3 * w + 10], 0);
            assert_eq!(alpha[3 * w + 20], 0);
        } else {
            assert!(alpha.is_empty());
        }
    }
}

#[test]
fn a_zoomed_out_pixel_leaves_empty_columns_out_of_the_mean() {
    // Floor on even x only: every 2 x 2 pixel of chunk 0 has two floor columns and two empty ones.
    let (full, _, _, w) = empty_draw(crate::Empty::Grey, 2, |_| true);
    let (mixed, alpha, _, _) = empty_draw(crate::Empty::Transparent, 2, |x| x % 2 == 0);
    assert_eq!(
        mixed[(w + 3) * 3..(w + 3) * 3 + 3],
        full[(w + 3) * 3..(w + 3) * 3 + 3]
    );
    assert_eq!(alpha[w + 3], 255);
    // A pixel with only empty columns, and one with a missing chunk.
    let (grey, _, _, w) = empty_draw(crate::Empty::Grey, 2, |x| x < 4);
    assert_eq!(grey[(w + 6) * 3..(w + 6) * 3 + 3], [64, 64, 64]);
    assert_eq!(grey[(w + 12) * 3..(w + 12) * 3 + 3], [64, 64, 64]);
}

/// A stone floor in each of the listed chunks of the overworld.
struct Floors(Vec<ChunkPos>);

impl WorldSource for Floors {
    fn dimensions(&self) -> Vec<Dimension> {
        vec![Dimension::Overworld]
    }

    fn chunks(&self, _: Dimension) -> Result<Vec<ChunkPos>, WorldError> {
        Ok(self.0.clone())
    }

    fn read_chunk(&self, dim: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError> {
        if !self.0.contains(&pos) {
            return Ok(None);
        }
        let mut floor = Blocks::default();
        for z in 0..16 {
            for x in 0..16 {
                floor.put(x, 5, z, "stone");
            }
        }
        let chunk = floor.read_chunk(dim, ChunkPos { x: 0, z: 0 })?;
        Ok(chunk.map(|c| Chunk { pos, ..c }))
    }

    fn bounds(&self, _: Dimension) -> Result<Option<Bounds>, WorldError> {
        Ok(None)
    }
}

/// Records the progress; with `cancel`, cancels once there was a progress call.
#[derive(Default)]
struct Recorder {
    calls: std::sync::Mutex<Vec<(u64, u64)>>,
    cancel: bool,
}

impl trace::Watch for Recorder {
    fn progress(&self, done: u64, total: u64) {
        self.calls.lock().unwrap().push((done, total));
    }

    fn cancelled(&self) -> bool {
        self.cancel && !self.calls.lock().unwrap().is_empty()
    }
}

#[test]
fn a_watched_map_is_the_same_map_and_can_be_cancelled() {
    // Chunks in two regions of the area and one region east of it.
    let w = Floors([0, 32, 64].map(|x| ChunkPos { x, z: 0 }).to_vec());
    let shade = crate::ShadeOptions {
        sun: sun(270.0, 45.0),
        water_depth: 1.0,
    };
    for (shade, column_tints, biome_colours) in [
        (None, false, false),
        (Some(shade), false, false),
        (None, true, false),
        (Some(shade), true, false),
        (None, false, true),
    ] {
        let request = crate::FlatRequest {
            dim: Dimension::Overworld,
            area: [0, 0, 1024, 16],
            blocks_per_pixel: 1,
            pixels_per_block: 1,
            shade,
            biome_colours,
            column_tints,
            start: crate::ScanStart::Top,
            empty: crate::Empty::Sky,
        };
        let plain = crate::draw_flat(&w, &request, &mut TestModels::new(), None).unwrap();
        let watch = Recorder::default();
        let watched = crate::draw_flat_watched(&w, &request, &mut TestModels::new(), None, &watch)
            .unwrap()
            .unwrap();
        assert_eq!(watched.rgb, plain.rgb);
        assert_eq!(watched.columns_checksum, plain.columns_checksum);
        let calls = watch.calls.into_inner().unwrap();
        let total = calls[0].1;
        assert!(total >= 2);
        assert!(calls.windows(2).all(|c| c[0].0 <= c[1].0), "{calls:?}");
        assert!(calls.iter().all(|c| c.1 == total), "{calls:?}");
        assert_eq!(calls.last(), Some(&(total, total)));

        let watch = Recorder {
            cancel: true,
            ..Recorder::default()
        };
        let drawn =
            crate::draw_flat_watched(&w, &request, &mut TestModels::new(), None, &watch).unwrap();
        assert!(drawn.is_none());
    }
}

/// What a drawer gets of a region, to compare.
#[derive(PartialEq, Debug)]
struct Seen {
    columns: RegionColumns,
    looks: Vec<std::sync::Arc<crate::Look>>,
    grid: Option<(Vec<f32>, f32)>,
    biome_ids: Vec<u16>,
}

fn seen(l: &crate::LoadedRegion<'_>) -> Seen {
    // The times and passes of a scan depend on what was done before it.
    let mut columns = l.columns.clone();
    let stats = &mut columns.stats;
    let zero = std::time::Duration::ZERO;
    (stats.read, stats.scan, stats.resolve, stats.icons) = (zero, zero, zero, zero);
    stats.rounds = 0;
    Seen {
        columns,
        looks: l.looks.to_vec(),
        grid: l.grid.map(|g| (g.values().to_vec(), g.max_height())),
        biome_ids: crate::region_biome_ids(l.columns.region, l.biome_ids),
    }
}

/// Advances the store until all of `wanted` were ready, checking each visit and the limits.
fn drain(
    store: &mut crate::RegionStore<'_>,
    wanted: &[world::RegionPos],
    expected: &std::collections::BTreeMap<world::RegionPos, Seen>,
) {
    let mut left = wanted.to_vec();
    let mut rounds = 0;
    while !left.is_empty() {
        let scanned = store.stats().scanned;
        let round = store.advance(&left, true).unwrap();
        assert!(store.stats().scanned <= scanned + 1, "one scan per round");
        assert!(store.held() <= 64);
        for &r in &round.drafts {
            assert!(left.contains(&r) && !round.ready.contains(&r), "{r:?}");
            assert!(!store.visit(r, &mut |_, _| panic!("a draft is not ready")));
            assert!(store.visit_draft(r, &mut |l, _| assert_eq!(l.columns.region, r)));
        }
        for r in round.ready {
            let visited = store.visit(r, &mut |l, _| assert!(seen(l) == expected[&r], "{r:?}"));
            assert!(visited);
            left.retain(|&w| w != r);
        }
        rounds += 1;
        assert!(rounds < 1000, "no progress: {left:?}");
    }
}

#[test]
fn a_store_gives_what_the_loader_gives() {
    // Two rows of regions, more than a store keeps, with floors at the borders.
    const WIDE: i32 = 35;
    let chunks = (0..2)
        .flat_map(|z| {
            (0..WIDE).map(move |x| ChunkPos {
                x: x * 32,
                z: z * 32,
            })
        })
        // One more chunk at the far corner of the first region, beside three others.
        .chain([ChunkPos { x: 31, z: 31 }])
        .collect();
    let w = Floors(chunks);
    let shade = crate::ShadeOptions {
        sun: sun(270.0, 45.0),
        water_depth: 1.0,
    };
    let tinted_models = || {
        let mut m = TestModels::new();
        m.biomes = Some(HeightBiomes);
        m
    };
    let at = |x, z| world::RegionPos { x, z };
    // The wide run once, the other settings on the first regions of the rows.
    for (shaded, tinted, wide) in [
        (true, true, WIDE),
        (true, false, 3),
        (false, true, 3),
        (false, false, 3),
    ] {
        let request = crate::FlatRequest {
            dim: Dimension::Overworld,
            area: [0, 0, wide * 512, 1024],
            blocks_per_pixel: 1,
            pixels_per_block: 1,
            shade: shaded.then_some(shade),
            biome_colours: false,
            column_tints: tinted,
            start: crate::ScanStart::Top,
            empty: crate::Empty::Sky,
        };
        let mut expected = std::collections::BTreeMap::new();
        crate::load_flat_regions_watched(
            &w,
            &request,
            &mut tinted_models(),
            None,
            &mut |l, _| {
                expected.insert(l.columns.region, seen(l));
            },
            &trace::Unwatched,
        )
        .unwrap();
        assert_eq!(expected.len(), wide as usize * 2);

        let mut models = tinted_models();
        let mut store = crate::RegionStore::new(
            &w,
            &mut models,
            None,
            Dimension::Overworld,
            crate::ScanStart::Top,
            shaded,
            tinted,
        )
        .unwrap();
        assert!(store.exists(at(0, 0)) && !store.exists(at(-1, 0)));
        // Regions that do not exist are left out.
        assert_eq!(
            store.advance(&[at(-1, 0)], true).unwrap(),
            crate::Round::default()
        );
        let wanted: Vec<_> = expected.keys().copied().collect();
        // Cold: with neighbours to wait for, the first region comes as a draft.
        let first = store.advance(&wanted, true).unwrap();
        if shaded || tinted {
            assert_eq!((first.ready, first.drafts), (vec![], vec![wanted[0]]));
        } else {
            assert_eq!((first.ready, first.drafts), (vec![wanted[0]], vec![]));
        }
        // While a region is ready, nothing more is scanned.
        let mut round = store.advance(&wanted, true).unwrap();
        while round.ready.is_empty() {
            round = store.advance(&wanted, true).unwrap();
        }
        let scanned = store.stats().scanned;
        let again = store.advance(&wanted, true).unwrap();
        assert_eq!((again.ready, again.drafts), (round.ready, vec![]));
        assert_eq!(store.stats().scanned, scanned);
        drain(&mut store, &wanted, &expected);
        // Again from the start, after regions were dropped.
        drain(&mut store, &wanted[..6], &expected);
        if wide == WIDE {
            assert!(store.stats().scanned > wanted.len() as u64);
        }
        assert_eq!(store.stats().read, 0);
    }
}

/// Every kind of rule in one chunk: caps, media, plants over floors and air, waterlogging,
/// cells in contact.
fn mixed() -> Blocks {
    let mut w = Blocks::default();
    // Ten water cells with air between them over a floor.
    w.put(0, 1, 0, "stone");
    for i in 0..10 {
        w.put(0, 3 + 2 * i, 0, "water");
    }
    // Deep water, glass on glass, and plants on and above floors.
    w.put(1, 2, 0, "stone");
    for y in 3..20 {
        w.put(1, y, 0, "water");
    }
    for y in 4..9 {
        w.put(2, y, 0, "glass");
    }
    for y in 0..3 {
        w.put(2, y, 0, "stone");
    }
    w.put(3, 4, 0, "stone");
    for y in 5..8 {
        w.put(3, y, 0, "plant");
    }
    w.put(3, 30, 0, "plant");
    // Waterlogged plants and glass, under water and under air.
    w.put(4, 1, 0, "stone");
    for y in 2..7 {
        w.put(4, y, 0, "plant");
        w.put1(4, y, 0, "water");
    }
    w.put(4, 7, 0, "water");
    w.put(5, 1, 0, "grass");
    for y in 2..15 {
        w.put(5, y, 0, "glass");
        w.put1(5, y, 0, "water");
    }
    // Twelve waterlogged cells in a row, past the cap, and no floor under them.
    for y in 1..30 {
        w.put(6, y, 0, "glass");
        if y % 3 != 0 {
            w.put1(6, y, 0, "water");
        }
    }
    w
}

#[test]
fn runs_and_kept_chunks_give_the_scan_of_every_cut() {
    let w = mixed();
    let mut models = TestModels::new();
    models.biomes = Some(HeightBiomes);
    let mut table = ClassTable::new();
    let kept =
        crate::CutStore::read(&w, Dimension::Overworld, (0, 0), &models, &mut table).unwrap();
    let runs = crate::CutRuns::build(&kept, &mut models, &mut table).unwrap();
    for cut in -2..34 {
        let want = scan_region(
            &w,
            Dimension::Overworld,
            crate::ScanStart::Cut(cut),
            0,
            0,
            &mut models,
            &mut ClassTable::new(),
        )
        .unwrap();
        let from_kept = kept.columns(cut, &models.rules, &table).unwrap().unwrap();
        for got in [runs.columns(cut), from_kept] {
            assert_eq!(got.checksum(), want.checksum(), "cut {cut}");
            assert_eq!(got.palette, want.palette, "cut {cut}");
            assert_eq!(got.layers, want.layers, "cut {cut}");
            assert_eq!(got.biomes, want.biomes, "cut {cut}");
        }
    }
}

/// One chunk, such as that of [`mixed`], at every listed position.
struct Copies(Vec<ChunkPos>, fn() -> Blocks);

impl WorldSource for Copies {
    fn dimensions(&self) -> Vec<Dimension> {
        vec![Dimension::Overworld]
    }

    fn chunks(&self, _: Dimension) -> Result<Vec<ChunkPos>, WorldError> {
        Ok(self.0.clone())
    }

    fn read_chunk(&self, dim: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError> {
        if !self.0.contains(&pos) {
            return Ok(None);
        }
        let chunk = (self.1)().read_chunk(dim, ChunkPos { x: 0, z: 0 })?;
        Ok(chunk.map(|c| Chunk { pos, ..c }))
    }

    fn bounds(&self, _: Dimension) -> Result<Option<Bounds>, WorldError> {
        Ok(None)
    }
}

/// Three regions with one chunk each, all beside each other.
fn three_regions() -> (Copies, [world::RegionPos; 3]) {
    let at = |x, z| world::RegionPos { x, z };
    let chunk = |x, z| ChunkPos { x, z };
    (
        Copies(vec![chunk(31, 31), chunk(32, 31), chunk(31, 32)], mixed),
        [at(0, 0), at(1, 0), at(0, 1)],
    )
}

/// A store of `w`, shaded and tinted.
fn cut_store<'a>(
    w: &'a Copies,
    models: &'a mut TestModels,
    cache: Option<RegionCache>,
    start: crate::ScanStart,
) -> crate::RegionStore<'a> {
    crate::RegionStore::new(w, models, cache, Dimension::Overworld, start, true, true).unwrap()
}

/// What a drawer gets of every region, without the palette numbers and scan counts.
fn contents(store: &mut crate::RegionStore<'_>, wanted: &[world::RegionPos]) -> Vec<String> {
    let mut left = wanted.to_vec();
    let mut out = BTreeMap::new();
    for _ in 0..100 {
        for r in store.advance(&left, true).unwrap().ready {
            store.visit(r, &mut |l, _| {
                let c = l.columns;
                let mut text = String::new();
                for i in 0..REGION_COLUMNS {
                    let (x, z) = (i % REGION_BLOCKS, i / REGION_BLOCKS);
                    let column = c.column(x, z);
                    if column.is_empty() && c.is_missing(x, z) {
                        continue;
                    }
                    for layer in column {
                        let entry = &c.palette[layer.palette as usize];
                        text += &format!("{i} {} {entry:?};", layer.y);
                    }
                    text += &format!("{:?};", c.biome(x, z));
                }
                let grid = l.grid.unwrap();
                let heights: Vec<u32> = grid.values().iter().map(|h| h.to_bits()).collect();
                let ids = crate::region_biome_ids(r, l.biome_ids);
                text += &format!("{heights:?} {ids:?} {}", grid.max_height());
                out.insert(r, text);
            });
            left.retain(|&w| w != r);
        }
        if left.is_empty() {
            return out.into_values().collect();
        }
    }
    panic!("no progress: {left:?}");
}

#[test]
fn a_store_with_a_new_start_gives_what_a_new_store_gives() {
    use crate::ScanStart::{Cut, Top, UnderRoof};
    let (w, wanted) = three_regions();
    let models = || {
        let mut m = TestModels::new();
        m.biomes = Some(HeightBiomes);
        m
    };
    for with_runs in [false, true] {
        let mut kept_models = models();
        let mut kept = cut_store(&w, &mut kept_models, None, Top);
        if with_runs {
            kept.keep_runs(usize::MAX);
            kept.want_runs(&wanted);
            while let Some(r) = kept.next_runs() {
                assert!(kept.build_runs(r).unwrap());
            }
        }
        for start in [Cut(6), Cut(3), Cut(40), Cut(-10), UnderRoof, Top, Cut(6)] {
            let mut new_models = models();
            let want = contents(&mut cut_store(&w, &mut new_models, None, start), &wanted);
            let before = kept.stats();
            kept.set_start(start, None);
            assert_eq!(kept.held(), 0);
            assert!(
                contents(&mut kept, &wanted) == want,
                "{start:?} {with_runs}"
            );
            let after = kept.stats();
            // Under a roof the runs are not used.
            let cut = with_runs && start != UnderRoof;
            assert_eq!(after.cut - before.cut, if cut { 3 } else { 0 });
            assert_eq!(after.scanned - before.scanned, if cut { 0 } else { 3 });
        }
    }
}

#[test]
fn runs_stay_within_their_limit() {
    let (w, [a, b, c]) = three_regions();
    let mut models = TestModels::new();
    let mut store = cut_store(&w, &mut models, None, crate::ScanStart::Top);
    let none = world::RegionPos { x: 7, z: 7 };
    store.keep_runs(usize::MAX);
    assert!(!store.build_runs(none).unwrap());
    assert!(store.build_runs(a).unwrap());
    // The three regions have the same chunk, so their runs are as large.
    let one = store.runs_bytes();
    store.keep_runs(2 * one);
    store.want_runs(&[a, b, c, none]);
    assert_eq!((store.next_runs(), store.runs_lacking()), (Some(b), 1));
    assert!(store.build_runs(b).unwrap());
    // The least urgent gets none.
    assert_eq!((store.next_runs(), store.runs_lacking()), (None, 0));
    assert!(!store.build_runs(c).unwrap());
    assert!(store.has_runs(a) && store.has_runs(b) && !store.has_runs(c));
    // A region no longer wanted goes first.
    store.want_runs(&[c, b]);
    assert_eq!(store.next_runs(), Some(c));
    assert!(store.build_runs(c).unwrap());
    assert!(!store.has_runs(a) && store.has_runs(b) && store.has_runs(c));
    // Of those not wanted, the one wanted longest ago.
    store.want_runs(&[b]);
    store.want_runs(&[a]);
    assert!(store.build_runs(a).unwrap());
    assert!(store.has_runs(a) && store.has_runs(b) && !store.has_runs(c));
    // A smaller limit keeps the more urgent.
    store.want_runs(&[b, a]);
    store.keep_runs(one);
    assert!(!store.has_runs(a) && store.has_runs(b));
    assert_eq!(store.runs_bytes(), one);
    store.drop_runs();
    assert_eq!((store.runs_bytes(), store.runs_lacking()), (0, 0));
}

#[test]
fn without_scans_a_store_scans_nothing_and_writes_nothing() {
    let (w, wanted) = three_regions();
    let dir = std::env::temp_dir().join(format!("lumlith-drag-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let start = crate::ScanStart::Cut(6);
    let cache = RegionCache::new(&dir, vec![1], start);
    let mut models = TestModels::new();
    let mut store = cut_store(&w, &mut models, Some(cache), start);
    let round = store.advance(&wanted, false).unwrap();
    assert_eq!((round.ready, round.drafts), (vec![], vec![]));
    assert_eq!(round.considered, wanted);
    // With the runs of one region only, it is a draft.
    store.keep_runs(usize::MAX);
    assert!(store.build_runs(wanted[0]).unwrap());
    let round = store.advance(&wanted, false).unwrap();
    assert_eq!((round.ready, round.drafts), (vec![], vec![wanted[0]]));
    assert!(store.visit_draft(wanted[0], &mut |_, _| {}));
    // With all of them, every region is ready.
    for r in wanted {
        assert!(store.build_runs(r).unwrap());
    }
    let round = store.advance(&wanted, false).unwrap();
    assert_eq!(round.ready, wanted);
    store.flush().unwrap();
    assert_eq!((store.stats().scanned, store.stats().cut), (0, 3));
    assert!(!dir.exists());
}

/// A column at every block of a chunk, of a height that changes along both axes; some of water.
fn stairs() -> Blocks {
    let mut w = Blocks::default();
    for (x, z) in (0..16).flat_map(|x| (0..16).map(move |z| (x, z))) {
        for y in 0..(x + 2 * z) % 11 {
            w.put(x, y, z, if (x * z) % 3 == 1 { "water" } else { "stone" });
        }
    }
    w
}

#[test]
fn a_thinned_column_is_the_one_near_the_middle_of_its_square() {
    let (mut w, wanted) = three_regions();
    w.1 = stairs;
    let cut = crate::ScanStart::Cut(6);
    let mut models = TestModels::new();
    models.biomes = Some(HeightBiomes);
    let mut store = cut_store(&w, &mut models, None, cut);
    store.keep_runs(usize::MAX);
    for r in wanted {
        assert!(store.build_runs(r).unwrap());
    }
    let one = store.runs_bytes() / 3;
    store.set_thin(4);
    let thin = store.thinned(&[(0, 0)]).unwrap().pop().unwrap();
    assert_eq!(thin.parts, wanted);
    let grid = thin.grid.as_ref().unwrap();
    let mut seen = 0;
    for r in wanted {
        let full = store.peek(r).unwrap();
        let looks_of = |c: &crate::RegionColumns, x, z| {
            let layers = c.column(x, z).iter();
            let cells: Vec<_> = layers
                .map(|l| (l.y, c.palette[l.palette as usize].clone()))
                .collect();
            (cells, c.biome(x, z), c.is_missing(x, z))
        };
        let (ox, oz) = (r.x as usize * 128, r.z as usize * 128);
        for (z, x) in (0..128).flat_map(|z| (0..128).map(move |x| (z, x))) {
            let want = looks_of(&full, 4 * x + 2, 4 * z + 2);
            assert_eq!(looks_of(&thin.columns, ox + x, oz + z), want);
            seen += usize::from(!want.0.is_empty());
            if !want.0.is_empty() {
                // Heights shrink as the other lengths do; a floor here is at most at y 6.
                assert!(grid.get((ox + x) as i32, (oz + z) as i32) <= 7.0 / 4.0);
            }
        }
    }
    assert!(seen > 0);

    // Without room for whole runs, thinned ones give the same columns.
    let mut other_models = TestModels::new();
    other_models.biomes = Some(HeightBiomes);
    let mut small = cut_store(&w, &mut other_models, None, cut);
    small.set_thin(4);
    small.keep_runs(one - 1);
    small.want_runs(&wanted);
    while let Some(r) = small.next_runs() {
        assert!(!small.build_runs(r).unwrap());
    }
    while let Some(r) = small.next_thin() {
        small.build_thin(r).unwrap();
    }
    assert_eq!(small.runs_lacking(), 0);
    assert!(small.runs_bytes() < one / 4);
    let same = small.thinned(&[(0, 0)]).unwrap().pop().unwrap();
    assert_eq!(same.columns.layers.len(), thin.columns.layers.len());
    assert_eq!(same.columns.biomes, thin.columns.biomes);
    assert_eq!(same.grid.unwrap().values(), grid.values());
    // Another level drops them.
    small.set_thin(2);
    assert!(wanted.iter().all(|&r| !small.thin_ready(r)));
}

/// The position of a cell as a number, for negative places too.
fn place_code([x, y, z]: [i32; 3]) -> u32 {
    (x + 512) as u32 | ((y + 512) as u32) << 10 | ((z + 512) as u32) << 20
}

/// Lone blocks in the chunk (-1, -1), below y 0, each in a column of its own.
const SPOTS: [[i32; 3]; 4] = [[-1, -1, -1], [-16, -16, -16], [-5, -3, -9], [-3, -12, -12]];

/// The world of [`SPOTS`].
struct Lone;

impl WorldSource for Lone {
    fn dimensions(&self) -> Vec<Dimension> {
        vec![Dimension::Overworld]
    }

    fn chunks(&self, _: Dimension) -> Result<Vec<ChunkPos>, WorldError> {
        Ok(vec![ChunkPos { x: -1, z: -1 }])
    }

    fn read_chunk(&self, _: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError> {
        if pos != (ChunkPos { x: -1, z: -1 }) {
            return Ok(None);
        }
        let mut indices = vec![0u16; 4096];
        for [x, y, z] in SPOTS {
            indices[(((y & 15) << 8) | ((z & 15) << 4) | (x & 15)) as usize] = 1;
        }
        let palette = ["minecraft:air", "minecraft:stone"]
            .map(|n| BlockState::new(n, vec![]))
            .to_vec();
        Ok(Some(Chunk {
            pos,
            dimension: Dimension::Overworld,
            sections: vec![Section {
                y: -1,
                layers: vec![SectionLayer { palette, indices }],
            }],
            biomes: Biomes {
                palette: vec!["minecraft:plains".into()],
                columns: vec![0; 256],
            },
        }))
    }

    fn bounds(&self, _: Dimension) -> Result<Option<Bounds>, WorldError> {
        Ok(None)
    }
}

/// Writes the position of the cell into its context.
struct Placed;

impl CellRules for Placed {
    fn needs_context(&self, _: &BlockState) -> bool {
        true
    }

    fn context<'a>(
        &self,
        pos: [i32; 3],
        _: &BlockState,
        _: Option<&BlockState>,
        _: &dyn Fn(i32, i32, i32) -> scene::Cell<'a>,
    ) -> Context {
        Context {
            layer0: place_code(pos),
            layer1: 0,
        }
    }
}

/// The test models under [`Placed`].
struct PlacedModels(TestModels);

impl CellModels for PlacedModels {
    fn rules(&self) -> &dyn CellRules {
        &Placed
    }

    fn model(&mut self, l0: &BlockState, l1: Option<&BlockState>, ctx: Context) -> CellModel {
        self.0.model(l0, l1, ctx)
    }
}

impl MapModels for PlacedModels {
    fn registry(&self) -> &Registry {
        self.0.registry()
    }

    fn icons(&mut self, models: &[ModelId]) -> Vec<trace::Icon> {
        self.0.icons(models)
    }
}

#[test]
fn the_rules_are_told_the_position_of_the_cell() {
    let mut models = PlacedModels(TestModels::new());
    let mut table = ClassTable::new();
    let r = scan_region(
        &Lone,
        Dimension::Overworld,
        crate::ScanStart::Top,
        -1,
        -1,
        &mut models,
        &mut table,
    )
    .unwrap();
    for [x, y, z] in SPOTS {
        let side = REGION_BLOCKS as i32;
        let layers = r.column((x + side) as usize, (z + side) as usize);
        assert_eq!(layers.len(), 1, "({x}, {y}, {z})");
        assert_eq!(layers[0].y, y);
        let ctx = r.palette[layers[0].palette as usize].ctx;
        assert_eq!(ctx.layer0, place_code([x, y, z]), "({x}, {y}, {z})");
    }
}

#[test]
fn missing_blocks_are_counted_by_columns_also_from_an_old_cache_file() {
    let mut w = Blocks::default();
    w.put(1, 5, 1, "gone");
    w.put1(1, 5, 1, "water");
    // The same column again, deeper: it is counted once.
    w.put(1, 3, 1, "gone");
    w.put(2, 5, 1, "gone");
    w.put(3, 5, 1, "stone");
    let dir = std::env::temp_dir().join(format!("lumlith-missing-test-{}", std::process::id()));
    let start = crate::ScanStart::Top;
    let region = world::RegionPos { x: 0, z: 0 };
    for from_cache in [false, true] {
        let cache = crate::RegionCache::new(&dir, b"one".to_vec(), start);
        let mut models = TestModels::new();
        let mut store = crate::RegionStore::new(
            &w,
            &mut models,
            Some(cache),
            Dimension::Overworld,
            start,
            false,
            false,
        )
        .unwrap();
        store.advance(&[region], true).unwrap();
        assert_eq!(store.stats().read, u64::from(from_cache));
        let expected = [("minecraft:gone".to_string(), 2)];
        assert_eq!(store.missing_blocks(region), expected);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
