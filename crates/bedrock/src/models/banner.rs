//! Banners, plain white: a cloth on a bar, the standing one also on a pole. The standing banner
//! is turned by `ground_sign_direction` like a standing sign, the wall one by `facing_direction`.
//!
//! A banner is taller than a cell. All its parts are built whole; only what lies in its own cell
//! is drawn, because a ray only meets a model inside the cell that holds it.

use blocks::{Face, Model, Part};
use world::BlockState;

use super::{box_unwrap, entity_box, int_property, spin, wall_turn};

const IMAGE: &str = "textures/entity/banner/banner_base";
const SIZE: (f32, f32) = (64.0, 64.0);
/// One texel of the image in sixteenths of a block: banners are drawn at 2/3 size.
const TEXEL: f32 = 2.0 / 3.0;

/// The box from `min` to `max` in texels, measured from the middle of the cell's floor, showing
/// the unwrap at `at` of a box of that size.
fn piece(at: [f32; 2], min: [f32; 3], max: [f32; 3]) -> Part {
    let place = |p: [f32; 3]| [8.0 + p[0] * TEXEL, p[1] * TEXEL, 8.0 + p[2] * TEXEL];
    let [w, h, d] = std::array::from_fn(|i| max[i] - min[i]);
    entity_box(
        (place(min), place(max)),
        &box_unwrap(at[0], at[1], w, h, d),
        (IMAGE, SIZE),
        (Face::South, Face::Up),
        &|_| true,
    )
}

/// All parts of a whole banner with its front on the south: the cloth, the bar and, on the
/// standing one, the pole. The wall banner hangs against the north side and much lower, so that
/// its cloth reaches into the cell below.
fn parts(wall: bool) -> Vec<Part> {
    // The height of the top of the bar and the z of its back, in texels.
    let (top, back) = if wall { (20.5, -11.5) } else { (44.0, -1.0) };
    let mut parts = vec![
        // The cloth hangs in front of the bar, from the bar's top.
        piece(
            [0.0, 0.0],
            [-10.0, top - 40.0, back + 2.0],
            [10.0, top, back + 3.0],
        ),
        piece(
            [0.0, 42.0],
            [-10.0, top - 2.0, back],
            [10.0, top, back + 2.0],
        ),
    ];
    if !wall {
        parts.push(piece([44.0, 0.0], [-1.0, 0.0, -1.0], [1.0, 42.0, 1.0]));
    }
    parts
}

/// The model of a standing or wall banner state.
pub(super) fn model(name: &str, state: &BlockState) -> Option<Model> {
    let (wall, turn) = match name {
        "standing_banner" => (false, int_property(state, "ground_sign_direction", 0)),
        "wall_banner" => (true, wall_turn(state)?),
        _ => return None,
    };
    Some(spin(parts(wall), turn))
}

#[cfg(test)]
mod tests {
    use world::PropValue;

    use super::super::test_support::{bounds, state};
    use super::*;

    fn built(name: &str, key: &str, value: i32) -> Model {
        model(name, &state(name, &[(key, PropValue::Int(value))])).unwrap()
    }

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-3)
    }

    #[test]
    fn standing_has_cloth_bar_and_pole_almost_two_blocks_high() {
        let banner = built("standing_banner", "ground_sign_direction", 0);
        let [cloth, bar, pole] = &banner.parts[..] else {
            panic!("three parts");
        };
        let (min, max) = bounds(cloth);
        assert!(near(min, [8.0 - 20.0 / 3.0, 8.0 / 3.0, 8.0 + 2.0 / 3.0]));
        assert!(near(max, [8.0 + 20.0 / 3.0, 88.0 / 3.0, 8.0 + 4.0 / 3.0]));
        assert!(near(
            bounds(bar).1,
            [8.0 + 20.0 / 3.0, 88.0 / 3.0, 8.0 + 2.0 / 3.0]
        ));
        assert!(near(
            bounds(pole).0,
            [8.0 - 2.0 / 3.0, 0.0, 8.0 - 2.0 / 3.0]
        ));
        assert!(near(
            bounds(pole).1,
            [8.0 + 2.0 / 3.0, 28.0, 8.0 + 2.0 / 3.0]
        ));
    }

    #[test]
    fn standing_turns_in_sixteenths() {
        let quarter = built("standing_banner", "ground_sign_direction", 4);
        // Turned to the west, the cloth is thin along x and on the west of the pole.
        let (min, max) = bounds(&quarter.parts[0]);
        assert!((max[0] - min[0] - TEXEL).abs() < 1e-3 && max[0] < 8.0);
        let slanted = built("standing_banner", "ground_sign_direction", 2);
        assert!(slanted.parts.len() > 3, "slanted boxes become quads");
    }

    #[test]
    fn wall_has_no_pole_and_hangs_against_the_wall_into_the_cell_below() {
        for (facing, axis, at) in [(3, 2, 0.0), (2, 2, 16.0), (5, 0, 0.0), (4, 0, 16.0)] {
            let banner = built("wall_banner", "facing_direction", facing);
            assert_eq!(banner.parts.len(), 2);
            let (min, max) = bounds(&banner.parts[0]);
            assert!(min[1] < -12.0 && max[1] < 16.0);
            assert!((min[axis] - at).abs() < 3.0 && (max[axis] - at).abs() < 3.0);
        }
    }
}
