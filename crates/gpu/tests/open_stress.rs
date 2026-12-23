//! Opens and drops the card many times in one process, each time on a new thread as the test
//! harness does. Run with:
//! `CHUNKRAY_STRESS_OPENS=200 cargo test -p gpu --test open_stress -- --ignored --nocapture`

use std::time::Instant;

/// Opens the card, on every third go with a small job, and drops it. `None` without a card.
fn open_once(go: usize) -> Option<f64> {
    let start = Instant::now();
    let gpu = match gpu::Gpu::open(None) {
        Ok(gpu) => gpu,
        Err(e) if e.contains("no GPU adapter") => return None,
        Err(e) => panic!("{e}"),
    };
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    if go.is_multiple_of(3) {
        gpu::smoke_on(&gpu, 64, 64).unwrap();
    }
    Some(ms)
}

#[test]
#[ignore = "a long stress test; see the top of the file"]
fn opens_and_drops() {
    let count: usize = std::env::var("CHUNKRAY_STRESS_OPENS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100);
    let start = Instant::now();
    for go in 0..count {
        // Every fifth go opens two at a time.
        let beside = if go % 5 == 4 { 2 } else { 1 };
        let threads: Vec<_> = (0..beside)
            .map(|i| std::thread::spawn(move || open_once(go + i)))
            .collect();
        for thread in threads {
            let Some(ms) = thread.join().unwrap() else {
                eprintln!("skipped: no GPU adapter");
                return;
            };
            if go < 2 {
                println!("open {}: {ms:.0} ms", go + 1);
            }
        }
    }
    println!(
        "{count} goes in {:.1} s, {:.0} ms each",
        start.elapsed().as_secs_f64(),
        start.elapsed().as_secs_f64() * 1000.0 / count as f64
    );
}
