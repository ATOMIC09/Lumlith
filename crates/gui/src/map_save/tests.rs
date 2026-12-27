//! The sizes, and the job on the synthetic world (needs `LUMLITH_PACKS` and a graphics device).

use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use project::Folders;
use world::Dimension;

use super::*;
use crate::light::Light;
use crate::map_saving::MapSaving;
use crate::map_worker::load_packs;

/// How long a job on the synthetic world may take.
const LIMIT: Duration = Duration::from_secs(120);

/// Each size as blocks per pixel, pixels per block and pixels.
fn scales(sizes: &[Size]) -> Vec<(usize, usize, [u32; 2])> {
    sizes
        .iter()
        .map(|s| {
            let l = s.level;
            (l.blocks_per_pixel(), l.pixels_per_block(), s.pixels)
        })
        .collect()
}

#[test]
fn the_whole_dimension_is_offered_at_the_three_sharpest_scales_that_fit() {
    assert_eq!(
        scales(&whole([-256, -256, 256, 256])),
        [
            (1, 16, [8192, 8192]),
            (1, 4, [2048, 2048]),
            (1, 1, [512, 512])
        ]
    );
    assert_eq!(
        scales(&whole([-1000, -2000, 1000, 1000])),
        [
            (1, 4, [8000, 12000]),
            (1, 1, [2000, 3000]),
            (2, 1, [1000, 1500])
        ]
    );
    // Rounded up, as the job does.
    assert_eq!(
        scales(&whole([-6944, -9904, 6928, 9888])),
        [
            (1, 1, [13872, 19792]),
            (2, 1, [6936, 9896]),
            (4, 1, [3468, 4948])
        ]
    );
    // Only two fit, then none.
    assert_eq!(
        scales(&whole([-50_000, -50_000, 50_000, 50_000])),
        [(8, 1, [12_500, 12_500]), (16, 1, [6250, 6250])]
    );
    assert_eq!(
        whole([-30_000_000, -30_000_000, 30_000_000, 30_000_000]),
        []
    );
    assert_eq!(whole([i32::MIN, i32::MIN, i32::MAX, i32::MAX]), []);
    assert_eq!(whole([0; 4]), []);
    // Exactly the limit fits.
    assert_eq!(whole([0, 0, 1250, 1250])[0].pixels, [20_000, 20_000]);
    assert_eq!(whole([0, 0, 1251, 1250])[0].level.pixels_per_block(), 4);
}

#[test]
fn the_part_in_view_is_offered_sharper_than_the_screen() {
    let level = |n, p| MapLevel::new(n, p).unwrap();
    let area = [-500, -300, 500, 300];
    assert_eq!(
        scales(&in_view(area, level(4, 1))),
        [(1, 16, [16_000, 9600]), (1, 4, [4000, 2400])]
    );
    assert_eq!(
        scales(&in_view(area, level(1, 2))),
        [(1, 16, [16_000, 9600]), (1, 4, [4000, 2400])]
    );
    assert_eq!(
        scales(&in_view(area, level(1, 4))),
        [(1, 16, [16_000, 9600])]
    );
    assert_eq!(in_view(area, level(1, 16)), []);
    assert_eq!(in_view(area, level(1, 64)), []);
    // The sharpest does not fit.
    let wide = [-4000, -3000, 4000, 3000];
    assert_eq!(
        scales(&in_view(wide, level(8, 1))),
        [(1, 1, [8000, 6000]), (2, 1, [4000, 3000])]
    );
    assert_eq!(scales(&in_view(wide, level(2, 1))), [(1, 1, [8000, 6000])]);
    assert_eq!(in_view([5, 5, 5, 9], level(16, 1)), []);
}

#[test]
fn the_blocks_of_a_view_are_whole_and_within_the_bounds() {
    let level = MapLevel::new(1, 4).unwrap();
    // Pixels -11 to 30 and -6 to 15: blocks in part are taken whole.
    let view = MapView::resting(level, [-11, -6], [41, 21]);
    assert_eq!(view_area(&view, [-64, -64, 64, 64]), [-3, -2, 8, 4]);
    assert_eq!(view_area(&view, [-2, -64, 5, 0]), [-2, -2, 5, 0]);
    let apart = view_area(&view, [160, 160, 320, 320]);
    assert!(apart[0] == apart[2] || apart[1] == apart[3], "{apart:?}");
    assert_eq!(in_view(apart, MapLevel::ONE), []);
}

#[test]
fn scales_are_told_in_words() {
    let labels: Vec<String> = whole([0, 0, 64, 64])
        .iter()
        .chain(&in_view(
            [0, 0, 40_000, 40_000],
            MapLevel::new(16, 1).unwrap(),
        ))
        .map(Size::label)
        .collect();
    assert_eq!(
        labels,
        [
            "16 pixels per block",
            "4 pixels per block",
            "1 pixel per block",
            "1 pixel per 2 blocks",
            "1 pixel per 4 blocks"
        ]
    );
}

#[test]
fn the_share_of_the_stages_rises_to_almost_all() {
    assert_eq!(share_of(Stage::Regions, (0, 0)), 0);
    assert_eq!(share_of(Stage::Regions, (5, 10)), REGIONS_END / 2);
    assert_eq!(share_of(Stage::Regions, (10, 10)), REGIONS_END);
    assert_eq!(share_of(Stage::Drawing, (0, 0)), REGIONS_END);
    assert_eq!(share_of(Stage::Writing, (0, 0)), DRAWING_END);
    assert_eq!(share_of(Stage::Writing, (10, 10)), ALMOST);
}

/// The synthetic world, its packs and a device; `None` where there are no packs or no device.
struct Setup {
    world: Arc<World>,
    packs: SharedPacks,
    gpu: gpu::Gpu,
}

impl Setup {
    fn new() -> Option<Setup> {
        let Some(packs_dir) = std::env::var_os("LUMLITH_PACKS") else {
            eprintln!("LUMLITH_PACKS is not set; skipping");
            return None;
        };
        let Ok(gpu) = gpu::Gpu::open(None) else {
            eprintln!("no graphics device; skipping");
            return None;
        };
        let folders = Folders {
            packs_dir: Some(PathBuf::from(packs_dir)),
            ..Folders::default()
        };
        let world = Arc::new(World {
            open: Arc::new(folders.open_world("synthetic:demo").unwrap()),
            named: String::new(),
            key: PathBuf::new(),
            cache: None,
            own: None,
        });
        let packs = load_packs(folders, egui::Context::default());
        Some(Setup { world, packs, gpu })
    }

    fn request(&self, path: PathBuf) -> Request {
        Request {
            world: Arc::clone(&self.world),
            packs: Arc::clone(&self.packs),
            gpu: self.gpu.clone(),
            what: What::Map {
                of: MapOf {
                    dim: Dimension::Overworld,
                    cut: None,
                    light: Light::default(),
                },
                area: None,
                level: MapLevel::new(1, 4).unwrap(),
            },
            path,
        }
    }
}

fn wait(save: &mut MapSave) -> Saved {
    let until = Instant::now() + LIMIT;
    loop {
        if let Some(saved) = save.done() {
            return saved;
        }
        assert!(Instant::now() < until, "the job did not end");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lumlith-gui-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_picture_is_that_of_the_map_job_and_the_share_rises_to_1() {
    let _guard = gpu::test_lock();
    let Some(setup) = Setup::new() else {
        return;
    };
    let dir = temp("map-save");
    let path = dir.join("a.png");
    let shares = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&shares);
    let mut save = MapSave::watched(
        setup.request(path.clone()),
        egui::Context::default(),
        move |_, share| kept.lock().unwrap().push(share),
    );
    assert_eq!(wait(&mut save), Ok(Some(path.clone())));
    assert_eq!(save.share(), 1.0);
    assert_eq!(save.done(), None);
    let shares = shares.lock().unwrap();
    assert!(shares.len() > 3);
    assert!(shares.iter().all(|&s| s < 1.0));
    assert!(shares.windows(2).all(|w| w[0] <= w[1]), "{shares:?}");

    let packs = setup.packs.wait().as_ref().ok().unwrap();
    let job = MapJob {
        dim: Dimension::Overworld,
        start: project::scan_start(Dimension::Overworld, None),
        area: None,
        blocks_per_pixel: 1,
        pixels_per_block: 4,
        shade: Light::default().shade(MapLevel::new(1, 4).unwrap()),
        biome_colours: false,
        empty: map::Empty::Black,
        column_tints: true,
        tint_colours: packs.tints.colours("plains").unwrap(),
        cache_dir: None,
        threads: None,
        device: Device::Open(setup.gpu.clone()),
    };
    let drawn = job
        .draw(
            &setup.world.open,
            &packs.packs,
            &packs.tints,
            &JobState::default(),
        )
        .unwrap()
        .unwrap();
    let read = image::open(&path).unwrap().into_rgb8();
    assert_eq!(read.dimensions(), (drawn.image.width, drawn.image.height));
    assert!(read.into_raw() == drawn.image.rgb, "the pixels differ");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_cancel_in_any_part_leaves_nothing_and_keeps_an_older_file() {
    let _guard = gpu::test_lock();
    let Some(setup) = Setup::new() else {
        return;
    };
    let dir = temp("map-save-cancel");
    let path = dir.join("a.png");
    std::fs::write(&path, b"older").unwrap();
    // The stage, and how much of it is done before the cancel.
    let parts = [
        (Stage::Regions, 0),
        (Stage::Regions, 1),
        (Stage::Drawing, 0),
        (Stage::Writing, 0),
        (Stage::Writing, 32),
    ];
    for (stage, after) in parts {
        let own: Arc<OnceLock<Arc<AtomicBool>>> = Arc::default();
        let ask = Arc::clone(&own);
        // The listener runs on the job's thread, which may be faster than the line below.
        let mut save = MapSave::watched(
            setup.request(path.clone()),
            egui::Context::default(),
            move |state, _| {
                if state.stage() == stage && state.progress().0 >= after {
                    ask.wait().store(true, Ordering::Relaxed);
                    state.cancel();
                }
            },
        );
        own.set(Arc::clone(&save.cancelled)).unwrap();
        assert_eq!(wait(&mut save), Ok(None), "{stage:?} {after}");
        assert!(save.share() < 1.0);
        assert_eq!(std::fs::read(&path).unwrap(), b"older");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    }
    // Dropped at once, it has ended and left nothing.
    drop(MapSave::start(
        setup.request(path.clone()),
        egui::Context::default(),
    ));
    assert_eq!(std::fs::read(&path).unwrap(), b"older");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_path_without_the_ending_replaces_nothing() {
    let dir = temp("map-save-name");
    std::fs::write(dir.join("a.png"), b"older").unwrap();
    assert_eq!(target(&dir.join("a.PNG")).unwrap(), dir.join("a.PNG"));
    assert_eq!(target(&dir.join("a")).unwrap(), dir.join("a 2.png"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// Saves the whole overworld of the world at `LUMLITH_SAVE_WORLD` and prints the time of each
/// part, and the longest a small step of the window's kind waited on the same device while the
/// picture was drawn. The cache is at `LUMLITH_SAVE_CACHE`, or in `out/`.
#[test]
#[ignore]
fn a_whole_overworld_is_saved_and_timed() {
    let _guard = gpu::test_lock();
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out/v8/map");
    let world = var("LUMLITH_SAVE_WORLD").expect("LUMLITH_SAVE_WORLD");
    let world = world.to_str().unwrap();
    let folders = Folders {
        packs_dir: var("LUMLITH_PACKS"),
        cache_dir: Some(var("LUMLITH_SAVE_CACHE").unwrap_or_else(|| out.join("cache"))),
        ..Folders::default()
    };
    let gpu = gpu::Gpu::open(None).unwrap();
    let window = gpu.clone();
    let request = Request {
        world: Arc::new(World {
            open: Arc::new(folders.open_world(world).unwrap()),
            named: String::new(),
            key: PathBuf::new(),
            cache: folders.map_cache(world),
            own: None,
        }),
        packs: load_packs(folders.clone(), egui::Context::default()),
        gpu,
        what: What::Map {
            of: MapOf {
                dim: Dimension::Overworld,
                cut: None,
                light: Light::default(),
            },
            area: None,
            level: MapLevel::ONE,
        },
        path: out.join("job.png"),
    };
    // The packs are not part of the job's time: the window has them.
    let _ = request.packs.wait();
    let started = Instant::now();
    // When each stage was first and last heard of.
    let stages = Arc::new(Mutex::new(Vec::<(Stage, f32, f32, f32)>::new()));
    let kept = Arc::clone(&stages);
    let mut save = MapSave::watched(request, egui::Context::default(), move |state, share| {
        let now = started.elapsed().as_secs_f32();
        let mut stages = kept.lock().unwrap();
        match stages.last_mut() {
            Some(last) if last.0 == state.stage() => (last.2, last.3) = (now, share),
            _ => stages.push((state.stage(), now, now, share)),
        }
    });
    let (mut longest, mut steps) = (Duration::ZERO, 0);
    let saved = loop {
        if let Some(saved) = save.done() {
            break saved;
        }
        // As a frame does: a submission, done only after all that was submitted before it.
        let drawing = || {
            let stages = stages.lock().unwrap();
            stages.last().is_some_and(|s| s.0 == Stage::Drawing)
        };
        let during = drawing();
        let done = Arc::new(AtomicBool::new(false));
        let told = Arc::clone(&done);
        let begun = Instant::now();
        window.queue.submit([]);
        window
            .queue
            .on_submitted_work_done(move || told.store(true, Ordering::Release));
        while !done.load(Ordering::Acquire) {
            window.device.poll(eframe::wgpu::PollType::Poll).unwrap();
            std::thread::sleep(Duration::from_millis(1));
        }
        if during || drawing() {
            (longest, steps) = (longest.max(begun.elapsed()), steps + 1);
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    let ended = started.elapsed().as_secs_f32();
    saved.unwrap().unwrap();
    for (stage, first, last, share) in stages.lock().unwrap().iter() {
        println!("{stage:?}: from {first:.2} s to {last:.2} s, share {share:.3}");
    }
    println!("done after {ended:.2} s");
    println!("while drawing: {steps} steps, the longest {longest:.1?}");
}

/// A job that waits for packs that never come, which needs no packs of the game.
#[test]
fn a_job_outlives_its_world_and_ends_with_the_program() {
    let _guard = gpu::test_lock();
    let Ok(gpu) = gpu::Gpu::open(None) else {
        eprintln!("no graphics device; skipping");
        return;
    };
    let world = Arc::new(World {
        open: Arc::new(Folders::default().open_world("synthetic:demo").unwrap()),
        named: String::new(),
        key: PathBuf::new(),
        cache: None,
        own: None,
    });
    let dir = temp("map-saving");
    let ctx = egui::Context::default();
    let mut saving = MapSaving::default();
    let write = saving.write(Request {
        world: Arc::clone(&world),
        packs: SharedPacks::default(),
        gpu,
        what: What::Map {
            of: MapOf {
                dim: Dimension::Overworld,
                cut: None,
                light: Light::default(),
            },
            area: None,
            level: MapLevel::ONE,
        },
        path: PathBuf::new(),
    });
    saving.poll(&ctx);
    assert!(!saving.busy(), "nothing starts before a place is chosen");
    write(dir.join("a.png"));
    saving.poll(&ctx);
    assert!(saving.running());
    // The world is left: its screen lets go of it, and the job has its own hold.
    saving.forget_note();
    drop(world);
    saving.poll(&ctx);
    assert!(saving.running());
    // The program ends.
    saving.end();
    assert!(!saving.busy());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_stopped_job_ends_without_a_note_and_a_saved_one_tells_its_file() {
    let _guard = gpu::test_lock();
    let Some(setup) = Setup::new() else {
        return;
    };
    let dir = temp("map-saving-note");
    let path = dir.join("a.png");
    let ctx = egui::Context::default();
    let mut saving = MapSaving::default();
    for stop in [true, false] {
        saving.write(setup.request(PathBuf::new()))(path.clone());
        saving.poll(&ctx);
        if stop {
            saving.stop();
            assert!(!saving.running() && saving.busy());
        }
        let until = Instant::now() + LIMIT;
        while saving.busy() {
            assert!(Instant::now() < until, "the job did not end");
            std::thread::sleep(Duration::from_millis(1));
            saving.poll(&ctx);
        }
        let told = (!stop).then(|| Ok(path.clone()));
        assert_eq!(saving.take_fresh(), told.as_ref());
        assert_eq!(saving.take_fresh(), None);
        assert_eq!(saving.note(), told.as_ref());
        assert_eq!(path.exists(), !stop);
    }
    std::fs::remove_dir_all(dir).unwrap();
}
