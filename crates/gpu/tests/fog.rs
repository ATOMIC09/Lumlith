//! Fog by distance on views whose distances are known: a wall seen straight, through a pane and in
//! still water.

mod common;

use blocks::surface::TintColours;
use common::{Before, PANE_ALPHA, camera, fog_atlas, fog_scene_and_registry};
use trace::{Camera, PathSettings, SeenSky, Settings, Tone, Tracer};

/// The distance from which on nothing but fog is left.
const END: f32 = 100.0;

/// The share of fog at `distance`, by the formula.
fn share(distance: f64) -> f32 {
    let end = f64::from(END);
    let s = ((distance - 0.2 * end) / (0.8 * end)).clamp(0.0, 1.0);
    (s * s * (3.0 - 2.0 * s)) as f32
}

/// The sun behind the wall, so that the face seen is lit by the sky alone.
fn light(fog: f32) -> PathSettings {
    PathSettings {
        sun: trace::sun_at_angles(180.0, 50.0),
        tone: Tone::None,
        fog,
        ..PathSettings::default()
    }
}

fn encode(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    255.0
        * if v <= 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        }
}

fn decode(byte: u8) -> f32 {
    let c = f32::from(byte) / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// `colour` dimmed by the fog of `distance`, towards `fog`.
fn fogged(colour: [f32; 3], fog: [f32; 3], distance: f64) -> [f32; 3] {
    let f = share(distance);
    std::array::from_fn(|k| colour[k] * (1.0 - f) + fog[k] * f)
}

/// The most that two linear colours differ, in steps of an 8-bit picture.
fn off(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3)
        .map(|k| (encode(a[k]) - encode(b[k])).abs())
        .fold(0.0, f32::max)
}

fn small(eye: [f64; 3], pitch: f64, fov: f64) -> Camera {
    let mut cam = camera(eye, 0.0, pitch, None);
    (cam.width, cam.height, cam.fov) = (40, 30, fov);
    cam
}

/// The direction of the ray through the centre of pixel `i`.
fn dir(cam: &Camera, i: usize) -> [f64; 3] {
    let w = cam.width as usize;
    cam.ray_from((i % w) as f64 + 0.5, (i / w) as f64 + 0.5).1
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

/// One sample per pixel, linear, on the CPU and on the GPU.
fn one_sample(before: Before, cam: &Camera, path: &PathSettings, gpu: &gpu::Gpu) -> [Vec<f32>; 2] {
    let (scene, registry) = fog_scene_and_registry(before);
    let atlas = fog_atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let settings = Settings {
        samples: 1,
        seed: 3,
        threads: None,
    };
    let cpu = trace::render_path(&tracer, cam, &settings, path).unwrap();
    let on_gpu = gpu::GpuScene::new(gpu, &tracer.pack().unwrap()).unwrap();
    let params = gpu::CameraParams::new(cam, on_gpu.box_min());
    let out = gpu::render_path(&on_gpu, &params, &settings, path).unwrap();
    [cpu.linear, out.sums]
}

/// The quick light of a view, as linear light.
fn quick(before: Before, cam: &Camera, path: &PathSettings, gpu: &gpu::Gpu) -> Vec<[f32; 3]> {
    let (scene, registry) = fog_scene_and_registry(before);
    let atlas = fog_atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let on_gpu = gpu::GpuScene::new(gpu, &tracer.pack().unwrap()).unwrap();
    let params = gpu::CameraParams::new(cam, on_gpu.box_min());
    let rgb = gpu::render_quick(&on_gpu, &params, path).unwrap();
    rgb.as_chunks::<3>()
        .0
        .iter()
        .map(|p| p.map(decode))
        .collect()
}

/// Path tracing: every pixel of one sample is the pixel without fog, dimmed by the fog of one of
/// the two ways its path can have gone, `ways`. Returns how often each way alone fits.
fn check_paths(
    name: &str,
    before: Before,
    cam: &Camera,
    ways: impl Fn(usize) -> [f64; 2],
    gpu: &gpu::Gpu,
) -> [[usize; 2]; 2] {
    let fog = SeenSky::new(light(0.0).sun).horizon_light();
    let clear = one_sample(before, cam, &light(0.0), gpu);
    let thick = one_sample(before, cam, &light(END), gpu);
    let mut counts = [[0usize; 2]; 2];
    for (side, device) in ["CPU", "GPU"].into_iter().enumerate() {
        let mut most = 0f32;
        let pairs = clear[side].as_chunks::<3>().0.iter();
        for (i, (&was, &is)) in pairs.zip(thick[side].as_chunks::<3>().0).enumerate() {
            let fits = ways(i).map(|d| off(fogged(was, fog, d), is));
            most = most.max(fits[0].min(fits[1]));
            for k in 0..2 {
                counts[side][k] += usize::from(fits[k] <= 0.5 && fits[1 - k] > 2.0);
            }
        }
        eprintln!("{name}, {device} path: at most {most:.3} of 255 off the formula");
        assert!(most <= 2.0, "{name} {device}: {most}");
    }
    counts
}

#[test]
fn a_wall_is_dimmed_as_the_formula_says() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let fog = SeenSky::new(light(0.0).sun).horizon_light();
    for distance in [35.0, 60.0, 85.0] {
        let cam = small([8.0, 8.0, 15.0 - distance], 0.0, 8.0);
        let wall = |i: usize| distance / dir(&cam, i)[2];
        let name = format!("wall at {distance}");
        check_paths(&name, Before::Nothing, &cam, |i| [wall(i); 2], &device);
        let was = quick(Before::Nothing, &cam, &light(0.0), &device);
        let is = quick(Before::Nothing, &cam, &light(END), &device);
        let most = (0..is.len())
            .map(|i| off(fogged(was[i], fog, wall(i)), is[i]))
            .fold(0.0, f32::max);
        eprintln!("{name}, quick: at most {most:.3} of 255 off the formula");
        assert!(most <= 2.0, "{name} quick: {most}");
    }
}

#[test]
fn a_wall_behind_a_pane_and_the_pane_have_their_own_distances() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let distance = 70.0;
    let cam = small([8.0, 8.0, 15.0 - distance], 0.0, 8.0);
    let wall = |i: usize| distance / dir(&cam, i)[2];
    // The pane stands 6.5 blocks before the wall.
    let pane = |i: usize| (distance - 6.5) / dir(&cam, i)[2];
    let counts = check_paths("pane", Before::Pane, &cam, |i| [pane(i), wall(i)], &device);
    for [on_pane, on_wall] in counts {
        assert!(on_pane > 100 && on_wall > 100, "{counts:?}");
    }

    // Quick light mixes the two: the pane covers its alpha of the pixel.
    let fog = SeenSky::new(light(0.0).sun).horizon_light();
    let cover = f32::from(PANE_ALPHA) / 255.0;
    let bare = quick(Before::Nothing, &cam, &light(0.0), &device);
    let was = quick(Before::Pane, &cam, &light(0.0), &device);
    let is = quick(Before::Pane, &cam, &light(END), &device);
    let most = (0..is.len())
        .map(|i| {
            // What the pane itself adds, its cover of the pixel times its colour.
            let own: [f32; 3] = std::array::from_fn(|k| was[i][k] - (1.0 - cover) * bare[i][k]);
            let (fp, fw) = (share(pane(i)), share(wall(i)));
            let want = std::array::from_fn(|k| {
                own[k] * (1.0 - fp)
                    + cover * fog[k] * fp
                    + (1.0 - cover) * (bare[i][k] * (1.0 - fw) + fog[k] * fw)
            });
            off(want, is[i])
        })
        .fold(0.0, f32::max);
    eprintln!("pane, quick: at most {most:.3} of 255 off the formula");
    assert!(most <= 2.0, "{most}");
}

#[test]
fn a_mirrored_wall_is_as_far_as_the_way_over_the_water() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let eye = [8.0, 5.0, -30.0];
    // So narrow that no ray meets the side of the water at the edge of the box.
    let cam = small(eye, 6.5, 2.0);
    // The water's top is at 14 sixteenths.
    let water = |i: usize| (0.875 - eye[1]) / dir(&cam, i)[1];
    // Mirrored, the way to the wall is as long as straight through the water to z = 15.
    let mirrored = |i: usize| (15.0 - eye[2]) / dir(&cam, i)[2];
    let counts = check_paths(
        "water",
        Before::Water,
        &cam,
        |i| [water(i), mirrored(i)],
        &device,
    );
    for [_, on_mirrored] in counts {
        assert!(on_mirrored > 100, "{counts:?}");
    }
}

#[test]
fn a_dry_nether_box_looks_the_same_from_far_outside_in_quick_light() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    // Parallel rays to the wall from just inside the box and from 30 blocks before it: the way
    // for the fog counts from the box, so it is below 0 outside, and nothing there is water.
    let view = |z: f64| {
        let cam = camera([8.0, 8.0, z], 0.0, 0.0, Some(4.0));
        let path = PathSettings {
            place: trace::Place::NETHER,
            ..light(24.0)
        };
        quick(Before::Nothing, &cam, &path, &device)
    };
    let (inside, outside) = (view(0.01), view(-30.0));
    let most = inside
        .iter()
        .zip(&outside)
        .map(|(&a, &b)| off(a, b))
        .fold(0.0, f32::max);
    assert!(most <= 1.0, "{most}");
}
