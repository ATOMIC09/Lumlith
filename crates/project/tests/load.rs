//! Progress and cancel of loading a town (needs `CHUNKRAY_DATA` and `CHUNKRAY_PACKS`).

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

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

    // The state is noted at every report, on the thread that loads, so that a step is what one
    // piece of work is worth and not what another thread got to see.
    let seen = Arc::new(Mutex::new((vec![0.0f32], HashSet::new())));
    let noted = Arc::clone(&seen);
    let state = JobState::listened(Arc::default(), move |state| {
        // Read under the lock: reports of several threads stay in order.
        let mut seen = noted.lock().unwrap();
        let (done, total) = state.progress();
        seen.0.push(state.share());
        seen.1.insert((state.stage() as u8, done.min(total)));
    });
    let started = Instant::now();
    assert!(load(&state));
    let whole = started.elapsed();
    let (mut shares, values) = std::mem::take(&mut *seen.lock().unwrap());
    // The end of the load is not reported.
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

    // A cancel is to end the load in a fraction of its own length. The best of three counts, as
    // the system may hold any one of them up.
    let limit = whole / 4;
    let mut length = whole;
    for part in [0.2, 0.5, 0.8] {
        // Loads differ in length: one that ends before its cancel is tried again, shorter.
        let (took, stage) = (0..10)
            .filter_map(|_| {
                let state = JobState::default();
                std::thread::scope(|s| {
                    let running = s.spawn(|| load(&state));
                    std::thread::sleep(length.mul_f64(part));
                    if running.is_finished() {
                        length = length.mul_f64(0.9);
                        return None;
                    }
                    let cancelled = Instant::now();
                    state.cancel();
                    // It may still end by itself in the last moment.
                    if running.join().unwrap() {
                        length = length.mul_f64(0.9);
                        return None;
                    }
                    Some((cancelled.elapsed(), state.stage()))
                })
            })
            .take(3)
            .min_by_key(|&(took, _)| took)
            .expect("a load that is still running at its cancel");
        eprintln!("cancel at {part}: {took:?} in stage {stage:?}, limit {limit:?}");
        assert!(
            took < limit,
            "cancel at {part} took {took:?}, limit {limit:?}"
        );
    }
}
