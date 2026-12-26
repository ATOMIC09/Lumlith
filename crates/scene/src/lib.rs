//! The voxel scene a tracer walks: a box of a world cut into 8 x 8 x 8 bricks of cell model ids.
//!
//! The scene knows nothing about an edition. The caller says, through [`CellRules`] and
//! [`CellModels`], which cells depend on their neighbours and which model a cell gets.

mod build;
mod edit;
mod missing;
mod store;
mod watch;

pub use build::{
    BuildStats, Cell, CellModel, CellModels, CellRules, SceneError, build, build_watched,
};
pub use missing::missing_names;
pub use watch::{Unwatched, Watch, drop_aside};

use blocks::ModelId;
use world::Dimension;

/// Cells along one side of a brick.
pub const BRICK: usize = 8;
/// Cells in a brick.
pub const BRICK_CELLS: usize = BRICK * BRICK * BRICK;
/// Bit 31 of a top grid entry: the brick is uniform and the low 16 bits hold its scene id.
pub const UNIFORM_BIT: u32 = 1 << 31;

/// The part of a world to build: half-open on every axis, in block coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderBox {
    /// The dimension.
    pub dim: Dimension,
    /// The lowest block, inclusive.
    pub min: [i32; 3],
    /// The block just past the highest one, exclusive.
    pub max: [i32; 3],
}

/// Coordinates beyond this are refused, so that sums of a few of them cannot overflow.
const LIMIT: i32 = 1 << 29;

impl RenderBox {
    /// A box; `min` must be below `max` on every axis and every coordinate within +-2^29.
    pub fn new(dim: Dimension, min: [i32; 3], max: [i32; 3]) -> Result<RenderBox, SceneError> {
        let b = RenderBox { dim, min, max };
        b.validate()?;
        Ok(b)
    }

    /// Checks `min < max` on every axis and the coordinate limit.
    pub fn validate(&self) -> Result<(), SceneError> {
        for axis in 0..3 {
            let name = ["x", "y", "z"][axis];
            if self.min[axis] >= self.max[axis] {
                return Err(SceneError::InvalidBox(format!(
                    "min {} is not below max {} on {name}",
                    self.min[axis], self.max[axis]
                )));
            }
            if self.min[axis].unsigned_abs() > LIMIT as u32
                || self.max[axis].unsigned_abs() > LIMIT as u32
            {
                return Err(SceneError::InvalidBox(format!(
                    "{name} coordinates must lie within +-{LIMIT}"
                )));
            }
        }
        Ok(())
    }

    /// The size in blocks.
    pub fn size(&self) -> [usize; 3] {
        std::array::from_fn(|a| (i64::from(self.max[a]) - i64::from(self.min[a])) as usize)
    }

    /// True when the block lies inside the box.
    pub fn contains(&self, x: i32, y: i32, z: i32) -> bool {
        let p = [x, y, z];
        (0..3).all(|a| p[a] >= self.min[a] && p[a] < self.max[a])
    }
}

/// One brick of the scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Brick<'a> {
    /// Every cell is air.
    Empty,
    /// Every cell has this scene id.
    Uniform(u16),
    /// 512 scene ids, cell order `(y << 6) | (z << 3) | x` inside the brick.
    Stored(&'a [u16]),
}

/// The bricks of a render box.
///
/// Bricks start at `bbox.min` and cover `grid` bricks per axis; cells past `bbox.max` inside the
/// last bricks are empty. A top grid entry is `0` for an empty brick, `UNIFORM_BIT | id` for a
/// uniform one, and otherwise `pool index + 1` for a stored one. The top grid is ordered with x
/// fastest, then z, then y: index `(by * grid[2] + bz) * grid[0] + bx`. Stored bricks sit in the
/// pool in the same order, 512 ids each.
///
/// Scene id 0 is empty air; id `i` (1 and up) is the registry model `models[i - 1]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scene {
    pub(crate) bbox: RenderBox,
    pub(crate) grid: [usize; 3],
    pub(crate) top: Vec<u32>,
    pub(crate) pool: Vec<u16>,
    pub(crate) models: Vec<ModelId>,
}

impl Scene {
    /// A one-cell scene (the box 0 to 1 of the overworld) holding `model` in its only cell.
    pub fn single(model: ModelId) -> Scene {
        let mut pool = vec![0u16; BRICK_CELLS];
        // Cell (0, 0, 0) is the first of the brick; the rest of the brick lies past the box.
        pool[0] = 1;
        Scene {
            bbox: RenderBox {
                dim: Dimension::Overworld,
                min: [0; 3],
                max: [1; 3],
            },
            grid: [1; 3],
            top: vec![1],
            pool,
            models: vec![model],
        }
    }

    /// The box this scene was built for.
    pub fn bbox(&self) -> &RenderBox {
        &self.bbox
    }

    /// The size of the box in blocks.
    pub fn size(&self) -> [usize; 3] {
        self.bbox.size()
    }

    /// Bricks per axis: `ceil(size / 8)`.
    pub fn grid(&self) -> [usize; 3] {
        self.grid
    }

    /// The top grid, one entry per brick, x fastest, then z, then y.
    pub fn top(&self) -> &[u32] {
        &self.top
    }

    /// The pool of stored bricks, 512 ids each.
    pub fn pool(&self) -> &[u16] {
        &self.pool
    }

    /// The registry models of scene ids 1 and up: scene id `i` is `models()[i - 1]`.
    pub fn models(&self) -> &[ModelId] {
        &self.models
    }

    /// The registry model of a scene id; `None` for 0 (air) and for ids past the table.
    pub fn model_id(&self, scene_id: u16) -> Option<ModelId> {
        let index = usize::from(scene_id).checked_sub(1)?;
        self.models.get(index).copied()
    }

    /// The brick at brick coordinates; `Empty` outside the grid.
    pub fn brick(&self, bx: usize, by: usize, bz: usize) -> Brick<'_> {
        if bx >= self.grid[0] || by >= self.grid[1] || bz >= self.grid[2] {
            return Brick::Empty;
        }
        let entry = self.top[(by * self.grid[2] + bz) * self.grid[0] + bx];
        if entry == 0 {
            Brick::Empty
        } else if entry & UNIFORM_BIT != 0 {
            Brick::Uniform((entry & 0xffff) as u16)
        } else {
            let start = (entry as usize - 1) * BRICK_CELLS;
            Brick::Stored(&self.pool[start..start + BRICK_CELLS])
        }
    }

    /// The scene id of the cell at world coordinates; 0 outside the box.
    pub fn cell(&self, x: i32, y: i32, z: i32) -> u16 {
        if !self.bbox.contains(x, y, z) {
            return 0;
        }
        let rel = |v: i32, a: usize| (i64::from(v) - i64::from(self.bbox.min[a])) as usize;
        let (rx, ry, rz) = (rel(x, 0), rel(y, 1), rel(z, 2));
        match self.brick(rx / BRICK, ry / BRICK, rz / BRICK) {
            Brick::Empty => 0,
            Brick::Uniform(id) => id,
            Brick::Stored(ids) => ids[((ry % BRICK) << 6) | ((rz % BRICK) << 3) | (rx % BRICK)],
        }
    }

    /// How many cells hold each scene id: entry `i` counts scene id `i`, `models().len() + 1`
    /// entries. Entry 0 only counts the air in stored bricks (empty bricks are not counted).
    pub fn cell_counts(&self) -> Vec<u64> {
        let mut counts = vec![0u64; self.models.len() + 1];
        for &entry in &self.top {
            if entry & UNIFORM_BIT != 0
                && let Some(c) = counts.get_mut((entry & 0xffff) as usize)
            {
                *c += BRICK_CELLS as u64;
            }
        }
        for &id in &self.pool {
            if let Some(c) = counts.get_mut(usize::from(id)) {
                *c += 1;
            }
        }
        counts
    }

    /// The bytes held: top grid, pool and model table.
    pub fn bytes(&self) -> usize {
        self.top.len() * 4 + self.pool.len() * 2 + self.models.len() * 4
    }

    /// FNV-1a 64 over the size, the top grid, the pool and the model table, each value in
    /// little-endian bytes, the pool and the table preceded by their lengths.
    pub fn checksum(&self) -> u64 {
        let mut h = Fnv::new();
        for s in self.size() {
            h.write(&(s as u64).to_le_bytes());
        }
        for &t in &self.top {
            h.write(&t.to_le_bytes());
        }
        h.write(&(self.pool.len() as u64).to_le_bytes());
        for &p in &self.pool {
            h.write(&p.to_le_bytes());
        }
        h.write(&(self.models.len() as u64).to_le_bytes());
        for m in &self.models {
            h.write(&m.0.to_le_bytes());
        }
        h.0
    }
}

/// FNV-1a, 64 bits.
struct Fnv(u64);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_validation() {
        let d = Dimension::Overworld;
        assert!(RenderBox::new(d, [0, 0, 0], [1, 1, 1]).is_ok());
        assert!(RenderBox::new(d, [0, 0, 0], [1, 0, 1]).is_err());
        assert!(RenderBox::new(d, [5, 0, 0], [1, 1, 1]).is_err());
        assert!(RenderBox::new(d, [i32::MIN, 0, 0], [1, 1, 1]).is_err());
        let b = RenderBox::new(d, [-3, -2, 4], [5, 2, 5]).unwrap();
        assert_eq!(b.size(), [8, 4, 1]);
        assert!(b.contains(-3, -2, 4) && b.contains(4, 1, 4));
        assert!(!b.contains(5, 0, 4) && !b.contains(-4, 0, 4) && !b.contains(0, 2, 4));
    }

    #[test]
    fn fnv_known_values() {
        let mut h = Fnv::new();
        assert_eq!(h.0, 0xcbf2_9ce4_8422_2325);
        h.write(b"a");
        assert_eq!(h.0, 0xaf63_dc4c_8601_ec8c);
        let mut h = Fnv::new();
        h.write(b"foobar");
        assert_eq!(h.0, 0x8594_4171_f739_67e8);
    }
}
