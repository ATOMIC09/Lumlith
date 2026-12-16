//! Tests with a hand-made world and hand-made models.

use std::collections::HashMap;

use blocks::atlas::AtlasBuilder;
use blocks::surface::TintColours;
use blocks::{
    Context, Face, Family, Material, Medium, Model, ModelFace, ModelId, Opacity, Registry, cross,
    model_of,
};
use scene::{CellModel, CellModels, CellRules};
use world::{
    Biomes, BlockState, Bounds, Chunk, ChunkPos, Dimension, Section, SectionLayer, WorldError,
    WorldSource,
};

use crate::{Class, ClassTable, MapModels, RegionColumns, scan_region, with_threads};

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
}

impl TestModels {
    fn new() -> TestModels {
        TestModels {
            registry: Registry::new(),
            rules: NoContext,
        }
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
    let r = scan_region(world, Dimension::Overworld, 0, 0, &mut models, &mut table).unwrap();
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
    assert_eq!(r.stats.layer_counts, [255, 1, 0, 0, 0]);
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
fn four_layers_cap_a_column() {
    let mut w = Blocks::default();
    w.put(6, 5, 6, "stone");
    // Water, with a gap of air above each cell, so that none is skipped.
    for y in [8, 10, 12, 14, 16] {
        w.put(6, y, 6, "water");
    }
    let (r, _) = scan(&w);
    assert_eq!(
        names(&r, 6, 6),
        pairs(&[("water", 16), ("water", 14), ("water", 12), ("water", 10)])
    );
    assert_eq!(r.stats.capped, 1);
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
