//! The game's own light: the corners and levels of small scenes, and its sky against quick light.

mod common;

use blocks::surface::TintColours;
use blocks::{Face, Family, Material, Model, ModelFace, Opacity, Part, Registry};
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
    let facts = painter.facts(&params, &path, &look()).unwrap();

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
            .sums(&params, &path, &look(), 16, &Unwatched)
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
            .sums(&params, &path, &look(), 16, &Unwatched)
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
        let drawn = painter.sums(&params, &path, &look, 1, &Unwatched);
        let drawn = drawn.unwrap().unwrap();
        let facts = painter.facts(&params, &path, &look).unwrap();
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
