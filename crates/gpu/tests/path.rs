//! The GPU path image against the CPU tracer on a small synthetic scene with a sun, a partial
//! water surface, glass and an emitter.

mod common;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use blocks::surface::TintColours;
use common::{atlas, camera, column_tints, scene_and_registry};
use trace::{PathSettings, Settings, Tracer, Watch};

fn open_gpu() -> Option<gpu::Gpu> {
    match gpu::Gpu::open(None) {
        Ok(g) => Some(g),
        Err(e) if e.contains("no GPU adapter") => {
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

/// The night view of the test scene: the sun far below the horizon, so the lamp is the only light
/// that matters. Small, so that the CPU can render it with many samples.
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
