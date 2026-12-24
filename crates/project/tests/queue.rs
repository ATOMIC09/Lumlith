//! The render queue against render jobs of the same scenes (needs `LUMLITH_PACKS` and a GPU, and
//! `LUMLITH_DATA` for the test world).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use bedrock::tints::BiomeTints;
use project::{
    Device, Error, Folders, JobState, LoadedScene, OpenWorld, Outputs, Packs, QueueHost, RenderId,
    RenderJob, RenderOrder, RenderQueue, RenderRow, RenderState, SceneBox, SceneFile, SceneMode,
};
use world::Dimension;

/// A temporary folder, removed when dropped.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("lumlith-queue-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// How often the host was told of a change.
#[derive(Default)]
struct Changes {
    count: Mutex<u64>,
    signal: Condvar,
}

struct Host {
    folders: Folders,
    packs: Arc<Packs>,
    tints: Arc<BiomeTints>,
    changes: Arc<Changes>,
}

impl QueueHost for Host {
    fn open_world(&self, world: &str) -> Result<Arc<OpenWorld>, Error> {
        assert!(world != "panic", "asked to panic");
        self.folders.open_world(world).map(Arc::new)
    }

    fn packs(&self) -> Result<(Arc<Packs>, Arc<BiomeTints>), Error> {
        Ok((Arc::clone(&self.packs), Arc::clone(&self.tints)))
    }

    fn changed(&self) {
        *self.changes.count.lock().unwrap() += 1;
        self.changes.signal.notify_all();
    }
}

/// A queue with what a test compares it with.
struct Setup {
    queue: RenderQueue,
    changes: Arc<Changes>,
    folders: Folders,
    packs: Arc<Packs>,
    tints: Arc<BiomeTints>,
    device: gpu::Gpu,
}

fn setup() -> Option<Setup> {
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
    let packs = Arc::new(folders.open_packs().unwrap());
    let tints = Arc::new(packs.load_tints().unwrap());
    let changes = Arc::new(Changes::default());
    let host = Host {
        folders: folders.clone(),
        packs: Arc::clone(&packs),
        tints: Arc::clone(&tints),
        changes: Arc::clone(&changes),
    };
    Some(Setup {
        queue: RenderQueue::start(host, device.clone()),
        changes,
        folders,
        packs,
        tints,
        device,
    })
}

impl Setup {
    /// Sleeps until the rows are as `wanted`, and returns them.
    fn wait(&self, wanted: impl Fn(&[RenderRow]) -> bool) -> Vec<RenderRow> {
        let limit = Instant::now() + Duration::from_secs(120);
        let mut count = self.changes.count.lock().unwrap();
        loop {
            let seen = *count;
            drop(count);
            let rows = self.queue.rows();
            if wanted(&rows) {
                return rows;
            }
            count = self.changes.count.lock().unwrap();
            while *count == seen {
                let left = limit.saturating_duration_since(Instant::now());
                assert!(!left.is_zero(), "waited too long: {rows:?}");
                count = self.changes.signal.wait_timeout(count, left).unwrap().0;
            }
        }
    }

    /// Waits until every render has ended.
    fn finish(&self) -> Vec<RenderRow> {
        self.wait(|rows| {
            rows.iter()
                .all(|r| matches!(r.state, RenderState::Done { .. } | RenderState::Failed(_)))
        })
    }

    /// Waits until `id` has samples.
    fn wait_rendering(&self, id: RenderId) {
        self.wait(|rows| {
            let state = &row(rows, id).state;
            assert!(!matches!(state, RenderState::Failed(_)), "{state:?}");
            matches!(state, RenderState::Rendering { done, .. } if *done > 0)
        });
    }

    fn add(&self, folder: &Path, stem: &str, scene: SceneFile) -> RenderId {
        self.queue.add(RenderOrder {
            scene,
            name: stem.to_string(),
            folder: folder.to_path_buf(),
            stem: stem.to_string(),
            scene_file: true,
            remove_noise: true,
            picture: None,
            world: None,
        })
    }
}

fn row(rows: &[RenderRow], id: RenderId) -> &RenderRow {
    rows.iter().find(|r| r.id == id).expect("the row is there")
}

fn ids(rows: &[RenderRow]) -> Vec<RenderId> {
    rows.iter().map(|r| r.id).collect()
}

fn failure(rows: &[RenderRow], id: RenderId) -> &str {
    match &row(rows, id).state {
        RenderState::Failed(text) => text,
        state => panic!("not failed: {state:?}"),
    }
}

fn scene(samples: u32) -> SceneFile {
    let bounds = SceneBox {
        min: [-16, 0, -16],
        max: [16, 128, 16],
    };
    let mut scene = SceneFile::for_box("synthetic:demo".into(), Dimension::Overworld, bounds);
    (scene.image.width, scene.image.height) = (320, 180);
    scene.render.samples = samples;
    scene
}

/// A render that does not end by itself.
fn endless() -> SceneFile {
    scene(1_000_000)
}

/// The PNG a render job on the same device writes, as `render --scene --gpu` does.
fn job_png(setup: &Setup, scene: &SceneFile, dir: &Temp) -> Vec<u8> {
    let state = JobState::default();
    let opened = setup.folders.open_world(&scene.world).unwrap();
    let colours = setup.tints.colours("plains").unwrap();
    let bbox = scene.render_box().unwrap();
    let loaded = LoadedScene::load(
        &opened,
        &setup.packs,
        &setup.tints,
        colours,
        true,
        bbox,
        &state,
    )
    .unwrap()
    .unwrap();
    let png = dir.0.join("job.png");
    let job = RenderJob {
        camera: scene.camera(),
        settings: scene.settings(None),
        mode: scene.mode(),
        device: Device::Open(setup.device.clone()),
        aimed: scene.render.aimed_rays,
        clean: true,
        outputs: Outputs {
            png: png.clone(),
            depth: scene.png_depth(),
            exr: None,
        },
        pace: Default::default(),
    };
    job.run(&loaded, &state).unwrap().unwrap();
    std::fs::read(png).unwrap()
}

/// Queues the scenes and compares their files with the jobs'.
fn check_files(setup: &Setup, scenes: &[SceneFile], tag: &str) {
    let dir = Temp::new(tag);
    let jobs = Temp::new(&format!("{tag}-jobs"));
    // A folder that is not there yet.
    let folder = dir.0.join("new");
    let added: Vec<RenderId> = (0..scenes.len())
        .map(|i| setup.add(&folder, &format!("r{i}"), scenes[i].clone()))
        .collect();
    let rows = setup.finish();
    for (i, (id, scene)) in added.iter().zip(scenes).enumerate() {
        let row = row(&rows, *id);
        let RenderState::Done {
            png,
            longest_gpu_ms,
            ..
        } = &row.state
        else {
            panic!("{:?}", row.state);
        };
        assert_eq!(*png, folder.join(format!("r{i}.png")));
        assert_eq!(
            std::fs::read(png).unwrap(),
            job_png(setup, scene, &jobs),
            "scene {i}"
        );
        assert_eq!(
            SceneFile::load(&folder.join(format!("r{i}.json"))).unwrap(),
            *scene
        );
        let picture = row.picture.as_ref().unwrap();
        assert!(picture.width <= 224 && picture.height <= 126);
        assert_eq!(
            picture.rgba.len(),
            (picture.width * picture.height * 4) as usize
        );
        assert_eq!(
            longest_gpu_ms.is_some(),
            scene.render.mode == SceneMode::Path
        );
        println!("scene {i}: longest GPU wait {longest_gpu_ms:?} ms");
    }
    assert_eq!(
        std::fs::read_dir(&folder).unwrap().count(),
        2 * scenes.len()
    );
}

#[test]
fn queued_scenes_give_the_files_of_the_jobs() {
    let _guard = gpu::test_lock();
    let Some(setup) = setup() else {
        return;
    };
    let mut deep = scene(8);
    deep.image.bits = 16;
    deep.camera.yaw += 20.0;
    let mut flat = scene(1);
    flat.render.mode = SceneMode::Albedo;
    let mut bright = scene(8);
    bright.render.exposure = 1.5;
    check_files(&setup, &[scene(64), deep, flat, bright], "files");
    assert!(!setup.queue.busy());
}

#[test]
fn a_queued_test_world_gives_the_files_of_the_jobs() {
    let _guard = gpu::test_lock();
    let Some(data) = std::env::var_os("LUMLITH_DATA") else {
        eprintln!("LUMLITH_DATA is not set; skipping");
        return;
    };
    let Some(setup) = setup() else {
        return;
    };
    let world = PathBuf::from(data).join("4-chunks");
    let world = world.to_str().unwrap();
    let all = setup
        .folders
        .open_world(world)
        .unwrap()
        .source()
        .bounds(Dimension::Overworld)
        .unwrap()
        .unwrap();
    let bounds = SceneBox {
        min: [all.min.x * 16, all.min_y, all.min.z * 16],
        max: [(all.max.x + 1) * 16, all.max_y, (all.max.z + 1) * 16],
    };
    let mut view = SceneFile::for_box(world.into(), Dimension::Overworld, bounds);
    (view.image.width, view.image.height) = (320, 180);
    view.render.samples = 16;
    check_files(&setup, &[view], "world");
}

#[test]
fn a_render_reads_the_world_it_was_added_with() {
    let _guard = gpu::test_lock();
    let Some(setup) = setup() else {
        return;
    };
    let dir = Temp::new("kept-world");
    let held = Arc::new(setup.folders.open_world("synthetic:demo").unwrap());
    let mut view = scene(4);
    // The host would fail for this name: only the held world can serve.
    view.world = "panic".to_string();
    let order = |stem: &str, scene: SceneFile| RenderOrder {
        scene,
        name: stem.to_string(),
        folder: dir.0.clone(),
        stem: stem.to_string(),
        scene_file: true,
        remove_noise: true,
        picture: None,
        world: Some(Arc::clone(&held)),
    };
    let first = setup.queue.add(order("a", view.clone()));
    let waiting = setup.queue.add(order("b", view));
    let kept = Arc::downgrade(&held);
    drop(held);
    assert!(kept.upgrade().is_some(), "the waiting render keeps it");
    let rows = setup.finish();
    for id in [first, waiting] {
        let state = &row(&rows, id).state;
        assert!(matches!(state, RenderState::Done { .. }), "{state:?}");
    }
    // A row is done a moment before the queue's thread lets go of the world.
    let until = Instant::now() + Duration::from_secs(10);
    while kept.upgrade().is_some() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(kept.upgrade().is_none(), "a finished render lets go");
}

#[test]
fn switching_between_in_use_and_not_keeps_the_bytes() {
    let _guard = gpu::test_lock();
    let Some(setup) = setup() else {
        return;
    };
    let dir = Temp::new("switch");
    let jobs = Temp::new("switch-jobs");
    let view = scene(3000);
    let id = setup.add(&dir.0, "switched", view.clone());
    // Every change of the row switches, which is after most batches.
    let switches = std::cell::Cell::new(0u32);
    let rows = setup.wait(|rows| {
        let state = &row(rows, id).state;
        if let RenderState::Rendering { .. } = state {
            switches.set(switches.get() + 1);
            setup.queue.set_in_use(switches.get() % 2 == 1);
        }
        matches!(state, RenderState::Done { .. } | RenderState::Failed(_))
    });
    println!("switched {} times", switches.get());
    assert!(switches.get() >= 4, "{}", switches.get());
    let RenderState::Done { png, .. } = &row(&rows, id).state else {
        panic!("{:?}", row(&rows, id).state);
    };
    assert_eq!(std::fs::read(png).unwrap(), job_png(&setup, &view, &jobs));
}

#[test]
fn cancelling_stops_the_running_one_and_removes_waiting_ones() {
    let _guard = gpu::test_lock();
    let Some(setup) = setup() else {
        return;
    };
    let dir = Temp::new("cancel");
    let first = setup.add(&dir.0, "first", endless());
    let second = setup.add(&dir.0, "second", endless());
    let third = setup.add(&dir.0, "third", scene(1));
    setup.wait_rendering(first);
    assert!(setup.queue.busy());
    setup.queue.cancel(third);
    assert_eq!(ids(&setup.queue.rows()), [first, second]);

    setup.queue.cancel(first);
    assert_eq!(ids(&setup.queue.rows()), [second]);
    setup.wait_rendering(second);

    let started = Instant::now();
    setup.queue.cancel(second);
    // The row is gone at once; the thread is free a moment later.
    assert!(setup.queue.rows().is_empty());
    setup.wait(|_| !setup.queue.busy());
    let took = started.elapsed();
    println!("cancel to idle: {took:?}");
    assert!(took < Duration::from_secs(1), "{took:?}");
    assert!(dir.names().is_empty(), "{:?}", dir.names());

    // A done row goes away and its files stay.
    let done = setup.add(&dir.0, "kept", scene(1));
    setup.finish();
    setup.queue.cancel(done);
    assert!(setup.queue.rows().is_empty());
    assert_eq!(dir.names(), ["kept.json", "kept.png"]);
}

#[test]
fn waiting_ones_change_places_and_finished_ones_are_newest_first() {
    let _guard = gpu::test_lock();
    let Some(setup) = setup() else {
        return;
    };
    let dir = Temp::new("order");
    let running = setup.add(&dir.0, "running", endless());
    setup.wait_rendering(running);
    let [a, b, c] = ["a", "b", "c"].map(|stem| setup.add(&dir.0, stem, scene(1)));
    let order = || ids(&setup.queue.rows());
    assert_eq!(order(), [running, a, b, c]);
    setup.queue.move_up(c);
    assert_eq!(order(), [running, a, c, b]);
    setup.queue.move_down(a);
    assert_eq!(order(), [running, c, a, b]);
    // The first cannot go up, the last cannot go down, and the running one does not move.
    setup.queue.move_up(c);
    setup.queue.move_down(b);
    setup.queue.move_down(running);
    assert_eq!(order(), [running, c, a, b]);
    let rows = setup.queue.rows();
    assert_eq!(row(&rows, a).state, RenderState::Waiting);
    assert_eq!(row(&rows, a).size, [320, 180]);
    assert_eq!(row(&rows, running).samples, 1_000_000);

    setup.queue.cancel(running);
    setup.finish();
    assert_eq!(order(), [b, a, c]);
}

#[test]
fn a_failed_render_says_why_and_the_next_one_runs() {
    let _guard = gpu::test_lock();
    let Some(setup) = setup() else {
        return;
    };
    let dir = Temp::new("fail");
    let mut gone = scene(1);
    gone.world = dir.0.join("no-such-world").to_str().unwrap().to_string();
    let mut panics = scene(1);
    panics.world = "panic".to_string();
    let mut large = scene(1);
    (large.image.width, large.image.height) = (20_000, 20_000);
    let file = dir.0.join("file");
    std::fs::write(&file, b"x").unwrap();

    let gone = setup.add(&dir.0, "gone", gone);
    let below = setup.add(&file.join("sub"), "below", scene(1));
    let panics = setup.add(&dir.0, "panics", panics);
    let large = setup.add(&dir.0, "large", large);
    let good = setup.add(&dir.0, "good", scene(1));
    let rows = setup.finish();
    assert!(failure(&rows, gone).contains("put the world back"));
    assert!(failure(&rows, below).contains("choose another folder"));
    assert!(failure(&rows, panics).contains("asked to panic"));
    assert!(failure(&rows, large).contains("make it smaller"));
    assert!(matches!(row(&rows, good).state, RenderState::Done { .. }));
    assert_eq!(dir.names(), ["file", "good.json", "good.png"]);
}

#[test]
fn taken_names_get_a_number() {
    let _guard = gpu::test_lock();
    let Some(setup) = setup() else {
        return;
    };
    let dir = Temp::new("taken");
    // Either name taken is enough.
    std::fs::write(dir.0.join("view.json"), b"old").unwrap();
    std::fs::write(dir.0.join("view 2.png"), b"old").unwrap();
    let first = setup.add(&dir.0, "view", scene(1));
    let second = setup.add(&dir.0, "view", scene(1));
    let rows = setup.finish();
    for (id, name) in [(first, "view 3.png"), (second, "view 4.png")] {
        let RenderState::Done { png, .. } = &row(&rows, id).state else {
            panic!("{:?}", row(&rows, id).state);
        };
        assert_eq!(*png, dir.0.join(name));
    }
    assert_eq!(
        dir.names(),
        [
            "view 2.png",
            "view 3.json",
            "view 3.png",
            "view 4.json",
            "view 4.png",
            "view.json"
        ]
    );
    assert_eq!(std::fs::read(dir.0.join("view.json")).unwrap(), b"old");
    assert_eq!(std::fs::read(dir.0.join("view 2.png")).unwrap(), b"old");

    // The plain ` 2`.
    std::fs::write(dir.0.join("other.png"), b"old").unwrap();
    setup.add(&dir.0, "other", scene(1));
    setup.finish();
    assert!(dir.0.join("other 2.png").is_file() && dir.0.join("other 2.json").is_file());
}

#[test]
fn dropping_the_queue_ends_the_running_render() {
    let _guard = gpu::test_lock();
    let Some(setup) = setup() else {
        return;
    };
    let dir = Temp::new("drop");
    let running = setup.add(&dir.0, "running", endless());
    setup.add(&dir.0, "waiting", scene(1));
    setup.wait_rendering(running);
    let started = Instant::now();
    drop(setup.queue);
    let took = started.elapsed();
    println!("drop: {took:?}");
    assert!(took < Duration::from_secs(1), "{took:?}");
    assert!(dir.names().is_empty(), "{:?}", dir.names());
}
