//! The game's own light: the corners and levels of small scenes, and its sky against quick light.

mod common;

use blocks::atlas::{Atlas, AtlasBuilder};
use blocks::surface::TintColours;
use blocks::{Face, Family, Material, Medium, Model, ModelFace, Opacity, Part, Registry};
use common::{atlas, camera};
use gpu::{CameraParams, FancyLook, FancyNumbers, FancyPainter, GpuScene};
use scene::{RenderBox, Scene};
use trace::{Camera, Levels, PathSettings, Place, Tracer, Unwatched};
use world::{BlockState, Dimension};

const CUBE: u16 = 1;
const LAMP: u16 = 2;
const SIZE: u32 = 256;

/// A floor of cubes at y = 0, a wall block on it at x 8, z 8, and a lamp block at x 3, z 3.
fn scene_and_registry() -> (Scene, Registry) {
    let mut registry = Registry::new();
    let ids = [("cube", 0.0), ("lamp", 14.0)]
        .into_iter()
        .map(|(name, emission)| {
            let state = BlockState::new(format!("t:{name}"), vec![]);
            registry.model(&state, |_| {
                let mut material = Material::plain(Opacity::Opaque);
                material.emission = emission;
                let faces = Face::ALL.map(|_| Some(ModelFace::new("pattern")));
                let part = Part::boxed([0.0; 3], [16.0; 3], faces, material);
                let model = Model {
                    parts: vec![part],
                    fallback: false,
                };
                (Family::Special, model)
            })
        })
        .collect();
    let bbox = RenderBox::new(Dimension::Overworld, [0; 3], [16, 4, 16]).unwrap();
    let scene = Scene::from_cells(bbox, ids, |x, y, z| match [x, y, z] {
        [_, 0, _] => CUBE,
        [8, 1, 8] => CUBE,
        [3, 1, 3] => LAMP,
        _ => 0,
    })
    .unwrap();
    (scene, registry)
}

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

fn look() -> FancyLook {
    FancyLook {
        brightness: 0.5,
        numbers: FancyNumbers::default(),
    }
}

/// The 8 facts of the pixel whose ray passes nearest to `x`, `z`, of parallel rays straight down.
fn fact(camera: &Camera, facts: &[f32], x: f64, z: f64) -> [f32; 8] {
    let mut best = (f64::INFINITY, 0);
    for py in 0..camera.height {
        for px in 0..camera.width {
            let (o, _) = camera.ray_from(f64::from(px) + 0.5, f64::from(py) + 0.5);
            let d = (o[0] - x).powi(2) + (o[2] - z).powi(2);
            if d < best.0 {
                best = (d, (py * camera.width + px) as usize);
            }
        }
    }
    std::array::from_fn(|k| facts[best.1 * 8 + k])
}

#[test]
fn corners_darken_and_levels_fall_from_the_lamp() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let on_gpu = GpuScene::new(&device, &tracer.pack_without_lists().unwrap()).unwrap();
    let levels = Levels::of(&scene, &registry, true, &Unwatched).unwrap();
    let painter = FancyPainter::new(&on_gpu, &levels).unwrap();
    let mut down = camera([8.0, 20.0, 8.0], 0.0, 90.0, Some(16.0));
    (down.width, down.height) = (SIZE, SIZE);
    let params = CameraParams::new(&down, on_gpu.box_min());
    let path = PathSettings::default();
    let facts = painter.facts(&on_gpu, &params, &path, &look()).unwrap();

    let open = fact(&down, &facts, 12.5, 3.5);
    assert_eq!(&open[3..5], &[0.0, 15.0]);
    assert_eq!(open[6], 1.0);
    // The mixed level lies between the cell's own and those around it.
    assert_eq!(levels.get(12, 1, 3) & 15, 5);
    assert!((open[5] - 4.5).abs() < 0.2, "block level {}", open[5]);
    // At the foot of the wall two of the four cells at each corner are the wall and one beside it.
    let beside = fact(&down, &facts, 7.98, 8.5);
    assert_eq!(beside[4], 15.0);
    assert!((beside[6] - 0.8).abs() < 0.02, "openness {}", beside[6]);
    assert!((fact(&down, &facts, 7.5, 8.5)[6] - 0.9).abs() < 0.03);
    // The lamp's level is 14: a step less in each cell away from it.
    let near = fact(&down, &facts, 5.5, 3.5);
    assert!((near[5] - 11.5).abs() < 0.2, "block level {}", near[5]);
    assert_eq!(fact(&down, &facts, 3.5, 3.5)[3], 5.0);

    // The same picture twice.
    let draw = || {
        painter
            .sums(&on_gpu, &params, &path, &look(), 16, &Unwatched)
            .unwrap()
            .unwrap()
    };
    let (a, b) = (draw(), draw());
    assert_eq!(a.sums, b.sums);
    assert_eq!(a.met, b.met);
}

#[test]
fn the_sky_is_that_of_quick_light() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let on_gpu = GpuScene::new(&device, &tracer.pack().unwrap()).unwrap();
    let levels = Levels::of(&scene, &registry, true, &Unwatched).unwrap();
    let painter = FancyPainter::new(&on_gpu, &levels).unwrap();
    let mut view = camera([-10.0, 4.0, -10.0], 315.0, -5.0, None);
    (view.width, view.height) = (SIZE, SIZE);
    let params = CameraParams::new(&view, on_gpu.box_min());
    for time in [6000.0, 12500.0, 18000.0] {
        let path = PathSettings {
            sun: trace::sun_at_time(time),
            exposure: 0.0,
            ..PathSettings::default()
        };
        let quick = gpu::render_quick_linear(&on_gpu, &params, &path, 16, &Unwatched)
            .unwrap()
            .unwrap();
        let fancy = painter
            .sums(&on_gpu, &params, &path, &look(), 16, &Unwatched)
            .unwrap()
            .unwrap();
        let mut sky = 0;
        for (p, met) in fancy.met.iter().enumerate() {
            if !met {
                assert_eq!(fancy.sums[p * 3..p * 3 + 3], quick[p * 3..p * 3 + 3]);
                sky += 1;
            }
        }
        assert!(sky > 1000 && sky < fancy.met.len(), "{sky} sky pixels");
    }
}

/// The display value of a linear one, and back.
fn display(l: f32) -> f32 {
    if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    }
}

#[test]
fn the_shader_shows_the_law_of_trace() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let on_gpu = GpuScene::new(&device, &tracer.pack_without_lists().unwrap()).unwrap();
    let mut view = camera([-6.0, 9.0, -6.0], 315.0, 35.0, None);
    (view.width, view.height) = (SIZE, SIZE);
    let params = CameraParams::new(&view, on_gpu.box_min());
    for (place, time, brightness) in [
        (Place::Overworld, 6000.0, 0.5),
        (Place::Overworld, 12800.0, 0.0),
        (Place::Overworld, 18000.0, 1.0),
        (Place::NETHER, 6000.0, 0.5),
        (Place::End { glow: true }, 6000.0, 1.0),
    ] {
        let open_sky = place == Place::Overworld;
        let levels = Levels::of(&scene, &registry, open_sky, &Unwatched).unwrap();
        let painter = FancyPainter::new(&on_gpu, &levels).unwrap();
        let path = PathSettings {
            sun: trace::sun_at_time(time),
            place,
            ..PathSettings::default()
        };
        let look = FancyLook {
            brightness,
            ..look()
        };
        // One ray through the middle of each pixel, as the facts have it.
        let drawn = painter.sums(&on_gpu, &params, &path, &look, 1, &Unwatched);
        let drawn = drawn.unwrap().unwrap();
        let facts = painter.facts(&on_gpu, &params, &path, &look).unwrap();
        let sky = trace::fancy_sky_colour(path.sun[1]);
        let sides = trace::fancy_even_sides(place).unwrap_or(look.numbers.side);
        let mut compared = 0;
        for (p, f) in facts.as_chunks::<8>().0.iter().enumerate() {
            // The sides of the facts: up, down, north or south, west or east.
            let (n, side) = match f[3] as i32 {
                0 => ([0.0, 1.0, 0.0], sides[0]),
                1 => ([0.0, -1.0, 0.0], sides[3]),
                2 => ([0.0, 0.0, 1.0], sides[1]),
                3 => ([1.0, 0.0, 0.0], sides[2]),
                _ => continue,
            };
            let ambient = trace::fancy_even_ambient(place, n, side)
                .unwrap_or_else(|| sky.map(|c| c * trace::fancy_curve(f[4])));
            let lamps = trace::fancy_lamps(f[5], look.numbers.lamp);
            for c in 0..3 {
                let want = f[c] * side * trace::fancy_shown(ambient[c] + lamps[c], brightness);
                let got = display(drawn.sums[p * 3 + c]);
                let want = want * f[6];
                assert!(
                    (got - want).abs() < 0.002,
                    "{place:?} {time}: {got} instead of {want}"
                );
            }
            compared += 1;
        }
        assert!(compared > 1000, "{compared} pixels");
    }
}

/// A box `high` cells tall with water from `low` up to below `top`, and below it the floor of
/// cubes if `low` is not 0.
fn water_scene(high: i32, low: i32, top: i32) -> (Scene, Registry) {
    let mut registry = Registry::new();
    let ids = [("cube", "pattern"), ("water", "clear")]
        .into_iter()
        .map(|(name, image)| {
            let state = BlockState::new(format!("t:{name}"), vec![]);
            registry.model(&state, |_| {
                let mut material = Material::plain(Opacity::Opaque);
                if name == "water" {
                    material = Material::plain(Opacity::Blend);
                    material.medium = Medium::Water;
                    material.ior = 1.0;
                }
                let faces = Face::ALL.map(|_| Some(ModelFace::new(image)));
                let part = Part::boxed([0.0; 3], [16.0; 3], faces, material);
                let model = Model {
                    parts: vec![part],
                    fallback: false,
                };
                (Family::Cube, model)
            })
        })
        .collect();
    let bbox = RenderBox::new(Dimension::Overworld, [0; 3], [16, high, 16]).unwrap();
    let scene = Scene::from_cells(bbox, ids, |_, y, _| match y {
        y if y >= low && y < top => 2,
        y if y < low => CUBE,
        _ => 0,
    })
    .unwrap();
    (scene, registry)
}

/// A floor of one colour and water all but clear.
fn water_atlas() -> Atlas {
    let mut b = AtlasBuilder::new();
    let flat = |rgba: [u8; 4]| rgba.repeat(256);
    b.add("pattern", 16, 16, flat([90, 60, 30, 255])).unwrap();
    b.add("clear", 16, 16, flat([40, 90, 60, 1])).unwrap();
    b.build(4)
}

#[test]
fn water_fades_only_what_shows_the_sky() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let atlas = water_atlas();
    let path = PathSettings::default();
    let sky = trace::fancy_sky_colour(path.sun[1]);
    let lit = |level: f32| sky.map(|c| trace::fancy_shown(c * trace::fancy_curve(level), 0.5));
    // The display value of the middle pixel, looking straight down.
    let seen = |scene: &Scene, registry: &Registry, height: f64| -> [f32; 3] {
        let tracer = Tracer::new(scene, registry, &atlas, &TintColours::default());
        let on_gpu = GpuScene::new(&device, &tracer.pack_without_lists().unwrap()).unwrap();
        let levels = Levels::of(scene, registry, true, &Unwatched).unwrap();
        let painter = FancyPainter::new(&on_gpu, &levels).unwrap();
        let mut down = camera([8.3, height, 8.3], 0.0, 90.0, Some(4.0));
        (down.width, down.height) = (64, 64);
        let params = CameraParams::new(&down, on_gpu.box_min());
        let drawn = painter.sums(&on_gpu, &params, &path, &look(), 1, &Unwatched);
        let at = (32 * 64 + 32) * 3;
        let sums = drawn.unwrap().unwrap().sums;
        std::array::from_fn(|c| display(sums[at + c]))
    };

    // Under three cells of water the floor has the light of its level, and no deep colour.
    let (scene, registry) = water_scene(8, 1, 4);
    let levels = Levels::of(&scene, &registry, true, &Unwatched).unwrap();
    let level = levels.get(8, 1, 8) >> 4;
    assert!(level < 15, "level {level}");
    let got = seen(&scene, &registry, 20.0);
    let light = lit(f32::from(level));
    for (c, texel) in [90.0, 60.0, 30.0].into_iter().enumerate() {
        let want = texel / 255.0 * light[c];
        assert!((got[c] - want).abs() < 0.01, "{got:?}: {want}");
    }

    // Water cut off by the box, with nothing behind it: the deep colour, not the sky.
    let (scene, registry) = water_scene(128, 0, 127);
    let got = seen(&scene, &registry, 140.0);
    let light = lit(15.0);
    for c in 0..3 {
        let want = display(trace::WATER_DEEP[c]) * light[c];
        assert!((got[c] - want).abs() < 0.01, "{got:?}: {want}");
    }
}

/// A floor over one region, 16 blocks high, with a roof at y 12 and a lower one at y 4, each over
/// part of it.
fn floor_region(device: &gpu::Gpu) -> gpu::RegionScene {
    let (_, registry) = scene_and_registry();
    let atlas = atlas();
    let tints = TintColours::default();
    let (scene, _) = scene_and_registry();
    let mut words = trace::model_words(&registry, scene.models(), &atlas, &tints);
    for face in words.faces.chunks_mut(trace::FACE_WORDS) {
        if face[0] != trace::NO_TEXTURE {
            face[..2].fill(0);
        }
    }
    let place = atlas.place(atlas.ids["pattern"]);
    let row = place.w as usize * 4;
    let mut rgba = Vec::new();
    for y in place.y..place.y + place.h {
        let at = (y as usize * atlas.width as usize + place.x as usize) * 4;
        rgba.extend_from_slice(&atlas.levels[0][at..at + row]);
    }
    let image = gpu::Image {
        width: place.w,
        height: place.h,
        rgba,
    };
    let region = gpu::PreparedRegion::new(
        [0, 0],
        2,
        16,
        |bx, by, bz, ids| {
            ids.fill(0);
            // Cells in the order y, z, x.
            if by == 0 {
                ids[..64].fill(CUBE);
                if (2..4).contains(&bx) && (2..4).contains(&bz) {
                    ids[4 * 64..5 * 64].fill(CUBE);
                }
            } else if bx < 2 {
                ids[4 * 64..5 * 64].fill(CUBE);
            }
            (bx >= 8 || bz >= 8).then_some(0)
        },
        |_, _| [0; 5],
    );
    let mut regions = gpu::RegionScene::new(device, 0, 16, 1 << 22).unwrap();
    regions.add_models(&words, &[image]).unwrap();
    regions.add_model_flags(&[3, 3]).unwrap();
    regions.add(&region).unwrap();
    regions
}

/// The picture of the floor seen at a slant, in the game's own light.
fn floor_picture(regions: &mut gpu::RegionScene) -> Vec<u8> {
    let painter = regions.fancy_painter().unwrap();
    let mut slant = camera([32.0, 40.0, -16.0], 0.0, 40.0, Some(48.0));
    (slant.width, slant.height) = (SIZE, SIZE);
    let params = CameraParams::new(&slant, regions.corner());
    let mut image = gpu::ViewImage::new(regions, [SIZE, SIZE]).unwrap();
    image
        .draw_fancy(
            regions,
            &painter,
            &params,
            &PathSettings::default(),
            &look(),
        )
        .unwrap();
    image.read().unwrap()
}

/// Levels of one byte everywhere in the region at 0 0 of [`floor_region`].
fn levels(byte: u32) -> gpu::PreparedLevels {
    gpu::PreparedLevels::new([0, 0], &vec![0x8000_0000 | byte; 2 * 64 * 64], &[])
}

#[test]
fn a_region_without_levels_is_under_the_open_sky_and_a_ceiling_lays_places_open() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let mut regions = floor_region(&device);
    let none = floor_picture(&mut regions);
    regions.add_levels(&levels(0xf0)).unwrap();
    assert!(floor_picture(&mut regions) == none);
    assert!(regions.remove_levels([0, 0]));
    regions.add_levels(&levels(0)).unwrap();
    let dark = floor_picture(&mut regions);
    assert!(dark != none);
    assert!(regions.remove_levels([0, 0]));
    assert!(floor_picture(&mut regions) == none);

    // Under a ceiling the upper roof is gone, and what sees straight up to it has the open sky.
    // The cover of hidden bricks is an id that no cell here has.
    regions.set_ceiling(Some((8, 2)));
    let open = floor_picture(&mut regions);
    regions.add_levels(&levels(0)).unwrap();
    let cut = floor_picture(&mut regions);
    let pixels = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|p| p.0 != p.1).count();
    let shaded = pixels(&cut, &open);
    assert!(shaded > 0, "the lower roof shades nothing");
    assert!(
        shaded < (SIZE * SIZE / 4) as usize,
        "{shaded} pixels differ"
    );
}
