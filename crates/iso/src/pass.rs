//! The pass: from the top layer down, a bitmap of sub-cells (4 x 4 per block column) says where
//! a ray is still alive. It moves along with the rays, and occluding cells clear it.
//!
//! The pass always moves towards +x and +z; the other directions are the same pass on a mirrored
//! scene.

use scene::{BRICK, BRICK_CELLS, Brick, Scene};

use crate::bits::{BrickSet, Volume};

/// Sub-cells along one side of a cell.
const SUB: usize = 4;

/// The way the rays go along x and z.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Direction {
    /// True when the rays go towards -x.
    pub to_low_x: bool,
    /// True when the rays go towards -z.
    pub to_low_z: bool,
}

/// The rays of yaw 45, 135, 225 and 315, in this order.
pub const DIRECTIONS: [Direction; 4] = [
    Direction {
        to_low_x: true,
        to_low_z: false,
    },
    Direction {
        to_low_x: true,
        to_low_z: true,
    },
    Direction {
        to_low_x: false,
        to_low_z: true,
    },
    Direction {
        to_low_x: false,
        to_low_z: false,
    },
];

/// How far the rays move along x, and along z, after `layers` layers, in sub-cells rounded down.
fn shift_after(layers: usize) -> usize {
    // One block down is 1 / tan(30) / sqrt(2) = sqrt(3 / 2) blocks along each of x and z.
    (layers as f64 * SUB as f64 * 1.5f64.sqrt()) as usize
}

/// The cells that rays of `directions` visit, up to and including the first occluding cell of
/// each. `occluding[id]` says whether scene id `id` stops a ray.
pub fn visited_cells(scene: &Scene, occluding: &[bool], directions: &[Direction]) -> Volume {
    visited_cells_while(scene, occluding, directions, &|| true).expect("it is never stopped")
}

/// [`visited_cells`] that gives up, with `None`, as soon as `go` says no; it is asked at each
/// layer.
pub(crate) fn visited_cells_while(
    scene: &Scene,
    occluding: &[bool],
    directions: &[Direction],
    go: &dyn Fn() -> bool,
) -> Option<Volume> {
    let solid = solid_cells(scene, occluding);
    let mut visited = Volume::new(scene.size());
    for &direction in directions {
        sweep(&solid, direction, &mut visited, go)?;
    }
    Some(visited)
}

/// The occluding cells of the scene.
fn solid_cells(scene: &Scene, occluding: &[bool]) -> Volume {
    let size = scene.size();
    let grid = scene.grid();
    let mut solid = Volume::new(size);
    let stops = |id: u16| occluding.get(usize::from(id)).copied().unwrap_or(false);
    for by in 0..grid[1] {
        for bz in 0..grid[2] {
            for bx in 0..grid[0] {
                let brick = scene.brick(bx, by, bz);
                if match brick {
                    Brick::Empty => true,
                    Brick::Uniform(id) => !stops(id),
                    Brick::Stored(_) => false,
                } {
                    continue;
                }
                for i in 0..BRICK_CELLS {
                    let id = match brick {
                        Brick::Empty => 0,
                        Brick::Uniform(id) => id,
                        Brick::Stored(ids) => ids[i],
                    };
                    let (x, y, z) = (
                        bx * BRICK + (i & 7),
                        by * BRICK + (i >> 6),
                        bz * BRICK + ((i >> 3) & 7),
                    );
                    if stops(id) && x < size[0] && y < size[1] && z < size[2] {
                        solid.set(x, y, z);
                    }
                }
            }
        }
    }
    solid
}

/// `row` of `width` bits back to front, into `out`.
fn mirror(row: &[u64], width: usize, out: &mut [u64]) {
    let n = row.len();
    let spare = n * 64 - width;
    for (i, o) in out.iter_mut().enumerate() {
        let low = row[n - 1 - i].reverse_bits();
        *o = low >> spare;
        if spare > 0 && i + 1 < n {
            *o |= row[n - 2 - i].reverse_bits() << (64 - spare);
        }
    }
}

/// 16 cell bits to 64 sub-cell bits, four per cell.
fn spread(cells: u64) -> u64 {
    let mut x = cells & 0xffff;
    x = (x | x << 24) & 0x0000_00ff_0000_00ff;
    x = (x | x << 12) & 0x000f_000f_000f_000f;
    x = (x | x << 6) & 0x0303_0303_0303_0303;
    x = (x | x << 3) & 0x1111_1111_1111_1111;
    x * 0xf
}

/// 64 sub-cell bits to 16 cell bits: a cell is set when any of its four bits is.
fn gather(sub: u64) -> u64 {
    let mut x = (sub | sub >> 1 | sub >> 2 | sub >> 3) & 0x1111_1111_1111_1111;
    x = (x | x >> 3) & 0x0303_0303_0303_0303;
    x = (x | x >> 6) & 0x000f_000f_000f_000f;
    x = (x | x >> 12) & 0x0000_00ff_0000_00ff;
    (x | x >> 24) & 0xffff
}

/// The bitmaps of one layer, in sub-cells: rows along x, one per sub-cell along z.
struct Sheet {
    /// Words per row.
    words: usize,
    /// Where a ray is alive.
    alive: Vec<u64>,
    /// Where a ray has been alive in this layer.
    seen: Vec<u64>,
    /// The occluding sub-cells; one row per cell along z.
    solid: Vec<u64>,
}

impl Sheet {
    /// Marks what is alive where it is now.
    fn mark(&mut self) {
        for (s, a) in self.seen.iter_mut().zip(&self.alive) {
            *s |= a;
        }
    }

    /// Marks what is alive where it is now, then ends the rays inside occluding cells.
    fn visit(&mut self) {
        let words = self.words;
        for (j, (alive, seen)) in self
            .alive
            .chunks_exact_mut(words)
            .zip(self.seen.chunks_exact_mut(words))
            .enumerate()
        {
            let solid = &self.solid[j / SUB * words..][..words];
            for ((a, s), o) in alive.iter_mut().zip(seen).zip(solid) {
                *s |= *a;
                *a &= !o;
            }
        }
    }

    /// Moves every ray one sub-cell along x and z; rays that come in at the edges are alive.
    fn step(&mut self) {
        let words = self.words;
        let rows = self.alive.len() / words;
        for j in (1..rows).rev() {
            let (before, after) = self.alive.split_at_mut(j * words);
            let from = &before[(j - 1) * words..];
            let to = &mut after[..words];
            let mut carry = 1;
            for (t, &f) in to.iter_mut().zip(from) {
                *t = f << 1 | carry;
                carry = f >> 63;
            }
        }
        self.alive[..words].fill(!0);
    }
}

/// Adds the cells the rays of one direction visit to `visited`.
fn sweep(
    solid: &Volume,
    direction: Direction,
    visited: &mut Volume,
    go: &dyn Fn() -> bool,
) -> Option<()> {
    let [width, height, depth] = solid.size;
    let cell_words = solid.row;
    let words = (width * SUB).div_ceil(64);
    let mut sheet = Sheet {
        words,
        alive: vec![!0; words * depth * SUB],
        seen: vec![0; words * depth * SUB],
        solid: vec![0; words * depth],
    };
    let z_of = |cz: usize| {
        if direction.to_low_z {
            depth - 1 - cz
        } else {
            cz
        }
    };
    let mut row = vec![0u64; cell_words];
    let mut turned = vec![0u64; cell_words];
    // The last word of a cell row may reach past the box.
    let last = !0u64 >> (cell_words * 64 - width);
    for layer in 0..height {
        if !go() {
            return None;
        }
        let y = height - 1 - layer;
        for cz in 0..depth {
            row.copy_from_slice(solid.row_at(y, z_of(cz)));
            if direction.to_low_x {
                mirror(&row, width, &mut turned);
                std::mem::swap(&mut row, &mut turned);
            }
            let out = &mut sheet.solid[cz * words..][..words];
            for (i, o) in out.iter_mut().enumerate() {
                *o = spread(row[i / 4] >> ((i % 4) * 16));
            }
        }
        sheet.seen.fill(0);
        // Where the rays enter the layer. The shift is rounded down, so they may still be above
        // it here: nothing ends at this place. Every later step lies inside the layer, so a
        // sub-cell that ends there holds no ray that could have got past.
        sheet.mark();
        for _ in shift_after(layer)..shift_after(layer + 1) {
            sheet.step();
            sheet.visit();
        }
        for cz in 0..depth {
            row.fill(0);
            for sub_row in sheet.seen[cz * SUB * words..][..SUB * words].chunks_exact(words) {
                for (i, &w) in sub_row.iter().enumerate() {
                    row[i / 4] |= gather(w) << ((i % 4) * 16);
                }
            }
            row[cell_words - 1] &= last;
            if direction.to_low_x {
                mirror(&row, width, &mut turned);
                std::mem::swap(&mut row, &mut turned);
            }
            for (v, &r) in visited.row_mut(y, z_of(cz)).iter_mut().zip(&row) {
                *v |= r;
            }
        }
    }
    Some(())
}

/// The bricks that hold a set cell or lie within one cell of one, corners included.
pub fn bricks_near(cells: &Volume) -> BrickSet {
    let [_, height, depth] = cells.size;
    let grid = cells.size.map(|s| s.div_ceil(BRICK));
    let mut set = BrickSet::new(grid);
    // The bricks within one cell of position `v` of an axis with `n` bricks.
    let near = |v: usize, n: usize| (v.saturating_sub(1) / BRICK)..=((v + 1) / BRICK).min(n - 1);
    let mut wide = vec![0u64; cells.row];
    for y in 0..height {
        for z in 0..depth {
            let row = cells.row_at(y, z);
            if row.iter().all(|&w| w == 0) {
                continue;
            }
            for (i, w) in wide.iter_mut().enumerate() {
                let below = if i > 0 { row[i - 1] >> 63 } else { 0 };
                let above = row.get(i + 1).map_or(0, |&n| n << 63);
                *w = row[i] | row[i] << 1 | row[i] >> 1 | below | above;
            }
            for bx in 0..grid[0] {
                // Eight cells of a brick are one byte of the row.
                if wide[bx / 8] >> ((bx % 8) * 8) & 0xff != 0 {
                    for by in near(y, grid[1]) {
                        for bz in near(z, grid[2]) {
                            set.insert(bx, by, bz);
                        }
                    }
                }
            }
        }
    }
    set
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sub_cell_words() {
        assert_eq!(spread(0b101), 0x0f0f);
        assert_eq!(spread(0x8000), 0xf000_0000_0000_0000);
        for cells in [0u64, 1, 0xffff, 0x1234, 0xa5a5] {
            assert_eq!(gather(spread(cells)), cells);
        }
        assert_eq!(gather(0x0000_0000_0008_0020), 0b10010);
    }

    #[test]
    fn mirrored_rows() {
        let mut out = [0u64; 2];
        mirror(&[0b11, 0], 70, &mut out);
        assert_eq!(out, [0, 0b11 << 4]);
        mirror(&[1 << 5, 0], 128, &mut out);
        assert_eq!(out, [0, 1 << 58]);
    }

    #[test]
    fn shift_follows_the_pitch() {
        assert_eq!(shift_after(1), 4);
        assert_eq!(shift_after(10), 48);
        assert_eq!(shift_after(1000), 4898);
    }
}
