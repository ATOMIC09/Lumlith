//! The light levels of the regions of the isometric view, for the game's own light: computed from
//! the world with a rim around the region, and kept in files beside the region files.
//!
//! A region file of the view holds only the bricks that can be seen, so its cells do not tell
//! where light gets; the levels come from the full scene of the region.

use blocks::Registry;
use iso::{IsoCache, REGION_SIDE};
use map::{Reader, open, seal, write_atomic};
use scene::{BRICK, BRICK_CELLS, RenderBox, UNIFORM_BIT, Watch};
use trace::Levels;
use world::{Dimension, RegionPos, WorldSource};

use crate::Packs;

/// The first bytes of every file.
const MAGIC: &[u8; 6] = b"LLLIT\0";
/// The layout of the files and the law of the light; change it whenever either changes.
const VERSION: u32 = 1;
/// The compression level of the files (0 to 9).
const LEVEL: u32 = 6;
/// The blocks read around a region: light reaches 15 of them at most.
const RIM: i32 = 16;
/// Bricks of the rim, and along one side of a region.
const RIM_BRICKS: usize = RIM as usize / BRICK;
const SIDE: usize = REGION_SIDE as usize / BRICK;

/// The levels of one region: an entry per brick (x fastest, then z, then y) and the bricks of more
/// than one value, as [`Levels`] has them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RegionLevels {
    pub pos: RegionPos,
    pub top: Vec<u32>,
    pub pool: Vec<u8>,
}

impl RegionLevels {
    /// Ready for the card.
    pub fn prepared(&self) -> gpu::PreparedLevels {
        gpu::PreparedLevels::new([self.pos.x, self.pos.z], &self.top, &self.pool)
    }
}

/// The lowest block of the box whose levels stand for the region at `pos`, and the one past its
/// highest.
fn around(dim: Dimension, cut: Option<i32>, pos: RegionPos) -> Result<RenderBox, String> {
    let (min_y, max_y) = iso::heights(dim, cut)?;
    let [x, z] = [pos.x, pos.z].map(|p| p * REGION_SIDE);
    RenderBox::new(
        dim,
        [x - RIM, min_y, z - RIM],
        [x + REGION_SIDE + RIM, max_y, z + REGION_SIDE + RIM],
    )
    .map_err(|e| e.to_string())
}

/// Computes the levels of the region at `pos` from the world; `None` when `watch` cancels.
pub(crate) fn region_levels(
    source: &dyn WorldSource,
    packs: &Packs,
    dim: Dimension,
    cut: Option<i32>,
    pos: RegionPos,
    watch: &dyn Watch,
) -> Result<Option<RegionLevels>, String> {
    let mut registry = Registry::new();
    let built = {
        let mut cells = packs.cells(&mut registry);
        scene::build_watched(source, around(dim, cut, pos)?, &mut cells, watch)
    };
    let Some((scene, _)) = built.map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    // Only the Overworld has sky light.
    let open_sky = dim == Dimension::Overworld;
    let Some(levels) = Levels::of(&scene, &registry, open_sky, watch) else {
        return Ok(None);
    };
    Ok(Some(cut_rim(&levels, scene.grid(), pos)))
}

/// The bricks of `levels`, of a box of `grid` bricks, without the rim around the region.
fn cut_rim(levels: &Levels, grid: [usize; 3], pos: RegionPos) -> RegionLevels {
    let [width, height, depth] = grid;
    let mut top = Vec::with_capacity(SIDE * SIDE * height);
    let mut pool = Vec::new();
    for y in 0..height {
        for z in RIM_BRICKS..RIM_BRICKS + SIDE {
            for x in RIM_BRICKS..RIM_BRICKS + SIDE {
                let entry = levels.top()[(y * depth + z) * width + x];
                if entry & UNIFORM_BIT != 0 {
                    top.push(entry);
                } else {
                    let at = entry as usize * BRICK_CELLS;
                    top.push((pool.len() / BRICK_CELLS) as u32);
                    pool.extend_from_slice(&levels.pool()[at..at + BRICK_CELLS]);
                }
            }
        }
    }
    RegionLevels { pos, top, pool }
}

/// The files of the levels of a world, beside its region files and under the same rules.
#[derive(Debug, Clone)]
pub(crate) struct LevelCache {
    regions: IsoCache,
    stamp: Vec<u8>,
    cut: Option<i32>,
}

impl LevelCache {
    /// Beside the files of `regions`, for a world with `stamp`, of levels cut at `cut`.
    pub fn new(regions: IsoCache, stamp: Vec<u8>, cut: Option<i32>) -> LevelCache {
        LevelCache {
            regions,
            stamp,
            cut,
        }
    }

    /// The file of a region: that of its region file, ending in `.lit`.
    fn path(&self, dim: Dimension, pos: RegionPos) -> std::path::PathBuf {
        self.regions.path(dim, pos).with_extension("lit")
    }

    /// What the file says about how the levels were made: the dimension, the place and the cut.
    fn tag(&self, dim: Dimension, pos: RegionPos) -> [u8; 14] {
        let mut tag = [0; 14];
        tag[0] = dim as u8;
        tag[1..5].copy_from_slice(&pos.x.to_le_bytes());
        tag[5..9].copy_from_slice(&pos.z.to_le_bytes());
        tag[9] = u8::from(self.cut.is_some());
        tag[10..].copy_from_slice(&self.cut.unwrap_or(0).to_le_bytes());
        tag
    }

    /// Whether a file of the region's levels is there.
    pub fn has(&self, dim: Dimension, pos: RegionPos) -> bool {
        self.path(dim, pos).is_file()
    }

    /// The levels from their file; `None` when there is no usable one.
    pub fn load(&self, dim: Dimension, pos: RegionPos) -> Option<RegionLevels> {
        let bytes = std::fs::read(self.path(dim, pos)).ok()?;
        let data = open(&bytes, MAGIC, VERSION, &self.tag(dim, pos), &self.stamp).ok()?;
        let mut r = Reader::new(&data);
        let (min_y, max_y) = iso::heights(dim, self.cut).ok()?;
        let cells = SIDE * SIDE * ((max_y - min_y) as usize).div_ceil(BRICK);
        let top: Vec<u32> = r
            .take(cells * 4)
            .ok()?
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_le_bytes(*b))
            .collect();
        let stored = top.iter().filter(|&&e| e & UNIFORM_BIT == 0).count();
        let pool = r.take(stored * BRICK_CELLS).ok()?.to_vec();
        let in_pool = |&e: &u32| e & UNIFORM_BIT != 0 || (e as usize) < stored;
        (r.is_done() && top.iter().all(in_pool)).then_some(RegionLevels { pos, top, pool })
    }

    /// Writes the file of `levels`.
    pub fn store(&self, dim: Dimension, levels: &RegionLevels) -> std::io::Result<()> {
        let mut data: Vec<u8> = levels.top.iter().flat_map(|e| e.to_le_bytes()).collect();
        data.extend_from_slice(&levels.pool);
        let tag = self.tag(dim, levels.pos);
        let bytes = seal(MAGIC, VERSION, &tag, &self.stamp, &data, LEVEL);
        write_atomic(&self.path(dim, levels.pos), &bytes)
    }
}

#[cfg(test)]
mod tests;
