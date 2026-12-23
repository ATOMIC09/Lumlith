//! What a point of the isometric view shows: the blocks along its ray, read from the region
//! files the tiles have written.

use std::path::Path;

use iso::{IsoCache, Region, RegionBrick};
use world::{BlockState, Dimension, RegionPos};

use crate::{IsoPlane, OpenWorld};

/// The regions kept in memory.
const HELD: usize = 8;
/// Blocks along one side of a region.
const REGION: i32 = iso::REGION_SIDE;
/// Blocks along one side of a brick.
const BRICK: i32 = 8;

/// The first block a ray of the view meets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IsoHit {
    /// The block.
    pub block: [i32; 3],
    /// Where the ray enters it.
    pub point: [f64; 3],
}

/// Looks up blocks of one dimension and height cut.
pub struct IsoBlocks {
    cache: IsoCache,
    dim: Dimension,
    heights: (i32, i32),
    /// The regions read, the one used last at the end.
    held: Vec<(RegionPos, Region)>,
    /// The regions without a file, as of this question.
    missing: Vec<RegionPos>,
}

impl IsoBlocks {
    /// For the region files in `dir` of `opened`; `None` for a world whose files cannot be told
    /// apart from others, or a cut below the dimension.
    pub fn new(
        opened: &OpenWorld,
        dir: &Path,
        dim: Dimension,
        cut: Option<i32>,
    ) -> Option<IsoBlocks> {
        let stamp = opened.source().stamp()?;
        Some(IsoBlocks {
            cache: IsoCache::new(dir, stamp, cut, iso::MARGIN),
            dim,
            heights: iso::heights(dim, cut).ok()?,
            held: Vec::new(),
            missing: Vec::new(),
        })
    }

    /// The region, from memory or its file; a missing file may be written later.
    fn region(&mut self, at: RegionPos) -> Option<&Region> {
        match self.held.iter().position(|(pos, _)| *pos == at) {
            Some(i) => {
                let found = self.held.remove(i);
                self.held.push(found);
            }
            None if self.missing.contains(&at) => return None,
            None => {
                let Some((region, _)) = self.cache.load(self.dim, at) else {
                    self.missing.push(at);
                    return None;
                };
                if self.held.len() == HELD {
                    self.held.remove(0);
                }
                self.held.push((at, region));
            }
        }
        self.held.last().map(|(_, region)| region)
    }

    /// True when the cell is not air, and `None` when its region cannot be read.
    fn filled(&mut self, cell: [i32; 3]) -> Option<bool> {
        self.cell(cell).map(|cell| cell != 0)
    }

    /// What the cell holds: 0 for air or a hidden one, else one more than its place in the
    /// palette of its region, which is then the one used last.
    fn cell(&mut self, [x, y, z]: [i32; 3]) -> Option<u16> {
        let at = RegionPos {
            x: x.div_euclid(REGION),
            z: z.div_euclid(REGION),
        };
        let low = self.heights.0;
        let region = self.region(at)?;
        let local = [x.rem_euclid(REGION), y - low, z.rem_euclid(REGION)];
        let [bx, by, bz] = local.map(|v| (v / BRICK) as usize);
        let [cx, cy, cz] = local.map(|v| (v % BRICK) as usize);
        Some(match region.brick(bx, by, bz) {
            RegionBrick::Empty | RegionBrick::Hidden => 0,
            RegionBrick::Uniform(cell) => cell,
            RegionBrick::Stored(cells) => cells[(cy << 6) | (cz << 3) | cx],
        })
    }

    /// The first block on the ray through (u, v) of `plane`; `None` when there is none or a
    /// region on the way has no file.
    pub fn hit(&mut self, plane: IsoPlane, uv: [f64; 2]) -> Option<IsoHit> {
        let mut found = None;
        self.walk(plane, uv, |_, block, point| {
            found = Some(IsoHit { block, point });
            false
        });
        found
    }

    /// Gives `take` the states of both layers of each block on the ray through (u, v) of
    /// `plane`, the nearest first, until it returns false.
    pub fn along(
        &mut self,
        plane: IsoPlane,
        uv: [f64; 2],
        mut take: impl FnMut(&BlockState, Option<&BlockState>) -> bool,
    ) {
        self.walk(plane, uv, |entry, _, _| {
            take(&entry.layer0, entry.layer1.as_ref())
        });
    }

    /// Follows that ray and shows `visit` each block on it with its place and where the ray
    /// enters it, until it returns false.
    fn walk(
        &mut self,
        plane: IsoPlane,
        uv: [f64; 2],
        mut visit: impl FnMut(&iso::Entry, [i32; 3], [f64; 3]) -> bool,
    ) {
        self.missing.clear();
        let (low, high) = self.heights;
        // Two points of the ray give its direction.
        let start = plane.at_height(uv, f64::from(high));
        let end = plane.at_height(uv, f64::from(high - 1));
        let step: [f64; 3] = std::array::from_fn(|a| end[a] - start[a]);
        // How far along the ray (in blocks of height) the next border of each axis is.
        let mut cell: [i32; 3] = std::array::from_fn(|a| start[a].floor() as i32);
        cell[1] = high - 1;
        let way = step.map(|d| if d < 0.0 { -1 } else { 1 });
        let apart = step.map(|d| 1.0 / d.abs());
        let mut next: [f64; 3] = std::array::from_fn(|a| {
            let border = if a == 1 {
                f64::from(high - 1)
            } else {
                f64::from(cell[a] + i32::from(way[a] > 0))
            };
            (border - start[a]) / step[a]
        });
        let mut t = 0.0;
        // A region without a file has nothing where the world has no land, so the ray goes on;
        // only when nothing is met is the answer unknown.
        while cell[1] >= low {
            let held = self.cell(cell).filter(|&c| c != 0);
            if let Some((held, (_, region))) = held.zip(self.held.last()) {
                // Just inside, so that its column is that of the block.
                let point = std::array::from_fn(|a| start[a] + step[a] * (t + 1e-6));
                if !visit(&region.palette()[usize::from(held) - 1], cell, point) {
                    return;
                }
            }
            let a = (0..3)
                .min_by(|&a, &b| next[a].total_cmp(&next[b]))
                .unwrap_or(1);
            t = next[a];
            cell[a] += way[a];
            next[a] += apart[a];
        }
    }

    /// The highest block of each column (x, z) that has one and a region file, in the order of
    /// their regions.
    pub fn tops(&mut self, mut columns: Vec<[i32; 2]>) -> Vec<i32> {
        self.missing.clear();
        // Region by region, so that each file is read once.
        columns.sort_unstable_by_key(|c| (c[1].div_euclid(REGION), c[0].div_euclid(REGION)));
        let (low, high) = self.heights;
        columns
            .into_iter()
            .filter_map(|[x, z]| {
                (low..high)
                    .rev()
                    .find(|&y| self.filled([x, y, z]) == Some(true))
            })
            .collect()
    }
}
