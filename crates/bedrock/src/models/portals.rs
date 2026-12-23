//! Nether portals, end portals and end gateways.

use blocks::{Face, Material, Model, ModelFace, Opacity};
use world::BlockState;

use super::parts::{cut, level, opaque};
use super::{parts_model, placed, str_property};

/// The stars seen in an end portal or gateway.
const STARS: &str = "textures/entity/end_portal";

/// The part of the large star image one block shows, in sixteenths of the image.
const STAR_PART: [f32; 4] = [0.0, 0.0, 4.0, 4.0];

/// A see-through sheet 4 thick across the middle of the cell, along `portal_axis`. Only its two
/// wide faces are drawn, so that neighbouring portal blocks join into one.
pub(super) fn nether(state: &BlockState) -> Model {
    let along_z = str_property(state, "portal_axis") == Some("z");
    let (min, max, sides) = if along_z {
        (
            [6.0, 0.0, 0.0],
            [10.0, 16.0, 16.0],
            [Face::East, Face::West],
        )
    } else {
        (
            [0.0, 0.0, 6.0],
            [16.0, 16.0, 10.0],
            [Face::North, Face::South],
        )
    };
    let material = Material::plain(Opacity::Blend);
    parts_model(vec![cut(min, max, material, |face| {
        sides
            .contains(&face)
            .then_some(("portal", [0.0, 0.0, 16.0, 16.0]))
    })])
}

/// A flat sheet of stars at three quarters of the cell's height.
pub(super) fn end() -> Model {
    let mut face = ModelFace::new(STARS);
    face.uv = STAR_PART;
    parts_model(vec![level(12.0, 0.0, 16.0, face, opaque())])
}

/// A full cube of stars.
pub(super) fn gateway() -> Model {
    let mut part = placed([0.0; 3], [16.0; 3], |_| Some(STARS.to_string()), opaque());
    if let blocks::Shape::Box { faces, .. } = &mut part.shape {
        for face in faces.iter_mut().flatten() {
            face.uv = STAR_PART;
        }
    }
    parts_model(vec![part])
}
