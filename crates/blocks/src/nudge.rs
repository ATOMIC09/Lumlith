//! Plants stand a little beside the middle of their block, each by its place in the world.
//!
//! The move is part of the cell's context: the look in the low bits and the number of the move
//! above [`SHIFT`]. A move depends on x and z alone, so what stands on top of itself stays in one
//! piece.

use crate::{Model, Shape};

/// Where the number of the move starts in a cell's context; 0 there is no move.
pub const SHIFT: u32 = 24;
/// The bits of the context below the move.
pub const LOOK: u32 = (1 << SHIFT) - 1;

/// How far a plant moves, in 1/16 block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    /// To every side.
    pub side: f32,
    /// Downwards.
    pub down: f32,
}

/// The plants that move: how far to every side and how far down, in 1/16 block, and their names.
type Row = (f32, f32, &'static [&'static str]);

/// Up to 4 to the side where the pictures of a plant are narrow. A plant whose pictures fill
/// its cell moves less: what passes the edge of the cell is cut off, and at most 1/16 of its
/// width may be. Its number is the room between its pictures and the edge plus that 1/16,
/// measured on the pictures.
const PLANTS: [Row; 8] = [
    (1.7, 3.2, &["short_grass", "fern"]),
    (3.2, 3.2, &["short_dry_grass"]),
    (2.4, 3.2, &["tall_dry_grass"]),
    (1.8, 1.6, &["small_dripleaf"]),
    (
        4.0,
        0.0,
        &[
            "dandelion",
            "golden_dandelion",
            "poppy",
            "allium",
            "azure_bluet",
            "red_tulip",
            "orange_tulip",
            "white_tulip",
            "pink_tulip",
            "oxeye_daisy",
            "cornflower",
            "wither_rose",
            "lily_of_the_valley",
            "open_eyeblossom",
            "closed_eyeblossom",
            "sunflower",
            "mangrove_propagule",
            "bamboo_sapling",
        ],
    ),
    (
        1.7,
        0.0,
        &[
            "torchflower",
            "lilac",
            "rose_bush",
            "tall_grass",
            "large_fern",
            "bamboo",
            "crimson_roots",
            "hanging_roots",
            "pointed_dripstone",
            "sulfur_spike",
        ],
    ),
    (
        2.4,
        0.0,
        &[
            "blue_orchid",
            "peony",
            "warped_roots",
            "nether_sprouts",
            "pitcher_plant",
        ],
    ),
    (1.0, 0.0, &["tall_seagrass"]),
];

/// How far the block of this name (without the namespace) moves; `None` when it stays.
pub fn range(name: &str) -> Option<Range> {
    let &(side, down, _) = PLANTS.iter().find(|row| row.2.contains(&name))?;
    Some(Range { side, down })
}

/// How many different moves a plant has.
pub const MOVES: u32 = 16;

/// The steps of the moves along z and downwards; along x it is the number of the move itself.
/// Each takes every step once, so no two moves lie in one line and they show no grid.
const Z: [u8; MOVES as usize] = [9, 3, 13, 6, 0, 11, 15, 4, 8, 1, 12, 5, 14, 2, 10, 7];
const Y: [u8; MOVES as usize] = [5, 12, 2, 15, 8, 0, 10, 3, 14, 6, 1, 13, 4, 11, 7, 9];

/// The move of number 1 to [`MOVES`] within `range`, as x, y and z in 1/16 block.
fn offset(range: Range, number: u32) -> [f32; 3] {
    let at = ((number - 1) % MOVES) as usize;
    let part = |step: u8| f32::from(step) / (MOVES - 1) as f32;
    [
        (2.0 * part(at as u8) - 1.0) * range.side,
        -part(Y[at]) * range.down,
        (2.0 * part(Z[at]) - 1.0) * range.side,
    ]
}

/// Moves the model of the block of this name by the move of this number; 0 and a block that
/// stays leave it.
pub fn apply(model: &mut Model, name: &str, number: u32) {
    if number == 0 {
        return;
    }
    let Some(range) = range(name) else {
        return;
    };
    let by = offset(range, number);
    let moved = |p: [f32; 3]| std::array::from_fn(|k| p[k] + by[k]);
    for part in &mut model.parts {
        match &mut part.shape {
            Shape::Box { min, max, faces } => {
                (*min, *max) = (moved(*min), moved(*max));
                // A face that left the side of the cell is no longer hidden by the neighbour.
                for face in faces.iter_mut().flatten() {
                    face.cull = face.cull.filter(|&c| by[crate::surface::plane(c).0] == 0.0);
                }
            }
            Shape::Quad { corners, .. } => *corners = corners.map(moved),
            Shape::Liquid { .. } => {}
        }
    }
}

/// A well mixed number for a place.
pub fn place_hash([x, y, z]: [i32; 3]) -> u64 {
    let mix = |v: u64| {
        let v = v.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let v = (v ^ (v >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let v = (v ^ (v >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        v ^ (v >> 31)
    };
    let flat = u64::from(x as u32) | (u64::from(z as u32) << 32);
    mix(mix(flat) ^ u64::from(y as u32))
}

/// The number of the move, 1 to [`MOVES`], of a plant at this x and z.
pub fn number(x: i32, z: i32) -> u32 {
    // The high bits, as the looks use the low ones of the same kind of number.
    (place_hash([x, 0, z]) >> 32) as u32 % MOVES + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_move_stays_in_its_range() {
        for name in PLANTS.iter().flat_map(|row| row.2) {
            let range = range(name).unwrap();
            assert!(range.side > 0.0 && range.side <= 4.0 && range.down <= 3.2);
            for number in 1..=MOVES {
                let [x, y, z] = offset(range, number);
                assert!(x.abs() <= range.side && z.abs() <= range.side, "{name}");
                assert!((-range.down..=0.0).contains(&y), "{name}");
            }
        }
        // The steps along z and down are each taken once.
        for steps in [Z, Y] {
            let mut sorted = steps;
            sorted.sort_unstable();
            assert!(sorted.iter().enumerate().all(|(i, &s)| usize::from(s) == i));
        }
    }
}
