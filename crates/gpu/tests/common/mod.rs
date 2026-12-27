//! A small synthetic scene shared by the GPU tests.

#![allow(dead_code)]

pub mod maps;

use blocks::atlas::{Atlas, AtlasBuilder};
use blocks::surface::{ColumnTint, ColumnTints, TintColours};
use blocks::{
    Context, Face, Family, Material, Medium, Model, ModelFace, Opacity, Part, Registry, Rgb, Shape,
    Tint, cross, model_of,
};
use scene::{Cell, CellModel, CellModels, CellRules, RenderBox, Scene};
use trace::Camera;
use world::{
    Biomes, BlockState, Bounds, Chunk, ChunkPos, Dimension, Section, SectionLayer, WorldError,
    WorldSource,
};

struct Tiny(Chunk);

impl WorldSource for Tiny {
    fn dimensions(&self) -> Vec<Dimension> {
        vec![Dimension::Overworld]
    }
    fn chunks(&self, _: Dimension) -> Result<Vec<ChunkPos>, WorldError> {
        Ok(vec![self.0.pos])
    }
    fn read_chunk(&self, _: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError> {
        Ok((pos == self.0.pos).then(|| self.0.clone()))
    }
    fn bounds(&self, _: Dimension) -> Result<Option<Bounds>, WorldError> {
        Ok(Some(Bounds {
            min: self.0.pos,
            max: self.0.pos,
            min_y: 0,
            max_y: 16,
        }))
    }
}

struct Rules;

impl CellRules for Rules {
    fn needs_context(&self, _: &BlockState) -> bool {
        false
    }
    fn context<'a>(
        &self,
        _: [i32; 3],
        _: &BlockState,
        _: Option<&BlockState>,
        _: &dyn Fn(i32, i32, i32) -> Cell<'a>,
    ) -> Context {
        Context::NONE
    }
}

struct Cells(Registry);

impl CellModels for Cells {
    fn rules(&self) -> &dyn CellRules {
        &Rules
    }
    fn model(&mut self, l0: &BlockState, _: Option<&BlockState>, _: Context) -> CellModel {
        let id = self.0.model(l0, |s| (Family::Cube, model_named(&s.name)));
        CellModel {
            id,
            fallback: false,
        }
    }
}

fn face(image: &str, tint: Tint) -> ModelFace {
    let mut f = ModelFace::new(image);
    f.tint = tint;
    f
}

fn six(f: ModelFace) -> [Option<ModelFace>; 6] {
    Face::ALL.map(|_| Some(f.clone()))
}

fn model_named(name: &str) -> Model {
    let plain = Material::plain;
    match name {
        "t:cube" => Model::cube(
            Face::ALL.map(|_| face("pattern", Tint::Grass)),
            plain(Opacity::Opaque),
        ),
        // Faces with an empty image and an image that is not in the atlas (both magenta).
        "t:glass" => {
            let mut faces = six(face("pattern", Tint::None));
            faces[0] = Some(face("", Tint::None));
            faces[1] = Some(face("not_in_atlas", Tint::None));
            let mut m = plain(Opacity::Blend);
            m.ior = 1.5;
            Model {
                parts: vec![Part::boxed([0.0; 3], [16.0; 3], faces, m)],
                fallback: false,
            }
        }
        "t:leaves" => {
            let mut f = face("pattern", Tint::Foliage);
            f.overlay = Some(Rgb([1, 2, 3]));
            f.rotation = 90;
            f.uv = [1.5, 2.5, 9.0, 12.25];
            Model::cube(Face::ALL.map(|_| f.clone()), plain(Opacity::Cutout))
        }
        "t:cutout" => {
            let mut f = face("pattern", Tint::DryFoliage);
            f.rotation = 270;
            Model::cube(Face::ALL.map(|_| f.clone()), plain(Opacity::Cutout))
        }
        "t:cross" => {
            let mut m = plain(Opacity::Cutout);
            m.shade_up = true;
            model_of(cross(12.0, &face("pattern", Tint::DryFoliage)), m)
        }
        "t:water" => {
            let mut m = plain(Opacity::Blend);
            m.medium = Medium::Water;
            m.ior = 1.33;
            let mut faces = six(face("pattern", Tint::Water));
            faces[1] = None;
            model_of(
                [Shape::Liquid {
                    heights: [14.0, 13.5, 12.0, 14.25],
                    flow: Some([0.6, -0.8]),
                    faces,
                }],
                m,
            )
        }
        "t:lava" => {
            let mut m = plain(Opacity::Opaque);
            m.medium = Medium::Lava;
            model_of(
                [Shape::Liquid {
                    heights: [16.0, 15.0, 16.0, 14.0],
                    flow: None,
                    faces: six(face("pattern", Tint::Fixed(Rgb([200, 100, 50])))),
                }],
                m,
            )
        }
        "t:lamp" => {
            let mut lit = plain(Opacity::Opaque);
            lit.emission = 15.0;
            Model {
                parts: vec![Part::boxed_placed(
                    [4.0, 0.0, 4.0],
                    [12.0, 10.0, 12.0],
                    six(face("pattern", Tint::None)),
                    lit,
                )],
                fallback: false,
            }
        }
        // A box and a quad that reach a block below and a block above their cell.
        "t:tall" => {
            let f = face("pattern", Tint::None);
            let m = plain(Opacity::Opaque);
            Model {
                parts: vec![
                    Part::boxed([2.0, -16.0, 2.0], [6.0, 32.0, 6.0], six(f.clone()), m),
                    Part::quad(
                        [
                            [8.0, 32.0, 8.0],
                            [16.0, 32.0, 8.0],
                            [16.0, -16.0, 8.0],
                            [8.0, -16.0, 8.0],
                        ],
                        f,
                        m,
                    ),
                ],
                fallback: false,
            }
        }
        // A sheet across its cell at z = 8 that lets part of the light through.
        "t:pane" => {
            let at = |x: f32, y: f32| [x, y, 8.0];
            Model {
                parts: vec![Part::quad(
                    [at(0.0, 16.0), at(16.0, 16.0), at(16.0, 0.0), at(0.0, 0.0)],
                    face("pane", Tint::None),
                    plain(Opacity::Blend),
                )],
                fallback: false,
            }
        }
        // Water with a level top at 14 sixteenths, which mirrors.
        "t:still" => {
            let mut m = plain(Opacity::Blend);
            m.medium = Medium::Water;
            m.ior = 1.33;
            let mut faces = six(face("pane", Tint::None));
            faces[1] = None;
            model_of(
                [Shape::Liquid {
                    heights: [14.0; 4],
                    flow: None,
                    faces,
                }],
                m,
            )
        }
        // Water that does not bend or mirror, all but clear, so that only its depth counts.
        "t:clear" => {
            let mut m = plain(Opacity::Blend);
            m.medium = Medium::Water;
            m.ior = 1.0;
            Model::cube(Face::ALL.map(|_| face("clear", Tint::None)), m)
        }
        // A cube that gives light: seen as its texel, without noise.
        "t:glow" => {
            let mut lit = plain(Opacity::Opaque);
            lit.emission = 15.0;
            Model::cube(Face::ALL.map(|_| face("pattern", Tint::None)), lit)
        }
        _ => Model::air(),
    }
}

/// A 16 x 16 image of varied colours; every fifth texel is see-through.
pub fn atlas() -> Atlas {
    let mut b = AtlasBuilder::new();
    let mut pixels = Vec::new();
    for y in 0..16u32 {
        for x in 0..16u32 {
            let alpha = if (x + 2 * y) % 5 == 0 { 40 } else { 255 };
            pixels.extend([(x * 16) as u8, (y * 16) as u8, ((x + y) * 8) as u8, alpha]);
        }
    }
    b.add("pattern", 16, 16, pixels).unwrap();
    b.build(4)
}

/// The alpha of the `pane` image of [`fog_atlas`].
pub const PANE_ALPHA: u8 = 110;

/// [`atlas`]'s pattern and a flat, partly see-through image named `pane`.
pub fn fog_atlas() -> Atlas {
    let mut b = AtlasBuilder::new();
    let flat = |rgba: [u8; 4]| rgba.repeat(256);
    b.add("pattern", 16, 16, flat([90, 60, 30, 255])).unwrap();
    b.add("pane", 16, 16, flat([40, 90, 60, PANE_ALPHA]))
        .unwrap();
    b.build(4)
}

/// What stands before the wall of [`fog_scene_and_registry`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Before {
    Nothing,
    /// A pane at z = 8.5.
    Pane,
    /// Still water over the floor.
    Water,
}

/// A 16 x 16 x 16 box with a wall of cubes at z = 15.
pub fn fog_scene_and_registry(before: Before) -> (Scene, Registry) {
    let mut indices = vec![0u16; 4096];
    let mut put = |x: usize, y: usize, z: usize, id: u16| indices[(y << 8) | (z << 4) | x] = id;
    for y in 0..16 {
        for x in 0..16 {
            // With water the wall starts above it, so that what goes down meets nothing.
            if y > 0 || before != Before::Water {
                put(x, y, 15, 1);
            }
            if before == Before::Pane {
                put(x, y, 8, 10);
            }
        }
    }
    if before == Before::Water {
        for z in 0..15 {
            for x in 0..16 {
                put(x, 0, z, 11);
            }
        }
    }
    let chunk = Chunk {
        pos: ChunkPos { x: 0, z: 0 },
        dimension: Dimension::Overworld,
        sections: vec![Section {
            y: 0,
            layers: vec![SectionLayer {
                palette: NAMES.iter().map(|n| BlockState::new(*n, vec![])).collect(),
                indices,
            }],
        }],
        biomes: Biomes {
            palette: vec!["minecraft:plains".to_string()],
            columns: vec![0; 256],
        },
    };
    let bbox = RenderBox::new(Dimension::Overworld, [0, 0, 0], [16, 16, 16]).unwrap();
    let mut cells = Cells(Registry::new());
    let (scene, _) = scene::build(&Tiny(chunk), bbox, &mut cells).unwrap();
    (scene, cells.0)
}

/// A 16 x 16 x 16 box: a floor of lamp cubes under `depth` blocks of clear water.
pub fn pool_scene_and_registry(depth: usize) -> (Scene, Registry) {
    let mut indices = vec![0u16; 4096];
    let mut put = |x: usize, y: usize, z: usize, id: u16| indices[(y << 8) | (z << 4) | x] = id;
    for z in 0..16 {
        for x in 0..16 {
            put(x, 0, z, 13);
            for y in 1..=depth {
                put(x, y, z, 12);
            }
        }
    }
    let chunk = Chunk {
        pos: ChunkPos { x: 0, z: 0 },
        dimension: Dimension::Overworld,
        sections: vec![Section {
            y: 0,
            layers: vec![SectionLayer {
                palette: NAMES.iter().map(|n| BlockState::new(*n, vec![])).collect(),
                indices,
            }],
        }],
        biomes: Biomes {
            palette: vec!["minecraft:plains".to_string()],
            columns: vec![0; 256],
        },
    };
    let bbox = RenderBox::new(Dimension::Overworld, [0, 0, 0], [16, 16, 16]).unwrap();
    let mut cells = Cells(Registry::new());
    let (scene, _) = scene::build(&Tiny(chunk), bbox, &mut cells).unwrap();
    (scene, cells.0)
}

/// A lamp's white image and the all but clear water of `t:clear`.
pub fn pool_atlas() -> Atlas {
    let mut b = AtlasBuilder::new();
    b.add("pattern", 16, 16, vec![255; 1024]).unwrap();
    b.add("clear", 16, 16, [0, 0, 0, 1].repeat(256)).unwrap();
    b.build(4)
}

const NAMES: [&str; 14] = [
    "minecraft:air",
    "t:cube",
    "t:glass",
    "t:leaves",
    "t:cross",
    "t:water",
    "t:lava",
    "t:lamp",
    "t:cutout",
    "t:tall",
    "t:pane",
    "t:still",
    "t:clear",
    "t:glow",
];

/// A 16 x 16 x 16 box: a floor, a uniform brick of cubes, and blocks of every kind on the floor.
pub fn scene_and_registry() -> (Scene, Registry) {
    let mut indices = vec![0u16; 4096];
    let mut put = |x: usize, y: usize, z: usize, id: u16| indices[(y << 8) | (z << 4) | x] = id;
    for z in 0..16 {
        for x in 0..16 {
            put(x, 0, z, 1);
        }
    }
    for y in 8..16 {
        for z in 8..16 {
            for x in 8..16 {
                put(x, y, z, 1);
            }
        }
    }
    put(1, 1, 1, 2);
    put(3, 1, 1, 3);
    put(5, 1, 1, 4);
    put(7, 1, 1, 6);
    put(7, 2, 1, 8);
    // A body of water, and a body of glass.
    for z in 4..6 {
        for x in 1..3 {
            put(x, 1, z, 5);
        }
    }
    for y in 1..3 {
        for z in 4..6 {
            for x in 4..6 {
                put(x, y, z, 2);
            }
        }
    }
    put(7, 1, 5, 7);
    put(9, 1, 9, 3);
    put(12, 1, 3, 2);
    put(13, 1, 3, 2);
    put(12, 1, 12, 5);
    put(13, 1, 12, 6);
    let layer = SectionLayer {
        palette: NAMES.iter().map(|n| BlockState::new(*n, vec![])).collect(),
        indices,
    };
    let chunk = Chunk {
        pos: ChunkPos { x: 0, z: 0 },
        dimension: Dimension::Overworld,
        sections: vec![Section {
            y: 0,
            layers: vec![layer],
        }],
        biomes: Biomes {
            palette: vec!["minecraft:plains".to_string()],
            columns: vec![0; 256],
        },
    };
    let bbox = RenderBox::new(Dimension::Overworld, [0, 0, 0], [16, 16, 16]).unwrap();
    let mut cells = Cells(Registry::new());
    let (scene, _) = scene::build(&Tiny(chunk), bbox, &mut cells).unwrap();
    (scene, cells.0)
}

/// An empty 16 x 16 x 16 box with one block, at (8, 8, 8), whose model reaches out of its cell.
pub fn tall_scene_and_registry() -> (Scene, Registry) {
    let mut indices = vec![0u16; 4096];
    indices[(8 << 8) | (8 << 4) | 8] = 9;
    let chunk = Chunk {
        pos: ChunkPos { x: 0, z: 0 },
        dimension: Dimension::Overworld,
        sections: vec![Section {
            y: 0,
            layers: vec![SectionLayer {
                palette: NAMES.iter().map(|n| BlockState::new(*n, vec![])).collect(),
                indices,
            }],
        }],
        biomes: Biomes {
            palette: vec!["minecraft:plains".to_string()],
            columns: vec![0; 256],
        },
    };
    let bbox = RenderBox::new(Dimension::Overworld, [0, 0, 0], [16, 16, 16]).unwrap();
    let mut cells = Cells(Registry::new());
    let (scene, _) = scene::build(&Tiny(chunk), bbox, &mut cells).unwrap();
    (scene, cells.0)
}

/// The far side of [`far_scene_and_registry`]: the wall stands at this x.
pub const WALL_X: i32 = 1000;

struct Wall(Chunk);

impl WorldSource for Wall {
    fn dimensions(&self) -> Vec<Dimension> {
        vec![Dimension::Overworld]
    }
    fn chunks(&self, _: Dimension) -> Result<Vec<ChunkPos>, WorldError> {
        let x = WALL_X.div_euclid(16);
        Ok((0..32).map(|z| ChunkPos { x, z }).collect())
    }
    fn read_chunk(&self, _: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError> {
        let there = pos.x == WALL_X.div_euclid(16) && (0..32).contains(&pos.z);
        Ok(there.then(|| Chunk {
            pos,
            ..self.0.clone()
        }))
    }
    fn bounds(&self, _: Dimension) -> Result<Option<Bounds>, WorldError> {
        let x = WALL_X.div_euclid(16);
        Ok(Some(Bounds {
            min: ChunkPos { x, z: 0 },
            max: ChunkPos { x, z: 31 },
            min_y: 0,
            max_y: 32,
        }))
    }
}

/// A long, empty box (x 0 to 1024, z 0 to 512) with a wall of cubes, full of holes, at [`WALL_X`].
pub fn far_scene_and_registry() -> (Scene, Registry) {
    let mut indices = vec![0u16; 4096];
    let x = WALL_X.rem_euclid(16) as usize;
    for y in 0..16 {
        for z in 0..16 {
            // Holes, so that there are many block edges and sides to see.
            if (y + 2 * z) % 7 != 0 {
                indices[(y << 8) | (z << 4) | x] = 1;
            }
        }
    }
    let layer = SectionLayer {
        palette: NAMES.iter().map(|n| BlockState::new(*n, vec![])).collect(),
        indices,
    };
    let chunk = Chunk {
        pos: ChunkPos { x: 0, z: 0 },
        dimension: Dimension::Overworld,
        sections: [0, 1]
            .map(|y| Section {
                y,
                layers: vec![layer.clone()],
            })
            .to_vec(),
        biomes: Biomes {
            palette: vec!["minecraft:plains".to_string()],
            columns: vec![0; 256],
        },
    };
    let bbox = RenderBox::new(Dimension::Overworld, [0, 0, 0], [1024, 32, 512]).unwrap();
    let mut cells = Cells(Registry::new());
    let (scene, _) = scene::build(&Wall(chunk), bbox, &mut cells).unwrap();
    (scene, cells.0)
}

pub fn camera(eye: [f64; 3], yaw: f64, pitch: f64, ortho: Option<f64>) -> Camera {
    Camera {
        eye,
        yaw,
        pitch,
        fov: 70.0,
        horizontal_fov: false,
        width: 200,
        height: 150,
        ortho,
        blur: 0.0,
        sharp: f64::INFINITY,
        panorama: false,
    }
}

/// Column tints for x below 12 only (the columns from x = 12 keep their compiled colours), with a
/// different grass, foliage, dry foliage and water colour and water coverage per column.
pub fn column_tints() -> ColumnTints {
    let base = ColumnTint::of(&TintColours::default());
    let mut columns = Vec::new();
    for z in 0..16u32 {
        for x in 0..12u32 {
            let k = (x * 7 + z * 13) as u8;
            let mut c = base;
            c.grass = [k.wrapping_mul(5), 200u8.wrapping_sub(k), 40 + x as u8 * 9];
            c.foliage = [30 + z as u8 * 8, k.wrapping_mul(3), 90];
            c.dry_foliage = [200, 120u8.wrapping_add(k), z as u8 * 15];
            c.water = [20 + x as u8 * 6, 80, 200u8.wrapping_sub(z as u8 * 9)];
            c.water_coverage = 0.3 + 0.05 * ((x + z) % 12) as f32;
            columns.push(c);
        }
    }
    ColumnTints {
        origin_x: 0,
        origin_z: 0,
        width: 12,
        depth: 16,
        columns,
    }
}
