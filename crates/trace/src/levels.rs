//! The game's two light levels, 0 to 15, of every cell of a scene: from lamps and from the sky.

use std::sync::atomic::{AtomicU8, Ordering};

use blocks::light::{BlockLight, SOLID, light_of};
use blocks::{Face, Registry};
use rayon::prelude::*;
use scene::{BRICK, BRICK_CELLS, Scene, UNIFORM_BIT, Watch};

/// Where the sky level sits in a byte; the block level sits at 0.
const SKY: u32 = 4;
const BLOCK: u32 = 0;
/// Frontiers shorter than this are spread on one core.
const SHARE: usize = 1024;

/// The sides of a cell as steps: axis, direction, the side left and the side entered.
const STEPS: [(usize, bool, Face, Face); 6] = [
    (0, true, Face::East, Face::West),
    (0, false, Face::West, Face::East),
    (1, true, Face::Up, Face::Down),
    (1, false, Face::Down, Face::Up),
    (2, true, Face::South, Face::North),
    (2, false, Face::North, Face::South),
];

/// The light levels of a scene, in the scene's bricks: the sky level in the high and the block
/// level in the low 4 bits of a byte per cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Levels {
    min: [i32; 3],
    size: [usize; 3],
    grid: [usize; 3],
    outside: u8,
    top: Vec<u32>,
    pool: Vec<u8>,
    flags: Vec<u32>,
}

/// In [`Levels::flags`]: nothing gets into the cell.
pub const SOLID_CELL: u32 = 1;
/// In [`Levels::flags`]: the cell darkens the corners around it.
pub const DARK_CELL: u32 = 2;

impl Levels {
    /// The levels of `scene`, whose models are those of `registry`; `None` when `watch` cancels.
    ///
    /// With `open_sky` the box stands free in the air, with sky level 15 all around it; without
    /// it (Nether, End) there is no sky light at all.
    pub fn of(
        scene: &Scene,
        registry: &Registry,
        open_sky: bool,
        watch: &dyn Watch,
    ) -> Option<Levels> {
        let kinds: Vec<BlockLight> = std::iter::once(BlockLight::default())
            .chain(
                scene
                    .models()
                    .iter()
                    .map(|&id| light_of(registry.get(id), registry.states(id))),
            )
            .collect();
        let flags = kinds
            .iter()
            .map(|k| (u32::from(k.loss >= SOLID) * SOLID_CELL) | (u32::from(k.darkens) * DARK_CELL))
            .collect();
        let grid = scene.grid();
        let outside = if open_sky { 15 << SKY } else { 0 };
        let count = grid.iter().product::<usize>() * BRICK_CELLS;
        let cells: Vec<AtomicU8> = (0..count).map(|_| AtomicU8::new(0)).collect();
        let field = Field {
            scene,
            kinds,
            size: scene.size(),
            grid,
            cells,
            watch,
        };
        // The progress: one unit for each pass over all cells and one for each level.
        const TOTAL: u64 = 2 + 2 * 15;
        watch.progress(0, TOTAL);
        let mut queues = field.start(open_sky)?;
        watch.progress(1, TOTAL);
        if open_sky {
            let edges = field.sky_edges()?;
            queues[1][15].extend(edges);
        }
        watch.progress(2, TOTAL);
        for (channel, (shift, queue)) in [BLOCK, SKY].into_iter().zip(queues).enumerate() {
            field.spread(shift, queue, |level| {
                watch.progress(2 + 15 * channel as u64 + 16 - level, TOTAL);
            })?;
        }
        let mut levels = field.packed(outside);
        levels.flags = flags;
        Some(levels)
    }

    /// The byte of the cell at world coordinates: `sky << 4 | block`; outside the box that of
    /// open air.
    pub fn get(&self, x: i32, y: i32, z: i32) -> u8 {
        let p = [x, y, z];
        let rel: [i64; 3] = std::array::from_fn(|a| i64::from(p[a]) - i64::from(self.min[a]));
        if (0..3).any(|a| rel[a] < 0 || rel[a] >= self.size[a] as i64) {
            return self.outside;
        }
        let [x, y, z] = rel.map(|v| v as usize);
        let brick = (y / BRICK * self.grid[2] + z / BRICK) * self.grid[0] + x / BRICK;
        let entry = self.top[brick];
        if entry & UNIFORM_BIT != 0 {
            return entry as u8;
        }
        let at = ((y % BRICK) << 6) | ((z % BRICK) << 3) | (x % BRICK);
        self.pool[entry as usize * BRICK_CELLS + at]
    }

    /// What each scene id does to the light around it, bits [`SOLID_CELL`] and [`DARK_CELL`]; id 0
    /// is air.
    pub fn flags(&self) -> &[u32] {
        &self.flags
    }

    /// The byte of open air outside the box.
    pub fn outside(&self) -> u8 {
        self.outside
    }

    /// One entry per brick of the scene, in its order: `UNIFORM_BIT | byte` for a brick of one
    /// value, else the number of the brick in the pool.
    pub fn top(&self) -> &[u32] {
        &self.top
    }

    /// The bricks of more than one value, 512 bytes each in the cell order of the scene's;
    /// cells past the box hold the value of open air.
    pub fn pool(&self) -> &[u8] {
        &self.pool
    }
}

/// Cells to spread from, by their level.
type Queue = [Vec<usize>; 16];

/// The levels while they are computed: a byte per cell, the bricks one after another.
struct Field<'a> {
    scene: &'a Scene,
    /// By scene id.
    kinds: Vec<BlockLight>,
    size: [usize; 3],
    grid: [usize; 3],
    cells: Vec<AtomicU8>,
    watch: &'a dyn Watch,
}

impl Field<'_> {
    fn go(&self) -> Option<()> {
        (!self.watch.cancelled()).then_some(())
    }

    fn kind(&self, i: usize) -> BlockLight {
        let entry = self.scene.top()[i / BRICK_CELLS];
        let id = if entry == 0 {
            0
        } else if entry & UNIFORM_BIT != 0 {
            entry as u16
        } else {
            self.scene.pool()[(entry as usize - 1) * BRICK_CELLS + i % BRICK_CELLS]
        };
        self.kinds[usize::from(id)]
    }

    fn level(&self, i: usize, shift: u32) -> u8 {
        (self.cells[i].load(Ordering::Relaxed) >> shift) & 15
    }

    /// Lifts the level of a cell to `level`; true when it was lower.
    fn raise(&self, i: usize, shift: u32, level: u8) -> bool {
        self.cells[i]
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |byte| {
                ((byte >> shift) & 15 < level).then_some((byte & !(15 << shift)) | (level << shift))
            })
            .is_ok()
    }

    /// Where the cell lies in the box.
    fn place(&self, i: usize) -> [usize; 3] {
        let (brick, at) = (i / BRICK_CELLS, i % BRICK_CELLS);
        let [gx, _, gz] = self.grid;
        [
            brick % gx * BRICK + (at & 7),
            brick / (gx * gz) * BRICK + (at >> 6),
            brick / gx % gz * BRICK + ((at >> 3) & 7),
        ]
    }

    /// The neighbour of cell `i` at `place` one step along `axis`; `None` past the box.
    fn neighbour(&self, i: usize, place: [usize; 3], axis: usize, up: bool) -> Option<usize> {
        let p = place[axis];
        if (up && p + 1 >= self.size[axis]) || (!up && p == 0) {
            return None;
        }
        // The step between cells and between bricks along each axis.
        let cell = [1, 64, 8][axis];
        let brick = [1, self.grid[0] * self.grid[2], self.grid[0]][axis] * BRICK_CELLS;
        Some(match up {
            true if p % BRICK < BRICK - 1 => i + cell,
            true => i + brick - (BRICK - 1) * cell,
            false if !p.is_multiple_of(BRICK) => i - cell,
            false => i + (BRICK - 1) * cell - brick,
        })
    }

    /// Sets the lamps, the sky straight down and what enters at the box's sides, a brick column
    /// at a time; returns what to spread from, for block and sky.
    fn start(&self, open_sky: bool) -> Option<[Queue; 2]> {
        let [gx, gy, gz] = self.grid;
        let parts: Vec<Option<[Queue; 2]>> = (0..gx * gz)
            .into_par_iter()
            .map(|column| {
                self.go()?;
                let mut queues: [Queue; 2] = Default::default();
                let (bx, bz) = (column % gx, column / gx);
                // Which of the 64 columns of cells still see straight up.
                let mut open = [open_sky; BRICK * BRICK];
                for y in (0..gy * BRICK).rev() {
                    for (at, open) in open.iter_mut().enumerate() {
                        let brick = (y / BRICK * gz + bz) * gx + bx;
                        let i = brick * BRICK_CELLS + ((y % BRICK) << 6) + at;
                        let place = [bx * BRICK + at % BRICK, y, bz * BRICK + at / BRICK];
                        if (0..3).any(|a| place[a] >= self.size[a]) {
                            if open_sky {
                                self.cells[i].store(15 << SKY, Ordering::Relaxed);
                            }
                            continue;
                        }
                        let kind = self.kind(i);
                        if kind.emission > 0 && self.raise(i, BLOCK, kind.emission) {
                            queues[0][usize::from(kind.emission)].push(i);
                        }
                        if !open_sky {
                            continue;
                        }
                        if *open {
                            let above = self.neighbour(i, place, 1, true);
                            *open = kind.loss == 0
                                && kind.covered & bit(Face::Up) == 0
                                && above
                                    .is_none_or(|a| self.kind(a).covered & bit(Face::Down) == 0);
                            if *open {
                                self.raise(i, SKY, 15);
                            }
                        }
                        if kind.loss >= SOLID {
                            continue;
                        }
                        let level = 15 - kind.loss.max(1);
                        let lit = STEPS.iter().any(|&(axis, up, side, _)| {
                            let edge = if up { self.size[axis] - 1 } else { 0 };
                            place[axis] == edge && kind.covered & bit(side) == 0
                        });
                        if lit && self.raise(i, SKY, level) {
                            queues[1][usize::from(level)].push(i);
                        }
                    }
                }
                Some(queues)
            })
            .collect();
        let mut all: [Queue; 2] = Default::default();
        for part in parts {
            for (all, part) in all.iter_mut().zip(part?) {
                for (all, mut part) in all.iter_mut().zip(part) {
                    all.append(&mut part);
                }
            }
        }
        Some(all)
    }

    /// The cells with sky 15 that have a neighbour left to light.
    fn sky_edges(&self) -> Option<Vec<usize>> {
        let parts: Vec<Option<Vec<usize>>> = (0..self.cells.len() / BRICK_CELLS)
            .into_par_iter()
            .map(|brick| {
                self.go()?;
                let start = brick * BRICK_CELLS;
                let cells = start..start + BRICK_CELLS;
                // In a brick full of 15 only the outer cells have a neighbour that is not.
                let full = cells.clone().all(|i| self.level(i, SKY) == 15);
                let mut found = Vec::new();
                for i in cells {
                    let at = i - start;
                    let inner = |v: usize| v > 0 && v < BRICK - 1;
                    if full && inner(at & 7) && inner((at >> 3) & 7) && inner(at >> 6) {
                        continue;
                    }
                    let place = self.place(i);
                    if self.level(i, SKY) == 15
                        && (0..3).all(|a| place[a] < self.size[a])
                        && self.steps(i, place, SKY, 15).next().is_some()
                    {
                        found.push(i);
                    }
                }
                Some(found)
            })
            .collect();
        let mut all = Vec::new();
        for part in parts {
            all.append(&mut part?);
        }
        Some(all)
    }

    /// The neighbours a cell of `level` would lift, with the level each would get.
    fn steps(
        &self,
        i: usize,
        place: [usize; 3],
        shift: u32,
        level: u8,
    ) -> impl Iterator<Item = (usize, u8)> + '_ {
        let covered = self.kind(i).covered;
        STEPS.iter().filter_map(move |&(axis, up, leaves, enters)| {
            if covered & bit(leaves) != 0 {
                return None;
            }
            let to = self.neighbour(i, place, axis, up)?;
            let has = self.level(to, shift);
            // Looked at first: most neighbours are as bright already.
            if has + 1 >= level {
                return None;
            }
            let kind = self.kind(to);
            let gets = level.saturating_sub(kind.loss.max(1));
            (gets > has && kind.covered & bit(enters) == 0).then_some((to, gets))
        })
    }

    /// Spreads one kind of light from the queued cells, the brightest first.
    fn spread(&self, shift: u32, mut queue: Queue, mut done: impl FnMut(u64)) -> Option<()> {
        for level in (2..16u8).rev() {
            self.go()?;
            done(u64::from(level));
            let frontier = std::mem::take(&mut queue[usize::from(level)]);
            // Cells of this level change no more: all that is written now is darker.
            let expand = |part: &[usize]| {
                let mut found = Vec::new();
                for &i in part {
                    if self.level(i, shift) != level {
                        continue;
                    }
                    for (to, gets) in self.steps(i, self.place(i), shift, level) {
                        if self.raise(to, shift, gets) {
                            found.push((gets, to));
                        }
                    }
                }
                found
            };
            let found: Vec<Vec<(u8, usize)>> = if frontier.len() < SHARE {
                vec![expand(&frontier)]
            } else {
                frontier.par_chunks(SHARE).map(expand).collect()
            };
            for (gets, to) in found.into_iter().flatten() {
                queue[usize::from(gets)].push(to);
            }
        }
        self.go()
    }

    /// The levels in their brick form, made where the cells lie.
    fn packed(self, outside: u8) -> Levels {
        // In place: an atomic byte is a byte.
        let mut pool: Vec<u8> = self.cells.into_iter().map(AtomicU8::into_inner).collect();
        let mut top = Vec::with_capacity(pool.len() / BRICK_CELLS);
        let mut stored = 0;
        for brick in 0..pool.len() / BRICK_CELLS {
            let start = brick * BRICK_CELLS;
            let cells = &pool[start..start + BRICK_CELLS];
            let first = cells[0];
            if cells.iter().all(|&v| v == first) {
                top.push(UNIFORM_BIT | u32::from(first));
            } else {
                pool.copy_within(start..start + BRICK_CELLS, stored * BRICK_CELLS);
                top.push(stored as u32);
                stored += 1;
            }
        }
        pool.truncate(stored * BRICK_CELLS);
        pool.shrink_to_fit();
        Levels {
            min: self.scene.bbox().min,
            size: self.size,
            grid: self.grid,
            outside,
            top,
            pool,
            flags: Vec::new(),
        }
    }
}

fn bit(face: Face) -> u8 {
    1 << face.index()
}

#[cfg(test)]
#[path = "levels_tests.rs"]
mod tests;
