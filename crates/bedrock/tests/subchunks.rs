//! Decodes every sub-chunk of the test worlds when `CHUNKRAY_DATA` is set.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

use bedrock::BedrockWorld;
use bedrock::nbt::read_block_state;
use bedrock::subchunk::decode_subchunk;
use world::{ChunkPos, Dimension};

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

/// The bits-per-block value of each layer, read from the raw record.
fn layer_bits(value: &[u8]) -> Option<Vec<usize>> {
    let (mut pos, count) = match *value.first()? {
        9 => (3, *value.get(1)?),
        8 => (2, *value.get(1)?),
        1 => (1, 1),
        _ => return None,
    };
    let mut out = Vec::new();
    for _ in 0..count {
        let bits = usize::from(*value.get(pos)? >> 1);
        out.push(bits);
        pos += 1;
        if bits == 0 {
            pos += read_block_state(value.get(pos..)?).ok()?.1;
            continue;
        }
        let words = 4096usize.div_ceil(32 / bits);
        pos += words * 4;
        let n = i32::from_le_bytes(value.get(pos..pos + 4)?.try_into().ok()?);
        pos += 4;
        for _ in 0..n {
            pos += read_block_state(value.get(pos..)?).ok()?.1;
        }
    }
    Some(out)
}

#[derive(Default)]
struct Counters {
    visited: [AtomicU64; 3],
    decoded: AtomicU64,
    errors: AtomicU64,
    one_layer: AtomicU64,
    two_layers: AtomicU64,
    hist0: Vec<AtomicU64>,
    hist1: Vec<AtomicU64>,
    bedrock: AtomicU64,
    bedrock_high: AtomicU64,
    first_errors: Mutex<Vec<String>>,
}

fn counters() -> Counters {
    Counters {
        hist0: (0..17).map(|_| AtomicU64::new(0)).collect(),
        hist1: (0..17).map(|_| AtomicU64::new(0)).collect(),
        ..Counters::default()
    }
}

fn histogram(h: &[AtomicU64]) -> String {
    let parts: Vec<String> = h
        .iter()
        .enumerate()
        .filter(|(_, n)| n.load(Relaxed) > 0)
        .map(|(bits, n)| format!("{bits}: {}", n.load(Relaxed)))
        .collect();
    parts.join(", ")
}

/// Scans a world, prints the summary lines and returns the counters.
fn scan(dir: &std::path::Path, name: &str) -> (BedrockWorld, Counters) {
    let world = BedrockWorld::open(&dir.join(name)).expect("open world");
    let c = counters();
    let start = Instant::now();
    let summary = world
        .for_each_subchunk(&DIMS, |dim, pos, index, value| {
            let slot = DIMS.iter().position(|d| *d == dim).unwrap();
            c.visited[slot].fetch_add(1, Relaxed);
            let section = match decode_subchunk(value, index) {
                Ok(s) => s,
                Err(e) => {
                    c.errors.fetch_add(1, Relaxed);
                    let mut first = c.first_errors.lock().unwrap();
                    if first.len() < 5 {
                        first.push(format!(
                            "{dim:?} chunk ({}, {}) y {index}: {e}",
                            pos.x, pos.z
                        ));
                    }
                    return;
                }
            };
            c.decoded.fetch_add(1, Relaxed);
            if section.layers.len() == 1 {
                c.one_layer.fetch_add(1, Relaxed);
            } else {
                c.two_layers.fetch_add(1, Relaxed);
            }
            if let Some(bits) = layer_bits(value) {
                c.hist0[bits[0]].fetch_add(1, Relaxed);
                if let Some(b) = bits.get(1) {
                    c.hist1[*b].fetch_add(1, Relaxed);
                }
            }
            if dim == Dimension::Overworld && index == -4 {
                let layer = &section.layers[0];
                let is_bedrock: Vec<bool> = layer
                    .palette
                    .iter()
                    .map(|s| s.name == "minecraft:bedrock")
                    .collect();
                for cell in 0..4096usize {
                    let p = if layer.indices.is_empty() {
                        0
                    } else {
                        layer.indices[cell] as usize
                    };
                    if is_bedrock[p] {
                        c.bedrock.fetch_add(1, Relaxed);
                        if cell >> 8 > 4 {
                            c.bedrock_high.fetch_add(1, Relaxed);
                        }
                    }
                }
            }
        })
        .expect("scan");
    let ms = start.elapsed().as_millis();

    let v = |i: usize| c.visited[i].load(Relaxed);
    println!(
        "{name}: visited {}/{}/{}, decoded {}, errors {}, one layer {}, two layers {}, bedrock cells in bottom sections {} (above y 4: {}), {ms} ms",
        v(0),
        v(1),
        v(2),
        c.decoded.load(Relaxed),
        c.errors.load(Relaxed),
        c.one_layer.load(Relaxed),
        c.two_layers.load(Relaxed),
        c.bedrock.load(Relaxed),
        c.bedrock_high.load(Relaxed),
    );
    println!("  layer 0 bits: {}", histogram(&c.hist0));
    println!("  layer 1 bits: {}", histogram(&c.hist1));
    for e in c.first_errors.lock().unwrap().iter() {
        println!("  error: {e}");
    }
    assert_eq!(summary.visited, v(0) + v(1) + v(2), "{name}: summary count");
    for (slot, dim) in DIMS.iter().enumerate() {
        assert_eq!(
            v(slot),
            world.dim_stats(*dim).subchunk_records as u64,
            "{name} {dim:?}: visited"
        );
    }
    assert_eq!(c.errors.load(Relaxed), 0, "{name}: errors");
    (world, c)
}

#[test]
fn big_town_subchunks() {
    let Some(dir) = data_dir() else { return };
    let (_, c) = scan(&dir, "big-town");
    assert_eq!(
        [
            c.visited[0].load(Relaxed),
            c.visited[1].load(Relaxed),
            c.visited[2].load(Relaxed)
        ],
        [460_825, 26_543, 7_254]
    );
    assert_eq!(c.one_layer.load(Relaxed), 452_477);
    assert_eq!(c.two_layers.load(Relaxed), 42_145);
    assert!(c.bedrock.load(Relaxed) > 0);
    assert_eq!(c.bedrock_high.load(Relaxed), 0);
}

#[test]
fn small_worlds_subchunks() {
    let Some(dir) = data_dir() else { return };
    scan(&dir, "4-chunks");
    let (world, _) = scan(&dir, "test-blocks");

    let pos = ChunkPos { x: 1, z: 0 };
    let (chunk, errors) = world
        .read_chunk_checked(Dimension::Overworld, pos)
        .expect("read chunk")
        .expect("chunk is listed");
    assert!(errors.is_empty(), "{errors:?}");
    assert!(chunk.sections.windows(2).all(|w| w[0].y < w[1].y));
    assert_eq!(
        chunk.block(0, 0, -60, 7).expect("block").name,
        "minecraft:oak_stairs"
    );
    assert_eq!(
        chunk.block(0, 0, -64, 0).expect("block").name,
        "minecraft:bedrock"
    );
}
