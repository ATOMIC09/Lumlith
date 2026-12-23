//! The end rod: a thin rod on a small foot, pointing along `facing_direction`.

use blocks::{Face, Material, Model, Opacity};
use world::BlockState;

use super::super::{frame_turn, int_property, parts_model, slot_image, turn_model};
use super::cut;
use crate::blockdata::ResolvedBlock;

/// Where the rod points for each `facing_direction`.
const POINTS: [Face; 6] = [
    Face::Down,
    Face::Up,
    Face::North,
    Face::South,
    Face::West,
    Face::East,
];

/// Built standing on the floor, then turned.
pub(super) fn model(entry: &ResolvedBlock, state: &BlockState) -> Option<Model> {
    let image = slot_image(entry, Face::North, 0)?;
    let material = Material::plain(Opacity::Opaque);
    let foot = cut([6.0, 0.0, 6.0], [10.0, 1.0, 10.0], material, |side| {
        let uv = match side {
            Face::Up | Face::Down => [2.0, 2.0, 6.0, 6.0],
            _ => [2.0, 6.0, 6.0, 7.0],
        };
        Some((image.clone(), uv))
    });
    let rod = cut([7.0, 1.0, 7.0], [9.0, 16.0, 9.0], material, |side| {
        let uv = match side {
            Face::Down => return None,
            Face::Up => [2.0, 0.0, 4.0, 2.0],
            _ => [0.0, 0.0, 2.0, 15.0],
        };
        Some((image.clone(), uv))
    });
    let facing = int_property(state, "facing_direction", 0).clamp(0, 5) as usize;
    let up = POINTS[facing];
    // Any front that is at a right angle to where the rod points.
    let front = match up {
        Face::Up | Face::Down => Face::North,
        _ => Face::Up,
    };
    let turn = frame_turn((Face::North, Face::Up), (front, up))?;
    Some(turn_model(parts_model(vec![foot, rod]), &turn))
}

#[cfg(test)]
mod tests {
    use world::PropValue;

    use super::super::super::test_support::{bounds, resolve, state};
    use super::super::test_support::in_cell;
    use super::*;

    #[test]
    fn the_foot_is_opposite_the_side_the_rod_points_to() {
        // The axis of the direction and where the foot's low corner lies on it.
        for (direction, axis, foot) in [
            (0, 1, 15.0),
            (1, 1, 0.0),
            (2, 2, 15.0),
            (3, 2, 0.0),
            (4, 0, 15.0),
            (5, 0, 0.0),
        ] {
            let state = state(
                "end_rod",
                &[("facing_direction", PropValue::Int(direction))],
            );
            let model = model(&resolve("end_rod").unwrap(), &state).unwrap();
            in_cell(&model);
            let (min, max) = bounds(&model.parts[0]);
            assert_eq!((min[axis], max[axis]), (foot, foot + 1.0), "{direction}");
            let (min, max) = bounds(&model.parts[1]);
            assert_eq!(max[axis] - min[axis], 15.0, "{direction}");
        }
    }
}
