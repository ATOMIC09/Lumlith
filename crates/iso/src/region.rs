//! One region of the isometric view: the bricks that can be seen, the cells in them and the
//! biomes of the columns, so that the region can be drawn without the world.

use std::collections::HashMap;

use blocks::surface::{ColumnTints, TINT_MARGIN, TintColours, blend_columns};
use blocks::{Context, ModelId};
use map::NO_BIOME;
use scene::{BRICK, BRICK_CELLS, CellModels, RenderBox, Scene};
use world::{BlockState, Dimension, RegionPos};

use crate::ALL_SIDES;
#[cfg(doc)]
use crate::Direction;

/// Blocks along one side of a region.
pub const REGION_SIDE: i32 = map::REGION_BLOCKS as i32;
/// Blocks read around a region, for what rays meet before they get there.
pub const MARGIN: i32 = 32;
/// Bricks along x, and along z, of a region.
pub(crate) const GRID_SIDE: usize = map::REGION_BLOCKS / BRICK;
/// Columns along one side of the biome grid: the region and the tint blend's margin around it.
pub(crate) const BIOME_SIDE: usize = map::REGION_BLOCKS + 2 * TINT_MARGIN;

/// Entries of the brick grid. 0 is an empty brick; any other value without a flag is one more
/// than the index of a stored brick in the pool.
pub(crate) const UNIFORM: u32 = 1 << 31;
pub(crate) const HIDDEN: u32 = 1 << 30;

/// The lowest block of a dimension and the one past its highest, cut after block `cut`.
pub fn heights(dim: Dimension, cut: Option<i32>) -> Result<(i32, i32), String> {
    let (min, max) = match dim {
        Dimension::Overworld => (-64, 320),
        Dimension::Nether => (0, 128),
        Dimension::End => (0, 256),
    };
    let max = cut.map_or(max, |y| y.saturating_add(1).min(max));
    if max <= min {
        return Err(format!(
            "the cut lies below the dimension, which starts at {min}"
        ));
    }
    Ok((min, max))
}

/// What a cell of a region is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The state of layer 0.
    pub layer0: BlockState,
    /// The state of layer 1, `None` for air.
    pub layer1: Option<BlockState>,
    /// The neighbour context.
    pub ctx: Context,
}

/// Counts of one region, by models as a scene would count them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Chunks of the region the world has.
    pub chunks: u64,
    /// Bricks whose cells are not all the same, seen or not.
    pub stored: u64,
    /// Those of them that are kept.
    pub kept: u64,
    /// Kept bricks of one model that is not air.
    pub uniform: u64,
    /// Bricks no ray sees, air ones included.
    pub hidden: u64,
}

/// One brick of a region; cells are 0 for air, else one more than an index into the palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionBrick<'a> {
    /// Seen, and all air.
    Empty,
    /// No ray of the view gets here.
    Hidden,
    /// Every cell is this.
    Uniform(u16),
    /// 512 cells in the order of a scene brick.
    Stored(&'a [u16]),
}

/// The visible part of one region of 512 x 512 blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Region {
    pub(crate) dim: Dimension,
    pub(crate) pos: RegionPos,
    pub(crate) cut: Option<i32>,
    pub(crate) margin: i32,
    /// The directions whose bricks are here, see [`Direction::bit`].
    pub(crate) sides: u8,
    pub(crate) counts: Counts,
    pub(crate) palette: Vec<Entry>,
    /// The brick grid, x fastest, then z, then y; see [`UNIFORM`] and [`HIDDEN`].
    pub(crate) bricks: Vec<u32>,
    pub(crate) pool: Vec<u16>,
    /// Biome ids of `BIOME_SIDE` x `BIOME_SIDE` columns, x fastest.
    pub(crate) biomes: Vec<u16>,
}

impl Region {
    /// The dimension.
    pub fn dim(&self) -> Dimension {
        self.dim
    }

    /// The region's place.
    pub fn pos(&self) -> RegionPos {
        self.pos
    }

    /// The highest block that is there, when the region was scanned with a height cut.
    pub fn cut(&self) -> Option<i32> {
        self.cut
    }

    /// The directions whose bricks the region holds, as bits of [`Direction::bit`].
    pub fn sides(&self) -> u8 {
        self.sides
    }

    /// True when the region holds what all four directions see; only such a region has a file.
    pub fn is_complete(&self) -> bool {
        self.sides == ALL_SIDES
    }

    /// The counts of the scan.
    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// What the cells stand for, sorted by content: cell `i + 1` is `palette()[i]`.
    pub fn palette(&self) -> &[Entry] {
        &self.palette
    }

    /// Bricks per axis.
    pub fn grid(&self) -> [usize; 3] {
        [
            GRID_SIDE,
            self.bricks.len() / (GRID_SIDE * GRID_SIDE),
            GRID_SIDE,
        ]
    }

    /// The blocks of the region, without a margin.
    pub fn bbox(&self) -> RenderBox {
        let (min_y, max_y) = heights(self.dim, self.cut).expect("checked when the region was made");
        let (x, z) = (self.pos.x * REGION_SIDE, self.pos.z * REGION_SIDE);
        RenderBox {
            dim: self.dim,
            min: [x, min_y, z],
            max: [x + REGION_SIDE, max_y, z + REGION_SIDE],
        }
    }

    /// The brick at brick coordinates from the region's lowest corner; `Empty` outside the grid.
    pub fn brick(&self, bx: usize, by: usize, bz: usize) -> RegionBrick<'_> {
        let [gx, gy, gz] = self.grid();
        if bx >= gx || by >= gy || bz >= gz {
            return RegionBrick::Empty;
        }
        match self.bricks[(by * gz + bz) * gx + bx] {
            0 => RegionBrick::Empty,
            HIDDEN => RegionBrick::Hidden,
            e if e & UNIFORM != 0 => RegionBrick::Uniform(e as u16),
            e => {
                let start = (e as usize - 1) * BRICK_CELLS;
                RegionBrick::Stored(&self.pool[start..start + BRICK_CELLS])
            }
        }
    }

    /// The biome id of the column at world (x, z), at its highest non-air block; `None` when the
    /// region does not hold the column, [`NO_BIOME`] when the column has none.
    pub fn biome(&self, x: i32, z: i32) -> Option<u16> {
        let first = |r: i32| i64::from(r) * i64::from(REGION_SIDE) - TINT_MARGIN as i64;
        let dx = usize::try_from(i64::from(x) - first(self.pos.x)).ok()?;
        let dz = usize::try_from(i64::from(z) - first(self.pos.z)).ok()?;
        (dx < BIOME_SIDE && dz < BIOME_SIDE).then(|| self.biomes[dz * BIOME_SIDE + dx])
    }

    /// The scene of the region's box, the hidden bricks made of `cover`.
    pub fn scene(&self, cells: &mut dyn CellModels, cover: ModelId) -> Result<Scene, String> {
        scene_of(std::slice::from_ref(self), self.bbox(), cells, cover)
    }
}

/// The scene of `bbox` from regions side by side, the hidden bricks made of `cover`; where there
/// is no region the scene is air.
///
/// The box must start and end on brick borders along x and z and start on one along y, and no
/// region may reach above it with blocks.
pub fn scene_of(
    regions: &[Region],
    bbox: RenderBox,
    cells: &mut dyn CellModels,
    cover: ModelId,
) -> Result<Scene, String> {
    let brick = BRICK as i32;
    let aligned = [
        bbox.min[0],
        bbox.min[1],
        bbox.min[2],
        bbox.max[0],
        bbox.max[2],
    ];
    if aligned.iter().any(|v| v % brick != 0) {
        return Err(format!("the box must lie on multiples of {brick}"));
    }
    // Scene id 1 is the cover; the others follow as the palettes name them.
    let mut models = vec![cover];
    let mut ids: HashMap<ModelId, u16> = HashMap::from([(cover, 1)]);
    let mut found: HashMap<(i32, i32), (&Region, Vec<u16>)> = HashMap::new();
    for region in regions.iter().filter(|r| r.dim == bbox.dim) {
        let mut lut = vec![0u16];
        for e in &region.palette {
            let model = cells.model(&e.layer0, e.layer1.as_ref(), e.ctx).id;
            let id = match ids.get(&model) {
                Some(&id) => id,
                None => {
                    models.push(model);
                    let id = u16::try_from(models.len())
                        .map_err(|_| "more than 65535 models in one scene".to_string())?;
                    ids.insert(model, id);
                    id
                }
            };
            lut.push(id);
        }
        found.insert((region.pos.x, region.pos.z), (region, lut));
    }
    let side = GRID_SIDE as i32;
    let base: [i32; 3] = std::array::from_fn(|a| bbox.min[a].div_euclid(brick));
    Scene::from_bricks(bbox, models, |bx, by, bz, out| {
        let (wx, wz) = (base[0] + bx as i32, base[2] + bz as i32);
        out.fill(0);
        let Some((region, lut)) = found.get(&(wx.div_euclid(side), wz.div_euclid(side))) else {
            return;
        };
        let Ok(y) = usize::try_from(base[1] + by as i32 - region.bbox().min[1] / brick) else {
            return;
        };
        let (x, z) = (wx.rem_euclid(side) as usize, wz.rem_euclid(side) as usize);
        match region.brick(x, y, z) {
            RegionBrick::Empty => {}
            RegionBrick::Hidden => out.fill(1),
            RegionBrick::Uniform(c) => out.fill(lut[usize::from(c)]),
            RegionBrick::Stored(c) => {
                for (o, &c) in out.iter_mut().zip(c) {
                    *o = lut[usize::from(c)];
                }
            }
        }
    })
    .map_err(|e| e.to_string())
}

/// The tints of the columns of `bbox` from the biomes of the regions, blended as for a render;
/// `colours` gives the colours of a biome id and `default` serves where there is none.
pub fn column_tints(
    regions: &[Region],
    bbox: RenderBox,
    mut colours: impl FnMut(u16) -> Option<TintColours>,
    default: &TintColours,
) -> ColumnTints {
    let m = TINT_MARGIN as i32;
    let [width, _, depth] = bbox.size();
    let found: HashMap<(i32, i32), &Region> = regions
        .iter()
        .filter(|r| r.dim == bbox.dim)
        .map(|r| ((r.pos.x, r.pos.z), r))
        .collect();
    let biome = |x: i32, z: i32| {
        let (rx, rz) = (x.div_euclid(REGION_SIDE), z.div_euclid(REGION_SIDE));
        // The column's own region, else a neighbour whose margin reaches it.
        let near = [0, -1, 1];
        found
            .get(&(rx, rz))
            .and_then(|r| r.biome(x, z))
            .or_else(|| {
                near.iter()
                    .flat_map(|&dz| near.iter().map(move |&dx| (rx + dx, rz + dz)))
                    .find_map(|at| found.get(&at).and_then(|r| r.biome(x, z)))
            })
    };
    let mut cache: HashMap<u16, Option<TintColours>> = HashMap::new();
    let mut grid = Vec::with_capacity((width + 4) * (depth + 4));
    for z in bbox.min[2] - m..bbox.max[2] + m {
        for x in bbox.min[0] - m..bbox.max[0] + m {
            let id = biome(x, z).filter(|&id| id != NO_BIOME);
            grid.push(id.and_then(|id| *cache.entry(id).or_insert_with(|| colours(id))));
        }
    }
    blend_columns(bbox.min[0], bbox.min[2], width, depth, &grid, default)
}
