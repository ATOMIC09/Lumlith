//! A region made ready for a [`crate::RegionScene`] on the CPU, so that a worker can do it.

use std::collections::HashMap;

use crate::region_lamps::{Lamp, inner_block};
use crate::region_table::REGION_BLOCKS;

/// Bricks along x, and along z, of a region.
pub(crate) const REGION_BRICKS: usize = REGION_BLOCKS as usize / 8;
/// Words of a brick of the pool: 512 cells of two bytes.
pub(crate) const BRICK_WORDS: usize = 256;
/// The words before the top grid in a region's block.
pub(crate) const BLOCK_HEAD: usize = 3;
const COLUMNS: usize = REGION_BLOCKS as usize * REGION_BLOCKS as usize;
const UNIFORM: u32 = 1 << 31;

/// One region as words, ready to be uploaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedRegion {
    /// The region's place (x, z).
    pub(crate) pos: [i32; 2],
    /// Bricks along y.
    pub(crate) bricks_y: usize,
    /// The block y just above the highest block a ray can see.
    pub(crate) top: i32,
    /// The block of the word buffer: see the layout in `regions.rs`. A stored brick's entry is one
    /// more than its number in `bricks`.
    pub(crate) block: Vec<u32>,
    /// The cells of the stored bricks, [`BRICK_WORDS`] words each.
    pub(crate) bricks: Vec<u32>,
    /// The cells that give light, in cell order (y, then z, then x).
    pub(crate) lamps: Vec<Lamp>,
}

impl PreparedRegion {
    /// Packs the region at `pos` (x, z) with `bricks_y` bricks of height.
    ///
    /// `brick(bx, by, bz, ids)` gives a brick: `Some(id)` when all its cells are the scene id `id`
    /// (0 for air), else `None` with the 512 ids written, in the order of a scene brick. `column`
    /// gives the 5 tint words of the column (x, z), counted from the region's lowest corner. `top`
    /// is the block y just above the highest block a ray can see.
    pub fn new(
        pos: [i32; 2],
        bricks_y: usize,
        top: i32,
        mut brick: impl FnMut(usize, usize, usize, &mut [u16; 512]) -> Option<u16>,
        mut column: impl FnMut(usize, usize) -> [u32; 5],
    ) -> PreparedRegion {
        let cells = REGION_BRICKS * REGION_BRICKS * bricks_y;
        let mut block = vec![0u32; BLOCK_HEAD];
        block.reserve(cells);
        let mut bricks = Vec::new();
        let mut ids = [0u16; 512];
        for by in 0..bricks_y {
            for bz in 0..REGION_BRICKS {
                for bx in 0..REGION_BRICKS {
                    let one = brick(bx, by, bz, &mut ids)
                        .or_else(|| ids.iter().all(|&v| v == ids[0]).then(|| ids[0]));
                    block.push(match one {
                        Some(0) => 0,
                        Some(id) => UNIFORM | u32::from(id),
                        None => {
                            let pairs = ids.as_chunks::<2>().0.iter();
                            bricks.extend(pairs.map(|c| u32::from(c[0]) | u32::from(c[1]) << 16));
                            (bricks.len() / BRICK_WORDS) as u32
                        }
                    });
                }
            }
        }

        // The distinct tint sets, and per column the number of its set.
        let mut sets: HashMap<[u32; 5], u32> = HashMap::new();
        let mut list: Vec<u32> = Vec::new();
        let mut indices = Vec::with_capacity(COLUMNS);
        for z in 0..REGION_BLOCKS as usize {
            for x in 0..REGION_BLOCKS as usize {
                let tint = column(x, z);
                let next = sets.len() as u32;
                let index = *sets.entry(tint).or_insert_with(|| {
                    list.extend(tint);
                    next
                });
                indices.push(index);
            }
        }
        let wide = sets.len() > 1 << 16;
        if wide {
            block.extend(indices);
        } else {
            let pairs = indices.as_chunks::<2>().0.iter();
            block.extend(pairs.map(|c| c[0] | c[1] << 16));
        }
        block[0] = (bricks_y as u32) << 1 | u32::from(wide);
        block[1] = block.len() as u32;
        block.extend(list);
        PreparedRegion {
            pos,
            bricks_y,
            top,
            block,
            bricks,
            lamps: Vec::new(),
        }
    }

    /// Notes the cells whose scene id `emits` gives light, for the aimed rays, and makes the lists
    /// of those inside the region; without this call the region has no lamps.
    pub fn find_lamps(&mut self, emits: impl Fn(u16) -> bool) {
        self.lamps.clear();
        let cells = REGION_BRICKS * REGION_BRICKS * self.bricks_y;
        let top = &self.block[BLOCK_HEAD..BLOCK_HEAD + cells];
        for (at, &entry) in top.iter().enumerate() {
            let uniform = entry & UNIFORM != 0;
            if entry == 0 || (uniform && !emits(entry as u16)) {
                continue;
            }
            let brick = [
                at % REGION_BRICKS,
                at / (REGION_BRICKS * REGION_BRICKS),
                at / REGION_BRICKS % REGION_BRICKS,
            ];
            for i in 0..512 {
                let id = if uniform {
                    entry as u16
                } else {
                    let word = self.bricks[(entry as usize - 1) * BRICK_WORDS + i / 2];
                    (word >> (16 * (i % 2))) as u16
                };
                if id != 0 && (uniform || emits(id)) {
                    let local = [i % 8, i / 64, i / 8 % 8];
                    self.lamps.push(Lamp {
                        cell: std::array::from_fn(|a| (brick[a] * 8 + local[a]) as u16),
                        model: id - 1,
                    });
                }
            }
        }
        self.lamps
            .sort_unstable_by_key(|l| (l.cell[1], l.cell[2], l.cell[0]));
        if self.block[2] != 0 {
            self.block.truncate(self.block[2] as usize);
            self.block[2] = 0;
        }
        if let Some(lists) = inner_block(self.bricks_y, &self.lamps) {
            self.block[2] = self.block.len() as u32;
            self.block.extend(lists);
        }
    }

    /// The region's place (x, z).
    pub fn pos(&self) -> [i32; 2] {
        self.pos
    }

    /// The block y just above the highest block a ray can see.
    pub fn top(&self) -> i32 {
        self.top
    }

    /// The bytes of its stored bricks.
    pub fn brick_bytes(&self) -> u64 {
        self.bricks.len() as u64 * 4
    }

    /// The bytes of its block in the word buffer: top grid and column tints.
    pub fn word_bytes(&self) -> u64 {
        self.block.len() as u64 * 4
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_region_can_be_handed_to_another_thread() {
        fn send<T: Send + 'static>() {}
        send::<PreparedRegion>();
    }

    #[test]
    fn uniform_bricks_are_not_stored_and_tints_are_shared() {
        let region = PreparedRegion::new(
            [0, 0],
            1,
            8,
            |bx, _, bz, ids| match (bx, bz) {
                (0, 0) => Some(3),
                // All the same, though given cell by cell.
                (1, 0) => {
                    ids.fill(4);
                    None
                }
                (2, 0) => {
                    ids.fill(0);
                    ids[5] = 7;
                    None
                }
                _ => Some(0),
            },
            |x, _| [u32::from(x >= 100), 0, 0, 0, 0],
        );
        let top = &region.block[BLOCK_HEAD..];
        assert_eq!(&top[..4], [UNIFORM | 3, UNIFORM | 4, 1, 0]);
        assert_eq!(region.bricks.len(), BRICK_WORDS);
        assert_eq!(region.bricks[2], 7 << 16);
        let tints = region.block[1] as usize;
        assert_eq!(tints, BLOCK_HEAD + 4096 + COLUMNS / 2);
        assert_eq!(region.block.len(), tints + 10);
        assert_eq!(region.block[0], 1 << 1);
        // Columns 0 and 1 use set 0, columns 100 and 101 set 1.
        let indices = BLOCK_HEAD + 4096;
        assert_eq!(region.block[indices], 0);
        assert_eq!(region.block[indices + 50], 1 | 1 << 16);
    }
}
