//! Render jobs on a small synthetic world box (needs `CHUNKRAY_PACKS`).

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
        let dir = std::env::temp_dir().join(format!("chunkray-job-{tag}-{}", std::process::id()));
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
    let Some(dir) = std::env::var_os("CHUNKRAY_PACKS") else {
        eprintln!("CHUNKRAY_PACKS is not set; skipping");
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
        }),
        device,
        aimed: true,
        outputs: Outputs {
            png: dir.0.join("img.png"),
            depth: PngDepth::Eight,
            exr: Some(dir.0.join("img.exr")),
        },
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

/// Cancels `job` from this thread once it has made progress.
fn cancel_while_rendering(loaded: &LoadedScene, job: &RenderJob) {
    let state = JobState::default();
    std::thread::scope(|s| {
        let running = s.spawn(|| job.run(loaded, &state));
        while !(state.stage() == Stage::Rendering && state.progress().0 > 0) {
            assert!(!running.is_finished(), "the job ended before any progress");
            std::thread::sleep(Duration::from_millis(5));
        }
        let cancelled = Instant::now();
        state.cancel();
        assert!(running.join().unwrap().unwrap().is_none());
        assert!(cancelled.elapsed() < Duration::from_secs(2));
    });
}

#[test]
fn a_cpu_job_cancelled_while_rendering_writes_nothing() {
    let Some(loaded) = load(&JobState::default()) else {
        return;
    };
    let dir = Temp::new("cpu");
    cancel_while_rendering(&loaded.unwrap(), &job(&dir, Device::Cpu, (64, 256), 4000));
    assert!(dir.is_empty());
}

#[test]
fn a_gpu_job_cancelled_while_rendering_writes_nothing() {
    let _guard = gpu::test_lock();
    match gpu::Gpu::open(None) {
        Ok(_) => {}
        Err(e) if e.contains("no GPU adapter") => {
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
    cancel_while_rendering(&loaded.unwrap(), &job(&dir, device, (64, 64), 1_000_000));
    assert!(dir.is_empty());
}
