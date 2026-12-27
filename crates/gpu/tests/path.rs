//! The GPU path image against the CPU tracer on a small synthetic scene with a sun, a partial
//! water surface, glass and an emitter.

mod common;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use blocks::atlas::AtlasBuilder;
use blocks::surface::TintColours;
use common::{
    Before, atlas, camera, column_tints, fog_scene_and_registry, pool_atlas,
    pool_scene_and_registry, scene_and_registry,
};
use trace::{PathSettings, Place, Settings, Tracer, Watch};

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

/// The mean of each channel of the linear light of `sums` over `samples` samples.
fn mean(sums: &[f32], samples: u32) -> [f64; 3] {
    let mut m = [0f64; 3];
    for p in sums.as_chunks::<3>().0 {
        for (m, v) in m.iter_mut().zip(p) {
            *m += f64::from(*v);
        }
    }
    let n = (sums.len() / 3) as f64 * f64::from(samples);
    m.map(|v| v / n)
}

#[test]
fn the_gpu_path_image_has_the_cpu_mean() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default())
        .with_column_tints(column_tints());
    let packed = tracer.pack().unwrap();
    let on_gpu = gpu::GpuScene::new(&device, &packed).unwrap();
    let settings = Settings {
        samples: 256,
        seed: 3,
        threads: None,
    };
    let path = PathSettings {
        sun: trace::sun_at_angles(120.0, 50.0),
        ..PathSettings::default()
    };
    let views = [
        // Water, glass and the lamp from the south-west.
        camera([-5.0, 9.0, -5.0], -45.0, 35.0, None),
        // Through the glass body and the water onto the floor.
        camera([5.013, 6.0, 0.507], 1.0, 35.0, None),
        camera([8.037, 30.0, 8.011], 180.0, 90.0, Some(23.7)),
    ];
    for (i, cam) in views.iter().enumerate() {
        let cpu = trace::render_path(&tracer, cam, &settings, &path).unwrap();
        let params = gpu::CameraParams::new(cam, on_gpu.box_min());
        let out = gpu::render_path(&on_gpu, &params, &settings, &path).unwrap();
        let (c, g) = (mean(&cpu.linear, 1), mean(&out.sums, 256));
        // `Render::linear` is already a mean per pixel; the GPU's is a sum.
        for k in 0..3 {
            let ratio = g[k] / c[k];
            eprintln!("view {i} channel {k}: mean ratio {ratio:.5}");
            assert!((ratio - 1.0).abs() < 0.01, "view {i} channel {k}: {ratio}");
        }
        assert!(
            out.see_through.iter().any(|s| *s),
            "view {i} has no see-through"
        );
    }
}

#[test]
fn the_sums_do_not_depend_on_the_batch_size() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default())
        .with_column_tints(column_tints());
    let packed = tracer.pack().unwrap();
    let on_gpu = gpu::GpuScene::new(&device, &packed).unwrap();
    let settings = Settings {
        samples: 12,
        seed: 9,
        threads: None,
    };
    let path = PathSettings::default();
    let cam = camera([5.013, 6.0, 0.507], 1.0, 35.0, None);
    let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
    let one = gpu::render_path_batched(&on_gpu, &params, &settings, &path, Some(1)).unwrap();
    let five = gpu::render_path_batched(&on_gpu, &params, &settings, &path, Some(5)).unwrap();
    let auto = gpu::render_path(&on_gpu, &params, &settings, &path).unwrap();
    assert_eq!(one.batches, 12);
    assert_eq!(five.batches, 3);
    assert_eq!(one.sums, five.sums);
    assert_eq!(one.sums, auto.sums);
    assert_eq!(one.fallback, five.fallback);
    assert_eq!(one.see_through, five.see_through);
    assert!(one.sums.iter().any(|v| *v > 0.0));
}

#[test]
fn the_gpu_has_the_cpu_mean_in_the_nether_and_the_end() {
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
        samples: 256,
        seed: 3,
        threads: None,
    };
    // Blocks on the floor make corners, one of them is a lamp, and there are water and glass;
    // both views see past the box, one with parallel rays.
    let views = [
        camera([-5.0, 9.0, -5.0], -45.0, 35.0, None),
        camera([-5.0, 9.0, -5.0], -45.0, 35.0, Some(23.7)),
    ];
    for place in [Place::NETHER, Place::End { glow: true }] {
        let path = PathSettings {
            place,
            ..PathSettings::default()
        };
        for (i, cam) in views.iter().enumerate() {
            let cpu = trace::render_path(&tracer, cam, &settings, &path).unwrap();
            let params = gpu::CameraParams::new(cam, on_gpu.box_min());
            let out = gpu::render_path(&on_gpu, &params, &settings, &path).unwrap();
            let (c, g) = (mean(&cpu.linear, 1), mean(&out.sums, 256));
            for k in 0..3 {
                let ratio = g[k] / c[k];
                eprintln!("{place:?} view {i} channel {k}: mean ratio {ratio:.5}");
                assert!((ratio - 1.0).abs() < 0.01, "{place:?} view {i}: {ratio}");
            }
        }
    }
}

#[test]
fn open_ground_has_the_even_light_in_path_and_quick_light() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    // The top of the wall of the fog scene, white all over.
    let (scene, registry) = fog_scene_and_registry(Before::Nothing);
    let mut atlas = AtlasBuilder::new();
    atlas.add("pattern", 16, 16, vec![255; 1024]).unwrap();
    let atlas = atlas.build(4);
    // The wall's cubes are tinted as grass is.
    let tints = TintColours {
        grass: [255; 3],
        ..TintColours::default()
    };
    let tracer = Tracer::new(&scene, &registry, &atlas, &tints);
    let on_gpu = gpu::GpuScene::new(&device, &tracer.pack().unwrap()).unwrap();
    let mut cam = camera([8.5, 22.0, 15.5], 0.0, 90.0, None);
    (cam.fov, cam.width, cam.height) = (1.0, 8, 8);
    let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
    let settings = Settings {
        samples: 4,
        seed: 3,
        threads: None,
    };
    for place in [Place::NETHER, Place::End { glow: true }] {
        let path = PathSettings {
            place,
            tone: trace::Tone::None,
            ..PathSettings::default()
        };
        let want = place.even_light([0.0, 1.0, 0.0]).unwrap();
        let out = gpu::render_path(&on_gpu, &params, &settings, &path).unwrap();
        for (got, want) in mean(&out.sums, 4).into_iter().zip(want) {
            assert!((got - f64::from(want)).abs() < 1e-5, "{place:?}: {got}");
        }
        let cpu = trace::render_path(&tracer, &cam, &settings, &path).unwrap();
        let quick = gpu::render_quick(&on_gpu, &params, &path).unwrap();
        for (&q, &c) in quick.iter().zip(&cpu.image.rgb) {
            assert!(q.abs_diff(c) <= 1, "{place:?}: quick {q}, path {c}");
        }
    }
}

#[test]
fn deep_water_is_as_dark_on_the_card_as_on_the_cpu() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (scene, registry) = pool_scene_and_registry(8);
    let atlas = pool_atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
    let on_gpu = gpu::GpuScene::new(&device, &tracer.pack().unwrap()).unwrap();
    let settings = Settings {
        samples: 1,
        seed: 3,
        threads: None,
    };
    // The water does not bend, so quick light's straight ray is the path's; the slanting rays
    // have longer ways, some out through the box's side.
    let mut cam = camera([8.0, 14.0, 8.0], 0.0, 90.0, None);
    (cam.width, cam.height) = (64, 64);
    let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
    // Noon and midnight: the deep colour has the sky's light.
    for ticks in [6000.0, 18000.0] {
        let path = PathSettings {
            sun: trace::sun_at_time(ticks),
            ..PathSettings::default()
        };
        let cpu = trace::render_path(&tracer, &cam, &settings, &path).unwrap();
        let out = gpu::render_path(&on_gpu, &params, &settings, &path).unwrap();
        // By chance a ray stops at the all but clear surface, about 1 in 500, not the same ones
        // on the card: those pixels are left out.
        let apart = out.sums.iter().zip(&cpu.linear);
        let apart = apart.filter(|(g, c)| (**g - **c).abs() >= 1e-3).count();
        assert!(apart < out.sums.len() / 100, "{ticks}: {apart} apart");
        let quick = gpu::render_quick(&on_gpu, &params, &path).unwrap();
        let apart = quick.iter().zip(&cpu.image.rgb);
        let apart = apart.filter(|(q, c)| q.abs_diff(**c) > 1).count();
        assert!(apart < quick.len() / 100, "{ticks}: quick {apart} apart");
    }
}

/// The night view of the test scene: the sun far below the horizon, so the lamp lights far more
/// than the moon and the sky. Small, so that the CPU can render it with many samples.
fn night() -> (trace::Camera, PathSettings) {
    let mut cam = camera([-5.0, 9.0, -5.0], -45.0, 35.0, None);
    cam.width = 80;
    cam.height = 60;
    let path = PathSettings {
        sun: trace::sun_at_angles(120.0, -40.0),
        ..PathSettings::default()
    };
    (cam, path)
}

#[test]
fn the_gpu_gives_an_open_white_face_the_full_moons_light() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    // The top of the wall of the fog scene, white all over.
    let (scene, registry) = fog_scene_and_registry(Before::Nothing);
    let mut atlas = AtlasBuilder::new();
    atlas.add("pattern", 16, 16, vec![255; 1024]).unwrap();
    let atlas = atlas.build(4);
    // The wall's cubes are tinted as grass is.
    let tints = TintColours {
        grass: [255; 3],
        ..TintColours::default()
    };
    let tracer = Tracer::new(&scene, &registry, &atlas, &tints);
    let on_gpu = gpu::GpuScene::new(&device, &tracer.pack().unwrap()).unwrap();
    let mut cam = camera([8.5, 22.0, 15.5], 0.0, 90.0, None);
    (cam.fov, cam.width, cam.height) = (1.0, 8, 8);
    // Midnight: the moon straight above.
    let path = PathSettings {
        sun: trace::sun_at_time(18000.0),
        ..PathSettings::default()
    };
    let settings = Settings {
        samples: 1024,
        seed: 3,
        threads: None,
    };
    let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
    let out = gpu::render_path(&on_gpu, &params, &settings, &path).unwrap();
    let cpu = trace::render_path(&tracer, &cam, &settings, &path).unwrap();
    let (c, g) = (mean(&cpu.linear, 1), mean(&out.sums, 1024));
    for k in 0..3 {
        let m = f64::from(trace::MOONLIGHT[k]);
        let want = 0.75 * m + 0.25 * m + 0.25 * 0.005;
        eprintln!("moon channel {k}: GPU {}, CPU {}, want {want}", g[k], c[k]);
        assert!((g[k] / want - 1.0).abs() < 0.01, "channel {k}: {}", g[k]);
        assert!((g[k] / c[k] - 1.0).abs() < 0.005, "channel {k}: {}", c[k]);
    }
}

/// The root mean square of the difference of two lists of values.
fn rms(a: &[f32], b: &[f32]) -> f64 {
    let sum: f64 = a
        .iter()
        .zip(b)
        .map(|(x, y)| (f64::from(*x) - f64::from(*y)).powi(2))
        .sum();
    (sum / a.len() as f64).sqrt()
}

#[test]
fn the_gpu_night_image_with_aimed_rays_has_the_cpu_mean() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default())
        .with_column_tints(column_tints());
    let packed = tracer.pack().unwrap();
    assert!(packed.emitters > 0);
    let on_gpu = gpu::GpuScene::new(&device, &packed).unwrap();
    let settings = Settings {
        samples: 1024,
        seed: 5,
        threads: None,
    };
    let (cam, path) = night();
    let cpu = trace::render_path(&tracer, &cam, &settings, &path).unwrap();
    let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
    let out = gpu::render_path(&on_gpu, &params, &settings, &path).unwrap();
    let (c, g) = (mean(&cpu.linear, 1), mean(&out.sums, 1024));
    for k in 0..3 {
        let ratio = g[k] / c[k];
        eprintln!("night channel {k}: mean ratio {ratio:.5}");
        assert!((ratio - 1.0).abs() < 0.01, "channel {k}: {ratio}");
    }
}

#[test]
fn aimed_rays_lower_the_gpu_noise_at_night() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default())
        .with_column_tints(column_tints());
    let packed = tracer.pack().unwrap();
    let mut on_gpu = gpu::GpuScene::new(&device, &packed).unwrap();
    let (cam, path) = night();
    let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
    let render = |scene: &gpu::GpuScene, samples: u32, seed: u64| {
        let settings = Settings {
            samples,
            seed,
            threads: None,
        };
        let out = gpu::render_path(scene, &params, &settings, &path).unwrap();
        out.sums
            .iter()
            .map(|v| v / samples as f32)
            .collect::<Vec<f32>>()
    };
    let reference = render(&on_gpu, 4096, 1);
    let aimed = rms(&render(&on_gpu, 64, 2), &reference);
    on_gpu.set_aimed_rays(false);
    let plain = rms(&render(&on_gpu, 64, 2), &reference);
    eprintln!("rms against the reference: aimed {aimed:.6}, not aimed {plain:.6}");
    assert!(aimed < plain, "aimed {aimed}, not aimed {plain}");
}

#[test]
fn words_without_reach_lists_aim_at_the_lamps_around() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default())
        .with_column_tints(column_tints());
    let without = tracer.pack_without_lists().unwrap();
    let mut on_gpu = gpu::GpuScene::new(&device, &without).unwrap();
    let (cam, path) = night();
    let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
    let render = |scene: &gpu::GpuScene, samples: u32, seed: u64| {
        let settings = Settings {
            samples,
            seed,
            threads: None,
        };
        let out = gpu::render_path(scene, &params, &settings, &path).unwrap();
        out.sums
            .iter()
            .map(|v| v / samples as f32)
            .collect::<Vec<f32>>()
    };
    let reference = render(&on_gpu, 4096, 1);
    let aimed = rms(&render(&on_gpu, 64, 2), &reference);
    on_gpu.set_aimed_rays(false);
    let plain = rms(&render(&on_gpu, 64, 2), &reference);
    eprintln!("without reach lists: aimed {aimed:.6}, not aimed {plain:.6}");
    assert!(aimed < plain, "aimed {aimed}, not aimed {plain}");
}

/// Counts the progress reports and cancels from the start or at the first report.
struct Watching {
    stop: AtomicBool,
    stop_on_progress: bool,
    calls: AtomicU64,
    most: AtomicU64,
    total: AtomicU64,
}

impl Watching {
    fn new(stopped: bool, stop_on_progress: bool) -> Watching {
        Watching {
            stop: AtomicBool::new(stopped),
            stop_on_progress,
            calls: AtomicU64::new(0),
            most: AtomicU64::new(0),
            total: AtomicU64::new(0),
        }
    }
}

impl Watch for Watching {
    fn progress(&self, done: u64, total: u64) {
        self.calls.fetch_add(1, Ordering::SeqCst);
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
fn a_watched_gpu_render_reports_progress_and_can_be_cancelled() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default())
        .with_column_tints(column_tints());
    let packed = tracer.pack().unwrap();
    let on_gpu = gpu::GpuScene::new(&device, &packed).unwrap();
    let settings = Settings {
        samples: 12,
        seed: 9,
        threads: None,
    };
    let path = PathSettings::default();
    let cam = camera([5.013, 6.0, 0.507], 1.0, 35.0, None);
    let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
    let call = |w: &Watching| {
        gpu::render_path_watched(&on_gpu, &params, &settings, &path, Some(5), w).unwrap()
    };
    let total = u64::from(cam.width) * u64::from(cam.height) * 12;
    let watch = Watching::new(false, false);
    let plain = gpu::render_path_batched(&on_gpu, &params, &settings, &path, Some(5)).unwrap();
    assert_eq!(call(&watch), Some(plain));
    assert_eq!(watch.calls.load(Ordering::SeqCst), 3);
    assert_eq!(watch.total.load(Ordering::SeqCst), total);
    assert_eq!(watch.most.load(Ordering::SeqCst), total);
    let from_start = Watching::new(true, false);
    assert!(call(&from_start).is_none());
    assert_eq!(from_start.calls.load(Ordering::SeqCst), 0);
    let at_first = Watching::new(false, true);
    assert!(call(&at_first).is_none());
    assert_eq!(at_first.calls.load(Ordering::SeqCst), 1);
}

/// Adds batches of `rows` rows until every pixel has `samples` samples, `per_pass` per pass.
fn fill(session: &mut gpu::PathSession, rows: u32, per_pass: u32, samples: u32) {
    while session.samples() < samples {
        session.add(rows, per_pass).unwrap();
    }
}

/// The sums and flags of `a` and `b` are the same, bit for bit.
fn assert_same(a: &gpu::PathSums, b: &gpu::PathSums) {
    assert_eq!(a.samples, b.samples);
    let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<u32>>();
    assert!(bits(&a.sums) == bits(&b.sums), "the sums differ");
    assert!(a.fallback == b.fallback, "the fallback flags differ");
    assert!(
        a.see_through == b.see_through,
        "the see-through flags differ"
    );
}

#[test]
fn a_session_gives_the_same_sums_however_its_batches_are_cut() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default())
        .with_column_tints(column_tints());
    let packed = tracer.pack().unwrap();
    let on_gpu = gpu::GpuScene::new(&device, &packed).unwrap();
    let path = PathSettings::default();
    let mut cam = camera([5.013, 6.0, 0.507], 1.0, 35.0, None);
    cam.width = 80;
    cam.height = 60;
    let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
    let reference = |samples| {
        let settings = Settings {
            samples,
            seed: 9,
            threads: None,
        };
        gpu::render_path_batched(&on_gpu, &params, &settings, &path, Some(1)).unwrap()
    };
    let new = || gpu::PathSession::new(&on_gpu, &params, &path, 9).unwrap();

    let ten = reference(10);
    for rows in [8, 24, 1000] {
        for per_pass in [1, 5] {
            let mut session = new();
            fill(&mut session, rows, per_pass, 10);
            assert_eq!(session.next_row(), 0);
            let out = session.read().unwrap();
            assert_same(&out, &ten);
            assert_eq!(out.batches, 10 / per_pass * 60u32.div_ceil(rows.min(60)));
        }
    }

    // Mixed calls: a pass of 3, then one of 7, with other row counts in each batch.
    let mut session = new();
    let first = session.add(5, 3).unwrap();
    assert_eq!((first.rows, first.samples), (0..8, 0..3));
    assert_eq!((session.next_row(), session.samples()), (8, 0));
    session.add(30, 3).unwrap();
    assert_eq!(session.next_row(), 40);
    let last = session.add(u32::MAX, 3).unwrap();
    assert_eq!(last.rows, 40..60);
    assert_eq!((session.next_row(), session.samples()), (0, 3));
    session.add(48, 7).unwrap();
    session.add(8, 7).unwrap();
    session.add(1, 7).unwrap();
    assert_same(&session.read().unwrap(), &ten);

    // Timed batches: one strip each with a tiny target, many samples with a large one; `until` is
    // never passed.
    let four = reference(4);
    for target in [1e-9, 100.0] {
        let mut session = new();
        let mut most = 0;
        while let Some(batch) = session.add_timed(target, 4).unwrap() {
            assert!(batch.samples.end <= 4);
            most = most.max(batch.samples.end - batch.samples.start);
            if target < 1.0 {
                assert!(batch.rows.end - batch.rows.start <= 8);
            }
        }
        assert_eq!(most > 1, target > 1.0);
        assert!(session.add_timed(target, 3).unwrap().is_none());
        assert_same(&session.read().unwrap(), &four);
    }
}

#[test]
fn a_session_resets_and_refuses_wrong_calls() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default())
        .with_column_tints(column_tints());
    let packed = tracer.pack().unwrap();
    let on_gpu = gpu::GpuScene::new(&device, &packed).unwrap();
    let path = PathSettings::default();
    let mut cam = camera([5.013, 6.0, 0.507], 1.0, 35.0, None);
    cam.width = 80;
    cam.height = 60;
    let mut other = camera([-5.0, 9.0, -5.0], -45.0, 35.0, None);
    other.width = 80;
    other.height = 60;
    let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
    let other = gpu::CameraParams::new(&other, on_gpu.box_min());

    let mut session = gpu::PathSession::new(&on_gpu, &params, &path, 9).unwrap();
    assert!(session.add(0, 1).is_err());
    assert!(session.add(8, 0).is_err());
    assert_eq!((session.next_row(), session.samples()), (0, 0));
    session.add(8, 2).unwrap();
    let e = session.add(8, 3).unwrap_err();
    assert!(e.contains("2 samples"), "{e}");
    assert!(session.read().is_err());
    // The pass in progress would pass `until`.
    assert!(session.add_timed(1.0, 1).is_err());
    assert_eq!((session.next_row(), session.samples()), (8, 0));

    // Reset in the middle of a pass, to another camera and seed.
    let night = PathSettings {
        sun: trace::sun_at_angles(120.0, -40.0),
        ..PathSettings::default()
    };
    let mut small = other;
    small.size = [40, 60];
    assert!(session.reset(&small, &night, 4).is_err());
    session.reset(&other, &night, 4).unwrap();
    assert_eq!((session.next_row(), session.samples()), (0, 0));
    let mut fresh = gpu::PathSession::new(&on_gpu, &other, &night, 4).unwrap();
    fill(&mut session, 24, 2, 4);
    fill(&mut fresh, 1000, 4, 4);
    let (a, b) = (session.read().unwrap(), fresh.read().unwrap());
    assert_same(&a, &b);
    assert!(a.sums.iter().any(|v| *v > 0.0));
    assert_eq!(a.batches, 6);
}

#[test]
fn the_gpu_fogs_the_nether_from_the_box_as_the_cpu_does() {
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
        samples: 64,
        seed: 3,
        threads: None,
    };
    // Far outside the box, through a narrow lens.
    let mut cam = camera([-150.0, 150.0, -150.0], -45.0, 35.0, None);
    cam.fov = 7.0;
    let path = PathSettings {
        place: Place::NETHER,
        fog: 96.0,
        ..PathSettings::default()
    };
    let cpu = trace::render_path(&tracer, &cam, &settings, &path).unwrap();
    let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
    let out = gpu::render_path(&on_gpu, &params, &settings, &path).unwrap();
    let (c, g) = (mean(&cpu.linear, 1), mean(&out.sums, 64));
    for k in 0..3 {
        assert!((g[k] / c[k] - 1.0).abs() < 0.01, "{g:?} {c:?}");
    }
    // Lost in the fog, the picture would be its plain colour.
    let clear = PathSettings { fog: 0.0, ..path };
    let unfogged = trace::render_path(&tracer, &cam, &settings, &clear).unwrap();
    assert!((mean(&unfogged.linear, 1)[1] / c[1] - 1.0).abs() < 0.05);
    // Quick light, with a fog that begins further on than the box is wide: no fog at all.
    let far = PathSettings { fog: 400.0, ..path };
    assert_eq!(
        gpu::render_quick(&on_gpu, &params, &far).unwrap(),
        gpu::render_quick(&on_gpu, &params, &clear).unwrap()
    );
}

#[test]
fn the_gpu_has_the_cpus_cloud_shadows() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    // Every other cell of 4 along x and z is a cloud.
    let rgba: Vec<u8> = (0..8 * 8)
        .flat_map(|i| {
            [
                255,
                255,
                255,
                if (i % 8 + i / 8) % 2 == 0 { 255 } else { 0 },
            ]
        })
        .collect();
    let pictures = trace::sky_pictures(None, None, Some((8, &rgba)));
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default())
        .with_column_tints(column_tints())
        .with_sky_pictures(pictures);
    let on_gpu = gpu::GpuScene::new(&device, &tracer.pack().unwrap()).unwrap();
    let settings = Settings {
        samples: 256,
        seed: 3,
        threads: None,
    };
    // Straight down, so that no cloud is in view, and narrow, so that the floor fills the picture.
    let mut cam = camera([8.0, 40.0, 8.0], 0.0, 90.0, None);
    cam.fov = 15.0;
    let path = PathSettings {
        // Low enough in the east that a border of two cloud cells crosses the box.
        sun: trace::sun_at_angles(90.0, 61.4),
        clouds: true,
        ..PathSettings::default()
    };
    let clear = PathSettings {
        clouds: false,
        ..path
    };
    let cpu = trace::render_path(&tracer, &cam, &settings, &path).unwrap();
    let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
    let out = gpu::render_path(&on_gpu, &params, &settings, &path).unwrap();
    let (c, g) = (mean(&cpu.linear, 1), mean(&out.sums, 256));
    for k in 0..3 {
        assert!((g[k] / c[k] - 1.0).abs() < 0.01, "{g:?} {c:?}");
    }
    let open = trace::render_path(&tracer, &cam, &settings, &clear).unwrap();
    assert!(c[1] < 0.95 * mean(&open.linear, 1)[1], "no shadow: {c:?}");
    let quick = gpu::render_quick(&on_gpu, &params, &path).unwrap();
    assert_ne!(quick, gpu::render_quick(&on_gpu, &params, &clear).unwrap());
}

#[test]
fn the_gpu_has_the_cpus_clouds_from_below_within_and_above() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    let rgba: Vec<u8> = (0..8 * 8)
        .flat_map(|i| {
            [
                255,
                255,
                255,
                if (i % 8 + i / 8) % 2 == 0 { 255 } else { 0 },
            ]
        })
        .collect();
    let pictures = trace::sky_pictures(None, None, Some((8, &rgba)));
    let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default())
        .with_column_tints(column_tints())
        .with_sky_pictures(pictures);
    let on_gpu = gpu::GpuScene::new(&device, &tracer.pack().unwrap()).unwrap();
    let settings = Settings {
        samples: 256,
        seed: 3,
        threads: None,
    };
    let path = PathSettings {
        sun: trace::sun_at_angles(120.0, 50.0),
        clouds: true,
        ..PathSettings::default()
    };
    let clear = PathSettings {
        clouds: false,
        ..path
    };
    // Below the clouds looking up past the box, within their layer and above them looking down
    // towards the box, with the sky around it.
    // The last two have the clouds at other heights, above and below the camera.
    for (cloud_height, height, pitch) in [
        (192.0, 20.0, -30.0),
        (192.0, 194.0, 60.0),
        (192.0, 260.0, 60.0),
        (300.0, 20.0, -30.0),
        (96.0, 140.0, 60.0),
    ] {
        let path = PathSettings {
            cloud_height,
            ..path
        };
        let mut cam = camera([-60.0, height, -60.0], -45.0, pitch, None);
        cam.fov = 60.0;
        let cpu = trace::render_path(&tracer, &cam, &settings, &path).unwrap();
        let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
        let out = gpu::render_path(&on_gpu, &params, &settings, &path).unwrap();
        let (c, g) = (mean(&cpu.linear, 1), mean(&out.sums, 256));
        for k in 0..3 {
            assert!((g[k] / c[k] - 1.0).abs() < 0.01, "{height}: {g:?} {c:?}");
        }
        let open = trace::render_path(&tracer, &cam, &settings, &clear).unwrap();
        assert_ne!(cpu.image.rgb, open.image.rgb, "{height}: no cloud");
        let quick = gpu::render_quick(&on_gpu, &params, &path).unwrap();
        assert_ne!(
            quick,
            gpu::render_quick(&on_gpu, &params, &clear).unwrap(),
            "{height}"
        );
    }
}

#[test]
fn the_gpu_sees_the_cpus_sky_in_the_end() {
    let _guard = gpu::test_lock();
    let Some(device) = open_gpu() else {
        return;
    };
    let (scene, registry) = scene_and_registry();
    let atlas = atlas();
    // Made-up pictures with a different value in every texel.
    let ramp: Vec<u8> = (0..64u32 * 64)
        .flat_map(|i| [(i % 64 * 4) as u8, (i / 64 * 4) as u8, (i % 251) as u8, 255])
        .collect();
    let pictures = trace::sky_pictures(Some((64, &ramp)), Some((64, &ramp)), None);
    let tracer =
        Tracer::new(&scene, &registry, &atlas, &TintColours::default()).with_sky_pictures(pictures);
    let on_gpu = gpu::GpuScene::new(&device, &tracer.pack().unwrap()).unwrap();
    let settings = Settings {
        samples: 1,
        seed: 3,
        threads: None,
    };
    // Up into the sky towards the glow, with nothing of the box in view.
    let cam = camera([8.0, 40.0, 8.0], 155.0, -30.0, None);
    for glow in [false, true] {
        let path = PathSettings {
            place: Place::End { glow },
            ..PathSettings::default()
        };
        let cpu = trace::render_path(&tracer, &cam, &settings, &path).unwrap();
        let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
        let out = gpu::render_path(&on_gpu, &params, &settings, &path).unwrap();
        // A ray that meets the border of two texels may round to either.
        let other = cpu
            .linear
            .iter()
            .zip(&out.sums)
            .filter(|(c, g)| (*c - *g).abs() > 1e-4)
            .count();
        assert!(
            other * 200 < out.sums.len(),
            "glow {glow}: {other} of {}",
            out.sums.len()
        );
        let quick = gpu::render_quick(&on_gpu, &params, &path).unwrap();
        let other = quick
            .iter()
            .zip(&cpu.image.rgb)
            .filter(|(q, c)| q.abs_diff(**c) > 1)
            .count();
        assert!(other * 50 < quick.len(), "glow {glow}: quick {other}");
    }
}

#[test]
fn the_gpu_has_the_cpus_sunbeams() {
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
        samples: 256,
        seed: 3,
        threads: None,
    };
    let path = PathSettings {
        sun: trace::sun_at_angles(120.0, 50.0),
        sunbeams: 1.0,
        ..PathSettings::default()
    };
    let cam = camera([-5.0, 9.0, -5.0], -45.0, 35.0, None);
    let cpu = trace::render_path(&tracer, &cam, &settings, &path).unwrap();
    let params = gpu::CameraParams::new(&cam, on_gpu.box_min());
    let out = gpu::render_path(&on_gpu, &params, &settings, &path).unwrap();
    let (c, g) = (mean(&cpu.linear, 1), mean(&out.sums, 256));
    for k in 0..3 {
        let ratio = g[k] / c[k];
        eprintln!("channel {k}: mean ratio {ratio:.5}");
        assert!((ratio - 1.0).abs() < 0.01, "channel {k}: {ratio}");
    }
    // The noise filter leaves the beams' light out of its work and adds it back.
    let cleaned = gpu::render_path_cleaned(
        &on_gpu,
        &params,
        &settings,
        &path,
        None,
        &trace::Unwatched,
        &mut |_| false,
    )
    .unwrap()
    .unwrap();
    let filtered = mean(&cleaned.cleaned, 256);
    for k in 0..3 {
        let ratio = filtered[k] / g[k];
        assert!((ratio - 1.0).abs() < 0.03, "channel {k}: {ratio}");
    }
}
