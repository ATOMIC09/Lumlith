//! Reads the biome ids of the test worlds when `CHUNKRAY_DATA` is set.

use std::path::PathBuf;

use bedrock::BedrockWorld;
use bedrock::biomes::{census, read_chunk_biomes, table_text};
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

#[test]
fn small_worlds_hold_one_id_without_errors() {
    let Some(data) = data_dir() else {
        return;
    };
    for name in ["4-chunks", "test-world", "test-blocks"] {
        let world = BedrockWorld::open(&data.join(name)).unwrap();
        let result = census(&world, &[Dimension::Overworld]).unwrap();
        assert_eq!(result.errors, 0, "{name}: {:?}", result.error_messages);
        assert_eq!(result.ids.len(), 1, "{name}");
        let only = result.ids[0];
        assert_eq!(only.cells, result.subchunks * 4096, "{name}");
        assert_eq!(only.chunks, result.chunks_3d + result.chunks_2d, "{name}");
        assert_eq!(
            result.chunks as u64,
            result.chunks_3d + result.chunks_2d + result.chunks_without,
            "{name}"
        );
        assert!(table_text(&result).starts_with("id\tcells\t"));
    }
}

#[test]
fn a_chunk_answers_id_at() {
    let Some(data) = data_dir() else {
        return;
    };
    let world = BedrockWorld::open(&data.join("4-chunks")).unwrap();
    let result = census(&world, &[Dimension::Overworld]).unwrap();
    let id = result.ids[0].id;
    for pos in world.chunks(Dimension::Overworld).unwrap() {
        if let Some(b) = read_chunk_biomes(&world, Dimension::Overworld, pos).unwrap() {
            assert_eq!(b.heights.len(), 256);
            assert_eq!(b.id_at(0, -64, 0), Some(id));
            assert_eq!(b.id_at(15, 100, 15), Some(id));
            assert_eq!(b.id_at(7, 5000, 7), Some(id));
            return;
        }
    }
    panic!("no chunk with biomes");
}

#[test]
fn every_id_of_big_town_has_a_name() {
    let Some(data) = data_dir() else {
        return;
    };
    let world = BedrockWorld::open(&data.join("big-town")).unwrap();
    for dim in [Dimension::Overworld, Dimension::Nether] {
        let result = census(&world, &[dim]).unwrap();
        assert_eq!(result.errors, 0, "{dim:?}: {:?}", result.error_messages);
        assert!(!result.ids.is_empty(), "{dim:?}");
        for r in &result.ids {
            assert!(
                bedrock::biome_names::biome_name(r.id).is_some(),
                "{dim:?}: id {} has no name",
                r.id
            );
        }
    }
}
