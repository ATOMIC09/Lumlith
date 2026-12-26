//! The books of lecterns and enchanting tables: how the parts of the layer `book` open, lie on
//! the desk and float over the table.

use super::place::Map;

/// The desk of a lectern whose reader stands north: the y of its top before its tilt, the z of
/// the middle of the book on it and the tilt in degrees about the middle of the cell.
const DESK_TOP: f32 = 16.02;
const DESK_MIDDLE: f32 = 9.5;
const DESK_TILT: f32 = -22.5;

/// How far the halves of an open book and the loose pages rise, in degrees.
const HALF_LIFT: f32 = 5.0;
const PAGE_LIFT: f32 = 20.0;

/// The middle of the closed book over an enchanting table and how far it leans back.
const HOVER: [f32; 3] = [8.0, 17.0, 8.0];
const LEAN: f32 = 45.0;

/// A turn about the upright line of a cover's hinge, at z `hinge` in the book's own frame.
fn hinged(degrees: f32, hinge: f32) -> Map {
    Map::turn(1, degrees, [0.0, 0.0, hinge])
}

/// The pose of a part of the open book: spine upright, pages towards -x, covers to both sides.
pub(super) fn open(part: &str) -> Map {
    match part {
        "right_lid" => hinged(-90.0 - HALF_LIFT, 1.0),
        "left_lid" => hinged(-90.0 + HALF_LIFT, -1.0),
        "right_pages" => hinged(-90.0 - HALF_LIFT, 0.0),
        "left_pages" => hinged(90.0 + HALF_LIFT, 0.0),
        "flip_page1" => hinged(-90.0 - PAGE_LIFT, 0.0),
        "flip_page2" => hinged(90.0 + PAGE_LIFT, 0.0),
        _ => Map::shift([0.0; 3]),
    }
}

/// The pose of a part of the closed book: covers and pages lie from the spine towards +x.
pub(super) fn closed(part: &str) -> Map {
    match part {
        "left_lid" => hinged(180.0, -1.0),
        _ => Map::shift([0.0; 3]),
    }
}

/// The open book flat on the desk, the top of its pages away from the reader, who is north.
pub(super) fn on_the_desk() -> Map {
    Map::axes(
        [[0.0, -1.0, 0.0], [0.0, 0.0, -1.0], [1.0, 0.0, 0.0]],
        [8.0, DESK_TOP, DESK_MIDDLE],
    )
    .then(Map::turn(0, DESK_TILT, [8.0; 3]))
}

/// The closed book over the table, standing and leaning back, its front towards the south.
pub(super) fn over_the_table() -> Map {
    // Lying flat first, the front cover up, then stood up and leant back.
    Map::axes(
        [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]],
        [-3.0, 0.0, 0.0],
    )
    .then(Map::turn(0, 90.0 - LEAN, [0.0; 3]))
    .then(Map::shift(HOVER))
}
