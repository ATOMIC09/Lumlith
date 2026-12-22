//! The place table of a region scene: a square of region places that slides over the world.

use std::collections::BTreeMap;

/// Regions along one side of the table.
pub(crate) const TABLE_SIDE: usize = 32;
/// Blocks along one side of a region.
pub(crate) const REGION_BLOCKS: i32 = 512;

/// The table and the cells it spans, both for one corner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Table {
    /// Per place (x fastest) the word of the region's block, 0 for none.
    pub places: Vec<u32>,
    /// The lowest cell and the one past the highest of the regions in the table, x and z, counted
    /// from the table's corner.
    pub lo: [u32; 2],
    pub hi: [u32; 2],
}

/// The table with its corner at region `origin` (x, z) for the regions at `blocks`. Regions
/// outside the square are left out. Without any region the bounds are one brick at the corner.
pub(crate) fn table(origin: [i32; 2], blocks: &BTreeMap<[i32; 2], u32>) -> Table {
    let mut places = vec![0u32; TABLE_SIDE * TABLE_SIDE];
    let (mut lo, mut hi) = ([u32::MAX; 2], [0u32; 2]);
    for (pos, &block) in blocks {
        let at: [i64; 2] = std::array::from_fn(|a| i64::from(pos[a]) - i64::from(origin[a]));
        if at.iter().any(|&v| v < 0 || v >= TABLE_SIDE as i64) {
            continue;
        }
        places[at[1] as usize * TABLE_SIDE + at[0] as usize] = block;
        for a in 0..2 {
            let cell = at[a] as u32 * REGION_BLOCKS as u32;
            lo[a] = lo[a].min(cell);
            hi[a] = hi[a].max(cell + REGION_BLOCKS as u32);
        }
    }
    if hi == [0; 2] {
        (lo, hi) = ([0; 2], [8; 2]);
    }
    Table { places, lo, hi }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{TABLE_SIDE, table};

    fn at(x: usize, z: usize) -> usize {
        z * TABLE_SIDE + x
    }

    #[test]
    fn places_and_bounds_follow_the_corner() {
        let blocks = BTreeMap::from([([-2, 3], 100), ([0, 5], 200)]);
        let t = table([-2, 3], &blocks);
        assert_eq!((t.places[at(0, 0)], t.places[at(2, 2)]), (100, 200));
        assert_eq!(t.places.iter().filter(|&&p| p != 0).count(), 2);
        assert_eq!((t.lo, t.hi), ([0, 0], [1536, 1536]));
        // Sliding moves the places and the bounds with them.
        let t = table([-4, 0], &blocks);
        assert_eq!((t.places[at(2, 3)], t.places[at(4, 5)]), (100, 200));
        assert_eq!((t.lo, t.hi), ([1024, 1536], [2560, 3072]));
    }

    #[test]
    fn regions_outside_the_square_are_left_out() {
        let blocks = BTreeMap::from([([0, 0], 1), ([32, 0], 2), ([31, 31], 3)]);
        let t = table([0, 0], &blocks);
        assert_eq!((t.places[at(0, 0)], t.places[at(31, 31)]), (1, 3));
        assert_eq!(t.places.iter().filter(|&&p| p != 0).count(), 2);
        // Slid past a region, it is gone; slid back, it is there again.
        let t = table([1, 0], &blocks);
        assert_eq!((t.places[at(31, 0)], t.places[at(30, 31)]), (2, 3));
        assert_eq!(t.places.iter().filter(|&&p| p != 0).count(), 2);
    }

    #[test]
    fn an_empty_table_spans_one_brick() {
        let t = table([7, 7], &BTreeMap::new());
        assert_eq!((t.lo, t.hi), ([0, 0], [8, 8]));
    }
}
