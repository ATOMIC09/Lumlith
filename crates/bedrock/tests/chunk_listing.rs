//! Lists the chunks of the test worlds when `CHUNKRAY_DATA` is set.

use std::path::PathBuf;

use bedrock::BedrockWorld;
use world::{Dimension, WorldSource};

fn data_dir() -> Option<PathBuf> {
    match std::env::var_os("CHUNKRAY_DATA") {
        Some(dir) => Some(PathBuf::from(dir)),
        None => {
            eprintln!("CHUNKRAY_DATA is not set; skipping");
            None
        }
    }
}

/// Opens a test world, prints one line per dimension and checks the listing.
fn list(dir: &std::path::Path, name: &str) -> BedrockWorld {
    let world = BedrockWorld::open(&dir.join(name)).expect("open world");
    for dim in world.dimensions() {
        let chunks = world.chunks(dim).expect("chunks");
        assert!(
            chunks.windows(2).all(|w| w[0] < w[1]),
            "{name} {dim:?}: not sorted or has duplicates"
        );
        let stats = world.dim_stats(dim);
        assert_eq!(chunks.len(), stats.chunks, "{name} {dim:?}");
        let b = world.bounds(dim).expect("bounds").expect("some bounds");
        println!(
            "{name} {dim:?}: chunks {}, with version {}, with sub-chunks {}, sub-chunk records {}, x {}..={}, z {}..={}, y {}..{}",
            stats.chunks,
            stats.with_version,
            stats.with_subchunks,
            stats.subchunk_records,
            b.min.x,
            b.max.x,
            b.min.z,
            b.max.z,
            b.min_y,
            b.max_y
        );
    }
    world
}

#[test]
fn big_town_listing() {
    let Some(dir) = data_dir() else { return };
    let world = list(&dir, "big-town");
    let expected = [
        (Dimension::Overworld, 49_011, 48_195, 48_190, 460_825),
        (Dimension::Nether, 3_693, 3_570, 3_570, 26_543),
        (Dimension::End, 2_444, 1_978, 1_878, 7_254),
    ];
    for (dim, chunks, version, with_sub, records) in expected {
        let s = world.dim_stats(dim);
        assert_eq!(s.chunks, chunks, "{dim:?} chunks");
        assert_eq!(s.with_version, version, "{dim:?} with version");
        assert_eq!(s.with_subchunks, with_sub, "{dim:?} with sub-chunks");
        assert_eq!(s.subchunk_records, records, "{dim:?} sub-chunk records");
    }
    let b = world
        .bounds(Dimension::Overworld)
        .unwrap()
        .expect("overworld bounds");
    // The highest sub-chunk record in this world has index 17, so the bounds
    // derived from the records end at 288, not at the 320 build limit.
    assert_eq!((b.min_y, b.max_y), (-64, 288));
}

#[test]
fn small_worlds_listing() {
    let Some(dir) = data_dir() else { return };
    list(&dir, "4-chunks");
    list(&dir, "test-blocks");
}
