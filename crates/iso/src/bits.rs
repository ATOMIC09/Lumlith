//! Bit sets over the cells and over the bricks of a box.

/// One bit per cell of a box, in rows along x.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    pub(crate) size: [usize; 3],
    /// Words per row.
    pub(crate) row: usize,
    /// Rows by y, then z.
    pub(crate) bits: Vec<u64>,
}

impl Volume {
    /// An empty volume of `size` cells.
    pub fn new(size: [usize; 3]) -> Volume {
        let row = size[0].div_ceil(64);
        Volume {
            size,
            row,
            bits: vec![0; row * size[1] * size[2]],
        }
    }

    /// The words of the row at (y, z).
    pub(crate) fn row_at(&self, y: usize, z: usize) -> &[u64] {
        let at = (y * self.size[2] + z) * self.row;
        &self.bits[at..at + self.row]
    }

    /// The words of the row at (y, z), for writing.
    pub(crate) fn row_mut(&mut self, y: usize, z: usize) -> &mut [u64] {
        let at = (y * self.size[2] + z) * self.row;
        &mut self.bits[at..at + self.row]
    }

    /// The bit of a cell, relative to the box minimum; false outside the box.
    pub fn get(&self, x: usize, y: usize, z: usize) -> bool {
        x < self.size[0]
            && y < self.size[1]
            && z < self.size[2]
            && self.row_at(y, z)[x / 64] >> (x % 64) & 1 != 0
    }

    /// Sets the bit of a cell inside the box.
    pub(crate) fn set(&mut self, x: usize, y: usize, z: usize) {
        self.row_mut(y, z)[x / 64] |= 1 << (x % 64);
    }
}

/// One bit per brick of a grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrickSet {
    grid: [usize; 3],
    bits: Vec<u64>,
}

impl BrickSet {
    /// An empty set for a grid of `grid` bricks.
    pub fn new(grid: [usize; 3]) -> BrickSet {
        BrickSet {
            grid,
            bits: vec![0; (grid[0] * grid[1] * grid[2]).div_ceil(64)],
        }
    }

    /// Bricks per axis.
    pub fn grid(&self) -> [usize; 3] {
        self.grid
    }

    fn index(&self, x: usize, y: usize, z: usize) -> Option<usize> {
        let [gx, gy, gz] = self.grid;
        (x < gx && y < gy && z < gz).then(|| (y * gz + z) * gx + x)
    }

    /// True when the brick is in the set; false outside the grid.
    pub fn get(&self, x: usize, y: usize, z: usize) -> bool {
        self.index(x, y, z)
            .is_some_and(|i| self.bits[i / 64] >> (i % 64) & 1 != 0)
    }

    /// Puts a brick of the grid into the set.
    pub fn insert(&mut self, x: usize, y: usize, z: usize) {
        if let Some(i) = self.index(x, y, z) {
            self.bits[i / 64] |= 1 << (i % 64);
        }
    }

    /// How many bricks are in the set.
    pub fn count(&self) -> usize {
        self.bits.iter().map(|w| w.count_ones() as usize).sum()
    }

    /// The part of the set that starts at brick `from`, with `grid` bricks per axis.
    pub fn crop(&self, from: [usize; 3], grid: [usize; 3]) -> BrickSet {
        let mut out = BrickSet::new(grid);
        for y in 0..grid[1] {
            for z in 0..grid[2] {
                for x in 0..grid[0] {
                    if self.get(from[0] + x, from[1] + y, from[2] + z) {
                        out.insert(x, y, z);
                    }
                }
            }
        }
        out
    }
}
