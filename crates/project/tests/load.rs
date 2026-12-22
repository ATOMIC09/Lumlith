//! Progress and cancel of loading a town (needs `CHUNKRAY_DATA` and `CHUNKRAY_PACKS`).

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use project::{Folders, JobState, LoadedScene};
use scene::RenderBox;
use world::Dimension;

#[test]
fn loading_a_town_counts_and_can_be_cancelled() {
    let (Some(data), Some(packs)) = (
        std::env::var_os("CHUNKRAY_DATA"),
        std::env::var_os("CHUNKRAY_PACKS"),
    ) else {
        eprintln!("CHUNKRAY_DATA or CHUNKRAY_PACKS is not set; skipping");
        return;
    };
    let folders = Folders {
        packs_dir: Some(PathBuf::from(packs)),
        ..Folders::default()
    };
    let packs = folders.open_packs().unwrap();
    let biome_tints = packs.load_tints().unwrap();
    let colours = biome_tints.colours("plains").unwrap();
    let town = PathBuf::from(data).join("big-town");
    let opened = folders.open_world(town.to_str().unwrap()).unwrap();
    let bbox = RenderBox::new(Dimension::Overworld, [-156, -64, -136], [356, 320, 376]).unwrap();
    let load = |state: &JobState| {
        LoadedScene::load(&opened, &packs, &biome_tints, colours, true, bbox, state)
            .unwrap()
            .is_some()
    };
    // The first load fills the disk cache, so that the times below compare.
    assert!(load(&JobState::default()));

    let state = JobState::default();
    let mut values = HashSet::new();
    let mut shares = vec![0.0f32];
    let started = Instant::now();
    std::thread::scope(|s| {
        let running = s.spawn(|| load(&state));
        while !running.is_finished() {
            let (done, total) = state.progress();
            assert!(done <= total);
            values.insert((state.stage() as u8, done));
            shares.push(state.share());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(running.join().unwrap());
    });
    let whole = started.elapsed();
    shares.push(state.share());
    let steps: Vec<f32> = shares.windows(2).map(|w| w[1] - w[0]).collect();
    let largest = steps.iter().copied().fold(0.0, f32::max);
    let last = *shares.last().unwrap();
    eprintln!("share ends at {last}, largest step {largest}");
    assert!(steps.iter().all(|&step| step >= 0.0), "the share fell");
    assert!(largest <= 0.15);
    // Just below 1: rendering has not started, and its step is no larger than the others.
    assert!((0.85..1.0).contains(&last));
    eprintln!("load {whole:?}, {} progress values", values.len());
    assert!(values.len() >= 20);

    let limit = Duration::from_millis(if cfg!(debug_assertions) { 1000 } else { 300 });
    let mut whole = whole;
    for part in [0.2, 0.5, 0.8] {
        // Loads differ in length: one that ends before its cancel is tried again, shorter.
        let (took, stage) = (0..5)
            .find_map(|_| {
                let state = JobState::default();
                std::thread::scope(|s| {
                    let running = s.spawn(|| load(&state));
                    std::thread::sleep(whole.mul_f64(part));
                    if running.is_finished() {
                        whole = whole.mul_f64(0.9);
                        return None;
                    }
                    let cancelled = Instant::now();
                    state.cancel();
                    // It may still end by itself in the last moment.
                    if running.join().unwrap() {
                        whole = whole.mul_f64(0.9);
                        return None;
                    }
                    Some((cancelled.elapsed(), state.stage()))
                })
            })
            .expect("a load that is still running at its cancel");
        eprintln!("cancel at {part}: {took:?} in stage {stage:?}");
        assert!(took < limit, "cancel at {part} took {took:?}");
    }
}
