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

/// The bits of all four directions, see [`Direction::bit`].
pub const ALL_SIDES: u8 = 0b1111;

impl Direction {
    /// The bit of this direction in a set of them, by its place in [`DIRECTIONS`].
    pub fn bit(self) -> u8 {
        let at = DIRECTIONS.iter().position(|&d| d == self);
        1 << at.expect("there are only these four")
    }

    /// The direction of the rays of `yaw`, one of 45, 135, 225 and 315 degrees.
    pub fn of_yaw(yaw: f64) -> Option<Direction> {
        let at = [45.0, 135.0, 225.0, 315.0].iter().position(|&y| y == yaw)?;
        Some(DIRECTIONS[at])
    }
}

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
/// layer. Each direction has a thread of its own.
pub(crate) fn visited_cells_while(
    scene: &Scene,
    occluding: &[bool],
    directions: &[Direction],
    go: &(dyn Fn() -> bool + Sync),
) -> Option<Volume> {
    let solid = solid_cells(scene, occluding);
    let open = open_layers(&solid);
    let one = |direction: Direction| {
        let mut visited = Volume::new(solid.size);
        sweep(&solid, direction, open, &mut visited, go).map(|()| visited)
    };
    let mut found: Vec<Option<Volume>> = std::thread::scope(|scope| {
        let others: Vec<_> = directions
            .iter()
            .skip(1)
            .map(|&d| scope.spawn(move || one(d)))
            .collect();
        let first = directions.first().map(|&d| one(d));
        first
            .into_iter()
            .chain(others.into_iter().map(|t| t.join().expect("the pass")))
            .collect()
    });
    let mut visited = found
        .pop()
        .unwrap_or_else(|| Some(Volume::new(solid.size)))?;
    for other in found {
        for (v, o) in visited.bits.iter_mut().zip(other?.bits) {
            *v |= o;
        }
    }
    see_open(&solid, open, &mut visited);
    Some(visited)
}

/// The bits of the last word of a cell row that lie in the box.
fn last_word(cells: &Volume) -> u64 {
    !0u64 >> (cells.row * 64 - cells.size[0])
}

/// The layers from the top that have no occluding cell: every ray crosses them alive.
fn open_layers(solid: &Volume) -> usize {
    let [_, height, depth] = solid.size;
    (0..height)
        .rev()
        .take_while(|&y| (0..depth).all(|z| solid.row_at(y, z).iter().all(|&w| w == 0)))
        .count()
}

/// Marks every cell of the `open` top layers.
fn see_open(solid: &Volume, open: usize, visited: &mut Volume) {
    let [_, height, depth] = solid.size;
    let last = last_word(solid);
    for y in height - open..height {
        for z in 0..depth {
            let row = visited.row_mut(y, z);
            row.fill(!0);
            if let Some(w) = row.last_mut() {
                *w = last;
            }
        }
    }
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

/// The bitmaps of one layer, in sub-cells: rows along x, one per sub-cell along z. A row keeps
/// one bit per chunk of `CHUNK` words that says it has a live ray, as most rows underground
/// have none but at their ends.
struct Sheet<const CHUNK: usize> {
    /// Words per row, a multiple of `CHUNK`.
    words: usize,
    /// Where a ray is alive; a chunk whose bit in `live` is clear is all zero.
    alive: Vec<u64>,
    live: Vec<u64>,
    /// Where a ray has been alive in this layer, and the chunks written.
    seen: Vec<u64>,
    touched: Vec<u64>,
    /// The occluding sub-cells; one row per cell along z.
    solid: Vec<u64>,
}

impl<const CHUNK: usize> Sheet<CHUNK> {
    /// A sheet with all rays alive, `rows` rows of at least `bits` sub-cells.
    fn new(bits: usize, rows: usize) -> Sheet<CHUNK> {
        let words = bits.div_ceil(64).next_multiple_of(CHUNK);
        assert!(words <= 64 * CHUNK, "the box is too wide for the pass");
        let all = !0u64 >> (64 - words / CHUNK);
        Sheet {
            words,
            alive: vec![!0; words * rows],
            live: vec![all; rows],
            seen: vec![0; words * rows],
            touched: vec![0; rows],
            solid: vec![0; words * rows / SUB],
        }
    }

    /// Starts a layer: what has been seen of it is what is alive where it is now. The shift is
    /// rounded down, so the rays may still be above the layer here: nothing ends at this place.
    fn enter(&mut self) {
        let words = self.words;
        for (j, (&live, touched)) in self.live.iter().zip(&mut self.touched).enumerate() {
            let mut bits = *touched | live;
            while bits != 0 {
                let at = j * words + bits.trailing_zeros() as usize * CHUNK;
                self.seen[at..at + CHUNK].copy_from_slice(&self.alive[at..at + CHUNK]);
                bits &= bits - 1;
            }
            *touched = live;
        }
    }

    /// Moves every ray one sub-cell along x and z (rays that come in at the edges are alive),
    /// marks them, and ends those inside occluding cells.
    fn step(&mut self) {
        let words = self.words;
        let all = !0u64 >> (64 - words / CHUNK);
        for j in (1..self.live.len()).rev() {
            let from = self.live[j - 1];
            // Where rays can be now: where they were, one chunk on by the carry, and the edge.
            let mut bits = (from | from << 1 | 1 | self.live[j]) & all;
            let (before, after) = self.alive.split_at_mut(j * words);
            let source = &before[(j - 1) * words..];
            let solid = &self.solid[j / SUB * words..][..words];
            let seen = &mut self.seen[j * words..][..words];
            let mut live = 0;
            self.touched[j] |= bits;
            while bits != 0 {
                let chunk = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let at = chunk * CHUNK;
                let mut carry = [1; CHUNK];
                if at > 0 {
                    carry[0] = source[at - 1] >> 63;
                }
                for k in 1..CHUNK {
                    carry[k] = source[at + k - 1] >> 63;
                }
                let mut any = 0;
                for k in 0..CHUNK {
                    let w = source[at + k] << 1 | carry[k];
                    seen[at + k] |= w;
                    let w = w & !solid[at + k];
                    after[at + k] = w;
                    any |= w;
                }
                live |= u64::from(any != 0) << chunk;
            }
            self.live[j] = live;
        }
        // The first row comes in from outside.
        let mut live = 0;
        for i in 0..words {
            self.seen[i] = !0;
            self.alive[i] = !self.solid[i];
            live |= u64::from(self.alive[i] != 0) << (i / CHUNK);
        }
        self.live[0] = live;
        self.touched[0] = all;
    }

    /// The cells of row `cz` that a ray has been in, into `out`.
    fn cells_seen(&self, cz: usize, out: &mut [u64]) {
        out.fill(0);
        let mut bits = self.touched[cz * SUB..][..SUB].iter().fold(0, |a, b| a | b);
        while bits != 0 {
            let chunk = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            for i in chunk * CHUNK..(chunk + 1) * CHUNK {
                let w =
                    (cz * SUB..(cz + 1) * SUB).fold(0, |w, j| w | self.seen[j * self.words + i]);
                if let Some(o) = out.get_mut(i / 4) {
                    *o |= gather(w) << ((i % 4) * 16);
                }
            }
        }
    }
}

/// Adds the cells the rays of one direction visit to `visited`, below the `open` top layers.
fn sweep(
    solid: &Volume,
    direction: Direction,
    open: usize,
    visited: &mut Volume,
    go: &(dyn Fn() -> bool + Sync),
) -> Option<()> {
    // A row has a mask of 64 chunks: wider boxes take longer chunks.
    match (solid.size[0] * SUB).div_ceil(64) {
        0..=256 => sweep_in::<4>(solid, direction, open, visited, go),
        257..=1024 => sweep_in::<16>(solid, direction, open, visited, go),
        _ => sweep_in::<256>(solid, direction, open, visited, go),
    }
}

/// [`sweep`] with rows in chunks of `CHUNK` words.
fn sweep_in<const CHUNK: usize>(
    solid: &Volume,
    direction: Direction,
    open: usize,
    visited: &mut Volume,
    go: &(dyn Fn() -> bool + Sync),
) -> Option<()> {
    let [width, height, depth] = solid.size;
    let cell_words = solid.row;
    let mut sheet = Sheet::<CHUNK>::new(width * SUB, depth * SUB);
    let words = sheet.words;
    let z_of = |cz: usize| {
        if direction.to_low_z {
            depth - 1 - cz
        } else {
            cz
        }
    };
    let mut row = vec![0u64; cell_words];
    let mut turned = vec![0u64; cell_words];
    let last = last_word(solid);
    for layer in open..height {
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
                *o = row.get(i / 4).map_or(0, |&w| spread(w >> ((i % 4) * 16)));
            }
        }
        // Where the rays enter the layer; every later step lies inside it, so a sub-cell that
        // ends there holds no ray that could have got past.
        sheet.enter();
        for _ in shift_after(layer)..shift_after(layer + 1) {
            sheet.step();
        }
        for cz in 0..depth {
            sheet.cells_seen(cz, &mut row);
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
