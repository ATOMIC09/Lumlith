//! The two halves of a double chest, each in its own cell, cut from the image of the large chest.

use blocks::{Face, Model};

use super::{PixRect, TURN, Unwrap, box_unwrap, entity_box, rows, spin};

/// The entity image of the large chest of a block name.
fn image(name: &str) -> Option<&'static str> {
    let name = name.strip_prefix("waxed_").unwrap_or(name);
    Some(match name {
        "chest" => "textures/entity/chest/double_normal",
        "trapped_chest" => "textures/entity/chest/trapped_double",
        "copper_chest" => "textures/entity/chest/copper_default_double",
        "exposed_copper_chest" => "textures/entity/chest/copper_exposed_double",
        "weathered_copper_chest" => "textures/entity/chest/copper_weathered_double",
        "oxidized_copper_chest" => "textures/entity/chest/copper_oxidized_double",
        _ => return None,
    })
}

/// Whether two chests of the block name can be halves of one.
pub(crate) fn is_double_chest(name: &str) -> bool {
    image(name).is_some()
}

const SIZE: (f32, f32) = (128.0, 64.0);

/// The columns `a` to `b` (counted from the left) of a rectangle.
fn cols(r: PixRect, a: f32, b: f32) -> PixRect {
    [r[0] + a, r[1], r[0] + b, r[3]]
}

/// The part of an unwrap that one half shows: `half` wide of `whole`. The front and top start on
/// the viewer's left, the back and bottom on the viewer's right.
fn halved(u: Unwrap, left: bool, whole: f32) -> Unwrap {
    let half = whole / 2.0;
    let (a, b) = if left { (0.0, half) } else { (half, whole) };
    Unwrap {
        top: cols(u.top, a, b),
        front: cols(u.front, a, b),
        bottom: cols(u.bottom, whole - b, whole - a),
        back: cols(u.back, whole - b, whole - a),
        ..u
    }
}

/// The half of a large chest whose front is on `front`. `left` is the half a viewer in front sees
/// on the left.
pub(crate) fn double_chest_half(name: &str, front: Face, left: bool) -> Option<Model> {
    let image = (image(name)?, SIZE);
    let at = TURN.iter().position(|f| *f == front)? as i32;
    let frame = (Face::South, Face::Up);
    let body = box_unwrap(0.0, 19.0, 30.0, 10.0, 14.0);
    let body = Unwrap {
        left: rows(body.left, 1.0, 10.0),
        front: rows(body.front, 1.0, 10.0),
        right: rows(body.right, 1.0, 10.0),
        back: rows(body.back, 1.0, 10.0),
        ..body
    };
    let body = halved(body, left, 30.0);
    let lid = halved(box_unwrap(0.0, 0.0, 30.0, 5.0, 14.0), left, 30.0);
    let latch = halved(box_unwrap(0.0, 0.0, 2.0, 4.0, 1.0), left, 2.0);
    // Built with the front on the south, where the viewer's left is west. No face where the
    // halves meet.
    let (x0, x1, inner) = if left {
        (1.0, 16.0, Face::East)
    } else {
        (0.0, 15.0, Face::West)
    };
    let (latch_x0, latch_x1) = if left { (15.0, 16.0) } else { (0.0, 1.0) };
    let parts = vec![
        entity_box(
            ([x0, 0.0, 1.0], [x1, 9.0, 15.0]),
            &body,
            image,
            frame,
            &|face| face != Face::Up && face != inner,
        ),
        entity_box(
            ([x0, 9.0, 1.0], [x1, 14.0, 15.0]),
            &lid,
            image,
            frame,
            &|face| face != Face::Down && face != inner,
        ),
        entity_box(
            ([latch_x0, 7.0, 15.0], [latch_x1, 11.0, 16.0]),
            &latch,
            image,
            frame,
            &|face| face != Face::North && face != inner,
        ),
    ];
    Some(spin(parts, 4 * at))
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{bounds, image_of};
    use super::*;
    use world::{BlockState, PropValue};

    #[test]
    fn halves_meet_on_every_front() {
        for (front, axis, low_is_left) in [
            (Face::South, 0, true),
            (Face::West, 2, true),
            (Face::North, 0, false),
            (Face::East, 2, false),
        ] {
            for left in [true, false] {
                let half = double_chest_half("chest", front, left).unwrap();
                let (min, max) = bounds(&half.parts[0]);
                assert_eq!(max[axis] - min[axis], 15.0, "{front:?}");
                // It reaches the side of the cell where the other half is.
                assert_eq!(max[axis] == 16.0, left == low_is_left, "{front:?} {left}");
                assert_eq!(
                    image_of(&half.parts[0], front),
                    "textures/entity/chest/double_normal"
                );
            }
        }
    }

    #[test]
    fn a_chest_state_marked_as_a_half_is_built_as_that_half() {
        for (value, left) in [("left", true), ("right", false)] {
            let state = BlockState::new(
                "minecraft:chest",
                vec![
                    (
                        "minecraft:cardinal_direction".into(),
                        PropValue::Str("north".into()),
                    ),
                    (
                        crate::chest_halves::HALF.into(),
                        PropValue::Str(value.into()),
                    ),
                ],
            );
            let got = super::super::chest_model("chest", &state).unwrap();
            let want = double_chest_half("chest", Face::North, left).unwrap();
            assert_eq!(got.parts, want.parts);
        }
    }

    #[test]
    fn large_chests_exist_for_wood_trapped_and_copper() {
        assert!(is_double_chest("waxed_oxidized_copper_chest"));
        assert!(is_double_chest("trapped_chest"));
        assert!(!is_double_chest("ender_chest"));
    }
}
