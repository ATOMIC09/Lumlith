//! Every place of one block or biome: the number, the nearest ones and the chunks.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use ::bedrock::biomes::read_chunk_biomes;
use world::{ChunkPos, Dimension, Section, SectionLayer, WorldSource};

use super::groups::{BlockGroup, Columns, Part, cell_masks, each_block, join, split};
use super::read::biome_numbers;
use super::{bedrock_biome, block_name, chunks_of, fold, for_chunks, split_id, words};
use crate::facts_count::is_block;
use crate::{Error, JobState, Kind, OpenWorld};

/// The most positions [`OpenWorld::spots`] gives.
pub const MOST_SPOTS: usize = 10_000;

/// What to find the places of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sought<'a> {
    /// A block by id, with or without `minecraft:`, or by its readable name; the ids of one
    /// name are found together.
    Block(&'a str),
    /// A biome by identifier or readable name.
    Biome(&'a str),
}

/// Where something is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spots {
    /// The blocks, or for a biome the columns.
    pub total: u64,
    /// The [`MOST_SPOTS`] nearest, nearest first by x and z: x, y, z.
    pub nearest: Vec<[i32; 3]>,
    /// Every chunk that has some, with its number, in order of position.
    pub chunks: Vec<(ChunkPos, u32)>,
    /// For a block all groups of blocks that stand close together, by their nearest block;
    /// their numbers add up to `total`. Empty for a biome.
    pub groups: Vec<BlockGroup>,
    /// The x and z asked from.
    pub(super) near: [i32; 2],
}

/// The square of the distance, then x, z and y, so that equals have one order.
pub(super) type Key = (u64, i32, i32, i32);

/// What one thread has found. The nearest are cut back before they are twice too many.
#[derive(Default)]
pub(super) struct Found {
    total: u64,
    nearest: Vec<Key>,
    chunks: Vec<(ChunkPos, u32)>,
    parts: Vec<Part>,
    /// Which ids and biome names are the sought one, so each is worked out once.
    matches: HashMap<String, bool>,
}

fn square(a: i64) -> u64 {
    a.unsigned_abs().saturating_pow(2)
}

/// The square of the distance from `near` to the nearest column of a chunk.
fn chunk_distance(pos: ChunkPos, near: [i32; 2]) -> u64 {
    let axis = |chunk: i32, at: i32| {
        let low = i64::from(chunk) * 16;
        let at = i64::from(at);
        square(at - at.clamp(low, low + 15))
    };
    axis(pos.x, near[0]).saturating_add(axis(pos.z, near[1]))
}

impl Found {
    /// Keeps the nearest [`MOST_SPOTS`] only; `bound` becomes the distance no other thread
    /// needs to look beyond.
    fn cut(&mut self, bound: &AtomicU64) {
        if self.nearest.len() > MOST_SPOTS {
            self.nearest.select_nth_unstable(MOST_SPOTS - 1);
            self.nearest.truncate(MOST_SPOTS);
        }
        if self.nearest.len() == MOST_SPOTS
            && let Some(last) = self.nearest.iter().max()
        {
            bound.fetch_min(last.0, Ordering::Relaxed);
        }
    }

    /// For each entry of the palette of a layer whether it is a sought block.
    pub(super) fn wanted(&mut self, layer: &SectionLayer, is: &dyn Fn(&str) -> bool) -> Vec<bool> {
        layer
            .palette
            .iter()
            .map(|state| {
                let name = state.name.as_str();
                match self.matches.get(name) {
                    Some(&yes) => yes,
                    None => {
                        let yes = is_block(name) && is(name);
                        self.matches.insert(name.to_owned(), yes);
                        yes
                    }
                }
            })
            .collect()
    }

    pub(super) fn push(&mut self, [x, y, z]: [i32; 3], near: [i32; 2], bound: &AtomicU64) {
        let axis = |v: i32, at: i32| square(i64::from(v) - i64::from(at));
        let distance = axis(x, near[0]).saturating_add(axis(z, near[1]));
        if distance <= bound.load(Ordering::Relaxed) {
            self.nearest.push((distance, x, z, y));
            if self.nearest.len() >= 2 * MOST_SPOTS {
                self.cut(bound);
            }
        }
    }

    fn add_chunk(&mut self, pos: ChunkPos, number: u64) {
        if number > 0 {
            self.total += number;
            let number = u32::try_from(number).unwrap_or(u32::MAX);
            self.chunks.push((pos, number));
        }
    }
}

/// The blocks of layer 0 of a chunk whose ids `is` says yes to.
pub(super) fn find_blocks(
    found: &mut Found,
    sections: &[Section],
    pos: ChunkPos,
    near: [i32; 2],
    bound: &AtomicU64,
    is: &dyn Fn(&str) -> bool,
) {
    let mut number = 0;
    // Positions of a chunk that is too far are not listed, only counted and grouped.
    let close = chunk_distance(pos, near) <= bound.load(Ordering::Relaxed);
    let mut columns = None;
    for section in sections {
        let Some(layer) = section.layers.first() else {
            continue;
        };
        let wanted = found.wanted(layer, is);
        if !wanted.contains(&true) {
            continue;
        }
        let cells = cell_masks(&layer.indices, &wanted);
        number += cells.iter().map(|m| u64::from(m.count_ones())).sum::<u64>();
        let y = i32::from(section.y);
        let columns = columns.get_or_insert_with(|| Columns::new(pos, near));
        split(&cells, columns, [pos.x, y, pos.z], &mut found.parts);
        if close {
            let base = [pos.x * 16, y * 16, pos.z * 16];
            for (cell, &mask) in cells.iter().enumerate() {
                each_block(base, cell, mask, |at| found.push(at, near, bound));
            }
        }
    }
    found.add_chunk(pos, number);
}

/// Says of a block id whether it is the sought block.
pub(super) fn is_sought<'a>(
    world: &'a OpenWorld,
    what: &'a str,
) -> impl Fn(&str) -> bool + Send + Sync + 'a {
    let (space, path) = split_id(what);
    let name = fold(&block_name(world, what));
    let typed = fold(path);
    move |id: &str| {
        let held = fold(&block_name(world, id));
        split_id(id).0 == space && (held == name || held == typed)
    }
}

/// The sections of a chunk, when it can be read.
pub(super) fn sections_of(
    world: &OpenWorld,
    dim: Dimension,
    pos: ChunkPos,
) -> Option<Vec<Section>> {
    match &world.kind {
        Kind::Java(w) => w.stored_chunk(dim, pos).ok().flatten().map(|c| c.0),
        _ => world
            .source()
            .read_chunk(dim, pos)
            .ok()
            .flatten()
            .map(|c| c.sections),
    }
}

/// The height of the highest block of each column of a chunk, index `(z << 4) | x`.
fn surface(sections: &[Section]) -> [Option<i32>; 256] {
    let mut top = [None; 256];
    let mut left = 256;
    // Sections come lowest first.
    for section in sections.iter().rev() {
        let Some(layer) = section.layers.first() else {
            continue;
        };
        let solid: Vec<bool> = layer.palette.iter().map(|s| is_block(&s.name)).collect();
        if !solid.contains(&true) {
            continue;
        }
        for cell in (0..4096usize).rev() {
            let column = cell & 255;
            let entry = layer.indices.get(cell).copied().unwrap_or(0);
            if top[column].is_none() && solid.get(usize::from(entry)) == Some(&true) {
                top[column] = Some(i32::from(section.y) * 16 + (cell >> 8) as i32);
                left -= 1;
            }
        }
        if left == 0 {
            break;
        }
    }
    top
}

/// The columns of a chunk that are in a biome, at the height of the surface; a column that has
/// it only below, as with cave biomes, counts at its highest height there. `is` says whether
/// the biome at x, y, z is the sought one; `bottom` is the lowest height looked at.
pub(super) fn find_columns(
    found: &mut Found,
    sections: &[Section],
    pos: ChunkPos,
    near: [i32; 2],
    bound: &AtomicU64,
    is: &dyn Fn(usize, i32, usize) -> bool,
) {
    let Some(bottom) = sections.first().map(|s| i32::from(s.y) * 16) else {
        return;
    };
    let mut number = 0;
    for (column, top) in surface(sections).into_iter().enumerate() {
        let Some(top) = top else {
            continue;
        };
        let (x, z) = (column & 15, column >> 4);
        // Biomes are stored in cells of four blocks; the top of each is asked below the
        // surface.
        let below = (bottom.div_euclid(4)..top.div_euclid(4))
            .rev()
            .map(|cell| cell * 4 + 3);
        if let Some(y) = std::iter::once(top).chain(below).find(|&y| is(x, y, z)) {
            number += 1;
            found.push(
                [pos.x * 16 + x as i32, y, pos.z * 16 + z as i32],
                near,
                bound,
            );
        }
    }
    found.add_chunk(pos, number);
}

impl OpenWorld {
    /// Every place of a block or biome in one dimension, on all cores, the positions nearest to
    /// `near` (x and z); `None` when `state` was cancelled. It never holds more than a few times
    /// [`MOST_SPOTS`] positions for each thread.
    pub fn spots(
        &self,
        dim: Dimension,
        sought: Sought<'_>,
        near: [i32; 2],
        state: &JobState,
    ) -> Result<Option<Spots>, Error> {
        let chunks = chunks_of(self, dim)?;
        let bound = AtomicU64::new(u64::MAX);
        let parts = match sought {
            Sought::Block(what) => {
                let is = is_sought(self, what);
                for_chunks(&chunks, state, |found: &mut Found, pos| {
                    if let Some(sections) = sections_of(self, dim, pos) {
                        find_blocks(found, &sections, pos, near, &bound, &is);
                    }
                })
            }
            Sought::Biome(what) => {
                let typed = fold(what.strip_prefix("minecraft:").unwrap_or(what));
                let is = |id: &str, name: &str| fold(id) == typed || fold(name) == typed;
                let is_named = |full: &str| {
                    let id = full.strip_prefix("minecraft:").unwrap_or(full);
                    is(id, &words(split_id(id).1))
                };
                for_chunks(&chunks, state, |found: &mut Found, pos| match &self.kind {
                    Kind::Bedrock(w, _) => {
                        let Ok(Some(biomes)) = read_chunk_biomes(w, dim, pos) else {
                            return;
                        };
                        let ids: Vec<i32> = biome_numbers(&biomes)
                            .into_iter()
                            .filter(|&id| {
                                let (identifier, name) = bedrock_biome(id);
                                is(&identifier, &name)
                            })
                            .collect();
                        if ids.is_empty() {
                            return;
                        }
                        if let Ok(Some(chunk)) = WorldSource::read_chunk(w.as_ref(), dim, pos) {
                            let at =
                                |x, y, z| biomes.id_at(x, y, z).is_some_and(|id| ids.contains(&id));
                            find_columns(found, &chunk.sections, pos, near, &bound, &at);
                        }
                    }
                    Kind::Java(w) => {
                        let Ok(Some((sections, biomes))) = w.stored_chunk(dim, pos) else {
                            return;
                        };
                        let ids: Vec<i32> = biomes
                            .names()
                            .iter()
                            .filter(|n| is_named(n))
                            .map(|n| i32::from(java::biomes::id_of(n)))
                            .collect();
                        if ids.is_empty() {
                            return;
                        }
                        let at =
                            |x, y, z| biomes.id_at(x, y, z).is_some_and(|id| ids.contains(&id));
                        find_columns(found, &sections, pos, near, &bound, &at);
                    }
                    Kind::Synthetic(w) => {
                        if let Ok(Some(chunk)) = w.read_chunk(dim, pos) {
                            let at = |x, _, z| is_named(chunk.biomes.get(x, z));
                            find_columns(found, &chunk.sections, pos, near, &bound, &at);
                        }
                    }
                })
            }
        };
        Ok(parts.map(|parts| Spots {
            near,
            ..gather(parts, &bound)
        }))
    }
}

/// Puts the threads' finds together.
pub(super) fn gather(parts: Vec<Found>, bound: &AtomicU64) -> Spots {
    let mut all = Found::default();
    for part in parts {
        all.total += part.total;
        all.nearest.extend(part.nearest);
        all.chunks.extend(part.chunks);
        all.parts.extend(part.parts);
        all.cut(bound);
    }
    all.nearest.sort_unstable();
    all.chunks.sort_unstable_by_key(|c| c.0);
    Spots {
        total: all.total,
        nearest: all.nearest.iter().map(|&(_, x, z, y)| [x, y, z]).collect(),
        chunks: all.chunks,
        groups: join(all.parts),
        near: [0; 2],
    }
}
