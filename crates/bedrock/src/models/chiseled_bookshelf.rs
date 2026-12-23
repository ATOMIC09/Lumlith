//! Chiseled bookshelves: a full cube whose front has two rows of three slots, each showing its
//! part of the empty or of the occupied image. Bit n of `books_stored` is the n-th slot as a
//! viewer in front reads them.

use blocks::{Face, Material, Model, Opacity};
use world::BlockState;

use super::{TURN, image_axes, int_property, parts_model, placed, slot_image};
use crate::blockdata::{ResolvedBlock, TextureError};

/// The columns of the slots on the front image, left to right; between the books of two slots
/// lies one column of texels, which goes with the outer slot.
const COLUMNS: [[f32; 2]; 3] = [[0.0, 6.0], [6.0, 10.0], [10.0, 16.0]];
/// The rows from the bottom of the block, top row first.
const ROWS: [[f32; 2]; 2] = [[8.0, 16.0], [0.0, 8.0]];

/// The model of a chiseled bookshelf; its front is on the side `direction` names (0 south).
pub(super) fn model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let front = TURN[int_property(state, "direction", 0).rem_euclid(4) as usize];
    let books = int_property(state, "books_stored", 0) & 63;
    let fronts = [
        slot_image(&entry, Face::North, 0)?,
        slot_image(&entry, Face::North, 1)?,
    ];
    let mut others: [Option<String>; 6] = Default::default();
    for face in Face::ALL {
        // The block list has the front on the north, so a north back shows the south image.
        let slot = if face == Face::North {
            Face::South
        } else {
            face
        };
        others[face.index()] = Some(slot_image(&entry, slot, 0)?);
    }
    let boxed = |min: [f32; 3], max: [f32; 3], occupied: bool| {
        let images = |face: Face| {
            let outer = match face {
                Face::Up => max[1] == 16.0,
                Face::Down => min[1] == 0.0,
                Face::North => min[2] == 0.0,
                Face::South => max[2] == 16.0,
                Face::East => max[0] == 16.0,
                Face::West => min[0] == 0.0,
            };
            if !outer {
                None
            } else if face == front {
                Some(fronts[usize::from(occupied)].clone())
            } else {
                others[face.index()].clone()
            }
        };
        placed(min, max, images, Material::plain(Opacity::Opaque))
    };
    // All slots alike need no cuts.
    if books == 0 || books == 63 {
        return Some(parts_model(vec![boxed([0.0; 3], [16.0; 3], books != 0)]));
    }
    // The way the image runs from left to right on the front.
    let right = image_axes(front).1;
    let along = if right[0] != 0 { 0 } else { 2 };
    let mut parts = Vec::with_capacity(6);
    for (row, [y0, y1]) in ROWS.into_iter().enumerate() {
        for (column, [u0, u1]) in COLUMNS.into_iter().enumerate() {
            let (mut min, mut max) = ([0.0, y0, 0.0], [16.0, y1, 16.0]);
            (min[along], max[along]) = if right[along] > 0 {
                (u0, u1)
            } else {
                (16.0 - u1, 16.0 - u0)
            };
            parts.push(boxed(min, max, books >> (row * 3 + column) & 1 != 0));
        }
    }
    Some(parts_model(parts))
}

#[cfg(test)]
mod tests {
    use blocks::{Face, Model, Shape};
    use world::PropValue;

    use super::super::build_in;
    use super::super::test_support::{resolve_variants, state};

    fn built(direction: i32, books: i32) -> Model {
        let props = [
            ("direction", PropValue::Int(direction)),
            ("books_stored", PropValue::Int(books)),
        ];
        let state = state("chiseled_bookshelf", &props);
        build_in(&|n| resolve_variants(n, 2), &state, 0).model
    }

    /// The boxes whose face `front` shows the occupied image, as (min, max).
    fn occupied(model: &Model, front: Face) -> Vec<([f32; 3], [f32; 3])> {
        model
            .parts
            .iter()
            .filter_map(|p| match &p.shape {
                Shape::Box { min, max, faces } => faces[front.index()]
                    .as_ref()?
                    .image
                    .ends_with("north_1")
                    .then_some((*min, *max)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn one_book_moves_in_reading_order() {
        // Facing south (seen towards the north) the viewer's left is west.
        let want = [
            ([0.0, 8.0], 0),
            ([6.0, 8.0], 1),
            ([10.0, 8.0], 2),
            ([0.0, 0.0], 3),
            ([6.0, 0.0], 4),
            ([10.0, 0.0], 5),
        ];
        for ([x, y], bit) in want {
            let boxes = occupied(&built(0, 1 << bit), Face::South);
            assert_eq!(boxes.len(), 1);
            assert_eq!((boxes[0].0[0], boxes[0].0[1]), (x, y), "bit {bit}");
        }
        // Facing north the viewer's left is east.
        assert_eq!(occupied(&built(2, 1), Face::North)[0].0, [10.0, 8.0, 0.0]);
    }

    #[test]
    fn uniform_shelves_are_one_cube_and_boxes_have_outer_faces_only() {
        assert_eq!(built(1, 0).parts.len(), 1);
        assert_eq!(occupied(&built(1, 63), Face::West).len(), 1);
        let split = built(1, 5);
        assert_eq!(split.parts.len(), 6);
        let faces: usize = split.parts.iter().map(|p| p.model_faces().count()).sum();
        // Front and back: six each; the two sides: two each; top and bottom: three each.
        assert_eq!(faces, 6 + 6 + 2 + 2 + 3 + 3);
    }
}
