//! Reading what a dimension holds: the names of its blocks and biomes and its signs.

use std::collections::{BTreeMap, HashMap};

use ::bedrock::BedrockWorld;
use ::bedrock::biomes::{BiomeSection, ChunkBiomes, read_chunk_biomes};
use ::bedrock::entities::BlockEntityKind;
use world::{ChunkPos, Dimension, Section, WorldSource};

use super::{bedrock_biome, block_name, chunks_of, fold, for_chunks, split_id, words};
use crate::facts_count::{cells_of, is_block};
use crate::{Error, JobState, Kind, OpenWorld};

/// What one dimension of a world holds, for [`Holdings::search`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Holdings {
    /// The blocks, the most frequent first.
    pub blocks: Vec<BlockHeld>,
    /// The biomes, the most widespread first.
    pub biomes: Vec<BiomeHeld>,
    /// The signs that say something.
    pub signs: Vec<SignHeld>,
}

/// A block that a dimension has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockHeld {
    /// The name for people.
    pub name: String,
    /// The ids that go by this name, in order; [`Sought::Block`](super::Sought) takes any.
    pub ids: Vec<String>,
    /// How many there are.
    pub number: u64,
}

/// A biome that a dimension has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BiomeHeld {
    /// The name for people.
    pub name: String,
    /// The identifier without `minecraft:`; [`Sought::Biome`](super::Sought) takes it.
    pub id: String,
    /// The chunks that have it.
    pub chunks: u64,
}

/// A sign with something written on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignHeld {
    /// The front and the back in one line.
    pub text: String,
    /// Where it stands: x, y, z.
    pub pos: [i32; 3],
}

/// What one thread has seen: ids and numbers, never chunks.
#[derive(Default)]
struct Tally {
    blocks: HashMap<String, u64>,
    /// By identifier and name.
    biomes: HashMap<(String, String), u64>,
    signs: Vec<SignHeld>,
}

impl Tally {
    /// Adds the blocks of a chunk; false when it holds none.
    fn add_blocks(&mut self, sections: &[Section]) -> bool {
        let mut held = false;
        for layer in sections.iter().filter_map(|s| s.layers.first()) {
            for (state, n) in layer.palette.iter().zip(cells_of(layer)) {
                if n == 0 || !is_block(&state.name) {
                    continue;
                }
                held = true;
                match self.blocks.get_mut(&state.name) {
                    Some(number) => *number += n,
                    None => {
                        self.blocks.insert(state.name.clone(), n);
                    }
                }
            }
        }
        held
    }

    /// Counts one chunk for a biome.
    fn add_biome(&mut self, biome: (String, String)) {
        *self.biomes.entry(biome).or_default() += 1;
    }

    /// Counts one chunk for each of these biome identifiers.
    fn add_named<'a>(&mut self, names: impl Iterator<Item = &'a str>) {
        let mut ids: Vec<&str> = names
            .map(|n| n.strip_prefix("minecraft:").unwrap_or(n))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        for id in ids {
            self.add_biome((id.to_owned(), words(split_id(id).1)));
        }
    }

    fn add_sign(&mut self, text: &str, pos: [i32; 3]) {
        let text = plain(text);
        if !text.is_empty() {
            self.signs.push(SignHeld { text, pos });
        }
    }
}

/// The text without formatting codes (a section sign and the character after it), on one line.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut letters = text.chars();
    while let Some(c) = letters.next() {
        if c == '\u{a7}' {
            letters.next();
        } else {
            out.push(if c.is_control() { ' ' } else { c });
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The distinct biome numbers a chunk uses, in order.
pub(super) fn biome_numbers(biomes: &ChunkBiomes) -> Vec<i32> {
    let mut ids: Vec<i32> = Vec::new();
    if let Some(columns) = &biomes.columns {
        ids.extend(columns.iter().map(|&id| i32::from(id)));
    }
    for section in &biomes.sections {
        match section {
            BiomeSection::Single(id) => ids.push(*id),
            BiomeSection::Palette { palette, indices } => {
                let mut used = vec![false; palette.len()];
                indices.iter().for_each(|&i| used[usize::from(i)] = true);
                let used = palette.iter().zip(used).filter(|(_, used)| *used);
                ids.extend(used.map(|(id, _)| *id));
            }
        }
        // Kept small: most sections repeat the same few.
        ids.sort_unstable();
        ids.dedup();
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn add_bedrock(tally: &mut Tally, world: &BedrockWorld, dim: Dimension, pos: ChunkPos) {
    for entity in world.chunk_block_entities(dim, pos) {
        if let BlockEntityKind::Sign { front, back, .. } = &entity.kind {
            let lines: Vec<&str> = front
                .lines
                .iter()
                .chain(&back.lines)
                .map(String::as_str)
                .collect();
            tally.add_sign(&lines.join(" "), entity.pos);
        }
    }
    let Ok(Some(chunk)) = WorldSource::read_chunk(world, dim, pos) else {
        return;
    };
    if tally.add_blocks(&chunk.sections)
        && let Ok(Some(biomes)) = read_chunk_biomes(world, dim, pos)
    {
        for id in biome_numbers(&biomes) {
            tally.add_biome(bedrock_biome(id));
        }
    }
}

impl Holdings {
    /// Reads one dimension on all cores; `None` when `state` was cancelled. Progress is in
    /// chunks, and a chunk that cannot be read is left out.
    pub fn read(
        world: &OpenWorld,
        dim: Dimension,
        state: &JobState,
    ) -> Result<Option<Holdings>, Error> {
        let chunks = chunks_of(world, dim)?;
        let tallies = for_chunks(&chunks, state, |tally: &mut Tally, pos| match &world.kind {
            Kind::Bedrock(w, _) => add_bedrock(tally, w, dim, pos),
            Kind::Java(w) => {
                if let Ok(Some(chunk)) = w.stored_chunk_signed(dim, pos) {
                    if tally.add_blocks(&chunk.sections) {
                        tally.add_named(chunk.biomes.names().iter().map(String::as_str));
                    }
                    for (pos, text) in &chunk.signs {
                        tally.add_sign(text, *pos);
                    }
                }
            }
            Kind::Synthetic(w) => {
                if let Ok(Some(chunk)) = w.read_chunk(dim, pos)
                    && tally.add_blocks(&chunk.sections)
                {
                    tally.add_named(chunk.biomes.palette.iter().map(String::as_str));
                }
            }
        });
        Ok(tallies.map(|tallies| gather(world, tallies)))
    }
}

/// Puts the threads' tallies together, ids of one name as one block.
fn gather(world: &OpenWorld, tallies: Vec<Tally>) -> Holdings {
    let mut ids: BTreeMap<String, u64> = BTreeMap::new();
    let mut biomes: BTreeMap<(String, String), u64> = BTreeMap::new();
    let mut signs = Vec::new();
    for tally in tallies {
        for (id, n) in tally.blocks {
            *ids.entry(id).or_default() += n;
        }
        for (biome, n) in tally.biomes {
            *biomes.entry(biome).or_default() += n;
        }
        signs.extend(tally.signs);
    }
    // Mods may reuse the game's names, so the namespace is part of what is one.
    let mut blocks: BTreeMap<(String, String), BlockHeld> = BTreeMap::new();
    for (id, n) in ids {
        let name = block_name(world, &id);
        let key = (split_id(&id).0.to_owned(), fold(&name));
        let held = blocks.entry(key).or_insert_with(|| BlockHeld {
            name,
            ids: Vec::new(),
            number: 0,
        });
        held.ids.push(id);
        held.number += n;
    }
    let mut blocks: Vec<BlockHeld> = blocks.into_values().collect();
    blocks.sort_by(|a, b| b.number.cmp(&a.number).then_with(|| a.ids.cmp(&b.ids)));
    let mut biomes: Vec<BiomeHeld> = biomes
        .into_iter()
        .map(|((id, name), chunks)| BiomeHeld { name, id, chunks })
        .collect();
    biomes.sort_by(|a, b| b.chunks.cmp(&a.chunks).then_with(|| a.id.cmp(&b.id)));
    signs.sort_by(|a: &SignHeld, b| (a.pos, &a.text).cmp(&(b.pos, &b.text)));
    Holdings {
        blocks,
        biomes,
        signs,
    }
}
