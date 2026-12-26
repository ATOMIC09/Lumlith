//! Plants stand a little beside the middle of their block, each by its place in the world.
//!
//! The move is part of the cell's context: the look in the low bits and the number of the move
//! above [`SHIFT`]. A move depends on x and z alone, so what stands on top of itself stays in one
//! piece.

use blocks::{Model, Shape};

/// Where the number of the move starts in a cell's context; 0 there is no move.
pub(crate) const SHIFT: u32 = 24;
/// The bits of the context below the move.
pub(crate) const LOOK: u32 = (1 << SHIFT) - 1;

/// True: a plant that fills its cell moves its full range, and what passes the edge of the cell
/// is cut off. False: it moves only so far that at most 1/16 of what is seen of it is cut.
const CUT_AT_CELL: bool = true;

/// How far a plant moves, in 1/16 block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Range {
    /// To every side.
    pub(crate) side: f32,
    /// Downwards.
    pub(crate) down: f32,
}

/// The plants that move: how far to the side and down, how far to the side without cutting more
/// than 1/16 of the width of their pictures, and their names.
type Row = (f32, f32, f32, &'static [&'static str]);

/// The third number is the room between the pictures and the edge of the cell plus 1/16 of
/// their width, measured on the pictures; a whole range where that is more.
const PLANTS: [Row; 9] = [
    (4.0, 3.2, 1.7, &["short_grass", "fern"]),
    (4.0, 3.2, 3.2, &["short_dry_grass"]),
    (4.0, 3.2, 2.4, &["tall_dry_grass"]),
    (4.0, 1.6, 1.8, &["small_dripleaf"]),
    (
        4.0,
        0.0,
        4.0,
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
        4.0,
        0.0,
        1.7,
        &[
            "torchflower",
            "lilac",
            "rose_bush",
            "tall_grass",
            "large_fern",
            "bamboo",
            "crimson_roots",
            "hanging_roots",
        ],
    ),
    (
        4.0,
        0.0,
        2.4,
        &[
            "blue_orchid",
            "peony",
            "warped_roots",
            "nether_sprouts",
            "pitcher_plant",
        ],
    ),
    (4.0, 0.0, 1.0, &["tall_seagrass"]),
    (2.0, 0.0, 1.7, &["pointed_dripstone", "sulfur_spike"]),
];

/// How far the block of this name (without the namespace) moves; `None` when it stays.
pub(crate) fn range(name: &str) -> Option<Range> {
    let &(side, down, kept, _) = PLANTS.iter().find(|row| row.3.contains(&name))?;
    Some(Range {
        side: if CUT_AT_CELL { side } else { side.min(kept) },
        down,
    })
}

/// How many different moves a plant has.
pub(crate) const MOVES: u32 = 16;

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
pub(crate) fn apply(model: &mut Model, name: &str, number: u32) {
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
                    face.cull = face
                        .cull
                        .filter(|&c| by[blocks::surface::plane(c).0] == 0.0);
                }
            }
            Shape::Quad { corners, .. } => *corners = corners.map(moved),
            Shape::Liquid { .. } => {}
        }
    }
}

#[cfg(test)]
#[path = "nudge_tests.rs"]
mod tests;
