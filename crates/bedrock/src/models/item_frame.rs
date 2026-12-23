//! Item frames and glow item frames, without their items: a plate with a wooden border 1 wide,
//! 1 deep, flat against one side of the block. `facing_direction` names the side the frame looks
//! to, so it hangs on the opposite one. A frame that holds a map (`item_frame_map_bit`) fills its
//! side of the block.

use blocks::{Face, Material, Model, Opacity, Part};
use world::BlockState;

use super::{
    DROPPER_FACES, bool_property, facing_in, front_turn, parts_model, placed, slot_image,
    turn_model,
};
use crate::blockdata::{ResolvedBlock, TextureError};

const BORDER: &str = "textures/blocks/planks_birch";

/// The parts of a frame that looks north, against the south side of the cell; its outer edge is
/// `inset` from the edges of the cell.
fn parts(plate: &str, inset: f32) -> Vec<Part> {
    let material = Material::plain(Opacity::Opaque);
    let (lo, hi) = (inset, 16.0 - inset);
    let bar = |min: [f32; 2], max: [f32; 2], hidden: &'static [Face]| {
        placed(
            [min[0], min[1], 15.0],
            [max[0], max[1], 16.0],
            move |face| (!hidden.contains(&face)).then(|| BORDER.to_string()),
            material,
        )
    };
    // The back of every part is against the block; the ends of the upright bars touch the others.
    const BACK: &[Face] = &[Face::South];
    const ENDS: &[Face] = &[Face::South, Face::Up, Face::Down];
    vec![
        // The plate lies a little behind the front of the border.
        placed(
            [lo + 1.0, lo + 1.0, 15.5],
            [hi - 1.0, hi - 1.0, 16.0],
            |face| (face == Face::North).then(|| plate.to_string()),
            material,
        ),
        bar([lo, hi - 1.0], [hi, hi], BACK),
        bar([lo, lo], [hi, lo + 1.0], BACK),
        bar([lo, lo + 1.0], [lo + 1.0, hi - 1.0], ENDS),
        bar([hi - 1.0, lo + 1.0], [hi, hi - 1.0], ENDS),
    ]
}

/// The model of an item frame or glow item frame state.
pub(super) fn model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let plate = slot_image(&resolve(name).ok()?, Face::Up, 0)?;
    let front = facing_in(state, &DROPPER_FACES)?;
    let inset = if bool_property(state, "item_frame_map_bit") {
        0.0
    } else {
        2.0
    };
    Some(turn_model(
        parts_model(parts(&plate, inset)),
        &front_turn(front)?,
    ))
}

#[cfg(test)]
mod tests {
    use world::PropValue;

    use super::super::test_support::{bounds, image_of, resolve, state};
    use super::*;

    fn built(facing: i32, map: bool) -> Model {
        let state = state(
            "frame",
            &[
                ("facing_direction", PropValue::Int(facing)),
                ("item_frame_map_bit", PropValue::Bool(map)),
            ],
        );
        model(&resolve, "frame", &state).unwrap()
    }

    /// The lowest and highest corner of all parts.
    fn whole(model: &Model) -> ([f32; 3], [f32; 3]) {
        model.parts.iter().map(bounds).fold(
            ([f32::MAX; 3], [f32::MIN; 3]),
            |(lo, hi), (min, max)| {
                (
                    std::array::from_fn(|i| lo[i].min(min[i])),
                    std::array::from_fn(|i| hi[i].max(max[i])),
                )
            },
        )
    }

    #[test]
    fn a_plate_in_a_border_on_the_far_side() {
        let frame = built(2, false);
        assert_eq!(frame.parts.len(), 5);
        assert_eq!(image_of(&frame.parts[0], Face::North), "frame_up");
        assert_eq!(
            bounds(&frame.parts[0]),
            ([3.0, 3.0, 15.5], [13.0, 13.0, 16.0])
        );
        assert_eq!(image_of(&frame.parts[1], Face::North), BORDER);
        assert_eq!(whole(&frame), ([2.0, 2.0, 15.0], [14.0, 14.0, 16.0]));
    }

    #[test]
    fn a_map_makes_it_as_wide_as_the_block() {
        assert_eq!(whole(&built(2, true)), ([0.0, 0.0, 15.0], [16.0; 3]));
    }

    #[test]
    fn it_hangs_opposite_the_side_it_looks_to() {
        for (facing, min, max) in [
            (0, [2.0, 15.0, 2.0], [14.0, 16.0, 14.0]),
            (1, [2.0, 0.0, 2.0], [14.0, 1.0, 14.0]),
            (3, [2.0, 2.0, 0.0], [14.0, 14.0, 1.0]),
            (4, [15.0, 2.0, 2.0], [16.0, 14.0, 14.0]),
            (5, [0.0, 2.0, 2.0], [1.0, 14.0, 14.0]),
        ] {
            assert_eq!(whole(&built(facing, false)), (min, max), "{facing}");
        }
    }
}
