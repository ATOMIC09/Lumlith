//! The GPU albedo image against the CPU tracer on a small synthetic scene.

use blocks::atlas::{Atlas, AtlasBuilder};
use blocks::surface::TintColours;
use blocks::{
    Context, Face, Family, Material, Medium, Model, ModelFace, Opacity, Part, Registry, Rgb, Shape,
    Tint, cross, model_of,
};
use scene::{Cell, CellModel, CellModels, CellRules, RenderBox, Scene};
use trace::{Camera, Settings, Tracer};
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
        _ => Model::air(),
    }
}

/// A 16 x 16 image of varied colours; every fifth texel is see-through.
fn atlas() -> Atlas {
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

const NAMES: [&str; 9] = [
    "minecraft:air",
    "t:cube",
    "t:glass",
    "t:leaves",
    "t:cross",
    "t:water",
    "t:lava",
    "t:lamp",
    "t:cutout",
];

/// A 16 x 16 x 16 box: a floor, a uniform brick of cubes, and blocks of every kind on the floor.
fn scene_and_registry() -> (Scene, Registry) {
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

fn camera(eye: [f64; 3], yaw: f64, pitch: f64, ortho: Option<f64>) -> Camera {
    Camera {
        eye,
        yaw,
        pitch,
        fov: 70.0,
        horizontal_fov: false,
        width: 200,
        height: 150,
        ortho,
    }
}

#[test]
fn the_gpu_albedo_matches_the_cpu() {
    let _guard = gpu::test_lock();
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let packed = tracer.pack().unwrap();
    let device = match gpu::Gpu::open(None) {
        Ok(g) => g,
        Err(e) if e.contains("no GPU adapter") => {
            eprintln!("skipped: {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let on_gpu = gpu::GpuScene::new(&device, &packed).unwrap();
    let views = [
        camera([-5.0, 9.0, -5.0], -45.0, 35.0, None),
        camera([20.013, 4.021, 8.017], 91.3, 15.0, None),
        camera([8.019, 3.0, 22.0], 181.1, 20.0, None),
        camera([2.0, 5.0, -8.0], 20.0, 10.0, None),
        camera([8.037, 30.0, 8.011], 180.0, 90.0, Some(23.7)),
        camera([1.013, 1.52, 7.007], 3.0, 2.0, None),
    ];
    for (i, cam) in views.iter().enumerate() {
        let cpu = trace::render(&tracer, cam, &Settings::default()).unwrap();
        let params = gpu::CameraParams::new(cam, on_gpu.box_min());
        let out = gpu::render_albedo(&on_gpu, &params).unwrap();
        assert_eq!((out.width, out.height), (cam.width, cam.height));
        let (mut off_other, mut non_sky) = (0, 0);
        for p in 0..(cam.width * cam.height) as usize {
            let (a, b) = (&cpu.image.rgb[p * 3..p * 3 + 3], &out.rgb[p * 3..p * 3 + 3]);
            non_sky += usize::from(a != trace::SKY);
            let off = a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > 2);
            off_other += usize::from(off && !out.see_through[p]);
        }
        assert!(non_sky > 1000, "view {i} shows too little: {non_sky}");
        assert_eq!(off_other, 0, "view {i}");
    }
}
