//! Blocks that stand close together as one group. The world is cut into cells of 4 x 4 x 4
//! blocks, and cells with the sought block that touch by a face, an edge or a corner are one.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicU64;

use rayon::prelude::*;
use world::{ChunkPos, Dimension, Section};

use super::spots::{Found, Key, gather, is_sought, sections_of};
use super::{MOST_SPOTS, Sought, Spots, for_chunks};
use crate::facts_count::key_order;
use crate::{Error, JobState, OpenWorld};
use trace::Watch;

/// Blocks that stand close together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockGroup {
    /// The blocks in it.
    pub number: u64,
    /// Its block nearest to the place asked from: x, y, z.
    pub nearest: [i32; 3],
    /// The cells it covers: a section as x, y, z and one bit for each cell of it.
    cells: Vec<([i32; 3], u64)>,
}

/// The cells of one section that are joined inside it.
#[derive(Clone, Copy)]
pub(super) struct Part {
    /// The section: x, y, z.
    at: [i32; 3],
    mask: u64,
    number: u32,
    nearest: Key,
}

/// The sought blocks of a section, one mask for each cell: cell `y << 4 | z << 2 | x` of the
/// section, and in it bit `y << 4 | z << 2 | x` for the block.
pub(super) type CellMasks = [u64; 64];

/// The masks of the blocks whose palette entry is wanted.
pub(super) fn cell_masks(indices: &[u16], wanted: &[bool]) -> CellMasks {
    if indices.is_empty() {
        let all = wanted.first() == Some(&true);
        return [if all { u64::MAX } else { 0 }; 64];
    }
    let mut sought = (0..wanted.len()).filter(|&i| wanted[i]);
    match (sought.next(), sought.next()) {
        // One entry, the usual case, is compared many blocks at a time.
        (Some(one), None) => {
            let one = one as u16;
            masks_of(indices, |entry| entry == one)
        }
        _ => masks_of(indices, |entry| {
            wanted.get(usize::from(entry)) == Some(&true)
        }),
    }
}

/// [`cell_masks`] by rows of 16 blocks along x.
fn masks_of(indices: &[u16], is: impl Fn(u16) -> bool) -> CellMasks {
    let mut cells = [0; 64];
    for (row, entries) in indices.as_chunks::<16>().0.iter().take(256).enumerate() {
        let mut bits = 0u32;
        for (x, &entry) in entries.iter().enumerate() {
            bits |= u32::from(is(entry)) << x;
        }
        if bits == 0 {
            continue;
        }
        let (z, y) = (row & 15, row >> 4);
        let first = (z >> 2) << 2 | (y >> 2) << 4;
        let shift = (y & 3) * 16 + (z & 3) * 4;
        for x in 0..4 {
            cells[first + x] |= u64::from(bits >> (4 * x) & 15) << shift;
        }
    }
    cells
}

/// Calls `add` with x, y, z of every block of a cell, in a section whose lowest corner is `base`.
pub(super) fn each_block(
    base: [i32; 3],
    cell: usize,
    mut mask: u64,
    mut add: impl FnMut([i32; 3]),
) {
    let cell = cell as i32;
    while mask != 0 {
        let bit = mask.trailing_zeros() as i32;
        mask &= mask - 1;
        add([
            base[0] + (cell & 3) * 4 + (bit & 3),
            base[1] + (cell >> 4) * 4 + (bit >> 4),
            base[2] + (cell >> 2 & 3) * 4 + (bit >> 2 & 3),
        ]);
    }
}

/// For the 16 columns of cells of a chunk their 16 columns of blocks, nearest first: the
/// distance, the place as `x << 8 | z << 4`, which sorts the same as [`Key`] does, and the
/// bit of the column in a cell.
pub(super) struct Columns([[(u64, u16, u8); 16]; 16]);

impl Columns {
    pub(super) fn new(pos: ChunkPos, near: [i32; 2]) -> Self {
        let square = |chunk: i32, i: usize, at: i32| {
            let d = i64::from(chunk) * 16 + i as i64 - i64::from(at);
            d.unsigned_abs().saturating_pow(2)
        };
        Self(std::array::from_fn(|cells| {
            let mut columns = std::array::from_fn(|bit| {
                let x = (cells & 3) * 4 + (bit & 3);
                let z = (cells >> 2) * 4 + (bit >> 2);
                let distance = square(pos.x, x, near[0]).saturating_add(square(pos.z, z, near[1]));
                (distance, (x << 8 | z << 4) as u16, bit as u8)
            });
            columns.sort_unstable();
            columns
        }))
    }

    /// The distance and place (`x << 8 | z << 4 | y`) of the nearest block of a cell that has
    /// some.
    fn nearest(&self, cell: usize, mask: u64) -> (u64, u16) {
        let held = (mask | mask >> 16 | mask >> 32 | mask >> 48) as u16;
        let columns = &self.0[cell & 15];
        let (distance, place, bit) = columns
            .iter()
            .copied()
            .find(|c| held >> c.2 & 1 == 1)
            .unwrap_or(columns[0]);
        let y = (mask >> bit & 0x0001_0001_0001_0001).trailing_zeros() / 16;
        (distance, place | ((cell >> 4) as u32 * 4 + y) as u16)
    }
}

/// Splits the section at `at` into its separate parts.
pub(super) fn split(cells: &CellMasks, columns: &Columns, at: [i32; 3], out: &mut Vec<Part>) {
    let held = cells
        .iter()
        .enumerate()
        .fold(0, |held, (i, &m)| held | u64::from(m != 0) << i);
    let mut rest: u64 = held;
    while rest != 0 {
        let mut mask = rest.isolate_lowest_one();
        loop {
            let grown = grow(mask, [true; 3]) & held;
            if grown == mask {
                break;
            }
            mask = grown;
        }
        rest &= !mask;
        let mut number = 0;
        let mut nearest = (u64::MAX, u16::MAX);
        let mut left = mask;
        while left != 0 {
            let cell = left.trailing_zeros() as usize;
            left &= left - 1;
            number += cells[cell].count_ones();
            nearest = nearest.min(columns.nearest(cell, cells[cell]));
        }
        let (distance, place) = nearest;
        let place = i32::from(place);
        let key = (
            distance,
            at[0] * 16 + (place >> 8),
            at[2] * 16 + (place >> 4 & 15),
            at[1] * 16 + (place & 15),
        );
        out.push(Part {
            at,
            mask,
            number,
            nearest: key,
        });
    }
}

/// The cells with coordinate 0 along x, z and y, and the step from one cell to the next.
const FIRST: [(u64, u32); 3] = [
    (0x1111_1111_1111_1111, 1),
    (0x000F_000F_000F_000F, 4),
    (0x0000_0000_0000_FFFF, 16),
];

/// The cells and their neighbours along the axes that are on: x, z, y.
fn grow(mut mask: u64, on: [bool; 3]) -> u64 {
    for ((first, step), on) in FIRST.into_iter().zip(on) {
        if on {
            let last = first << (3 * step);
            mask |= (mask & !last) << step | (mask & !first) >> step;
        }
    }
    mask
}

/// The cells of the section `to` (-1, 0 or 1 along x, z, y) that touch a cell of `mask`.
fn touching(mut mask: u64, to: [i32; 3]) -> u64 {
    for ((first, step), to) in FIRST.into_iter().zip(to) {
        match to {
            1 => mask = (mask >> (3 * step)) & first,
            -1 => mask = (mask & first) << (3 * step),
            _ => {}
        }
    }
    grow(mask, to.map(|t| t == 0))
}

fn root(parents: &mut [usize], mut at: usize) -> usize {
    while parents[at] != at {
        parents[at] = parents[parents[at]];
        at = parents[at];
    }
    at
}

/// Joins the parts of neighbouring sections that touch, sorted by their nearest block.
pub(super) fn join(mut parts: Vec<Part>) -> Vec<BlockGroup> {
    // The order the threads found them in must not show.
    parts.par_sort_unstable_by_key(|p| (p.at, p.mask.trailing_zeros()));
    // Half of the 26 directions, those that lead on in the order of the sections: the other
    // half is seen from the other section. A direction is x, y, z.
    let directions: Vec<[i32; 3]> = (14..27)
        .map(|n| [n / 9 - 1, n / 3 % 3 - 1, n % 3 - 1])
        .collect();
    // The neighbour in one direction only moves forward through the sorted parts.
    let mut cursors = [0; 13];
    let mut parents: Vec<usize> = (0..parts.len()).collect();
    for (i, part) in parts.iter().enumerate() {
        for (&[x, y, z], cursor) in directions.iter().zip(&mut cursors) {
            let at = [part.at[0] + x, part.at[1] + y, part.at[2] + z];
            while parts.get(*cursor).is_some_and(|p| p.at < at) {
                *cursor += 1;
            }
            let mut other = *cursor;
            if parts.get(other).is_none_or(|p| p.at != at) {
                continue;
            }
            let reach = touching(part.mask, [x, z, y]);
            while let Some(p) = parts.get(other).filter(|p| p.at == at) {
                if p.mask & reach != 0 {
                    let (a, b) = (root(&mut parents, i), root(&mut parents, other));
                    parents[a] = b;
                }
                other += 1;
            }
        }
    }
    let mut groups: HashMap<usize, (Key, BlockGroup)> = HashMap::new();
    for (i, part) in parts.iter().enumerate() {
        let (key, group) = groups.entry(root(&mut parents, i)).or_insert_with(|| {
            let group = BlockGroup {
                number: 0,
                nearest: [0; 3],
                cells: Vec::new(),
            };
            (part.nearest, group)
        });
        *key = part.nearest.min(*key);
        group.number += u64::from(part.number);
        group.cells.push((part.at, part.mask));
    }
    let mut groups: Vec<(Key, BlockGroup)> = groups.into_values().collect();
    groups.sort_unstable_by_key(|g| g.0);
    groups
        .into_iter()
        .map(|((_, x, z, y), mut group)| {
            group.nearest = [x, y, z];
            group
        })
        .collect()
}

/// Whether the block at x, y, z lies in one of the cells.
fn in_cells(cells: &HashMap<[i32; 3], u64>, [x, y, z]: [i32; 3]) -> bool {
    let at = [x >> 4, y >> 4, z >> 4];
    let cell = (x >> 2 & 3) | (z >> 2 & 3) << 2 | (y >> 2 & 3) << 4;
    cells.get(&at).is_some_and(|mask| mask >> cell & 1 == 1)
}

/// The sought blocks of a chunk that lie in the cells.
fn add_blocks(
    found: &mut Found,
    sections: &[Section],
    pos: ChunkPos,
    cells: &HashMap<[i32; 3], u64>,
    near: [i32; 2],
    bound: &AtomicU64,
    is: &dyn Fn(&str) -> bool,
) {
    for section in sections {
        let y = i32::from(section.y);
        let Some(&group) = cells.get(&[pos.x, y, pos.z]) else {
            continue;
        };
        let Some(layer) = section.layers.first() else {
            continue;
        };
        let wanted = found.wanted(layer, is);
        let base = [pos.x * 16, y * 16, pos.z * 16];
        for (cell, mask) in cell_masks(&layer.indices, &wanted).into_iter().enumerate() {
            if group >> cell & 1 == 1 {
                each_block(base, cell, mask, |at| found.push(at, near, bound));
            }
        }
    }
}

impl OpenWorld {
    /// The blocks of group `index` of `spots`, which [`OpenWorld::spots`] gave for the same
    /// `dim` and `sought`: nearest first, at most [`MOST_SPOTS`]; `None` when `state` was
    /// cancelled. The world is read only when `spots.nearest` does not hold all blocks.
    pub fn group_blocks(
        &self,
        dim: Dimension,
        sought: Sought<'_>,
        spots: &Spots,
        index: usize,
        state: &JobState,
    ) -> Result<Option<Vec<[i32; 3]>>, Error> {
        if state.cancelled() {
            return Ok(None);
        }
        let (Some(group), Sought::Block(what)) = (spots.groups.get(index), sought) else {
            return Ok(Some(Vec::new()));
        };
        let cells: HashMap<[i32; 3], u64> =
            group
                .cells
                .iter()
                .fold(HashMap::new(), |mut all, &(at, m)| {
                    *all.entry(at).or_default() |= m;
                    all
                });
        if spots.total <= MOST_SPOTS as u64 {
            let held = spots.nearest.iter().copied();
            return Ok(Some(held.filter(|&p| in_cells(&cells, p)).collect()));
        }
        let chunks: HashSet<(i32, i32)> = cells.keys().map(|&[x, _, z]| (x, z)).collect();
        let mut chunks: Vec<ChunkPos> =
            chunks.into_iter().map(|(x, z)| ChunkPos { x, z }).collect();
        if self.bedrock().is_some() {
            chunks.sort_by_key(|&pos| key_order(pos));
        } else {
            chunks.sort_unstable();
        }
        let is = is_sought(self, what);
        let bound = AtomicU64::new(u64::MAX);
        let parts = for_chunks(&chunks, state, |found: &mut Found, pos| {
            if let Some(sections) = sections_of(self, dim, pos) {
                add_blocks(found, &sections, pos, &cells, spots.near, &bound, &is);
            }
        });
        Ok(parts.map(|parts| gather(parts, &bound).nearest))
    }
}
