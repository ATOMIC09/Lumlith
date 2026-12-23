//! Straw beds: a low mat without legs over two cells, with a pillow at the far end of the head
//! cell. The head lies towards `minecraft:cardinal_direction`. Its image holds entity box
//! unwraps. The loose straws around the edges lie outside the two cells and are left out.

use blocks::{Face, Model};
use world::BlockState;

use super::{bool_property, box_unwrap, entity_box, facing_model};

const IMAGE: &str = "textures/blocks/straw_bed";
const SIZE: (f32, f32) = (64.0, 64.0);
/// The height of the mat, and of the pillow that stands a little above it.
const MAT: f32 = 4.0;
const PILLOW: f32 = 5.0;

/// The model of one half of a straw bed. Built with the head to the north, then turned.
pub(super) fn model(state: &BlockState) -> Option<Model> {
    // `front` of every unwrap is the end that looks to the foot.
    let piece = |v: f32, height: f32, z: [f32; 2], keep: &dyn Fn(Face) -> bool| {
        entity_box(
            ([0.0, 0.0, z[0]], [16.0, height, z[1]]),
            &box_unwrap(0.0, v, 16.0, height, z[1] - z[0]),
            (IMAGE, SIZE),
            (Face::South, Face::Up),
            keep,
        )
    };
    let parts = if bool_property(state, "head_piece_bit") {
        vec![
            piece(0.0, PILLOW, [0.0, 8.0], &|_| true),
            // The mat between the pillow and the foot half has no ends.
            piece(13.0, MAT, [8.0, 16.0], &|f| {
                !matches!(f, Face::North | Face::South)
            }),
        ]
    } else {
        vec![piece(25.0, MAT, [0.0, 16.0], &|f| f != Face::North)]
    };
    facing_model(parts, state)
}

#[cfg(test)]
mod tests {
    use world::PropValue;

    use super::super::test_support::{bounds, state};
    use super::*;

    fn built(head: bool, direction: &str) -> Model {
        let state = state(
            "straw_bed",
            &[
                ("head_piece_bit", PropValue::Bool(head)),
                (
                    "minecraft:cardinal_direction",
                    PropValue::Str(direction.to_string()),
                ),
            ],
        );
        model(&state).unwrap()
    }

    #[test]
    fn low_halves_with_the_pillow_at_the_head_end() {
        let head: Vec<_> = built(true, "north").parts.iter().map(bounds).collect();
        assert_eq!(
            head,
            [
                ([0.0, 0.0, 0.0], [16.0, 5.0, 8.0]),
                ([0.0, 0.0, 8.0], [16.0, 4.0, 16.0]),
            ]
        );
        let foot = built(false, "north");
        assert_eq!(foot.parts.len(), 1);
        assert_eq!(bounds(&foot.parts[0]), ([0.0; 3], [16.0, 4.0, 16.0]));
    }

    #[test]
    fn the_pillow_turns_with_the_direction() {
        let pillow = |direction| bounds(&built(true, direction).parts[0]);
        assert_eq!(pillow("south"), ([0.0, 0.0, 8.0], [16.0, 5.0, 16.0]));
        assert_eq!(pillow("east"), ([8.0, 0.0, 0.0], [16.0, 5.0, 16.0]));
        assert_eq!(pillow("west"), ([0.0, 0.0, 0.0], [8.0, 5.0, 16.0]));
    }
}
