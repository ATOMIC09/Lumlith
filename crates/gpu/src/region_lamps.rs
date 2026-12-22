//! The lamps of a region scene: the emitter cells of each region, and the lists a path ray chooses
//! from.
//!
//! The candidates of a point are the emitters of the 3 x 3 x 3 cubes of 16 cells around its cube
//! (`crates/trace/src/aim.rs`). A region has 32 x 32 columns of cubes. The inner 30 x 30 of them
//! need only the region's own lamps: their lists are made once, with the region, and stay. The
//! columns along the border need the lamps of the regions around as well: each place of the table
//! has a small block of its own for those, made again when a region around it comes or goes. Both
//! blocks have the same layout:
//!
//! ```text
//! 0       the lowest cube layer (y) with candidates      1       the layers
//! 2       the length of the list
//! then    32 x 32 x layers + 1 offsets into the list (x fastest, then z, then y)
//! then    the list: numbers of emitter records
//! then    the records of 4 words: cell x, y, z counted from the place's corner (i32), model
//! ```

use crate::region_table::REGION_BLOCKS;

/// Cells along a side of a cube.
const CUBE: i32 = 16;
/// Cubes along x, and along z, of a region.
const CUBES: i32 = REGION_BLOCKS / CUBE;

/// A cell that gives light.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Lamp {
    /// The cell, counted from the region's lowest corner.
    pub cell: [u16; 3],
    /// The index of its model among the scene's models.
    pub model: u16,
}

/// The offsets of a place and the eight around it, in regions.
pub(crate) fn neighbours() -> impl Iterator<Item = [i32; 2]> {
    (-1..=1).flat_map(|z| (-1..=1).map(move |x| [x, z]))
}

/// The cell of `lamp` of the region `d` regions from a place, counted from the place's corner, when
/// the lamp can be a candidate there.
fn seen_from(lamp: &Lamp, d: [i32; 2]) -> Option<[i32; 3]> {
    let cell = [
        i32::from(lamp.cell[0]) + d[0] * REGION_BLOCKS,
        i32::from(lamp.cell[1]),
        i32::from(lamp.cell[2]) + d[1] * REGION_BLOCKS,
    ];
    let near = |c: i32| (-CUBE..REGION_BLOCKS + CUBE).contains(&c);
    (near(cell[0]) && near(cell[2])).then_some(cell)
}

/// True when `lamp` of the region `d` regions from a place is in the lists of its border.
pub(crate) fn reaches(lamp: &Lamp, d: [i32; 2]) -> bool {
    seen_from(lamp, d).is_some_and(on_border)
}

/// True for a column of cubes along the border of a place.
fn border(x: i32, z: i32) -> bool {
    x == 0 || z == 0 || x == CUBES - 1 || z == CUBES - 1
}

/// True when a lamp at `cell` is a candidate in a column of the border.
fn on_border(cell: [i32; 3]) -> bool {
    let near = |c: i32| !(2 * CUBE..REGION_BLOCKS - 2 * CUBE).contains(&c);
    near(cell[0]) || near(cell[2])
}

/// The lists of the inner columns of a region with `bricks_y` bricks of height and `lamps` in cell
/// order; `None` without lamps.
pub(crate) fn inner_block(bricks_y: usize, lamps: &[Lamp]) -> Option<Vec<u32>> {
    let lamps = lamps
        .iter()
        .filter_map(|l| Some((seen_from(l, [0, 0])?, l.model)));
    lists(bricks_y, lamps.collect(), |x, z| !border(x, z))
}

/// The lists of the border columns of a place, from the lamps of the regions around it and its
/// own (their offsets and lamps); `None` when no lamp is near.
pub(crate) fn border_block<'a>(
    bricks_y: usize,
    around: impl Iterator<Item = ([i32; 2], &'a [Lamp])>,
) -> Option<Vec<u32>> {
    let mut lamps: Vec<([i32; 3], u16)> = Vec::new();
    for (d, held) in around {
        let seen = held
            .iter()
            .filter_map(|l| Some((seen_from(l, d)?, l.model)));
        lamps.extend(seen.filter(|l| on_border(l.0)));
    }
    // Cell order: y, then z, then x. Each region's lamps come in order, which the sort uses.
    lamps.sort_by_key(|&(c, _)| (c[1], c[2], c[0]));
    lists(bricks_y, lamps, border)
}

/// The block of the lists of the columns that `keep` chooses, from `lamps` in cell order.
fn lists(
    bricks_y: usize,
    lamps: Vec<([i32; 3], u16)>,
    keep: impl Fn(i32, i32) -> bool,
) -> Option<Vec<u32>> {
    if lamps.is_empty() {
        return None;
    }
    let height = (bricks_y as i32 * 8 + CUBE - 1) / CUBE;
    let first = (lamps[0].0[1] / CUBE - 1).max(0);
    let end = (lamps[lamps.len() - 1].0[1] / CUBE + 2).min(height);
    let layers = (end - first) as usize;
    let cubes = layers * (CUBES * CUBES) as usize;

    // The cubes around each lamp: counted first, then filled.
    let each = |cell: [i32; 3], visit: &mut dyn FnMut(usize)| {
        let r = cell.map(|c| c.div_euclid(CUBE));
        for z in (r[2] - 1).max(0)..(r[2] + 2).min(CUBES) {
            for x in (r[0] - 1).max(0)..(r[0] + 2).min(CUBES) {
                if keep(x, z) {
                    for y in (r[1] - 1).max(first)..(r[1] + 2).min(end) {
                        visit((((y - first) * CUBES + z) * CUBES + x) as usize);
                    }
                }
            }
        }
    };
    let mut offsets = vec![0u32; cubes + 1];
    for &(cell, _) in &lamps {
        each(cell, &mut |cube| offsets[cube + 1] += 1);
    }
    for i in 1..=cubes {
        offsets[i] += offsets[i - 1];
    }
    let length = offsets[cubes] as usize;
    let mut words = Vec::with_capacity(3 + cubes + 1 + length + lamps.len() * 4);
    words.extend([first as u32, layers as u32, length as u32]);
    words.extend_from_slice(&offsets);
    let list = words.len();
    words.resize(list + length, 0);
    // From here on `offsets[cube]` is where the next number of that cube goes.
    for (n, &(cell, _)) in lamps.iter().enumerate() {
        each(cell, &mut |cube| {
            words[list + offsets[cube] as usize] = n as u32;
            offsets[cube] += 1;
        });
    }
    for (cell, model) in lamps {
        words.extend(cell.map(|c| c as u32));
        words.push(u32::from(model));
    }
    Some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lamp(x: u16, y: u16, z: u16) -> Lamp {
        Lamp {
            cell: [x, y, z],
            model: 7,
        }
    }

    /// The records of the candidates of the cube at (x, y, z) of a block.
    fn candidates(block: &[u32], [x, y, z]: [u32; 3]) -> Vec<[i32; 3]> {
        let (first, layers, length) = (block[0], block[1], block[2] as usize);
        if y < first || y >= first + layers {
            return Vec::new();
        }
        let at = 3 + (((y - first) * 32 + z) * 32 + x) as usize;
        let list = 3 + layers as usize * 1024 + 1;
        (block[at]..block[at + 1])
            .map(|k| {
                let record = list + length + 4 * block[list + k as usize] as usize;
                std::array::from_fn(|a| block[record + a] as i32)
            })
            .collect()
    }

    #[test]
    fn the_border_takes_the_lamps_around_and_the_inside_only_its_own() {
        let own = [lamp(200, 20, 5), lamp(5, 40, 5), lamp(200, 40, 200)];
        // Just past the west border, and too far past it.
        let west = [lamp(511, 40, 5), lamp(495, 40, 5)];
        assert!(reaches(&west[0], [-1, 0]) && !reaches(&west[1], [-1, 0]));
        let around = [([-1, 0], &west[..]), ([0, 0], &own[..])];
        let border = border_block(48, around.into_iter()).unwrap();
        // In cell order, and the neighbour's lamp counted from this place's corner.
        assert_eq!(candidates(&border, [0, 2, 0]), [[-1, 40, 5], [5, 40, 5]]);
        assert_eq!(candidates(&border, [12, 0, 0]), [[200, 20, 5]]);
        assert!(candidates(&border, [12, 2, 12]).is_empty());
        let inner = inner_block(48, &own).unwrap();
        assert_eq!(candidates(&inner, [1, 3, 1]), [[5, 40, 5]]);
        assert_eq!(candidates(&inner, [12, 2, 12]), [[200, 40, 200]]);
        assert!(candidates(&inner, [0, 2, 0]).is_empty());
        assert!(candidates(&inner, [3, 2, 1]).is_empty());
        assert!(candidates(&inner, [1, 5, 1]).is_empty());
        assert_eq!(inner_block(48, &[]), None);
        assert_eq!(border_block(48, [([1, 1], &own[..1])].into_iter()), None);
    }
}
