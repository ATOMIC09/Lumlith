//! A census: how many blocks of each state a world holds, per layer.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use world::{BlockState, Dimension, PropValue, WorldError};

use crate::BedrockWorld;
use crate::subchunk::decode_subchunk;

/// Blocks in one layer of a sub-chunk.
const CELLS: u64 = 4096;

/// How many error messages are kept.
const MAX_ERRORS: usize = 10;

/// The number of blocks of one state in each layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateCount {
    /// The block state.
    pub state: BlockState,
    /// Blocks of this state in layer 0.
    pub layer0: u64,
    /// Blocks of this state in layer 1.
    pub layer1: u64,
}

/// The result of `run`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Census {
    /// The dimensions that were counted.
    pub dims: Vec<Dimension>,
    /// Chunks listed.
    pub chunks: usize,
    /// Chunks with at least one sub-chunk record.
    pub chunks_with_subchunks: usize,
    /// Sub-chunks decoded and counted.
    pub subchunks: u64,
    /// Sub-chunks that failed to decode and were skipped.
    pub bad_subchunks: u64,
    /// Damaged table blocks skipped while scanning.
    pub bad_blocks: u64,
    /// The first messages about sub-chunks that failed to decode.
    pub errors: Vec<String>,
    /// One row per state, most blocks first (see `sort_states`).
    pub states: Vec<StateCount>,
}

impl Census {
    /// Blocks that are not air in `layer` (0 or 1).
    pub fn non_air(&self, layer: usize) -> u64 {
        self.states
            .iter()
            .filter(|s| !s.state.is_air())
            .map(|s| count_in(s, layer))
            .sum()
    }

    /// Rows of `states`, air included.
    pub fn distinct_states(&self) -> usize {
        self.states.len()
    }

    /// States other than air with at least one block in `layer`.
    pub fn distinct_non_air(&self, layer: usize) -> usize {
        self.states
            .iter()
            .filter(|s| !s.state.is_air() && count_in(s, layer) > 0)
            .count()
    }
}

fn count_in(s: &StateCount, layer: usize) -> u64 {
    if layer == 0 { s.layer0 } else { s.layer1 }
}

/// Counts every block of every sub-chunk of `dims`, in parallel.
pub fn run(world: &BedrockWorld, dims: &[Dimension]) -> Result<Census, WorldError> {
    let mut census = Census {
        dims: dims.to_vec(),
        ..Census::default()
    };
    for &dim in dims {
        let stats = world.dim_stats(dim);
        census.chunks += stats.chunks;
        census.chunks_with_subchunks += stats.with_subchunks;
    }

    // One map per thread, so counting never waits on a lock held by another
    // thread; the last map is for callbacks that run outside the pool.
    let maps: Vec<Mutex<HashMap<BlockState, [u64; 2]>>> = (0..=rayon::current_num_threads())
        .map(|_| Mutex::new(HashMap::new()))
        .collect();
    let good = AtomicU64::new(0);
    let bad = AtomicU64::new(0);
    let errors: Mutex<Vec<String>> = Mutex::new(Vec::new());

    let summary = world.for_each_subchunk(dims, |dim, pos, index, value| {
        let counted = decode_subchunk(value, index).and_then(|section| {
            let mut local = Vec::with_capacity(section.layers.len());
            for layer in &section.layers {
                local.push(count_layer(&layer.palette, &layer.indices)?);
            }
            Ok((section, local))
        });
        match counted {
            Ok((section, local)) => {
                good.fetch_add(1, Relaxed);
                let slot = rayon::current_thread_index().unwrap_or(maps.len() - 1) % maps.len();
                let mut map = maps[slot].lock().unwrap_or_else(|e| e.into_inner());
                for (layer, counts) in local.iter().enumerate().take(2) {
                    for (state, &n) in section.layers[layer].palette.iter().zip(counts) {
                        if n == 0 {
                            continue;
                        }
                        match map.get_mut(state) {
                            Some(entry) => entry[layer] += n,
                            None => {
                                let mut entry = [0u64; 2];
                                entry[layer] = n;
                                map.insert(state.clone(), entry);
                            }
                        }
                    }
                }
            }
            Err(e) => {
                bad.fetch_add(1, Relaxed);
                let mut errors = errors.lock().unwrap_or_else(|e| e.into_inner());
                if errors.len() < MAX_ERRORS {
                    errors.push(format!(
                        "{dim:?} chunk ({}, {}) sub-chunk {index}: {e}",
                        pos.x, pos.z
                    ));
                }
            }
        }
    })?;

    let mut total: HashMap<BlockState, [u64; 2]> = HashMap::new();
    for map in maps {
        for (state, counts) in map.into_inner().unwrap_or_else(|e| e.into_inner()) {
            let entry = total.entry(state).or_insert([0; 2]);
            entry[0] += counts[0];
            entry[1] += counts[1];
        }
    }
    census.states = total
        .into_iter()
        .map(|(state, [layer0, layer1])| StateCount {
            state,
            layer0,
            layer1,
        })
        .collect();
    sort_states(&mut census.states);
    census.subchunks = good.into_inner();
    census.bad_subchunks = bad.into_inner();
    census.bad_blocks = summary.bad_blocks;
    census.errors = errors.into_inner().unwrap_or_else(|e| e.into_inner());
    Ok(census)
}

/// Blocks per palette entry of one layer.
fn count_layer(palette: &[BlockState], indices: &[u16]) -> Result<Vec<u64>, WorldError> {
    let mut counts = vec![0u64; palette.len()];
    if indices.is_empty() {
        match counts.first_mut() {
            Some(c) => *c = CELLS,
            None => return Err(WorldError::Corrupt("layer with an empty palette".into())),
        }
        return Ok(counts);
    }
    for &i in indices {
        match counts.get_mut(usize::from(i)) {
            Some(c) => *c += 1,
            None => {
                return Err(WorldError::Corrupt(format!(
                    "block index {i} is outside the palette of {}",
                    palette.len()
                )));
            }
        }
    }
    Ok(counts)
}

/// The state as text: its name, then `[key=value,...]` in key order if it has properties.
pub fn state_text(state: &BlockState) -> String {
    let mut text = state.name.clone();
    if state.properties.is_empty() {
        return text;
    }
    text.push('[');
    for (i, (key, value)) in state.properties.iter().enumerate() {
        if i > 0 {
            text.push(',');
        }
        text.push_str(key);
        text.push('=');
        match value {
            PropValue::Bool(b) => text.push_str(if *b { "true" } else { "false" }),
            PropValue::Int(n) => text.push_str(&n.to_string()),
            PropValue::Str(s) => {
                text.push('"');
                text.push_str(s);
                text.push('"');
            }
        }
    }
    text.push(']');
    text
}

/// The table line of one row, without the line ending.
fn row_text(s: &StateCount) -> String {
    format!("{}\t{}\t{}", s.layer0, s.layer1, state_text(&s.state))
}

/// Sorts by total count, largest first, then by table line text.
fn sort_states(states: &mut [StateCount]) {
    states.sort_by_cached_key(|s| (std::cmp::Reverse(s.layer0 + s.layer1), row_text(s)));
}

/// The state count table: a header, then one tab-separated line per state.
///
/// Rows are in the order of `run`: total count descending, then line text.
pub fn table_text(census: &Census) -> String {
    let mut states = census.states.clone();
    sort_states(&mut states);
    let mut text = String::from("layer0\tlayer1\tstate\n");
    for s in &states {
        text.push_str(&row_text(s));
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(name: &str, props: Vec<(String, PropValue)>) -> BlockState {
        BlockState::new(name, props)
    }

    fn row(name: &str, layer0: u64, layer1: u64) -> StateCount {
        StateCount {
            state: st(name, vec![]),
            layer0,
            layer1,
        }
    }

    #[test]
    fn state_text_without_properties() {
        assert_eq!(
            state_text(&st("minecraft:stone", vec![])),
            "minecraft:stone"
        );
    }

    #[test]
    fn state_text_value_kinds_and_key_order() {
        let state = st(
            "minecraft:oak_stairs",
            vec![
                ("weirdo_direction".to_string(), PropValue::Int(0)),
                ("upside_down_bit".to_string(), PropValue::Bool(false)),
                (
                    "minecraft:corner".to_string(),
                    PropValue::Str("inner_right".to_string()),
                ),
                ("lit".to_string(), PropValue::Bool(true)),
                ("age".to_string(), PropValue::Int(-3)),
            ],
        );
        assert_eq!(
            state_text(&state),
            "minecraft:oak_stairs[age=-3,lit=true,minecraft:corner=\"inner_right\",upside_down_bit=false,weirdo_direction=0]"
        );
    }

    #[test]
    fn table_has_header_order_and_tie_break() {
        let census = Census {
            states: vec![
                row("minecraft:b", 5, 0),
                row("minecraft:stone", 1, 1),
                row("minecraft:big", 10, 20),
                row("minecraft:a", 5, 0),
                row("minecraft:c", 0, 5),
            ],
            ..Census::default()
        };
        assert_eq!(
            table_text(&census),
            "layer0\tlayer1\tstate\n\
             10\t20\tminecraft:big\n\
             0\t5\tminecraft:c\n\
             5\t0\tminecraft:a\n\
             5\t0\tminecraft:b\n\
             1\t1\tminecraft:stone\n"
        );
    }

    #[test]
    fn counts_and_distinct() {
        let census = Census {
            states: vec![
                row("minecraft:air", 100, 7),
                row("minecraft:stone", 10, 0),
                row("minecraft:water", 0, 3),
            ],
            ..Census::default()
        };
        assert_eq!(census.non_air(0), 10);
        assert_eq!(census.non_air(1), 3);
        assert_eq!(census.distinct_states(), 3);
        assert_eq!(census.distinct_non_air(0), 1);
        assert_eq!(census.distinct_non_air(1), 1);
    }

    #[test]
    fn layer_counts() {
        let palette = vec![st("minecraft:air", vec![]), st("minecraft:stone", vec![])];
        assert_eq!(count_layer(&palette[..1], &[]).unwrap(), vec![4096]);
        let mut idx = vec![0u16; 4096];
        idx[0] = 1;
        idx[5] = 1;
        assert_eq!(count_layer(&palette, &idx).unwrap(), vec![4094, 2]);
        idx[7] = 2;
        assert!(count_layer(&palette, &idx).is_err());
    }
}
