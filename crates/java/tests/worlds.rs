//! Reads the test worlds when `LUMLITH_DATA` is set.

use std::path::PathBuf;

use java::JavaWorld;
use rayon::prelude::*;
use world::WorldSource;

#[test]
fn every_finished_chunk_is_read() {
    let Some(data) = std::env::var_os("LUMLITH_DATA").map(PathBuf::from) else {
        eprintln!("LUMLITH_DATA is not set; skipping");
        return;
    };
    for (name, finished, listed) in [
        ("java-1144", 1_502, 3_034),
        ("java-1165", 806, 1_016),
        ("java-world", 35_077, 35_196),
        ("java-part", 5_024, 7_168),
        ("java-test", 990, 2_860),
    ] {
        let world = JavaWorld::open(&data.join(name)).unwrap();
        let mut found = (0, 0);
        for dim in world.dimensions() {
            let chunks = world.chunks(dim).unwrap();
            found.1 += chunks.len();
            found.0 += chunks
                .par_iter()
                .filter(|&&pos| world.read_chunk(dim, pos).unwrap().is_some())
                .count();
        }
        assert_eq!(found, (finished, listed), "{name}");
    }
}
