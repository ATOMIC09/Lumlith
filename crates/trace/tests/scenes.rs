//! The tracer on hand-made scenes and atlases.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use blocks::atlas::{Atlas, AtlasBuilder};
use blocks::surface::TintColours;
use blocks::{
    Context, Face, Family, Material, Medium, Model, ModelFace, Opacity, Part, Registry, cube_part,
};
use scene::{Cell, CellModel, CellModels, CellRules, RenderBox, Scene};
use trace::{
    Camera, Hit, PathSettings, Place, SKY, Settings, Tracer, Watch, render, render_path,
    render_path_watched, render_watched,
};
use world::{
    Biomes, BlockState, Bounds, Chunk, ChunkPos, Dimension, Section, SectionLayer, WorldError,
    WorldSource,
};

/// A world of named blocks at given positions, in chunks 0 to 3 on both axes, y 0 to 63.
struct Blocks {
    names: Vec<&'static str>,
    at: HashMap<(i32, i32, i32), usize>,
}

impl WorldSource for Blocks {
    fn dimensions(&self) -> Vec<Dimension> {
        vec![Dimension::Overworld]
    }

    fn chunks(&self, _: Dimension) -> Result<Vec<ChunkPos>, WorldError> {
        Ok((0..4)
            .flat_map(|x| (0..4).map(move |z| ChunkPos { x, z }))
            .collect())
    }

    fn read_chunk(&self, _: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError> {
        if !(0..4).contains(&pos.x) || !(0..4).contains(&pos.z) {
            return Ok(None);
        }
        let mut palette = vec![BlockState::new("minecraft:air", vec![])];
        palette.extend(self.names.iter().map(|n| BlockState::new(*n, vec![])));
        let sections = (0..4i8)
            .map(|sy| {
                let mut indices = vec![0u16; 4096];
                for y in 0..16 {
                    for z in 0..16 {
                        for x in 0..16 {
                            let key = (pos.x * 16 + x, i32::from(sy) * 16 + y, pos.z * 16 + z);
                            if let Some(&i) = self.at.get(&key) {
                                indices[((y << 8) | (z << 4) | x) as usize] = i as u16 + 1;
                            }
                        }
                    }
                }
                Section {
                    y: sy,
                    layers: vec![SectionLayer {
                        palette: palette.clone(),
                        indices,
                    }],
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
        _: &dyn Fn(i32, i32, i32) -> Cell<'a>,
    ) -> Context {
        Context::NONE
    }
}

/// Gives each block name its model.
struct Cells<'a> {
    registry: &'a mut Registry,
    models: HashMap<&'static str, Model>,
}

impl CellModels for Cells<'_> {
    fn rules(&self) -> &dyn CellRules {
        &NoContext
    }

    fn model(&mut self, l0: &BlockState, l1: Option<&BlockState>, _: Context) -> CellModel {
        let models = &self.models;
        let id = self
            .registry
            .cell(l0, l1, |s| (Family::Cube, models[s.name.as_str()].clone()));
        CellModel {
            id,
            fallback: self.registry.get(id).fallback,
        }
    }
}

/// A 16 x 16 image whose texel (x, y) is (16 x, 16 y, 128, 255): it names its own u and v.
fn coordinates() -> Vec<u8> {
    (0..16)
        .flat_map(|y| (0..16).flat_map(move |x| [x * 16, y * 16, 128, 255]))
        .collect()
}

/// Left half opaque red, right half clear.
fn half_holes() -> Vec<u8> {
    (0..16)
        .flat_map(|_| {
            (0..16).flat_map(|x| {
                if x < 8 {
                    [200, 0, 0, 255]
                } else {
                    [0, 200, 0, 0]
                }
            })
        })
        .collect()
}

fn solid(rgba: [u8; 4]) -> Vec<u8> {
    rgba.iter().copied().cycle().take(16 * 16 * 4).collect()
}

fn atlas() -> Atlas {
    let mut b = AtlasBuilder::new();
    b.add("coords", 16, 16, coordinates()).unwrap();
    b.add("holes", 16, 16, half_holes()).unwrap();
    b.add("blue", 16, 16, solid([0, 0, 200, 255])).unwrap();
    b.add("white", 16, 16, solid([255, 255, 255, 255])).unwrap();
    // An opaque texture with alpha 0: opaque parts ignore it.
    b.add("ghost", 16, 16, solid([10, 200, 30, 0])).unwrap();
    // Clear except for one opaque texel at (2, 3).
    let mut dot = solid([0, 0, 0, 0]);
    let at = (3 * 16 + 2) * 4;
    dot[at..at + 4].copy_from_slice(&[255, 0, 0, 255]);
    b.add("dot", 16, 16, dot).unwrap();
    b.build(4)
}

fn cube(image: &str, opacity: Opacity) -> Model {
    Model::cube(
        Face::ALL.map(|_| ModelFace::new(image)),
        Material::plain(opacity),
    )
}

/// The scene of the blocks (name, position) in the box 0 to `side`, and the registry.
fn scene_of(
    blocks: &[(&'static str, [i32; 3])],
    models: Vec<(&'static str, Model)>,
    side: i32,
) -> (Scene, Registry) {
    let names: Vec<&'static str> = models.iter().map(|(n, _)| *n).collect();
    let at = blocks
        .iter()
        .map(|(n, p)| {
            let i = names.iter().position(|m| m == n).unwrap();
            ((p[0], p[1], p[2]), i)
        })
        .collect();
    let world = Blocks { names, at };
    let mut registry = Registry::new();
    let mut cells = Cells {
        registry: &mut registry,
        models: models.into_iter().collect(),
    };
    let bbox = RenderBox::new(Dimension::Overworld, [0; 3], [side; 3]).unwrap();
    let (scene, _) = scene::build(&world, bbox, &mut cells).unwrap();
    (scene, registry)
}

/// A ray from `point` moved 3 blocks out along `face`'s normal, looking at the point.
fn shoot_at(tracer: &Tracer, face: Face, point: [f64; 3]) -> Option<Hit> {
    let n = match face {
        Face::Up => [0.0, 1.0, 0.0],
        Face::Down => [0.0, -1.0, 0.0],
        Face::North => [0.0, 0.0, -1.0],
        Face::South => [0.0, 0.0, 1.0],
        Face::East => [1.0, 0.0, 0.0],
        Face::West => [-1.0, 0.0, 0.0],
    };
    let origin = [0, 1, 2].map(|k| point[k] + 3.0 * n[k]);
    tracer.trace(origin, n.map(|c| -c))
}

/// The world point of the block at `cell` whose face `face` shows the view position (`a`, `b`),
/// by the convention of `ModelFace`: a to the right and b downwards for a viewer outside.
fn point_on(face: Face, cell: [f64; 3], a: f64, b: f64) -> [f64; 3] {
    let (x, y, z) = match face {
        Face::South => (a, 1.0 - b, 1.0),
        Face::North => (1.0 - a, 1.0 - b, 0.0),
        Face::East => (1.0, 1.0 - b, 1.0 - a),
        Face::West => (0.0, 1.0 - b, a),
        Face::Up => (a, 1.0, b),
        Face::Down => (1.0 - a, 0.0, b),
    };
    [cell[0] + x, cell[1] + y, cell[2] + z]
}

/// The texel of `coordinates()` at image position (`u`, `v`) in 0 to 1, as a colour.
fn texel(u: f64, v: f64) -> [u8; 3] {
    [
        (u * 16.0).floor() as u8 * 16,
        (v * 16.0).floor() as u8 * 16,
        128,
    ]
}

/// Image position shown at view position (`a`, `b`) when the image is turned clockwise.
fn turned(a: f64, b: f64, degrees: u16) -> (f64, f64) {
    match degrees {
        0 => (a, b),
        90 => (b, 1.0 - a),
        180 => (1.0 - a, 1.0 - b),
        _ => (1.0 - b, a),
    }
}

const CELL: [f64; 3] = [8.0, 8.0, 8.0];

#[test]
fn every_face_of_a_cube_follows_the_convention() {
    let corners = [(0.1, 0.1), (0.9, 0.1), (0.1, 0.9), (0.9, 0.9), (0.3, 0.6)];
    for face in Face::ALL {
        for rotation in [0, 90, 180, 270] {
            let mut model = cube("coords", Opacity::Opaque);
            let part = &mut model.parts[0];
            let blocks::Shape::Box { faces, .. } = &mut part.shape else {
                unreachable!()
            };
            faces[face.index()].as_mut().unwrap().rotation = rotation;
            let (scene, registry) = scene_of(&[("a", [8, 8, 8])], vec![("a", model)], 16);
            let atlas = atlas();
            let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
            for (a, b) in corners {
                let hit = shoot_at(&tracer, face, point_on(face, CELL, a, b))
                    .unwrap_or_else(|| panic!("{face:?} {rotation} ({a}, {b}) missed"));
                let (u, v) = turned(a, b, rotation);
                assert_eq!(
                    hit.rgb,
                    texel(u, v),
                    "{face:?} rotation {rotation} at ({a}, {b})"
                );
                assert!(!hit.fallback);
            }
        }
    }
}

#[test]
fn a_quad_has_the_same_texel_from_behind() {
    // A quad in the plane z = 8 of its block (local), front towards +z (south).
    let quad = Part::quad(
        [
            [0.0, 16.0, 8.0],
            [16.0, 16.0, 8.0],
            [16.0, 0.0, 8.0],
            [0.0, 0.0, 8.0],
        ],
        ModelFace::new("coords"),
        Material::plain(Opacity::Opaque),
    );
    let model = Model {
        parts: vec![quad],
        fallback: false,
    };
    let (scene, registry) = scene_of(&[("q", [8, 8, 8])], vec![("q", model)], 16);
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    for (a, b) in [(0.1, 0.1), (0.9, 0.1), (0.1, 0.9), (0.9, 0.9)] {
        let (x, y) = (8.0 + a, 8.0 + 1.0 - b);
        // From the south the image reads left to right in +x.
        let front = tracer.trace([x, y, 12.0], [0.0, 0.0, -1.0]).unwrap();
        assert_eq!(front.rgb, texel(a, b), "front ({a}, {b})");
        // From the north the picture is seen mirrored, but the point has the same texel.
        let back = tracer.trace([x, y, 4.0], [0.0, 0.0, 1.0]).unwrap();
        assert_eq!(back.rgb, texel(a, b), "back ({a}, {b})");
        // The quad is half way through its block.
        assert!((front.t - (12.0 - 8.5)).abs() < 1e-5);
    }
    // Outside the block nothing is met.
    assert!(tracer.trace([20.0, 8.5, 12.0], [0.0, 0.0, -1.0]).is_none());
}

#[test]
fn a_flat_quad_blocks_light_from_below_only_at_its_opaque_texel() {
    // A quad 1/64 block above a floor, front up, with one opaque texel at (2, 3).
    let quad = Part::quad(
        [
            [0.0, 0.25, 0.0],
            [16.0, 0.25, 0.0],
            [16.0, 0.25, 16.0],
            [0.0, 0.25, 16.0],
        ],
        ModelFace::new("dot"),
        Material::plain(Opacity::Cutout),
    );
    let model = Model {
        parts: vec![quad],
        fallback: false,
    };
    let (scene, registry) = scene_of(
        &[("q", [8, 8, 8]), ("f", [8, 7, 8])],
        vec![("q", model), ("f", cube("white", Opacity::Opaque))],
        16,
    );
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let up = [0.0, 1.0, 0.0];
    let under = |tx: f64, tz: f64| {
        let o = [8.0 + (tx + 0.5) / 16.0, 8.001, 8.0 + (tz + 0.5) / 16.0];
        tracer.transmittance(o, up, None)
    };
    assert_eq!(under(2.0, 3.0), [0.0; 3]);
    // The mirrored texel and others are clear.
    assert_eq!(under(13.0, 3.0), [1.0; 3]);
    assert_eq!(under(2.0, 12.0), [1.0; 3]);
    assert_eq!(under(8.0, 8.0), [1.0; 3]);
}

#[test]
fn a_cutout_hole_shows_the_cell_behind() {
    let models = vec![
        ("leaf", cube("holes", Opacity::Cutout)),
        ("blue", cube("blue", Opacity::Opaque)),
    ];
    let (scene, registry) = scene_of(&[("leaf", [8, 8, 8]), ("blue", [8, 8, 6])], models, 16);
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    // Going north (-z) through the south face of the leaf cell: the left half (x < 8.5) is solid.
    let solid = tracer.trace([8.25, 8.5, 12.0], [0.0, 0.0, -1.0]).unwrap();
    assert_eq!(solid.rgb, [200, 0, 0]);
    assert!((solid.t - 3.0).abs() < 1e-5);
    // The right half is a hole: the ray goes on and meets the south face of the blue cell
    // (at z = 7, 5 blocks on), through the leaf cell and the empty cell between.
    let hole = tracer.trace([8.75, 8.5, 12.0], [0.0, 0.0, -1.0]).unwrap();
    assert_eq!(hole.rgb, [0, 0, 200]);
    assert!((hole.t - 5.0).abs() < 1e-5, "{}", hole.t);
    // With nothing behind the hole, the ray leaves the scene.
    assert!(tracer.trace([8.75, 12.5, 12.0], [0.0, 0.0, -1.0]).is_none());
}

#[test]
fn opaque_parts_ignore_the_alpha_of_the_texel() {
    let (scene, registry) = scene_of(
        &[("g", [8, 8, 8])],
        vec![("g", cube("ghost", Opacity::Opaque))],
        16,
    );
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let hit = shoot_at(&tracer, Face::Up, [8.5, 9.0, 8.5]).unwrap();
    assert_eq!(hit.rgb, [10, 200, 30]);
}

#[test]
fn missing_images_are_magenta_and_counted_as_fallback() {
    let models = vec![
        ("empty", cube("", Opacity::Opaque)),
        ("absent", cube("not/in/atlas", Opacity::Cutout)),
        ("fallback", Model::fallback()),
        ("blue", cube("blue", Opacity::Opaque)),
    ];
    let blocks = [
        ("empty", [2, 8, 8]),
        ("absent", [4, 8, 8]),
        ("fallback", [6, 8, 8]),
        ("blue", [8, 8, 8]),
    ];
    let (scene, registry) = scene_of(&blocks, models, 16);
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    for (name, x) in [("empty", 2.5), ("absent", 4.5), ("fallback", 6.5)] {
        let hit = shoot_at(&tracer, Face::Up, [x, 9.0, 8.5]).unwrap();
        assert_eq!((hit.rgb, hit.fallback), ([255, 0, 255], true), "{name}");
    }
    let hit = shoot_at(&tracer, Face::Up, [8.5, 9.0, 8.5]).unwrap();
    assert_eq!((hit.rgb, hit.fallback), ([0, 0, 200], false));
}

/// A small deterministic generator for the tests.
fn lcg(state: &mut u64) -> f64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    (*state >> 11) as f64 / (1u64 << 53) as f64
}

/// The distance at which the ray enters the unit cube at `cell`, if it does.
fn enters(o: [f64; 3], d: [f64; 3], cell: [i32; 3]) -> Option<f64> {
    let (mut t0, mut t1) = (0.0f64, f64::INFINITY);
    for a in 0..3 {
        let (lo, hi) = (f64::from(cell[a]), f64::from(cell[a]) + 1.0);
        let (mut near, mut far) = ((lo - o[a]) / d[a], (hi - o[a]) / d[a]);
        if near > far {
            std::mem::swap(&mut near, &mut far);
        }
        t0 = t0.max(near);
        t1 = t1.min(far);
    }
    (t0 <= t1).then_some(t0)
}

#[test]
fn the_walk_finds_the_nearest_cube_like_a_brute_force_search() {
    let mut state = 12345u64;
    let side = 40;
    let mut blocks = Vec::new();
    let mut positions: Vec<[i32; 3]> = Vec::new();
    while positions.len() < 1500 {
        let p = [0, 1, 2].map(|_| (lcg(&mut state) * f64::from(side)) as i32);
        if !positions.contains(&p) {
            positions.push(p);
            blocks.push(("blue", p));
        }
    }
    let (scene, registry) = scene_of(&blocks, vec![("blue", cube("blue", Opacity::Opaque))], side);
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let (mut hits, mut misses) = (0, 0);
    for _ in 0..3000 {
        // Origins from a little way outside the box, so some rays start outside.
        let o = [0, 1, 2].map(|_| lcg(&mut state) * f64::from(side + 20) - 10.0);
        let d = [0, 1, 2].map(|_| lcg(&mut state) * 2.0 - 1.0);
        let len = d.iter().map(|c| c * c).sum::<f64>().sqrt();
        let d = d.map(|c| c / len);
        // A ray that starts inside a block sees its inside faces culled; skip those.
        let inside = positions
            .iter()
            .any(|p| (0..3).all(|a| o[a] >= f64::from(p[a]) && o[a] < f64::from(p[a]) + 1.0));
        if inside {
            continue;
        }
        let expected = positions
            .iter()
            .filter_map(|&p| enters(o, d, p))
            .min_by(f64::total_cmp);
        let got = tracer.trace(o, d);
        match (expected, got) {
            (None, None) => misses += 1,
            (Some(e), Some(g)) => {
                assert!(
                    (e - g.t).abs() < 1e-6,
                    "expected {e}, got {} for {o:?} {d:?}",
                    g.t
                );
                hits += 1;
            }
            (e, g) => panic!("expected {e:?}, got {g:?} for {o:?} {d:?}"),
        }
    }
    assert!(hits > 500 && misses > 100, "{hits} hits, {misses} misses");
}

fn test_scene() -> (Scene, Registry) {
    let mut state = 99u64;
    let mut blocks = Vec::new();
    for _ in 0..120 {
        let p = [0, 1, 2].map(|_| (lcg(&mut state) * 24.0) as i32);
        blocks.push((if p[0] % 2 == 0 { "blue" } else { "coords" }, p));
    }
    blocks.sort_by_key(|b| b.1);
    blocks.dedup_by_key(|b| b.1);
    blocks.push(("pink", [12, 12, 12]));
    scene_of(
        &blocks,
        vec![
            ("blue", cube("blue", Opacity::Opaque)),
            ("coords", cube("coords", Opacity::Opaque)),
            ("pink", Model::fallback()),
        ],
        24,
    )
}

fn camera(w: u32, h: u32) -> Camera {
    Camera {
        eye: [-6.5, 14.2, -5.5],
        yaw: 315.0,
        pitch: 12.0,
        fov: 80.0,
        horizontal_fov: false,
        width: w,
        height: h,
        ortho: None,
        blur: 0.0,
        sharp: f64::INFINITY,
        panorama: false,
    }
}

#[test]
fn the_image_is_the_same_for_any_number_of_threads() {
    let (scene, registry) = test_scene();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let run = |threads, samples| {
        let settings = Settings {
            samples,
            seed: 5,
            threads: Some(threads),
        };
        render(&tracer, &camera(48, 32), &settings).unwrap()
    };
    for samples in [1, 3] {
        let one = run(1, samples);
        let four = run(4, samples);
        assert_eq!(one.image, four.image);
        assert_eq!(one.stats.checksum, four.stats.checksum);
        assert_eq!(one.stats.magenta_pixels, four.stats.magenta_pixels);
        assert_eq!(run(1, samples).image, one.image);
    }
    let (single, many) = (run(2, 1), run(2, 3));
    // More samples change edges, not which pixels are magenta (the centre sample decides).
    assert_eq!(single.stats.magenta_pixels, many.stats.magenta_pixels);
    assert_ne!(single.image, many.image);
    // The default pool gives the same image too.
    let settings = Settings::default();
    let default = render(&tracer, &camera(48, 32), &settings).unwrap();
    assert_eq!(default.image, single.image);
    assert_eq!(single.stats.samples, 1);
    assert_eq!((many.stats.width, many.stats.height), (48, 32));
}

#[test]
fn sky_and_magenta_in_a_render() {
    let (scene, registry) = scene_of(
        &[("pink", [8, 8, 8])],
        vec![("pink", Model::fallback())],
        16,
    );
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    // Looking south from the north side of the block, in the middle of the image.
    let cam = Camera {
        eye: [8.5, 8.5, 3.5],
        yaw: 0.0,
        pitch: 0.0,
        fov: 60.0,
        horizontal_fov: false,
        width: 21,
        height: 21,
        ortho: None,
        blur: 0.0,
        sharp: f64::INFINITY,
        panorama: false,
    };
    let out = render(&tracer, &cam, &Settings::default()).unwrap();
    let at = |x: usize, y: usize| {
        let i = (y * 21 + x) * 3;
        out.image.rgb[i..i + 3].to_vec()
    };
    assert_eq!(at(10, 10), [255, 0, 255]);
    assert_eq!(at(0, 0), SKY);
    assert!(out.stats.magenta_pixels > 0);
    assert_eq!(out.stats.magenta_pixels, {
        let n = out
            .image
            .rgb
            .chunks(3)
            .filter(|p| *p == [255, 0, 255])
            .count();
        n as u64
    });
    // The pixel counts are 3 per pixel in the image.
    assert_eq!(out.image.rgb.len(), 21 * 21 * 3);
    assert!(
        render(
            &tracer,
            &cam,
            &Settings {
                samples: 0,
                ..Settings::default()
            }
        )
        .is_err()
    );
}

#[test]
fn cube_part_is_usable_here() {
    // The helper the models use for full blocks: a face is hit from outside only.
    let part = cube_part(
        Face::ALL.map(|_| ModelFace::new("blue")),
        Material::plain(Opacity::Opaque),
    );
    let model = Model {
        parts: vec![part],
        fallback: false,
    };
    let (scene, registry) = scene_of(&[("c", [8, 8, 8])], vec![("c", model)], 16);
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    // From inside the block, its own faces are behind the ray: nothing is met.
    assert!(tracer.trace([8.5, 8.5, 8.5], [0.0, 1.0, 0.0]).is_none());
}

/// The linear light of an sRGB byte.
fn linear(v: u8) -> f64 {
    let c = f64::from(v) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// A camera 3 x 3 pixels wide looking at (`x`, `y`, `z`) from `eye`, 1 degree across.
fn narrow(eye: [f64; 3], yaw: f64, pitch: f64) -> Camera {
    Camera {
        eye,
        yaw,
        pitch,
        fov: 1.0,
        horizontal_fov: false,
        width: 3,
        height: 3,
        ortho: None,
        blur: 0.0,
        sharp: f64::INFINITY,
        panorama: false,
    }
}

#[test]
fn an_open_white_face_under_the_full_moon_has_its_light() {
    let (scene, registry) = scene_of(
        &[("white", [8, 8, 8])],
        vec![("white", cube("white", Opacity::Opaque))],
        16,
    );
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    // Midnight: the moon straight above.
    let path = PathSettings {
        sun: trace::sun_at_time(18000.0),
        ..PathSettings::default()
    };
    let settings = Settings {
        samples: 4000,
        seed: 3,
        threads: None,
    };
    let cam = narrow([8.5, 14.0, 8.5], 0.0, 90.0);
    let out = render_path(&tracer, &cam, &settings, &path).unwrap();
    // 0.75 of the moonlight from the moon, 0.25 of it from the sky, and the sky's own 0.005.
    for (k, &l) in out.linear[12..15].iter().enumerate() {
        let m = trace::MOONLIGHT[k];
        let want = 0.75 * m + 0.25 * m + 0.25 * 0.005;
        assert!(
            (l / want - 1.0).abs() < 0.01,
            "channel {k}: {l}, not {want}"
        );
    }
}

/// A floor of the image `white` over x and z 4 to 11, with `wall` a wall on it at x = 8, and a
/// camera that looks straight down.
fn floor_under_an_even_light(colour: [u8; 3], wall: bool) -> (Scene, Registry, Atlas) {
    let mut blocks = Vec::new();
    for x in 4..12 {
        for z in 4..12 {
            blocks.push(("white", [x, 0, z]));
        }
        if wall {
            for y in 1..4 {
                blocks.push(("white", [8, y, x]));
            }
        }
    }
    let (scene, registry) = scene_of(&blocks, vec![("white", cube("white", Opacity::Opaque))], 16);
    let mut b = AtlasBuilder::new();
    let [r, g, b_] = colour;
    b.add("white", 16, 16, solid([r, g, b_, 255])).unwrap();
    (scene, registry, b.build(4))
}

#[test]
fn open_ground_shows_its_stored_colour_times_the_places_factor() {
    let (scene, registry, atlas) = floor_under_an_even_light([180; 3], false);
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let cam = narrow([6.5, 8.0, 8.5], 0.0, 90.0);
    for (place, factor) in [
        (Place::NETHER, [0.887, 0.887, 0.887]),
        (Place::End { glow: true }, [0.63, 0.729, 0.683]),
    ] {
        let path = PathSettings {
            place,
            ..PathSettings::default()
        };
        let out = render_path(&tracer, &cam, &Settings::default(), &path).unwrap();
        for (&got, factor) in out.image.rgb[12..15].iter().zip(factor) {
            let want = 180.0 * factor;
            assert!(
                (f64::from(got) - want).abs() <= 2.0,
                "{place:?}: {got}, not {want}"
            );
        }
    }
}

#[test]
fn fog_in_the_nether_counts_from_where_the_ray_enters_the_box() {
    let (scene, registry, atlas) = floor_under_an_even_light([180; 3], false);
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let seen = |place, height: f64, fog: f32| {
        let cam = narrow([6.5, height, 8.5], 0.0, 90.0);
        let path = PathSettings {
            place,
            fog,
            ..PathSettings::default()
        };
        render_path(&tracer, &cam, &Settings::default(), &path)
            .unwrap()
            .linear[12]
    };
    // 200 blocks above the box, whose top is 15 blocks above the floor.
    let clear = seen(Place::NETHER, 216.0, 0.0);
    assert_eq!(seen(Place::NETHER, 216.0, 96.0), clear);
    assert_ne!(
        seen(Place::End { glow: false }, 216.0, 96.0),
        seen(Place::End { glow: false }, 216.0, 0.0)
    );
    // From inside, 7 blocks above the floor, the fog is that of the way from the eye.
    let s = (7.0 - 0.2 * 8.0) / (0.8 * 8.0);
    let share = (s * s * (3.0 - 2.0 * s)) as f32;
    let Place::Nether { fog } = Place::NETHER else {
        unreachable!()
    };
    let want = seen(Place::NETHER, 8.0, 0.0) * (1.0 - share) + trace::to_linear(fog[0]) * share;
    let got = seen(Place::NETHER, 8.0, 8.0);
    assert!((got - want).abs() < 1e-3, "{got} {want}");
}

#[test]
fn clouds_dim_the_sun_and_cover_the_land_in_perspective_views() {
    let (scene, registry, atlas) = floor_under_an_even_light([180; 3], false);
    // A cloud over the cell that holds the floor.
    let mut rgba = vec![0; 16 * 16 * 4];
    rgba[3] = 255;
    let pictures = trace::sky_pictures(None, None, Some((16, &rgba)));
    let tracer =
        Tracer::new(&scene, &registry, &atlas, &TintColours::default()).with_sky_pictures(pictures);
    let seen = |height: f64, ortho: Option<f64>, clouds: bool| {
        let mut cam = narrow([6.5, height, 8.5], 0.0, 90.0);
        cam.ortho = ortho;
        let path = PathSettings {
            sun: trace::sun_at_time(6000.0),
            clouds,
            ..PathSettings::default()
        };
        let out = render_path(&tracer, &cam, &Settings::default(), &path).unwrap();
        out.linear[13]
    };
    // 0.75 of the light is the sun's, and 0.7 of that is kept off.
    let shaded = seen(8.0, None, true);
    let ratio = shaded / seen(8.0, None, false);
    assert!((ratio - 0.475).abs() < 0.02, "{ratio}");
    // From above, the white top of the cloud covers 0.6 of the floor.
    let got = seen(200.0, None, true);
    assert!((got - (0.6 + 0.4 * shaded)).abs() < 0.01, "{got} {shaded}");
    // Within the cloud, its cell is passed.
    let within = seen(194.0, None, true);
    assert!((within - shaded).abs() < 0.01, "{within} {shaded}");
    assert_eq!(seen(8.0, Some(0.1), true), seen(8.0, Some(0.1), false));
    // At another height: the same shadow below them, their top from above, nothing between
    // them and the floor.
    let moved = |height: f64| {
        let path = PathSettings {
            sun: trace::sun_at_time(6000.0),
            cloud_height: 300.0,
            ..PathSettings::default()
        };
        let cam = narrow([6.5, height, 8.5], 0.0, 90.0);
        let out = render_path(&tracer, &cam, &Settings::default(), &path).unwrap();
        out.linear[13]
    };
    assert!((moved(200.0) - shaded).abs() < 0.01);
    assert!((moved(310.0) - (0.6 + 0.4 * shaded)).abs() < 0.01);
}

#[test]
fn a_corner_is_darker_than_open_ground_under_an_even_light() {
    let (scene, registry, atlas) = floor_under_an_even_light([180; 3], true);
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let path = PathSettings {
        place: Place::NETHER,
        ..PathSettings::default()
    };
    let settings = Settings {
        samples: 4000,
        seed: 3,
        threads: None,
    };
    let at = |x: f64| {
        let out = render_path(&tracer, &narrow([x, 8.0, 8.5], 0.0, 90.0), &settings, &path);
        out.unwrap().linear[13]
    };
    let (corner, open) = (at(7.8), at(5.5));
    assert!(corner < 0.85 * open, "{corner} {open}");
}

#[test]
fn an_open_white_face_at_noon_reflects_radiance_one() {
    let (scene, registry) = scene_of(
        &[("white", [8, 8, 8])],
        vec![("white", cube("white", Opacity::Opaque))],
        16,
    );
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    // Straight down at the top face, half a stop dark so the average does not clip.
    let cam = narrow([8.5, 14.0, 8.5], 0.0, 90.0);
    let path = PathSettings {
        depth: 1,
        exposure: -1.0,
        ..PathSettings::default()
    };
    let settings = Settings {
        samples: 2000,
        seed: 3,
        threads: None,
    };
    let out = render_path(&tracer, &cam, &settings, &path).unwrap();
    for px in out.image.rgb.chunks(3) {
        // Sky light is grey, so every channel is 1.
        for &c in px {
            let l = 2.0 * linear(c);
            assert!((l - 1.0).abs() < 0.02, "average {l}");
        }
    }
}

#[test]
fn a_face_in_shadow_gets_no_sun() {
    let lit = |roof: bool| {
        let mut blocks = vec![("white", [8, 8, 8])];
        if roof {
            blocks.push(("white", [8, 10, 8]));
        }
        let (scene, registry) =
            scene_of(&blocks, vec![("white", cube("white", Opacity::Opaque))], 16);
        let atlas = atlas();
        let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
        // Looking south, level with the gap between the cubes, at the top face of the lower one.
        let cam = narrow([8.5, 9.6, 4.0], 0.0, 7.6);
        // Depth 0 is the sun term alone.
        let path = PathSettings {
            depth: 0,
            ..PathSettings::default()
        };
        let settings = Settings {
            samples: 8,
            ..Settings::default()
        };
        render_path(&tracer, &cam, &settings, &path).unwrap().image
    };
    assert!(lit(true).rgb.iter().all(|&v| v == 0), "{:?}", lit(true).rgb);
    assert!(lit(false).rgb.iter().all(|&v| v > 100));
}

#[test]
fn path_images_are_the_same_for_any_number_of_threads() {
    let (scene, registry) = test_scene();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let run = |threads| {
        let settings = Settings {
            samples: 4,
            seed: 9,
            threads: Some(threads),
        };
        let path = PathSettings {
            depth: 3,
            ..PathSettings::default()
        };
        render_path(&tracer, &camera(48, 32), &settings, &path).unwrap()
    };
    let (one, four) = (run(1), run(4));
    assert_eq!(one.image, four.image);
    assert_eq!(one.stats.checksum, four.stats.checksum);
    assert_eq!(run(2).image, one.image);
    assert_eq!(one.stats.magenta_pixels, four.stats.magenta_pixels);
}

/// A small path render with an exposure that pushes the lit faces and the sun into the shoulder.
fn bright_path_render() -> trace::Render {
    let (scene, registry) = test_scene();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let settings = Settings {
        samples: 4,
        seed: 5,
        threads: Some(2),
    };
    let path = PathSettings {
        depth: 2,
        exposure: 1.0,
        ..PathSettings::default()
    };
    render_path(&tracer, &camera(48, 32), &settings, &path).unwrap()
}

#[test]
fn exr_reads_back_the_linear_image_exactly() {
    let out = bright_path_render();
    let dir = std::env::temp_dir().join("lumlith-trace-exr-test");
    let file = dir.join("linear.exr");
    trace::write_exr(&file, 48, 32, &out.linear).unwrap();
    let image = exr::prelude::read_first_rgba_layer_from_file(
        &file,
        |size, _| vec![0f32; size.width() * size.height() * 3],
        |buf: &mut Vec<f32>, pos, (r, g, b, _a): (f32, f32, f32, f32)| {
            let i = (pos.y() * 48 + pos.x()) * 3;
            buf[i..i + 3].copy_from_slice(&[r, g, b]);
        },
    )
    .unwrap();
    assert_eq!(image.layer_data.channel_data.pixels, out.linear);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_16_bit_and_8_bit_outputs_agree() {
    let out = bright_path_render();
    assert_eq!(out.rgb16.len(), out.image.rgb.len());
    let mut off_by_one = 0;
    for (&v16, &v8) in out.rgb16.iter().zip(&out.image.rgb) {
        let d = (f64::from(v16) / 257.0).round() as i32 - i32::from(v8);
        assert!(d.abs() <= 1, "{v16} {v8}");
        off_by_one += usize::from(d != 0);
    }
    println!("16-bit values one off from the 8-bit value: {off_by_one}");
    assert!(out.stats.clipped_pixels > 0);
}

/// A full white cube of light level `level`.
fn lamp(level: f32) -> Model {
    Model::cube(
        Face::ALL.map(|_| ModelFace::new("white")),
        Material {
            emission: level,
            ..Material::plain(Opacity::Opaque)
        },
    )
}

/// A white floor cell (9, 0, 8) beside a lamp at (8, 1, 8), and a camera above the floor cell.
fn lamp_by_the_floor(level: f32) -> (Scene, Registry) {
    scene_of(
        &[("white", [9, 0, 8]), ("lamp", [8, 1, 8])],
        vec![
            ("white", cube("white", Opacity::Opaque)),
            ("lamp", lamp(level)),
        ],
        16,
    )
}

#[test]
fn a_level_15_lamp_lights_the_floor_beside_it_to_daylight() {
    let (scene, registry) = lamp_by_the_floor(15.0);
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    assert_eq!(tracer.emitter_cells(), 1);
    // Midnight: no sun, but the moon and its sky. The linear output is read, so nothing clips.
    let cam = narrow([9.5, 6.0, 8.5], 0.0, 90.0);
    let path = PathSettings {
        depth: 1,
        sun: trace::sun_at_time(18000.0),
        ..PathSettings::default()
    };
    let settings = Settings {
        samples: 40000,
        seed: 3,
        threads: None,
    };
    // What the moon and the sky alone give the floor beside an unlit lamp, taken away from the
    // pictures below; the lamp's own light is what is measured.
    let (scene, registry) = lamp_by_the_floor(0.0);
    let dark = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let dark = render_path(&dark, &cam, &settings, &path).unwrap().linear;
    let out = render_path(&tracer, &cam, &settings, &path).unwrap();
    // The centre pixel looks at the point itself; the others see it a few percent nearer or
    // further from the lamp.
    for (lit, unlit) in out.linear[12..15].iter().zip(&dark[12..15]) {
        let l = lit - unlit;
        assert!((l - 1.0).abs() < 0.02, "average {l}");
    }
    // A lamp of level 5 casts a third as much.
    let (scene, registry) = lamp_by_the_floor(5.0);
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let out = render_path(&tracer, &cam, &settings, &path).unwrap();
    let l = out.linear[12] - dark[12];
    assert!((l - 1.0 / 3.0).abs() < 0.01, "average {l}");
}

#[test]
fn a_lamp_is_seen_as_its_texture_at_night() {
    let (scene, registry) = lamp_by_the_floor(15.0);
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    // Looking at the lamp's west face from outside.
    let cam = narrow([4.0, 1.5, 8.5], 270.0, 0.0);
    let path = PathSettings {
        depth: 3,
        sun: trace::sun_at_time(18000.0),
        tone: trace::Tone::None,
        ..PathSettings::default()
    };
    let out = render_path(&tracer, &cam, &Settings::default(), &path).unwrap();
    assert!(
        out.image.rgb.iter().all(|&v| v == 255),
        "{:?}",
        out.image.rgb
    );
}

/// A torch-sized emitter: a box 2 x 10 x 2 (1/16 block) standing in the middle of its cell.
fn small_lamp() -> Model {
    Model {
        parts: vec![Part::boxed(
            [7.0, 0.0, 7.0],
            [9.0, 10.0, 9.0],
            Face::ALL.map(|_| Some(ModelFace::new("white"))),
            Material {
                emission: 14.0,
                ..Material::plain(Opacity::Opaque)
            },
        )],
        fallback: false,
    }
}

#[test]
fn aimed_rays_keep_the_mean_light_of_a_small_emitter() {
    // A white floor of 5 x 5 cells, a small lamp on it, and a block that shades part of it.
    let mut blocks = vec![("lamp", [8, 1, 8]), ("white", [10, 1, 8])];
    for x in 6..11 {
        for z in 6..11 {
            blocks.push(("white", [x, 0, z]));
        }
    }
    let (scene, registry) = scene_of(
        &blocks,
        vec![
            ("white", cube("white", Opacity::Opaque)),
            ("lamp", small_lamp()),
        ],
        16,
    );
    let atlas = atlas();
    let mut tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    assert_eq!(tracer.emitter_cells(), 1);
    // Midnight, looking down at the floor beside the lamp; the linear light is compared.
    let cam = Camera {
        eye: [6.5, 3.0, 8.5],
        yaw: 0.0,
        pitch: 90.0,
        fov: 20.0,
        horizontal_fov: false,
        width: 8,
        height: 8,
        ortho: None,
        blur: 0.0,
        sharp: f64::INFINITY,
        panorama: false,
    };
    let path = PathSettings {
        depth: 3,
        sun: trace::sun_at_time(18000.0),
        tone: trace::Tone::None,
        ..PathSettings::default()
    };
    let settings = Settings {
        samples: 400000,
        seed: 4,
        threads: None,
    };
    let mean = |t: &Tracer| {
        let out = render_path(t, &cam, &settings, &path).unwrap();
        let n = (out.linear.len() / 3) as f64;
        let mut m = [0.0f64; 3];
        for px in out.linear.chunks(3) {
            for k in 0..3 {
                m[k] += f64::from(px[k]) / n;
            }
        }
        m
    };
    let aimed = mean(&tracer);
    tracer.set_aimed_rays(false);
    let old = mean(&tracer);
    println!("aimed {aimed:?} old {old:?}");
    for k in 0..3 {
        assert!(old[k] > 0.0);
        assert!((aimed[k] / old[k] - 1.0).abs() < 0.01, "{aimed:?} {old:?}");
    }
}

// ---- See-through surfaces ----

/// An image: left half alpha 255, right half alpha `right`, both with colour `rgb`.
fn halves(rgb: [u8; 3], right: u8) -> Vec<u8> {
    (0..16)
        .flat_map(|_| {
            (0..16).flat_map(move |x| {
                let a = if x < 8 { 255 } else { right };
                [rgb[0], rgb[1], rgb[2], a]
            })
        })
        .collect()
}

fn see_atlas() -> Atlas {
    let mut b = AtlasBuilder::new();
    b.add("water", 16, 16, solid([100, 140, 200, 255])).unwrap();
    b.add("blue", 16, 16, solid([0, 0, 200, 255])).unwrap();
    // Clear glass: alpha 255 in the left half and 0 in the right half.
    b.add("glass", 16, 16, halves([200, 220, 230], 0)).unwrap();
    b.add("stained", 16, 16, solid([200, 20, 20, 102])).unwrap();
    b.build(4)
}

fn blend(medium: Medium) -> Material {
    Material {
        opacity: Opacity::Blend,
        emission: 0.0,
        medium,
        shade_up: false,
        ior: 0.0,
    }
}

/// A cube of a blend material.
fn blend_cube(image: &str, medium: Medium) -> Model {
    cube_of(image, blend(medium), 16.0)
}

/// A box from the bottom of the cell up to `height` (in 1/16 block).
fn cube_of(image: &str, material: Material, height: f32) -> Model {
    let faces = Face::ALL.map(|_| Some(ModelFace::new(image)));
    Model {
        parts: vec![Part::boxed([0.0; 3], [16.0, height, 16.0], faces, material)],
        fallback: false,
    }
}

/// Follows a ray through partial surfaces, returning every surface it stops at or passes.
fn crossings(tracer: &Tracer, mut origin: [f64; 3], dir: [f64; 3]) -> Vec<Hit> {
    let mut out = Vec::new();
    let mut skip = None;
    while let Some(hit) = tracer.trace_skipping(origin, dir, skip) {
        out.push(hit);
        if hit.coverage >= 1.0 {
            break;
        }
        origin = [0, 1, 2].map(|k| origin[k] + dir[k] * hit.t);
        skip = Some(hit.spot);
    }
    out
}

#[test]
fn water_covers_by_the_biome_transparency() {
    let models = vec![("w", blend_cube("water", Medium::Water))];
    let (scene, registry) = scene_of(&[("w", [8, 8, 8])], models, 16);
    let atlas = see_atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let hit = tracer.trace([8.5, 8.5, 12.0], [0.0, 0.0, -1.0]).unwrap();
    assert!((hit.coverage - 0.65).abs() < 1e-6, "{}", hit.coverage);
    let tints = TintColours {
        water_coverage: 0.4,
        ..TintColours::default()
    };
    let tracer = Tracer::new(&scene, &registry, &atlas, &tints);
    let hit = tracer.trace([8.5, 8.5, 12.0], [0.0, 0.0, -1.0]).unwrap();
    assert!((hit.coverage - 0.4).abs() < 1e-6);
}

#[test]
fn clear_glass_is_all_or_nothing() {
    let models = vec![("g", blend_cube("glass", Medium::None))];
    let (scene, registry) = scene_of(&[("g", [8, 8, 8])], models, 16);
    let atlas = see_atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    // Facing south, +x is to the right: the left half of the image is alpha 255.
    let solid = tracer.trace([8.25, 8.5, 12.0], [0.0, 0.0, -1.0]).unwrap();
    assert_eq!(solid.coverage, 1.0);
    assert_eq!(solid.rgb, [200, 220, 230]);
    // The clear half is passed, and so is the back face of the cell.
    assert!(tracer.trace([8.75, 8.5, 12.0], [0.0, 0.0, -1.0]).is_none());
}

#[test]
fn faces_between_cells_of_one_medium_are_skipped() {
    let models = vec![
        ("w", blend_cube("water", Medium::Water)),
        ("low", cube_of("water", blend(Medium::Water), 8.0)),
    ];
    let atlas = see_atlas();
    let dir = [1.0, 0.0, 0.0];

    // Two water cells side by side: from inside the first, the inner face is not drawn.
    let (scene, registry) = scene_of(&[("w", [8, 8, 8]), ("w", [9, 8, 8])], models.clone(), 16);
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    assert!(tracer.trace([8.5, 8.5, 8.5], dir).is_none());
    // With a gap between them it is drawn.
    let (scene, registry) = scene_of(&[("w", [8, 8, 8]), ("w", [10, 8, 8])], models.clone(), 16);
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let hit = tracer.trace([8.5, 8.5, 8.5], dir).unwrap();
    assert!((hit.t - 1.5).abs() < 1e-5);

    // Low water at x = 8, a full cell at x = 9: the part of the side beside the low water is
    // skipped, the part above it is drawn.
    let (scene, registry) = scene_of(&[("low", [8, 8, 8]), ("w", [9, 8, 8])], models, 16);
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    assert!(tracer.trace([8.5, 8.25, 8.5], dir).is_none());
    let hit = tracer.trace([8.5, 8.9, 8.5], dir).unwrap();
    assert!((hit.t - 0.5).abs() < 1e-5);
}

#[test]
fn faces_between_cells_of_one_glass_are_skipped() {
    let models = vec![
        ("g", blend_cube("glass", Medium::None)),
        ("s", blend_cube("stained", Medium::None)),
    ];
    let atlas = see_atlas();
    let dir = [1.0, 0.0, 0.0];
    // Two glass cells: the inner face is skipped (the left half of its image is solid).
    let (scene, registry) = scene_of(&[("g", [8, 8, 8]), ("g", [9, 8, 8])], models.clone(), 16);
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    assert!(tracer.trace([8.5, 8.5, 8.25], dir).is_none());
    // Glass beside stained glass: a different block, so the face is drawn.
    let (scene, registry) = scene_of(&[("g", [8, 8, 8]), ("s", [9, 8, 8])], models, 16);
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let hit = tracer.trace([8.5, 8.5, 8.25], dir).unwrap();
    assert!((hit.coverage - 102.0 / 255.0).abs() < 1e-6);
    assert!((hit.t - 0.5).abs() < 1e-5);
}

#[test]
fn albedo_mixes_the_surfaces_front_to_back() {
    let models = vec![
        ("w", blend_cube("water", Medium::Water)),
        ("blue", cube("blue", Opacity::Opaque)),
    ];
    let (scene, registry) = scene_of(&[("w", [8, 8, 6]), ("blue", [8, 8, 8])], models, 16);
    let atlas = see_atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let cam = Camera {
        eye: [8.5, 8.5, 3.5],
        yaw: 0.0,
        pitch: 0.0,
        fov: 10.0,
        horizontal_fov: false,
        width: 1,
        height: 1,
        ortho: None,
        blur: 0.0,
        sharp: f64::INFINITY,
        panorama: false,
    };
    let out = render(&tracer, &cam, &Settings::default()).unwrap();
    // 0.65 of the water, then 0.35 of the blue block behind it.
    let want = [65i32, 91, 200];
    for (got, want) in out.image.rgb.iter().zip(want) {
        assert!((i32::from(*got) - want).abs() <= 1, "{:?}", out.image.rgb);
    }
    assert_eq!(out.stats.see_through_pixels, 1);
    // Nothing behind the water: the rest is the sky colour.
    let (scene, registry) = scene_of(
        &[("w", [8, 8, 6])],
        vec![("w", blend_cube("water", Medium::Water))],
        16,
    );
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let out = render(&tracer, &cam, &Settings::default()).unwrap();
    let want = [
        (0.65 * 100.0 + 0.35 * f64::from(SKY[0])) as i32,
        (0.65 * 140.0 + 0.35 * f64::from(SKY[1])) as i32,
        (0.65 * 200.0 + 0.35 * f64::from(SKY[2])) as i32,
    ];
    for (got, want) in out.image.rgb.iter().zip(want) {
        assert!((i32::from(*got) - want).abs() <= 1, "{:?}", out.image.rgb);
    }
}

#[test]
fn a_shadow_ray_keeps_the_light_a_partial_surface_lets_through() {
    let models = vec![
        ("w", blend_cube("water", Medium::Water)),
        ("blue", cube("blue", Opacity::Opaque)),
    ];
    let atlas = see_atlas();
    let up = [0.0, 1.0, 0.0];
    let (scene, registry) = scene_of(&[("w", [8, 10, 8])], models.clone(), 16);
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    // One water cell above: 0.35 of the light.
    let lit = tracer.transmittance([8.5, 8.5, 8.5], up, None);
    assert!(lit.iter().all(|v| (v - 0.35).abs() < 1e-6), "{lit:?}");
    // Free sky: all of it. An opaque cell: none.
    assert_eq!(tracer.transmittance([2.5, 8.5, 2.5], up, None), [1.0; 3]);
    let (scene, registry) = scene_of(&[("w", [8, 10, 8]), ("blue", [8, 12, 8])], models, 16);
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    assert_eq!(tracer.transmittance([8.5, 8.5, 8.5], up, None), [0.0; 3]);
}

#[test]
fn a_ray_follows_partial_surfaces_one_after_another() {
    let models = vec![("w", blend_cube("water", Medium::Water))];
    // Two cells with a gap: two partial hits, one per cell's near face.
    let (scene, registry) = scene_of(&[("w", [8, 8, 6]), ("w", [8, 8, 9])], models, 16);
    let atlas = see_atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let list = crossings(&tracer, [8.5, 8.5, 3.5], [0.0, 0.0, 1.0]);
    assert_eq!(list.len(), 2);
    assert!(list.iter().all(|h| (h.coverage - 0.65).abs() < 1e-6));
}

/// A water column with a sloped top: `heights` are north-west, north-east, south-east and
/// south-west, in 1/16 block.
fn liquid_of(image: &str, heights: [f32; 4]) -> Model {
    let faces = Face::ALL.map(|_| Some(ModelFace::new(image)));
    Model {
        parts: vec![blocks::Part {
            shape: blocks::Shape::Liquid {
                heights,
                flow: None,
                faces,
            },
            material: blend(Medium::Water),
        }],
        fallback: false,
    }
}

#[test]
fn the_side_between_two_sloped_cells_is_skipped_where_water_covers_it() {
    // Cell a has its east edge at 8, cell b its west edge at 8 (the same height), and cell c
    // its west edge at 12.
    let models = vec![
        ("a", liquid_of("water", [12.0, 8.0, 8.0, 12.0])),
        ("b", liquid_of("water", [8.0, 12.0, 12.0, 8.0])),
        ("c", liquid_of("water", [12.0, 12.0, 12.0, 12.0])),
    ];
    let atlas = see_atlas();
    let dir = [1.0, 0.0, 0.0];
    let tints = TintColours::default();

    // Two cells that share an edge: from inside the first, the inner side is skipped fully
    // (the ray at 4/16 and at 7.9/16 of the cell is under the edge).
    let (scene, registry) = scene_of(&[("a", [8, 8, 8]), ("b", [9, 8, 8])], models.clone(), 16);
    let tracer = Tracer::new(&scene, &registry, &atlas, &tints);
    for y in [8.25, 8.0 + 7.9 / 16.0] {
        assert!(tracer.trace([8.5, y, 8.5], dir).is_none(), "{y}");
    }
    // The same two cells with a gap: the side of the second is drawn.
    let (scene, registry) = scene_of(&[("a", [8, 8, 8]), ("b", [10, 8, 8])], models.clone(), 16);
    let tracer = Tracer::new(&scene, &registry, &atlas, &tints);
    let hit = tracer.trace([8.5, 8.25, 8.5], dir).unwrap();
    assert!((hit.t - 1.5).abs() < 1e-5);
    // Where the next cell's side is higher than the edge of the first, the part above that edge
    // is drawn: a's west edge is 12 high and its east edge 8; c's west edge is 12.
    let (scene, registry) = scene_of(&[("a", [8, 8, 8]), ("c", [9, 8, 8])], models, 16);
    let tracer = Tracer::new(&scene, &registry, &atlas, &tints);
    // Over a's surface (x 0.9 of the cell: its top is 8.4/16), at 10/16, above a and level
    // with c's side.
    let hit = tracer.trace([8.9, 8.0 + 10.0 / 16.0, 8.5], dir).unwrap();
    assert!((hit.t - 0.1).abs() < 1e-4, "{}", hit.t);
    assert_eq!(hit.normal, [-1.0, 0.0, 0.0]);
    // Under that edge it is skipped.
    assert!(tracer.trace([8.9, 8.0 + 5.0 / 16.0, 8.5], dir).is_none());
}

#[test]
fn a_sloped_top_has_a_sloped_normal() {
    let models = vec![("a", liquid_of("water", [4.0, 12.0, 12.0, 4.0]))];
    let (scene, registry) = scene_of(&[("a", [8, 8, 8])], models, 16);
    let atlas = see_atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    // The top rises from 4 at the west to 12 at the east: 8 at the middle.
    let hit = tracer.trace([8.5, 12.0, 8.5], [0.0, -1.0, 0.0]).unwrap();
    assert!(
        (hit.t - (12.0 - (8.0 + 8.0 / 16.0))).abs() < 1e-4,
        "{}",
        hit.t
    );
    assert!(hit.normal[0] < 0.0 && hit.normal[1] > 0.0 && hit.normal[2].abs() < 1e-6);
    // Its length is one.
    let len: f32 = hit.normal.iter().map(|c| c * c).sum::<f32>().sqrt();
    assert!((len - 1.0).abs() < 1e-5);
}

#[test]
fn a_part_with_an_index_of_refraction_mirrors_and_one_without_does_not() {
    let render = |ior: f32| {
        let material = Material {
            ior,
            ..blend(Medium::None)
        };
        let models = vec![("s", cube_of("stained", material, 16.0))];
        let (scene, registry) = scene_of(&[("s", [8, 8, 8])], models, 16);
        let atlas = see_atlas();
        let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
        // A grazing look at the top face.
        let cam = narrow([8.5, 9.3, 4.0], 0.0, 6.0);
        let settings = Settings {
            samples: 32,
            seed: 5,
            threads: Some(1),
        };
        let path = PathSettings {
            depth: 2,
            ..PathSettings::default()
        };
        render_path(&tracer, &cam, &settings, &path).unwrap().image
    };
    assert_eq!(render(0.0), render(0.0));
    assert_ne!(render(0.0), render(1.5));
}

#[test]
fn an_orthographic_top_view_shows_the_top_texels_one_to_one() {
    let (scene, registry) = scene_of(
        &[("coords", [8, 8, 8])],
        vec![("coords", cube("coords", Opacity::Opaque))],
        16,
    );
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    // Straight down, yaw 180 (the top of the image is north), over exactly the one block.
    let cam = Camera {
        eye: [8.5, 20.0, 8.5],
        yaw: 180.0,
        pitch: 90.0,
        fov: 60.0,
        horizontal_fov: false,
        width: 16,
        height: 16,
        ortho: Some(1.0),
        blur: 0.0,
        sharp: f64::INFINITY,
        panorama: false,
    };
    let out = render(&tracer, &cam, &Settings::default()).unwrap();
    let mut differ = 0;
    for j in 0..16usize {
        for i in 0..16usize {
            let want = texel((i as f64 + 0.5) / 16.0, (j as f64 + 0.5) / 16.0);
            let at = (j * 16 + i) * 3;
            if out.image.rgb[at..at + 3] != want {
                differ += 1;
            }
        }
    }
    assert_eq!(differ, 0);
}

fn grass_cube() -> Model {
    let mut face = ModelFace::new("white");
    face.tint = blocks::Tint::Grass;
    Model::cube(
        Face::ALL.map(|_| face.clone()),
        Material::plain(Opacity::Opaque),
    )
}

#[test]
fn a_uniform_column_grid_changes_nothing() {
    let (scene, registry) = scene_of(
        &[("g", [8, 8, 8]), ("g", [9, 8, 8])],
        vec![("g", grass_cube())],
        16,
    );
    let atlas = atlas();
    let plain = TintColours::default();
    let bare = Tracer::new(&scene, &registry, &atlas, &plain);
    let grid = blocks::surface::blend_columns(0, 0, 16, 16, &vec![Some(plain); 20 * 20], &plain);
    let gridded = Tracer::new(&scene, &registry, &atlas, &plain).with_column_tints(grid);
    for x in [8.5, 9.5, 3.5] {
        let o = [x, 12.0, 8.5];
        assert_eq!(
            bare.trace(o, [0.0, -1.0, 0.0]),
            gridded.trace(o, [0.0, -1.0, 0.0])
        );
    }
}

#[test]
fn a_face_takes_the_tint_of_its_column() {
    let (scene, registry) = scene_of(
        &[("g", [8, 8, 8]), ("g", [9, 8, 8])],
        vec![("g", grass_cube())],
        16,
    );
    let atlas = atlas();
    let plain = TintColours::default();
    let mut grid =
        blocks::surface::blend_columns(0, 0, 16, 16, &vec![Some(plain); 20 * 20], &plain);
    let mut other = blocks::surface::ColumnTint::of(&plain);
    other.grass = [10, 20, 30];
    grid.columns[8 * 16 + 9] = other;
    let tracer = Tracer::new(&scene, &registry, &atlas, &plain).with_column_tints(grid);
    let down = [0.0, -1.0, 0.0];
    // White times the tint is the tint.
    assert_eq!(
        tracer.trace([8.5, 12.0, 8.5], down).unwrap().rgb,
        plain.grass
    );
    assert_eq!(
        tracer.trace([9.5, 12.0, 8.5], down).unwrap().rgb,
        [10, 20, 30]
    );
}

/// Records the progress of a render and cancels it from the start or at the first report.
struct Watching {
    stop: AtomicBool,
    stop_on_progress: bool,
    most: AtomicU64,
    total: AtomicU64,
}

impl Watching {
    fn new(stopped: bool, stop_on_progress: bool) -> Watching {
        Watching {
            stop: AtomicBool::new(stopped),
            stop_on_progress,
            most: AtomicU64::new(0),
            total: AtomicU64::new(0),
        }
    }
}

impl Watch for Watching {
    fn progress(&self, done: u64, total: u64) {
        self.most.fetch_max(done, Ordering::SeqCst);
        self.total.store(total, Ordering::SeqCst);
        if self.stop_on_progress {
            self.stop.store(true, Ordering::SeqCst);
        }
    }

    fn cancelled(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }
}

#[test]
fn watched_renders_report_progress_and_can_be_cancelled() {
    let (scene, registry) = test_scene();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let cam = camera(24, 16);
    // One thread: a cancel at the first report then always has rows left to stop.
    let settings = Settings {
        samples: 3,
        seed: 1,
        threads: Some(1),
    };
    let path = PathSettings::default();
    type Call<'a> = &'a dyn Fn(&dyn Watch) -> Option<trace::Render>;
    let albedo: Call = &|w| render_watched(&tracer, &cam, &settings, w).unwrap();
    let lit: Call = &|w| render_path_watched(&tracer, &cam, &settings, &path, w).unwrap();
    let plain = [
        render(&tracer, &cam, &settings).unwrap(),
        render_path(&tracer, &cam, &settings, &path).unwrap(),
    ];
    for (call, plain) in [albedo, lit].into_iter().zip(plain) {
        let watch = Watching::new(false, false);
        let out = call(&watch).expect("never cancelled");
        assert_eq!(out.image, plain.image);
        assert_eq!(out.rgb16, plain.rgb16);
        assert_eq!(out.linear, plain.linear);
        assert_eq!(out.stats.checksum, plain.stats.checksum);
        assert_eq!(watch.total.load(Ordering::SeqCst), 24 * 16 * 3);
        assert_eq!(watch.most.load(Ordering::SeqCst), 24 * 16 * 3);
        assert!(call(&Watching::new(true, false)).is_none());
        assert!(call(&Watching::new(false, true)).is_none());
    }
}

/// The names in `dir`, sorted.
fn names_in(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn the_writers_leave_a_whole_file_or_none() {
    let dir = std::env::temp_dir().join(format!("lumlith-trace-write-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let image = trace::Image {
        width: 2,
        height: 1,
        rgb: vec![7; 6],
    };
    type Writer<'a> = &'a dyn Fn(&std::path::Path) -> Result<(), String>;
    let writers: [(&str, Writer); 3] = [
        ("a.png", &|p| trace::write_png(p, &image)),
        ("b.png", &|p| trace::write_png16(p, 2, 1, &[7; 6])),
        ("c.exr", &|p| trace::write_exr(p, 2, 1, &[0.5; 6])),
    ];
    for (name, write) in writers {
        let good = dir.join(name).join("good");
        write(&good.join(name)).unwrap();
        // A second time, over the file that is there.
        write(&good.join(name)).unwrap();
        assert_eq!(names_in(&good), [name]);
        // The target is a folder.
        let bad = dir.join(name).join("bad");
        std::fs::create_dir_all(bad.join(name)).unwrap();
        let error = write(&bad.join(name)).unwrap_err();
        assert!(error.starts_with(&format!("{}: ", bad.join(name).display())));
        assert_eq!(names_in(&bad), [name]);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn parts_that_reach_out_of_their_cell_are_only_met_inside_it() {
    // A box and a flat quad from one block below the cell to one block above it.
    let face = || ModelFace::new("white");
    let material = Material::plain(Opacity::Opaque);
    let tall = Model {
        parts: vec![
            Part::boxed(
                [2.0, -16.0, 2.0],
                [6.0, 32.0, 6.0],
                Face::ALL.map(|_| Some(face())),
                material,
            ),
            Part::quad(
                [
                    [8.0, 32.0, 8.0],
                    [16.0, 32.0, 8.0],
                    [16.0, -16.0, 8.0],
                    [8.0, -16.0, 8.0],
                ],
                face(),
                material,
            ),
        ],
        fallback: false,
    };
    let (scene, registry) = scene_of(&[("tall", [8, 8, 8])], vec![("tall", tall)], 16);
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    // Northwards through the box (x 8.25) and through the quad (x 8.75).
    for x in [8.25, 8.75] {
        let at = |y: f64| tracer.trace([x, y, 12.0], [0.0, 0.0, -1.0]);
        assert!(at(8.5).is_some(), "x {x}");
        assert!(at(7.5).is_none() && at(9.5).is_none(), "x {x}");
    }
    // A slanted ray that crosses the quad's plane above the cell misses it too.
    assert!(
        tracer
            .trace([8.75, 9.5, 12.0], [0.0, -0.01, -1.0])
            .is_none()
    );
}

/// What the middle of the camera sees of a lamp floor of white through water blocks. The water
/// does not bend or mirror (index 1) and is all but clear, so that only its depth counts.
fn through_water(water: &[[i32; 3]], rest: &[(&'static str, [i32; 3])], cam: &Camera) -> [f32; 3] {
    let mut still = Material::plain(Opacity::Blend);
    still.medium = Medium::Water;
    still.ior = 1.0;
    let mut lit = Material::plain(Opacity::Opaque);
    lit.emission = 15.0;
    let faces = |image: &str| Face::ALL.map(|_| ModelFace::new(image));
    let mut blocks: Vec<_> = water.iter().map(|&p| ("water", p)).collect();
    blocks.extend(rest);
    let models = vec![
        ("water", Model::cube(faces("clear"), still)),
        ("lamp", Model::cube(faces("white"), lit)),
        ("white", cube("white", Opacity::Opaque)),
    ];
    let (scene, registry) = scene_of(&blocks, models, 32);
    let mut b = AtlasBuilder::new();
    b.add("clear", 16, 16, solid([0, 0, 0, 1])).unwrap();
    b.add("white", 16, 16, solid([255; 4])).unwrap();
    let atlas = b.build(4);
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let out = render_path(&tracer, cam, &Settings::default(), &PathSettings::default()).unwrap();
    [out.linear[12], out.linear[13], out.linear[14]]
}

/// A white lamp behind `length` blocks of water, with the water's deep colour at `level`.
fn assert_water(got: [f32; 3], length: f32, level: f32) {
    for (k, &got) in got.iter().enumerate() {
        let t = (-length * trace::WATER_LOSS[k]).exp();
        let want = trace::WATER_DEEP[k] * level * (1.0 - t) + t;
        assert!(
            (got - want).abs() < 1e-5,
            "{length} blocks, channel {k}: {} not {want}",
            got
        );
    }
}

#[test]
fn water_takes_light_by_the_length_of_the_way_through_it() {
    for depth in [1, 3, 8, 20] {
        let mut water: Vec<_> = (1..=depth).map(|y| [16, y, 16]).collect();
        let lamp = [("lamp", [16, 0, 16])];
        let cam = narrow([16.5, f64::from(depth) + 2.0, 16.5], 0.0, 90.0);
        assert_water(through_water(&water, &lamp, &cam), depth as f32, 1.0);
        // Under a roof the deep colour is not lit: the water only takes.
        let mut rest = lamp.to_vec();
        for x in 0..32 {
            rest.extend((0..32).map(|z| ("white", [x, depth + 3, z])));
        }
        water.truncate(depth as usize);
        assert_water(through_water(&water, &rest, &cam), depth as f32, 0.0);
    }
}

#[test]
fn a_waterfall_counts_only_its_own_block_and_not_the_air_behind() {
    let water: Vec<_> = (14..19)
        .flat_map(|x| (6..11).map(move |y| [x, y, 10]))
        .collect();
    let wall: Vec<_> = (14..19)
        .flat_map(|x| (6..11).map(move |y| ("lamp", [x, y, 15])))
        .collect();
    let cam = narrow([16.5, 8.5, 6.5], 0.0, 0.0);
    assert_water(through_water(&water, &wall, &cam), 1.0, 1.0);
}

#[test]
fn panes_behind_each_other_multiply_the_colour_of_their_light() {
    let models = vec![("s", blend_cube("stained", Medium::None))];
    let (scene, registry) = scene_of(&[("s", [8, 10, 8]), ("s", [8, 12, 8])], models, 16);
    let atlas = see_atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let up = [0.0, 1.0, 0.0];
    let both = tracer.transmittance([8.5, 8.5, 8.5], up, None);
    let one = tracer.transmittance([8.5, 11.5, 8.5], up, None);
    // Red passes more than the rest, and two panes take twice.
    assert!(one[0] > 0.5 && one[1] < 0.2 && one[1] == one[2], "{one:?}");
    for k in 0..3 {
        assert!((both[k] - one[k] * one[k]).abs() < 1e-6, "{both:?} {one:?}");
    }
}

#[test]
fn sunbeams_add_light_where_the_sun_gets_into_the_air() {
    let atlas = atlas();
    let cam = narrow([8.5, 9.5, 2.5], 0.0, 0.0);
    let shot = |blocks: &[(&'static str, [i32; 3])], sunbeams: f32| {
        let models = vec![("blue", cube("blue", Opacity::Opaque))];
        let (scene, registry) = scene_of(blocks, models, 16);
        let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
        let path = PathSettings {
            sun: trace::sun_at_angles(180.0, 60.0),
            sunbeams,
            ..PathSettings::default()
        };
        let settings = Settings {
            samples: 16,
            ..Settings::default()
        };
        render_path(&tracer, &cam, &settings, &path).unwrap().linear
    };
    let open = [("blue", [8, 9, 12])];
    let (off, on) = (shot(&open, 0.0), shot(&open, 1.0));
    assert!(off.iter().zip(&on).all(|(a, b)| b > a), "{off:?} {on:?}");
    // A roof over the whole way leaves the air dark.
    let mut roofed: Vec<(&'static str, [i32; 3])> = open.to_vec();
    for x in 0..16 {
        for z in 0..16 {
            roofed.push(("blue", [x, 14, z]));
        }
    }
    let (off, on) = (shot(&roofed, 0.0), shot(&roofed, 1.0));
    assert_eq!(off, on);
}

#[test]
fn the_camera_sees_the_colour_of_stained_glass_in_full() {
    // A lamp seen through two red glass blocks, a pane each; at midnight nothing else
    // that counts lights the sides of the glass the camera sees.
    let (scene, registry) = scene_of(
        &[("s", [8, 8, 5]), ("s", [8, 8, 7]), ("lamp", [8, 8, 9])],
        vec![
            ("s", blend_cube("stained", Medium::None)),
            ("lamp", lamp(1.0)),
        ],
        16,
    );
    let mut b = AtlasBuilder::new();
    b.add("stained", 16, 16, solid([200, 20, 20, 102])).unwrap();
    b.add("white", 16, 16, solid([255; 4])).unwrap();
    let atlas = b.build(4);
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let path = PathSettings {
        sun: trace::sun_at_time(18000.0),
        clouds: false,
        ..PathSettings::default()
    };
    let settings = Settings {
        samples: 4000,
        seed: 3,
        threads: None,
    };
    let cam = narrow([8.5, 8.5, 3.0], 0.0, 0.0);
    let out = render_path(&tracer, &cam, &settings, &path).unwrap();
    // Red: all of its hue passes, as much as of the light that gets through. Two panes multiply.
    let hue = (linear(20) / linear(200)) as f32;
    for (k, t) in [1.0, hue, hue].into_iter().enumerate() {
        let want = t * t;
        let got = out.linear[12 + k];
        assert!((got - want).abs() < 0.03, "channel {k}: {got}, {want}");
    }
}

#[test]
fn sunbeams_are_strong_under_a_roof_and_weak_under_the_open_sky() {
    // A level ray into the sky; the sun is low in +x and passes beside the roof above the ray.
    let beam = |roof: bool, walls: bool, altitude: f64| {
        let mut blocks = vec![("white", [0, 0, 0])];
        if walls {
            // High beside the ray, low enough for a high sun to pass over them.
            for x in [4, 12] {
                for y in 0..13 {
                    for z in 0..16 {
                        blocks.push(("white", [x, y, z]));
                    }
                }
            }
        }
        if roof {
            for x in 5..11 {
                for z in 0..16 {
                    blocks.push(("white", [x, 12, z]));
                }
            }
        }
        let models = vec![("white", cube("white", Opacity::Opaque))];
        let (scene, registry) = scene_of(&blocks, models, 16);
        let atlas = atlas();
        let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
        let light = |sunbeams| {
            let path = PathSettings {
                sun: trace::sun_at_angles(90.0, altitude),
                clouds: false,
                sunbeams,
                ..PathSettings::default()
            };
            let settings = Settings {
                samples: 4000,
                seed: 3,
                threads: None,
            };
            let cam = narrow([8.5, 8.5, 0.5], 0.0, 0.0);
            render_path(&tracer, &cam, &settings, &path).unwrap().linear[13]
        };
        light(1.0) - light(0.0)
    };
    let (open, roofed) = (beam(false, false, 30.0), beam(true, false, 30.0));
    assert!(open > 0.0, "{open}");
    // Much of the sky is hidden by the roof, and there the air counts twenty times as much.
    assert!(
        roofed > 4.0 * open && roofed < 20.0 * open,
        "{roofed}, {open}"
    );
    // Walls around leave the sky above, so the air counts as under the open sky.
    let (open, walled) = (beam(false, false, 80.0), beam(false, true, 80.0));
    assert!((walled / open - 1.0).abs() < 0.01, "{walled}, {open}");
}
