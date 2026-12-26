//! The worker on the synthetic world (needs `LUMLITH_PACKS` and a graphics device).

use std::path::PathBuf;
use std::sync::mpsc::RecvTimeoutError;

use map::MapLevel;
use project::Folders;

use super::*;

/// How long a message may take.
const LIMIT: Duration = Duration::from_secs(60);

fn want(cut: Option<i32>, tiles: &[TileKey], dragging: bool) -> Want {
    Want {
        of: MapOf {
            dim: Dimension::Overworld,
            cut,
            light: Light::default(),
        },
        tiles: tiles.to_vec(),
        dragging,
        keep: Some(tiles.to_vec()),
        light_keep: None,
    }
}

#[test]
fn one_maker_serves_two_heights_and_sleeps_between_them() {
    let _guard = gpu::test_lock();
    let Some(packs_dir) = std::env::var_os("LUMLITH_PACKS") else {
        eprintln!("LUMLITH_PACKS is not set; skipping");
        return;
    };
    let Ok(device) = gpu::Gpu::open(None) else {
        eprintln!("no graphics device; skipping");
        return;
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
    let ctx = egui::Context::default();
    let packs = load_packs(folders, ctx.clone());
    let (worker, messages) = MapWorker::start(world, packs, device, ctx);
    let level = MapLevel::ONE;
    let tiles = [(-1, -1), (0, -1), (-1, 0), (0, 0)].map(|(x, z)| TileKey { level, x, z });

    let mut seen = 0;
    // Takes messages until one of the height shows every tile and `enough` holds.
    let until = |cut: Option<i32>, enough: fn(usize, usize) -> bool, seen: &mut u64| loop {
        let Message::Step {
            of,
            tiles,
            undrawn,
            missing,
            runs_lacking,
            tops,
            ..
        } = messages.recv_timeout(LIMIT).unwrap()
        else {
            panic!("the worker failed");
        };
        *seen += 1;
        if of.cut == cut && undrawn == 0 && enough(missing, runs_lacking) {
            return (tiles, tops);
        }
    };

    worker.want(want(None, &tiles, false), seen);
    until(None, |missing, lacking| missing + lacking == 0, &mut seen);
    // While dragging nothing is read from the world: only the runs kept can paint these.
    for cut in [63, 62] {
        worker.want(want(Some(cut), &tiles, true), seen);
        let (got, tops) = until(Some(cut), |_, _| true, &mut seen);
        assert!(got.iter().all(|t| t.2 && !matches!(t.1, Tile::Waiting)));
        assert!(tops.is_empty());
    }
    // With nothing more to do it is silent.
    let mut more = 0;
    loop {
        match messages.recv_timeout(Duration::from_millis(500)) {
            Ok(_) => more += 1,
            Err(e) => {
                assert_eq!(e, RecvTimeoutError::Timeout);
                break;
            }
        }
        assert!(more < 20, "the worker does not sleep");
    }
    // After the release the heights of the regions are told.
    worker.want(want(Some(62), &tiles, false), seen);
    let told = std::iter::from_fn(|| messages.recv_timeout(Duration::from_secs(5)).ok())
        .any(|m| matches!(m, Message::Step { tops, .. } if !tops.is_empty()));
    assert!(told);
    // Asked again for what is finished and told, it still says when it has nothing more to do:
    // a wait for heights has an end.
    worker.want(want(Some(62), &tiles, false), seen);
    let asked = worker.asked();
    let answered = std::iter::from_fn(|| messages.recv_timeout(Duration::from_secs(5)).ok())
        .any(|m| matches!(m, Message::Step { answered, .. } if answered == Some(asked)));
    assert!(answered);
    worker.stop();
    worker.join();
}

/// The worker answers a question for a name between its steps, under the cut asked for.
#[test]
fn names_the_top_block_shown() {
    let _guard = gpu::test_lock();
    let Some(packs_dir) = std::env::var_os("LUMLITH_PACKS") else {
        eprintln!("LUMLITH_PACKS is not set; skipping");
        return;
    };
    let Ok(device) = gpu::Gpu::open(None) else {
        eprintln!("no graphics device; skipping");
        return;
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
    let ctx = egui::Context::default();
    let packs = load_packs(folders, ctx.clone());
    let (worker, messages) = MapWorker::start(world, packs, device, ctx);
    let tile = TileKey {
        level: MapLevel::ONE,
        x: 0,
        z: 0,
    };
    let name = |cut: Option<i32>| {
        worker.want(want(cut, &[tile], false), 0);
        let ask = NameAsk {
            dim: Dimension::Overworld,
            cut,
            at: [8, 8],
        };
        // Until the region is at hand the answer is empty.
        let started = std::time::Instant::now();
        loop {
            assert!(started.elapsed() < LIMIT, "no name at {cut:?}");
            std::thread::sleep(Duration::from_millis(10));
            worker.ask_name(ask);
            if let Message::Name { ask: of, named } = messages.recv_timeout(LIMIT).unwrap() {
                assert_eq!(of, ask);
                if let Some(named) = named {
                    return named.block;
                }
            }
        }
    };
    let top = name(None);
    // The lowest block of the column, far under the ground.
    let low = name(Some(-60));
    assert_ne!(top, low, "{top} / {low}");
}
