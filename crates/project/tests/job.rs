//! Render jobs on a small synthetic world box (needs `LUMLITH_PACKS`).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use project::{Device, Folders, JobState, LoadedScene, Mode, Outputs, PngDepth, RenderJob, Stage};
use scene::RenderBox;
use trace::{Camera, PathSettings, Settings, Tone};
use world::Dimension;

/// A temporary folder, removed when dropped.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("lumlith-job-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }

    fn is_empty(&self) -> bool {
        std::fs::read_dir(&self.0).unwrap().next().is_none()
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn load(state: &JobState) -> Option<Option<LoadedScene>> {
    let Some(dir) = std::env::var_os("LUMLITH_PACKS") else {
        eprintln!("LUMLITH_PACKS is not set; skipping");
        return None;
    };
    let folders = Folders {
        packs_dir: Some(PathBuf::from(dir)),
        ..Folders::default()
    };
    let packs = folders.open_packs().unwrap();
    let biome_tints = packs.load_tints().unwrap();
    let colours = biome_tints.colours("plains").unwrap();
    let opened = folders.open_world("synthetic:demo").unwrap();
    let bbox = RenderBox::new(Dimension::Overworld, [-16, 0, -16], [16, 128, 16]).unwrap();
    Some(LoadedScene::load(&opened, &packs, &biome_tints, colours, true, bbox, state).unwrap())
}

fn job(dir: &Temp, device: Device, size: (u32, u32), samples: u32) -> RenderJob {
    RenderJob {
        camera: Camera {
            eye: [0.0, 90.0, 30.0],
            yaw: 180.0,
            pitch: 40.0,
            fov: 70.0,
            horizontal_fov: false,
            width: size.0,
            height: size.1,
            ortho: None,
            blur: 0.0,
            sharp: f64::INFINITY,
            panorama: false,
        },
        settings: Settings {
            samples,
            ..Settings::default()
        },
        mode: Mode::Path(PathSettings {
            depth: 3,
            sun: trace::sun_at_time(6000.0),
            exposure: 0.0,
            tone: Tone::Shoulder,
            clouds: true,
            cloud_height: trace::CLOUD_BASE,
            fog: 0.0,
            place: Default::default(),
            sunbeams: 0.0,
            vibrant: false,
        }),
        device,
        aimed: true,
        clean: false,
        outputs: Outputs {
            png: dir.0.join("img.png"),
            depth: PngDepth::Eight,
            exr: Some(dir.0.join("img.exr")),
        },
        pace: Default::default(),
    }
}

#[test]
fn a_cpu_path_job_writes_the_tracers_image() {
    let Some(loaded) = load(&JobState::default()) else {
        return;
    };
    let loaded = loaded.unwrap();
    let dir = Temp::new("write");
    let job = job(&dir, Device::Cpu, (64, 48), 2);
    let result = job.run(&loaded, &JobState::default()).unwrap().unwrap();
    assert!(job.outputs.exr.as_ref().unwrap().is_file());
    let Mode::Path(path) = job.mode else {
        unreachable!()
    };
    let direct = trace::render_path(&loaded.tracer(), &job.camera, &job.settings, &path).unwrap();
    assert_eq!(result.image, direct.image);
    let expected = dir.0.join("direct.png");
    trace::write_png(&expected, &direct.image).unwrap();
    assert_eq!(
        std::fs::read(&job.outputs.png).unwrap(),
        std::fs::read(expected).unwrap()
    );
}

#[test]
fn an_open_device_renders_the_same_bytes_job_after_job() {
    let _guard = gpu::test_lock();
    let open = match gpu::Gpu::open(None) {
        Ok(open) => open,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("no GPU adapter; skipping");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let Some(loaded) = load(&JobState::default()) else {
        return;
    };
    let loaded = loaded.unwrap();
    let dir = Temp::new("open");
    let run = |device: Device, mode: Option<Mode>| {
        let mut job = job(&dir, device, (64, 48), 2);
        if let Some(mode) = mode {
            job.mode = mode;
            job.settings.samples = 1;
            job.outputs.exr = None;
        }
        let result = job.run(&loaded, &JobState::default()).unwrap().unwrap();
        assert!(result.gpu.is_some());
        let exr = job.outputs.exr.map(|p| std::fs::read(p).unwrap());
        (result.image, std::fs::read(&job.outputs.png).unwrap(), exr)
    };
    for mode in [None, Some(Mode::Albedo)] {
        let own = run(Device::Gpu { adapter: None }, mode);
        assert_eq!(run(Device::Open(open.clone()), mode), own);
        assert_eq!(run(Device::Open(open.clone()), mode), own);
    }
}

#[test]
fn a_preview_on_the_cpu_is_refused() {
    let Some(loaded) = load(&JobState::default()) else {
        return;
    };
    let dir = Temp::new("preview-cpu");
    let mut job = job(&dir, Device::Cpu, (64, 48), 1);
    let Mode::Path(path) = job.mode else {
        unreachable!()
    };
    job.mode = Mode::Preview(path);
    let error = job.run(&loaded.unwrap(), &JobState::default()).unwrap_err();
    assert!(error.to_string().contains("only on the GPU"), "{error}");
    assert!(dir.is_empty());
}

#[test]
fn a_cancelled_state_loads_nothing() {
    let state = JobState::default();
    state.cancel();
    if let Some(loaded) = load(&state) {
        assert!(loaded.is_none());
    }
}

#[test]
fn a_job_cancelled_before_it_starts_writes_nothing() {
    let Some(loaded) = load(&JobState::default()) else {
        return;
    };
    let dir = Temp::new("early");
    let state = JobState::default();
    state.cancel();
    let out = job(&dir, Device::Cpu, (64, 48), 2)
        .run(&loaded.unwrap(), &state)
        .unwrap();
    assert!(out.is_none());
    assert!(dir.is_empty());
}

/// What cancelling a running job showed.
struct Cancelled {
    /// Progress right after the cancel.
    at_cancel: u64,
    /// Progress once the job had returned.
    at_end: u64,
    total: u64,
    /// From the cancel to the job's return.
    took: Duration,
}

/// Cancels `job` from this thread once it has made progress.
fn cancel_while_rendering(loaded: &LoadedScene, job: &RenderJob) -> Cancelled {
    let state = JobState::default();
    let (at_cancel, took) = std::thread::scope(|s| {
        let running = s.spawn(|| job.run(loaded, &state));
        while !(state.stage() == Stage::Rendering && state.progress().0 > 0) {
            assert!(!running.is_finished(), "the job ended before any progress");
            std::thread::sleep(Duration::from_millis(5));
        }
        let cancelled = Instant::now();
        state.cancel();
        let at_cancel = state.progress().0;
        assert!(running.join().unwrap().unwrap().is_none());
        (at_cancel, cancelled.elapsed())
    });
    let (at_end, total) = state.progress();
    Cancelled {
        at_cancel,
        at_end,
        total,
        took,
    }
}

#[test]
fn a_cpu_job_cancelled_while_rendering_writes_nothing() {
    let Some(loaded) = load(&JobState::default()) else {
        return;
    };
    let dir = Temp::new("cpu");
    let c = cancel_while_rendering(&loaded.unwrap(), &job(&dir, Device::Cpu, (64, 256), 4000));
    assert!(c.at_end < c.total);
    assert!(c.took < Duration::from_secs(2), "took {:?}", c.took);
    assert!(dir.is_empty());
}

#[test]
fn a_gpu_job_cancelled_while_rendering_writes_nothing() {
    let _guard = gpu::test_lock();
    match gpu::Gpu::open(None) {
        Ok(_) => {}
        Err(e) if e.contains("no graphics card") => {
            eprintln!("no GPU adapter; skipping");
            return;
        }
        Err(e) => panic!("{e}"),
    }
    let Some(loaded) = load(&JobState::default()) else {
        return;
    };
    let dir = Temp::new("gpu");
    let device = Device::Gpu { adapter: None };
    let c = cancel_while_rendering(&loaded.unwrap(), &job(&dir, device, (64, 64), 1_000_000));
    // At most the batch in flight still ends. A batch has at most twice the samples of the one
    // before it, so it cannot more than triple the progress; further batches would.
    assert!(
        c.at_end <= 3 * c.at_cancel,
        "{} then {}",
        c.at_cancel,
        c.at_end
    );
    // Only against a hang: closing the device is the driver's work, which takes seconds when
    // other programs keep every processor thread busy.
    assert!(c.took < Duration::from_secs(30), "took {:?}", c.took);
    assert!(dir.is_empty());
}
