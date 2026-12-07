//! Counts every block of the test worlds when `CHUNKRAY_DATA` is set.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use bedrock::BedrockWorld;
use bedrock::census::{run, table_text};
use bedrock::subchunk::decode_subchunk;
use world::Dimension;

const DIMS: [Dimension; 3] = [Dimension::Overworld, Dimension::Nether, Dimension::End];

fn data_dir() -> Option<PathBuf> {
    match std::env::var_os("CHUNKRAY_DATA") {
        Some(dir) => Some(PathBuf::from(dir)),
        None => {
            eprintln!("CHUNKRAY_DATA is not set; skipping");
            None
        }
    }
}

#[test]
fn every_cell_is_counted_once() {
    let Some(data) = data_dir() else {
        return;
    };
    for name in ["test-blocks", "4-chunks"] {
        let world = BedrockWorld::open(&data.join(name)).unwrap();
        let census = run(&world, &DIMS).unwrap();
        let records: usize = DIMS
            .iter()
            .map(|d| world.dim_stats(*d).subchunk_records)
            .sum();
        assert_eq!(census.subchunks, records as u64, "{name}");
        assert_eq!(census.bad_subchunks, 0, "{name}: {:?}", census.errors);

        let two_layers = AtomicU64::new(0);
        world
            .for_each_subchunk(&DIMS, |_, _, index, value| {
                let section = decode_subchunk(value, index).unwrap();
                if section.layers.len() == 2 {
                    two_layers.fetch_add(1, Relaxed);
                }
            })
            .unwrap();
        let cells: u64 = census.states.iter().map(|s| s.layer0 + s.layer1).sum();
        assert_eq!(
            cells,
            census.subchunks * 4096 + two_layers.load(Relaxed) * 4096,
            "{name}"
        );

        let again = run(&world, &DIMS).unwrap();
        assert_eq!(table_text(&census), table_text(&again), "{name}");
    }
}
