//! The preview of a scene against the render jobs of the same scene (needs `LUMLITH_PACKS`, and
//! `LUMLITH_DATA` for the test world).

use std::path::PathBuf;
use std::time::Instant;

use project::Tints;
use project::{
    Device, Folders, JobState, LoadedScene, Mode, OpenWorld, Outputs, Packs, PngDepth, Preview,
    RenderJob, SceneBox, SceneFile, SceneMode, Sun,
};
use world::Dimension;

const SIZE: [u32; 2] = [320, 180];

/// The packs, tints and device; `None` when the packs or a GPU are missing.
fn setup() -> Option<(Folders, Packs, Tints, gpu::Gpu)> {
    let Some(dir) = std::env::var_os("LUMLITH_PACKS") else {
        eprintln!("LUMLITH_PACKS is not set; skipping");
        return None;
    };
    let device = match gpu::Gpu::open(None) {
        Ok(g) => g,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("no GPU adapter; skipping");
            return None;
        }
        Err(e) => panic!("{e}"),
    };
    let folders = Folders {
        packs_dir: Some(PathBuf::from(dir)),
        ..Folders::default()
    };
    let packs = folders.open_packs().unwrap();
    let tints = packs.load_tints().unwrap();
    Some((folders, packs, tints, device))
}

/// The bytes the image must have after `samples` samples of `scene` at `size`, by a render job on
/// the same device.
fn job_bytes(
    loaded: &LoadedScene,
    scene: &SceneFile,
    size: [u32; 2],
    samples: u32,
    device: &gpu::Gpu,
) -> Vec<u8> {
    let mut camera = scene.camera();
    (camera.width, camera.height) = (size[0], size[1]);
    let mut settings = scene.settings(None);
    settings.samples = samples;
    let name = format!("lumlith-preview-{}.png", std::process::id());
    let png = std::env::temp_dir().join(name);
    let job = RenderJob {
        camera,
        settings,
        mode: match scene.mode() {
            fancy @ Mode::Fancy(..) => fancy,
            _ => Mode::Path(scene.path_settings()),
        },
        device: Device::Open(device.clone()),
        aimed: scene.render.aimed_rays,
        clean: true,
        outputs: Outputs {
            png: png.clone(),
            depth: PngDepth::Eight,
            exr: None,
        },
        pace: Default::default(),
    };
    let result = job.run(loaded, &JobState::default()).unwrap().unwrap();
    let _ = std::fs::remove_file(png);
    opaque(&result.image.rgb)
}

/// RGB bytes as the image has them.
fn opaque(rgb: &[u8]) -> Vec<u8> {
    rgb.as_chunks::<3>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2], 255])
        .collect()
}

/// The bytes the image must have after the quick light of `scene` at [`SIZE`].
fn quick_bytes(loaded: &LoadedScene, scene: &SceneFile, device: &gpu::Gpu) -> Vec<u8> {
    let mut tracer = loaded.tracer();
    tracer.set_aimed_rays(scene.render.aimed_rays);
    let mut on_gpu = gpu::GpuScene::new(device, &tracer.pack().unwrap()).unwrap();
    on_gpu.set_aimed_rays(scene.render.aimed_rays);
    let mut camera = scene.camera();
    (camera.width, camera.height) = (SIZE[0], SIZE[1]);
    let camera = gpu::CameraParams::new(&camera, on_gpu.box_min());
    opaque(&gpu::render_quick(&on_gpu, &camera, &scene.path_settings()).unwrap())
}

/// Adds samples up to `samples`, draws them and reads the image.
fn path_bytes(preview: &mut Preview, samples: u32) -> Vec<u8> {
    while preview.add(0.05, samples).unwrap() {}
    assert_eq!(preview.samples(), samples);
    preview.draw_path().unwrap();
    preview.image().read().unwrap()
}

fn assert_bytes(got: &[u8], want: &[u8], what: &str) {
    assert_eq!(got.len(), want.len(), "{what}");
    let off = got.iter().zip(want).filter(|(a, b)| a != b).count();
    assert_eq!(off, 0, "{what}: {off} bytes differ");
}

/// The preview of `scene` against render jobs, through the changes of a view.
fn check(opened: &OpenWorld, packs: &Packs, tints: &Tints, device: &gpu::Gpu, scene: &SceneFile) {
    let state = JobState::default();
    let load = || {
        Preview::load(opened, packs, tints, scene, device, &state)
            .unwrap()
            .unwrap()
    };
    let loaded = LoadedScene::load(
        opened,
        packs,
        tints,
        tints.colours("plains").unwrap(),
        true,
        scene.render_box().unwrap(),
        &state,
    )
    .unwrap()
    .unwrap();
    let mut preview = load();
    assert_eq!(preview.image().size(), [1, 1]);
    assert!(preview.fits(scene));
    preview.set_view(scene, SIZE).unwrap();

    preview.draw_quick().unwrap();
    let quick = preview.image().read().unwrap();
    assert_bytes(&quick, &quick_bytes(&loaded, scene, device), "quick light");
    // More than one colour: the camera sees the box.
    assert!(quick.as_chunks::<4>().0.iter().any(|p| *p != quick[..4]));
    assert_eq!(preview.samples(), 0, "the quick light adds no samples");

    let got = path_bytes(&mut preview, 64);
    let want = job_bytes(&loaded, scene, SIZE, 64, device);
    assert_bytes(&got, &want, "64 samples");
    preview.set_view(scene, SIZE).unwrap();
    assert_eq!(preview.samples(), 64, "the same view again");

    // Exposure and tone change the picture and keep the samples.
    let mut view = scene.clone();
    view.render.exposure = 1.5;
    view.render.tone = trace::Tone::None;
    preview.set_view(&view, SIZE).unwrap();
    assert_eq!(preview.samples(), 64);
    preview.draw_path().unwrap();
    let want = job_bytes(&loaded, &view, SIZE, 64, device);
    assert_bytes(&preview.image().read().unwrap(), &want, "exposure and tone");
    preview.draw_quick().unwrap();
    let want = quick_bytes(&loaded, &view, device);
    assert_bytes(
        &preview.image().read().unwrap(),
        &want,
        "quick light, exposure",
    );
    assert_eq!(preview.samples(), 64);

    // Each of these differs from the one before and starts the samples again.
    let mut changes: Vec<(&str, SceneFile, [u32; 2])> = Vec::new();
    view.camera.yaw += 7.0;
    changes.push(("another camera", view.clone(), SIZE));
    view.render.sun = Sun::Time(1000.0);
    changes.push(("another time of day", view.clone(), SIZE));
    changes.push(("another size", view.clone(), [203, 117]));
    view.render.depth = 2;
    changes.push(("another depth", view.clone(), [203, 117]));
    view.render.seed = 9;
    changes.push(("another seed", view.clone(), [203, 117]));
    for (what, view, size) in changes {
        preview.set_view(&view, size).unwrap();
        assert_eq!(preview.samples(), 0, "{what}");
        let got = path_bytes(&mut preview, 8);
        let mut fresh = load();
        fresh.set_view(&view, size).unwrap();
        assert_bytes(&got, &path_bytes(&mut fresh, 8), what);
        let want = job_bytes(&loaded, &view, size, 8, device);
        assert_bytes(&got, &want, what);
    }

    // The look Vibrant has a shader of its own, so the samples start again. The view grades the
    // rounded bytes and the job the values before: a byte may differ by one.
    let mut vibrant = view.clone();
    vibrant.render.mode = SceneMode::Vibrant;
    preview.set_view(&vibrant, SIZE).unwrap();
    assert_eq!(preview.samples(), 0, "Vibrant");
    let got = path_bytes(&mut preview, 8);
    let want = job_bytes(&loaded, &vibrant, SIZE, 8, device);
    let far = got.iter().zip(&want).filter(|(a, b)| a.abs_diff(**b) > 1);
    assert_eq!((got.len(), far.count()), (want.len(), 0), "Vibrant");
    preview.set_view(&view, SIZE).unwrap();
    assert_eq!(preview.samples(), 0, "back to path tracing");
    let got = path_bytes(&mut preview, 8);
    let want = job_bytes(&loaded, &view, SIZE, 8, device);
    assert_bytes(&got, &want, "back to path tracing");

    // The game's own light: the job's picture once all its rays are in, and at once again after
    // another look.
    let mut fancy = view.clone();
    fancy.render.mode = SceneMode::Fancy;
    for _ in 0..2 {
        preview.set_view(&fancy, SIZE).unwrap();
        preview.draw_quick().unwrap();
        while preview.refine().unwrap().rays < preview.quick_rays() {}
        let want = job_bytes(&loaded, &fancy, SIZE, 1, device);
        assert_bytes(&preview.image().read().unwrap(), &want, "fancy");
        preview.set_view(&view, SIZE).unwrap();
        preview.draw_quick().unwrap();
        let want = quick_bytes(&loaded, &view, device);
        assert_bytes(&preview.image().read().unwrap(), &want, "quick light again");
    }

    let mut other = scene.clone();
    other.bounds.max[1] -= 1;
    assert!(!preview.fits(&other));
    assert!(preview.set_view(&other, SIZE).is_err());
    let mut other = scene.clone();
    other.render.aimed_rays = false;
    assert!(!preview.fits(&other));
    let mut other = scene.clone();
    other.biome = Some("desert".to_string());
    assert!(!preview.fits(&other));
}

#[test]
fn a_preview_of_the_synthetic_world_matches_the_jobs() {
    let _guard = gpu::test_lock();
    let Some((folders, packs, tints, device)) = setup() else {
        return;
    };
    let opened = folders.open_world("synthetic:demo").unwrap();
    let bounds = SceneBox {
        min: [-16, 0, -16],
        max: [16, 128, 16],
    };
    let scene = SceneFile::for_box("synthetic:demo".into(), Dimension::Overworld, bounds);
    check(&opened, &packs, &tints, &device, &scene);

    let cancelled = JobState::default();
    cancelled.cancel();
    let preview = Preview::load(&opened, &packs, &tints, &scene, &device, &cancelled);
    assert!(preview.unwrap().is_none());
}

#[test]
fn a_preview_of_a_test_world_matches_the_jobs() {
    let _guard = gpu::test_lock();
    let Some(data) = std::env::var_os("LUMLITH_DATA") else {
        eprintln!("LUMLITH_DATA is not set; skipping");
        return;
    };
    let Some((folders, packs, tints, device)) = setup() else {
        return;
    };
    let world = PathBuf::from(data).join("4-chunks");
    let opened = folders.open_world(world.to_str().unwrap()).unwrap();
    let all = opened
        .source()
        .bounds(Dimension::Overworld)
        .unwrap()
        .unwrap();
    let bounds = SceneBox {
        min: [all.min.x * 16, all.min_y, all.min.z * 16],
        max: [(all.max.x + 1) * 16, all.max_y, (all.max.z + 1) * 16],
    };
    let scene = SceneFile::for_box("4-chunks".into(), Dimension::Overworld, bounds);
    check(&opened, &packs, &tints, &device, &scene);
}

/// Prints the load time and the preview's speed for the scene file `LUMLITH_SCENE` names:
/// `cargo test --release -p project --test preview -- --ignored --nocapture`.
#[test]
#[ignore = "timing only"]
fn print_the_preview_times() {
    let _guard = gpu::test_lock();
    let Some(file) = std::env::var_os("LUMLITH_SCENE") else {
        eprintln!("LUMLITH_SCENE is not set; skipping");
        return;
    };
    let Some((folders, packs, tints, device)) = setup() else {
        return;
    };
    let scene = SceneFile::load(&PathBuf::from(file)).unwrap();
    let size = [1280, 720];
    let started = Instant::now();
    let opened = folders.open_world(&scene.world).unwrap();
    let state = JobState::default();
    let mut preview = Preview::load(&opened, &packs, &tints, &scene, &device, &state)
        .unwrap()
        .unwrap();
    println!("load {:.2} s", started.elapsed().as_secs_f64());

    // 60 views that turn around the box by 2 degrees each, keeping it in sight.
    let (eye, forward) = (scene.camera.eye, scene.camera().forward());
    let middle: [f64; 3] =
        std::array::from_fn(|k| f64::from(scene.bounds.min[k] + scene.bounds.max[k]) / 2.0);
    let distance: f64 = (0..3).map(|k| (middle[k] - eye[k]) * forward[k]).sum();
    let target: [f64; 3] = std::array::from_fn(|k| eye[k] + distance * forward[k]);
    let mut view = scene.clone();
    let mut times = Vec::new();
    for i in 0..60 {
        view.camera.yaw = scene.camera.yaw + f64::from(2 * i);
        let forward = view.camera().forward();
        view.camera.eye = std::array::from_fn(|k| target[k] - distance * forward[k]);
        preview.set_view(&view, size).unwrap();
        times.push(preview.draw_quick().unwrap());
    }
    times.sort_by(f64::total_cmp);
    let median = (times[29] + times[30]) / 2.0;
    println!("draw_quick 1280x720: median {:.2} ms", median * 1000.0);

    preview.set_view(&scene, size).unwrap();
    let started = Instant::now();
    let mut batches = 0;
    while started.elapsed().as_secs_f64() < 8.0 {
        preview.add(0.010, u32::MAX).unwrap();
        preview.draw_path().unwrap();
        batches += 1;
    }
    let seconds = started.elapsed().as_secs_f64();
    let samples = preview.samples();
    let per_second = f64::from(samples) * 1280.0 * 720.0 / seconds;
    println!(
        "add(0.010) + draw_path: {samples} samples per pixel in {seconds:.2} s, {batches} \
         batches: {:.1} million samples per second",
        per_second / 1e6
    );
}
