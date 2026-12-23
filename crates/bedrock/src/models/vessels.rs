//! Composters, cauldrons and brewing stands.

use blocks::{Face, Material, Medium, Model, ModelFace, Opacity, Part, Tint};
use world::BlockState;

use super::parts::{block_image, cut, cutout, fit, level, opaque};
use super::{bool_property, int_property, parts_model, slot_image, str_property};
use crate::blockdata::{ResolvedBlock, TextureError};

/// An open box with walls 2 thick; what is composted lies inside it.
pub(super) fn composter(state: &BlockState) -> Model {
    let image = |face: Face| match face {
        Face::Up => "composter_top",
        Face::Down => "composter_bottom",
        _ => "composter_side",
    };
    let mut parts = vec![
        fit([0.0; 3], [2.0, 16.0, 16.0], image),
        fit([14.0, 0.0, 0.0], [16.0; 3], image),
        fit([2.0, 0.0, 0.0], [14.0, 16.0, 2.0], image),
        fit([2.0, 0.0, 14.0], [14.0, 16.0, 16.0], image),
        fit([2.0, 0.0, 2.0], [14.0, 2.0, 14.0], |_| "composter_bottom"),
    ];
    let fill = int_property(state, "composter_fill_level", 0).clamp(0, 8);
    if fill > 0 {
        let name = if fill == 8 {
            "compost_ready"
        } else {
            "compost"
        };
        let mut face = ModelFace::new(block_image(name));
        face.uv = [2.0, 2.0, 14.0, 14.0];
        let y = 1.0 + 2.0 * fill.min(7) as f32;
        parts.push(level(y, 2.0, 14.0, face, opaque()));
    }
    parts_model(parts)
}

/// How much light the content of a cauldron gives: only lava shines.
pub(crate) fn cauldron_light(state: &BlockState) -> u8 {
    let lava = str_property(state, "cauldron_liquid") == Some("lava");
    if lava && int_property(state, "fill_level", 0) > 0 {
        15
    } else {
        0
    }
}

/// The iron pot on its four feet, and the surface of what it holds.
pub(super) fn cauldron(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    state: &BlockState,
) -> Option<Model> {
    let image = |face: Face| match face {
        Face::Up => "cauldron_top",
        Face::Down => "cauldron_bottom",
        _ => "cauldron_side",
    };
    let inner = |side: Face| {
        move |face: Face| {
            if face == side {
                "cauldron_inner"
            } else {
                image(face)
            }
        }
    };
    let mut parts = vec![
        fit([0.0, 3.0, 0.0], [2.0, 16.0, 16.0], inner(Face::East)),
        fit([14.0, 3.0, 0.0], [16.0; 3], inner(Face::West)),
        fit([2.0, 3.0, 0.0], [14.0, 16.0, 2.0], inner(Face::South)),
        fit([2.0, 3.0, 14.0], [14.0, 16.0, 16.0], inner(Face::North)),
        fit([2.0, 3.0, 2.0], [14.0, 4.0, 14.0], inner(Face::Up)),
    ];
    // Each foot is an L, as the bottom image shows it: 5 x 3 and 3 x 2.
    for (west, north) in [(true, true), (false, true), (true, false), (false, false)] {
        let span = |low: bool, a: f32, b: f32| {
            if low { (a, b) } else { (16.0 - b, 16.0 - a) }
        };
        for (width, from, to) in [(5.0, 0.0, 3.0), (3.0, 3.0, 5.0)] {
            let (x0, x1) = span(west, 0.0, width);
            let (z0, z1) = span(north, from, to);
            parts.push(fit([x0, 0.0, z0], [x1, 3.0, z1], image));
        }
    }
    let fill = int_property(state, "fill_level", 0).clamp(0, 6);
    if fill > 0 {
        let top = 4.0 + 11.0 * fill as f32 / 6.0;
        let (block, material, tint) = match str_property(state, "cauldron_liquid") {
            Some("lava") => (
                "lava",
                Material {
                    emission: 15.0,
                    medium: Medium::Lava,
                    ..opaque()
                },
                Tint::None,
            ),
            Some("powder_snow") => ("powder_snow", opaque(), Tint::None),
            _ => (
                "water",
                Material {
                    medium: Medium::Water,
                    ior: 1.33,
                    ..Material::plain(Opacity::Blend)
                },
                Tint::Water,
            ),
        };
        let mut face = ModelFace::new(slot_image(&resolve(block).ok()?, Face::Up, 0)?);
        face.uv = [2.0, 2.0, 14.0, 14.0];
        face.tint = tint;
        parts.push(level(top, 2.0, 14.0, face, material));
    }
    Some(parts_model(parts))
}

/// A rod on three feet, with an arm and perhaps a bottle towards each foot.
pub(super) fn brewing_stand(state: &BlockState) -> Model {
    let rod = cut([7.0, 0.0, 7.0], [9.0, 14.0, 9.0], cutout(), |face| {
        let uv = match face {
            Face::Up => [7.0, 2.0, 9.0, 4.0],
            Face::Down => [7.0, 14.0, 9.0, 16.0],
            _ => [7.0, 2.0, 9.0, 16.0],
        };
        Some(("brewing_stand", uv))
    });
    let mut parts = vec![rod];
    for (x, z) in [(9.0, 5.0), (1.0, 1.0), (1.0, 9.0)] {
        parts.push(fit(
            [x, 0.0, z],
            [x + 6.0, 2.0, z + 6.0],
            |_| "brewing_stand_base",
        ));
    }
    // Slot a is over the east foot, b over the south-west one, c over the north-west one.
    let h = 8.0 * std::f32::consts::FRAC_1_SQRT_2;
    let arms = [
        ("brewing_stand_slot_a_bit", [16.0, 8.0]),
        ("brewing_stand_slot_b_bit", [8.0 - h, 8.0 + h]),
        ("brewing_stand_slot_c_bit", [8.0 - h, 8.0 - h]),
    ];
    for (bit, [x, z]) in arms {
        // The left half of the image holds a bottle with the rod side at u 8; the right half is
        // the empty arm with the rod side at its left.
        let (outer, inner) = if bool_property(state, bit) {
            (0.0, 8.0)
        } else {
            (16.0, 8.0)
        };
        let mut face = ModelFace::new(block_image("brewing_stand"));
        face.uv = [outer, 0.0, inner, 16.0];
        let corners = [[x, 16.0, z], [8.0, 16.0, 8.0], [8.0, 0.0, 8.0], [x, 0.0, z]];
        parts.push(Part::quad(corners, face, cutout()));
    }
    parts_model(parts)
}
