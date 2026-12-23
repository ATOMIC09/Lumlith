//! Bells: the bell with its rim, and what it hangs from.

use blocks::{Face, Model};
use world::BlockState;

use super::parts::{cut, fit, opaque};
use super::workshop::direction_side;
use super::{spin, str_property};

/// The model of a bell state. It is built with the front on the south, the wall of a side bell
/// on the north, then turned to `direction`.
pub(super) fn model(state: &BlockState) -> Model {
    let body = cut([5.0, 6.0, 5.0], [11.0, 13.0, 11.0], opaque(), |face| {
        Some(match face {
            Face::Up => ("bell_top", [1.0, 1.0, 7.0, 7.0]),
            Face::Down => ("bell_bottom", [1.0, 1.0, 7.0, 7.0]),
            _ => ("bell_side", [1.0, 0.0, 7.0, 7.0]),
        })
    });
    let rim = cut([4.0, 4.0, 4.0], [12.0, 6.0, 12.0], opaque(), |face| {
        Some(match face {
            Face::Up => ("bell_top", [0.0, 0.0, 8.0, 8.0]),
            Face::Down => ("bell_bottom", [0.0, 0.0, 8.0, 8.0]),
            _ => ("bell_side", [0.0, 7.0, 8.0, 9.0]),
        })
    });
    let mut parts = vec![body, rim];
    let wood = |_| "planks_big_oak";
    match str_property(state, "attachment") {
        Some("hanging") => parts.push(fit([7.0, 13.0, 7.0], [9.0, 16.0, 9.0], wood)),
        Some("side") => parts.push(fit([7.0, 13.0, 0.0], [9.0, 15.0, 9.0], wood)),
        Some("multiple") => parts.push(fit([7.0, 13.0, 0.0], [9.0, 15.0, 16.0], wood)),
        _ => {
            for x in [0.0, 14.0] {
                parts.push(fit([x, 0.0, 6.0], [x + 2.0, 16.0, 10.0], |_| "stone"));
            }
            parts.push(fit([2.0, 13.0, 7.0], [14.0, 15.0, 9.0], wood));
        }
    }
    let quarters = match direction_side(state) {
        Face::West => 1,
        Face::North => 2,
        Face::East => 3,
        _ => 0,
    };
    spin(parts, 4 * quarters)
}
