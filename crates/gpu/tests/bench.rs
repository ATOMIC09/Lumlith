//! The counting shader of the path bench: it builds, adds up the same light and counts the same
//! every time.

mod common;

use blocks::surface::TintColours;
use blocks::{Context, Face, Family, Material, Model, ModelFace, Opacity, Registry};
use common::{atlas, camera, column_tints, scene_and_registry};
use gpu::bench::{
    COUNT_CHANGES, VARIANTS, build_variant, production_pipeline, source_of, variant_source,
    variant_sums,
};
use scene::{Cell, CellModel, CellModels, CellRules, RenderBox};
use trace::{PathSettings, Settings, Tracer};
use world::{
    Biomes, BlockState, Bounds, Chunk, ChunkPos, Dimension, Section, SectionLayer, WorldError,
    WorldSource,
};

fn open_gpu() -> Option<gpu::Gpu> {
    match gpu::Gpu::open(None) {
        Ok(g) => Some(g),
        Err(e) if e.contains("no graphics card") => {
            eprintln!("skipped: {e}");
            None
        }
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn every_find_text_occurs_once_and_the_shader_builds() {
    variant_source(COUNT_CHANGES).unwrap();
    let missing = variant_source(&[("no such text", "")]).unwrap_err();
    assert!(missing.contains("no such text"), "{missing}");
    assert!(variant_source(&[("fn ", "")]).is_err());

    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let on_gpu = gpu::GpuScene::new(&device, &tracer.pack().unwrap()).unwrap();
    gpu::bench::variant_pipeline(&on_gpu, "bench counts", COUNT_CHANGES).unwrap();
}

#[test]
fn counting_keeps_the_sums_and_repeats() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default())
        .with_column_tints(column_tints());
    let on_gpu = gpu::GpuScene::new(&device, &tracer.pack().unwrap()).unwrap();
    let settings = Settings {
        samples: 3,
        seed: 7,
        threads: None,
    };
    let path = PathSettings {
        sun: trace::sun_at_angles(120.0, 50.0),
        depth: 3,
        ..PathSettings::default()
    };
    let cam = camera([-5.0, 9.0, -5.0], -45.0, 35.0, None);
    let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
    let first = gpu::bench::count(&on_gpu, &params, &settings, &path).unwrap();
    let second = gpu::bench::count(&on_gpu, &params, &settings, &path).unwrap();
    assert!(first.sums_equal);
    assert_eq!(first, second);
    // Four bounces of three kinds, then the three totals.
    assert_eq!(first.rows.len(), 15);
    for total in &first.rows[12..] {
        assert!(total.totals[0] > 0, "kind {} has no walk", total.kind);
    }
    assert!(first.rows[14].totals[8] > 0, "no emitter candidates");
}

#[test]
fn variants_build_and_those_with_the_same_paths_keep_the_sums() {
    for v in VARIANTS {
        source_of(v).unwrap();
    }
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default())
        .with_column_tints(column_tints());
    let on_gpu = gpu::GpuScene::new(&device, &tracer.pack().unwrap()).unwrap();
    let path = PathSettings {
        sun: trace::sun_at_angles(120.0, 50.0),
        depth: 3,
        ..PathSettings::default()
    };
    let cam = camera([-5.0, 9.0, -5.0], -45.0, 35.0, None);
    let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
    let sums = |pipeline: &gpu::bench::Pipeline| {
        variant_sums(&on_gpu, &params, 7, &path, true, pipeline).unwrap()
    };
    let base = sums(production_pipeline(&on_gpu).unwrap());
    for v in VARIANTS {
        let pipeline = build_variant(&on_gpu, v).unwrap();
        if v.same_paths {
            assert_eq!(sums(&pipeline), base, "{}", v.name);
        }
    }
}

/// One chunk with a single stone-like cube at (8, 8, 8).
struct OneBlock(Chunk);

impl WorldSource for OneBlock {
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

struct Cubes(Registry);

impl CellModels for Cubes {
    fn rules(&self) -> &dyn CellRules {
        &Rules
    }
    fn model(&mut self, l0: &BlockState, _: Option<&BlockState>, _: Context) -> CellModel {
        let id = self.0.model(l0, |s| {
            let model = if s.name == "t:cube" {
                Model::cube(
                    Face::ALL.map(|_| ModelFace::new("pattern")),
                    Material::plain(Opacity::Opaque),
                )
            } else {
                Model::air()
            };
            (Family::Cube, model)
        });
        CellModel {
            id,
            fallback: false,
        }
    }
}

#[test]
fn a_ray_straight_at_one_block_is_counted_by_hand() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let mut indices = vec![0u16; 4096];
    indices[(8 << 8) | (8 << 4) | 8] = 1;
    let chunk = Chunk {
        pos: ChunkPos { x: 0, z: 0 },
        dimension: Dimension::Overworld,
        sections: vec![Section {
            y: 0,
            layers: vec![SectionLayer {
                palette: ["minecraft:air", "t:cube"]
                    .map(|n| BlockState::new(n, vec![]))
                    .to_vec(),
                indices,
            }],
        }],
        biomes: Biomes {
            palette: vec!["minecraft:plains".to_string()],
            columns: vec![0; 256],
        },
    };
    let bbox = RenderBox::new(Dimension::Overworld, [0, 0, 0], [16, 16, 16]).unwrap();
    let mut cells = Cubes(Registry::new());
    let (scene, _) = scene::build(&OneBlock(chunk), bbox, &mut cells).unwrap();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &cells.0, &atlas, &TintColours::default());
    let on_gpu = gpu::GpuScene::new(&device, &tracer.pack().unwrap()).unwrap();
    let settings = Settings {
        samples: 1,
        seed: 0,
        threads: None,
    };
    // One pixel: sample 0 goes through its centre, straight down the middle of the block.
    let mut cam = camera([8.5, 30.0, 8.5], 0.0, 90.0, None);
    cam.width = 1;
    cam.height = 1;
    let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
    let path = PathSettings {
        depth: 0,
        ..PathSettings::default()
    };
    let counts = gpu::bench::count(&on_gpu, &params, &settings, &path).unwrap();
    assert!(counts.sums_equal);
    let row = &counts.rows[0];
    assert_eq!((row.bounce, row.kind), (Some(0), 0));
    // The ray enters the box at y = 16, in the upper brick (y 8 to 16), which holds the block: one
    // walk, one brick step, one brick entered. Its cells from y = 15 down to y = 8 are eight cell
    // steps; only the last one has a model, so one cell is tested. A cube is one part, and its top
    // face is solid at once, so the parts are looped over once and one texel is read. The block is
    // opaque, so no neighbour is tested, and there are no emitters.
    assert_eq!(row.totals, [1, 1, 1, 8, 1, 1, 1, 0, 0]);
    assert_eq!(row.alive, 1.0);
    // One pixel: its tile counts one pixel.
    assert_eq!(row.lane_use, Some(1.0));
}
