//! The light levels of the regions of a [`crate::RegionScene`], in a buffer of their own
//! (`shaders/fancy_region.wgsl`): the place table, the flags of the scene ids and a block per
//! region.

use std::collections::BTreeMap;

use crate::region_data::REGION_BRICKS;
use crate::region_store::{SharedTable, Words};
use crate::region_table::{TABLE_SIDE, table};

const UNIFORM: u32 = 1 << 31;
/// Words of a stored brick: 512 cells of one byte.
const BRICK_WORDS: usize = 128;

/// The light levels of one region as words, ready to be uploaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedLevels {
    pos: [i32; 2],
    pub(crate) bricks_y: usize,
    /// The top grid, then the stored bricks.
    block: Vec<u32>,
}

impl PreparedLevels {
    /// The levels of the region at `pos` (x, z). `top` has an entry per brick of the region (64 x
    /// bricks high x 64, x fastest, then z, then y), as [`trace::Levels::top`] has them: the high
    /// bit and the byte of a brick of one value, else the number of the brick in `pool`, whose
    /// bricks are 512 bytes each.
    pub fn new(pos: [i32; 2], top: &[u32], pool: &[u8]) -> PreparedLevels {
        let cells = top.len();
        let mut block = Vec::with_capacity(cells + pool.len() / 4);
        block.extend(top.iter().map(|&e| {
            if e & UNIFORM != 0 {
                e
            } else {
                (cells + e as usize * BRICK_WORDS) as u32
            }
        }));
        let words = pool.as_chunks::<4>().0;
        block.extend(words.iter().map(|w| u32::from_le_bytes(*w)));
        PreparedLevels {
            pos,
            bricks_y: cells / (REGION_BRICKS * REGION_BRICKS),
            block,
        }
    }

    /// The region's place (x, z).
    pub fn pos(&self) -> [i32; 2] {
        self.pos
    }

    /// The bytes it takes on the card.
    pub fn bytes(&self) -> u64 {
        self.block.len() as u64 * 4
    }
}

/// The buffer of the levels and what is in it.
pub(crate) struct LevelStore {
    words: Words,
    places: u32,
    flags: SharedTable,
    /// Per region its block and its length.
    held: BTreeMap<[i32; 2], (u32, u32)>,
}

impl LevelStore {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<LevelStore, String> {
        let mut words = Words::new(device, queue);
        // The place table comes first, so that it is at word 0.
        let places = words.alloc((TABLE_SIDE * TABLE_SIDE) as u32)?;
        let flags = SharedTable::new(&mut words, 256)?;
        Ok(LevelStore {
            words,
            places,
            flags,
            held: BTreeMap::new(),
        })
    }

    /// Makes sure that `more` flags can be added; false when the buffer has no room.
    pub fn reserve_flags(&mut self, more: usize) -> Result<bool, String> {
        let fits = self.flags.reserve(&mut self.words, more)?;
        if fits || !self.held.is_empty() {
            return Ok(fits);
        }
        let flags = std::slice::from_mut(&mut self.flags);
        SharedTable::pack(&mut self.words, flags, &[more])
    }

    pub fn add_flags(&mut self, flags: &[u32]) -> Result<(), String> {
        self.flags.append(&mut self.words, flags)
    }

    pub fn add(&mut self, levels: &PreparedLevels) -> Result<(), String> {
        if self.held.contains_key(&levels.pos) {
            return Err("the levels of the region are there already".to_string());
        }
        let len = levels.block.len() as u32;
        let block = self.words.alloc(len)?;
        self.words.write(block, &levels.block);
        self.held.insert(levels.pos, (block, len));
        Ok(())
    }

    pub fn remove(&mut self, pos: [i32; 2]) -> bool {
        let Some((block, len)) = self.held.remove(&pos) else {
            return false;
        };
        self.words.free(block, len);
        true
    }

    /// Writes the place table for a table whose corner is at `origin`.
    pub fn write_places(&self, origin: [i32; 2]) {
        let blocks = self.held.iter().map(|(&pos, b)| (pos, b.0)).collect();
        self.words
            .write(self.places, &table(origin, &blocks).places);
    }

    /// The buffer and where the flags begin in it, as they are now.
    pub fn bound(&self) -> (wgpu::Buffer, u32) {
        (self.words.buffer.clone(), self.flags.at)
    }

    pub fn buffer_bytes(&self) -> u64 {
        self.words.buffer.size()
    }

    pub fn limit_to(&mut self, bytes: u64) {
        self.words
            .limit_to(u32::try_from(bytes / 4).unwrap_or(u32::MAX));
    }
}
