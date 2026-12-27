//! Counting what a world holds, chunk by chunk.

use std::collections::HashSet;

use bedrock::BedrockWorld;
use bedrock::biomes::{BiomeSection, ChunkBiomes, read_chunk_biomes};
use rayon::prelude::*;
use trace::Watch;
use world::{AIR, ChunkPos, Dimension, Section, SectionLayer};

use crate::{Error, JobState, Kind, OpenWorld, Stage, other};

/// What the chunks of a world hold, over all dimensions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// The chunks that hold a block, for each dimension that has some.
    pub chunks: Vec<(Dimension, u64)>,
    /// The cells of layer 0 that are not air.
    pub blocks: u64,
    /// The distinct names of those blocks.
    pub kinds: usize,
    /// The distinct biomes of those chunks.
    pub biomes: usize,
}

/// Bedrock's biomes are numbers, the others' are names.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Biome {
    Number(i32),
    Name(String),
}

/// The counts of the chunks one thread has seen. It holds names, never chunks.
#[derive(Default)]
struct Tally {
    chunks: [u64; 3],
    blocks: u64,
    kinds: HashSet<String>,
    biomes: HashSet<Biome>,
}

const DIMENSIONS: [Dimension; 3] = [Dimension::Overworld, Dimension::Nether, Dimension::End];

pub(crate) fn is_block(name: &str) -> bool {
    !matches!(
        name,
        "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air" | AIR
    )
}

/// The cells of a layer for each entry of its palette.
pub(crate) fn cells_of(layer: &SectionLayer) -> Vec<u64> {
    let mut cells = vec![0u64; layer.palette.len()];
    if layer.indices.is_empty() {
        if let Some(first) = cells.first_mut() {
            *first = 4096;
        }
    } else {
        for &i in &layer.indices {
            if let Some(n) = cells.get_mut(usize::from(i)) {
                *n += 1;
            }
        }
    }
    cells
}

impl Tally {
    /// Adds the blocks of a chunk; false when it holds none.
    fn add_blocks(&mut self, sections: &[Section]) -> bool {
        let before = self.blocks;
        for layer in sections.iter().filter_map(|s| s.layers.first()) {
            let cells = cells_of(layer);
            for (state, n) in layer.palette.iter().zip(cells) {
                if n > 0 && is_block(&state.name) {
                    self.blocks += n;
                    if !self.kinds.contains(&state.name) {
                        self.kinds.insert(state.name.clone());
                    }
                }
            }
        }
        self.blocks > before
    }

    fn add_names(&mut self, names: &[String]) {
        for name in names {
            let biome = Biome::Name(name.clone());
            if !self.biomes.contains(&biome) {
                self.biomes.insert(biome);
            }
        }
    }

    /// Adds the biome numbers a chunk uses.
    fn add_numbers(&mut self, biomes: &ChunkBiomes) {
        let mut add = |id: i32| {
            self.biomes.insert(Biome::Number(id));
        };
        if let Some(columns) = &biomes.columns {
            columns.iter().for_each(|&id| add(i32::from(id)));
        }
        for section in &biomes.sections {
            match section {
                BiomeSection::Single(id) => add(*id),
                BiomeSection::Palette { palette, indices } => {
                    let mut used = vec![false; palette.len()];
                    indices.iter().for_each(|&i| used[usize::from(i)] = true);
                    let used = palette.iter().zip(used).filter(|(_, used)| *used);
                    used.for_each(|(id, _)| add(*id));
                }
            }
        }
    }

    fn merge(mut self, other: Tally) -> Tally {
        for (mine, theirs) in self.chunks.iter_mut().zip(other.chunks) {
            *mine += theirs;
        }
        self.blocks += other.blocks;
        self.kinds.extend(other.kinds);
        self.biomes.extend(other.biomes);
        self
    }
}

/// The place of a chunk's records in the database's order, so that chunks read one after
/// another share its blocks.
pub(crate) fn key_order(pos: ChunkPos) -> (u32, u32) {
    ((pos.x as u32).swap_bytes(), (pos.z as u32).swap_bytes())
}

impl OpenWorld {
    /// Counts over all dimensions on `threads` threads (at least one). Progress is in chunks;
    /// `None` when `state` was cancelled. A chunk that cannot be read is left out.
    pub fn count(&self, threads: usize, state: &JobState) -> Result<Option<Counts>, Error> {
        let mut jobs = Vec::new();
        for dim in self.source().dimensions() {
            let chunks = self.source().chunks(dim).map_err(other)?;
            jobs.extend(chunks.into_iter().map(|pos| (dim, pos)));
        }
        if self.bedrock().is_some() {
            jobs.sort_by_key(|&(dim, pos)| (key_order(pos), dim));
        }
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads.max(1))
            .build()
            .map_err(other)?;
        state.set_stage(Stage::World);
        let total = jobs.len() as u64;
        let done = std::sync::atomic::AtomicU64::new(0);
        let tally = pool.install(|| {
            jobs.par_iter()
                .fold(Tally::default, |mut tally, &(dim, pos)| {
                    if !state.cancelled() {
                        self.add_chunk(&mut tally, dim, pos);
                        let done = 1 + done.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        // Not for every chunk: a listener redraws on each report.
                        if done.is_multiple_of(64) || done == total {
                            Watch::progress(state, done, total);
                        }
                    }
                    tally
                })
                .reduce(Tally::default, Tally::merge)
        });
        if state.cancelled() {
            return Ok(None);
        }
        Ok(Some(Counts {
            chunks: DIMENSIONS
                .into_iter()
                .zip(tally.chunks)
                .filter(|(_, n)| *n > 0)
                .collect(),
            blocks: tally.blocks,
            kinds: tally.kinds.len(),
            biomes: tally.biomes.len(),
        }))
    }

    fn add_chunk(&self, tally: &mut Tally, dim: Dimension, pos: ChunkPos) {
        let held = match &self.kind {
            // As stored: what the views add to show entities is no block of the world.
            Kind::Java(world) => match world.stored_chunk(dim, pos) {
                Ok(Some((sections, biomes))) => {
                    let held = tally.add_blocks(&sections);
                    if held {
                        tally.add_names(biomes.names());
                    }
                    held
                }
                _ => false,
            },
            Kind::Bedrock(world, _) => add_bedrock(tally, world, dim, pos),
            Kind::Synthetic(world) => match world::WorldSource::read_chunk(world, dim, pos) {
                Ok(Some(chunk)) => {
                    let held = tally.add_blocks(&chunk.sections);
                    if held {
                        tally.add_names(&chunk.biomes.palette);
                    }
                    held
                }
                _ => false,
            },
        };
        if held {
            let slot = match dim {
                Dimension::Overworld => 0,
                Dimension::Nether => 1,
                Dimension::End => 2,
            };
            tally.chunks[slot] += 1;
        }
    }
}

fn add_bedrock(tally: &mut Tally, world: &BedrockWorld, dim: Dimension, pos: ChunkPos) -> bool {
    let Ok(Some(chunk)) = world::WorldSource::read_chunk(world, dim, pos) else {
        return false;
    };
    let held = tally.add_blocks(&chunk.sections);
    if held && let Ok(Some(biomes)) = read_chunk_biomes(world, dim, pos) {
        tally.add_numbers(&biomes);
    }
    held
}
