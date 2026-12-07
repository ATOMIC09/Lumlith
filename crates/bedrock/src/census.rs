//! A census: how many blocks of each state a world holds, per layer.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use world::{BlockState, Dimension, PropValue, SectionLayer, WorldError};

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

/// The number of cells with one pair of states in layers 0 and 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairCount {
    /// The layer-0 state.
    pub layer0: BlockState,
    /// The layer-1 state (never air).
    pub layer1: BlockState,
    /// Cells with this pair.
    pub cells: u64,
}

/// Counts the cells whose layer 1 is not air, by (layer-0 state, layer-1 state), in parallel.
///
/// Sorted by cells, largest first, then by the two state texts. Sub-chunks that fail to decode
/// are skipped (`run` reports them).
pub fn pairs(world: &BedrockWorld, dims: &[Dimension]) -> Result<Vec<PairCount>, WorldError> {
    type Key = (BlockState, BlockState);
    // One map per thread, plus one for callbacks that run outside the pool (as in `run`).
    let maps: Vec<Mutex<HashMap<Key, u64>>> = (0..=rayon::current_num_threads())
        .map(|_| Mutex::new(HashMap::new()))
        .collect();

    world.for_each_subchunk(dims, |_, _, index, value| {
        let Ok(section) = decode_subchunk(value, index) else {
            return;
        };
        let [first, second, ..] = section.layers.as_slice() else {
            return;
        };
        let mut local = pair_cells(first, second);
        if local.is_empty() {
            return;
        }
        let slot = rayon::current_thread_index().unwrap_or(maps.len() - 1) % maps.len();
        let mut map = maps[slot].lock().unwrap_or_else(|e| e.into_inner());
        for ((i0, i1), n) in local.drain() {
            let key = (
                first.palette[usize::from(i0)].clone(),
                second.palette[usize::from(i1)].clone(),
            );
            *map.entry(key).or_insert(0) += n;
        }
    })?;

    let mut total: HashMap<Key, u64> = HashMap::new();
    for map in maps {
        for (key, n) in map.into_inner().unwrap_or_else(|e| e.into_inner()) {
            *total.entry(key).or_insert(0) += n;
        }
    }
    let mut list: Vec<PairCount> = total
        .into_iter()
        .map(|((layer0, layer1), cells)| PairCount {
            layer0,
            layer1,
            cells,
        })
        .collect();
    sort_pairs(&mut list);
    Ok(list)
}

/// Palette index pairs of the cells of one sub-chunk whose layer 1 is not air, with their counts.
///
/// Indices outside a palette are ignored (the sub-chunk is damaged; `run` reports it).
fn pair_cells(first: &SectionLayer, second: &SectionLayer) -> HashMap<(u16, u16), u64> {
    let mut counts = HashMap::new();
    let at = |layer: &SectionLayer, cell: usize| -> Option<u16> {
        let i = if layer.indices.is_empty() {
            0
        } else {
            *layer.indices.get(cell)?
        };
        (usize::from(i) < layer.palette.len()).then_some(i)
    };
    // A whole-layer air palette entry cannot pair with anything.
    let air: Vec<bool> = second.palette.iter().map(BlockState::is_air).collect();
    for cell in 0..CELLS as usize {
        let (Some(i0), Some(i1)) = (at(first, cell), at(second, cell)) else {
            continue;
        };
        if !air[usize::from(i1)] {
            *counts.entry((i0, i1)).or_insert(0) += 1;
        }
    }
    counts
}

/// Sorts by cells, largest first, then by the layer-0 and layer-1 state texts.
fn sort_pairs(list: &mut [PairCount]) {
    list.sort_by_cached_key(|p| {
        (
            std::cmp::Reverse(p.cells),
            state_text(&p.layer0),
            state_text(&p.layer1),
        )
    });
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

    fn layer(names: &[&str], indices: Vec<u16>) -> SectionLayer {
        SectionLayer {
            palette: names.iter().map(|n| st(n, vec![])).collect(),
            indices,
        }
    }

    #[test]
    fn pair_cells_skip_air_and_handle_uniform_layers() {
        let mut idx0 = vec![0u16; 4096];
        idx0[1] = 1;
        let mut idx1 = vec![0u16; 4096];
        idx1[0] = 1; // water under stone-less air
        idx1[1] = 1; // water under stone
        idx1[2] = 2; // lava under air
        let first = layer(&["minecraft:air", "minecraft:stone"], idx0);
        let second = layer(
            &["minecraft:air", "minecraft:water", "minecraft:lava"],
            idx1,
        );
        let counts = pair_cells(&first, &second);
        assert_eq!(counts.len(), 3);
        assert_eq!(counts[&(0, 1)], 1);
        assert_eq!(counts[&(1, 1)], 1);
        assert_eq!(counts[&(0, 2)], 1);

        // A uniform layer 1 of air gives nothing; a uniform water layer pairs every cell.
        let air = layer(&["minecraft:air"], vec![]);
        assert!(pair_cells(&first, &air).is_empty());
        let water = layer(&["minecraft:water"], vec![]);
        let all = pair_cells(&first, &water);
        assert_eq!(all[&(0, 0)] + all[&(1, 0)], 4096);

        // An index outside the palette is ignored.
        let mut bad = vec![0u16; 4096];
        bad[3] = 9;
        let broken = layer(&["minecraft:water"], bad);
        let counts = pair_cells(&first, &broken);
        assert_eq!(counts.values().sum::<u64>(), 4095);
    }

    #[test]
    fn pairs_sort_by_cells_then_text() {
        let p = |a: &str, b: &str, cells| PairCount {
            layer0: st(a, vec![]),
            layer1: st(b, vec![]),
            cells,
        };
        let mut list = vec![
            p("minecraft:b", "minecraft:water", 5),
            p("minecraft:a", "minecraft:water", 5),
            p("minecraft:z", "minecraft:grass", 9),
            p("minecraft:a", "minecraft:grass", 5),
        ];
        sort_pairs(&mut list);
        let order: Vec<(&str, &str)> = list
            .iter()
            .map(|p| (p.layer0.name.as_str(), p.layer1.name.as_str()))
            .collect();
        assert_eq!(
            order,
            vec![
                ("minecraft:z", "minecraft:grass"),
                ("minecraft:a", "minecraft:grass"),
                ("minecraft:a", "minecraft:water"),
                ("minecraft:b", "minecraft:water"),
            ]
        );
    }
}
