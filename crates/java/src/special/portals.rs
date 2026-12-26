//! End portals and end gateways: the stars of one large picture.

use blocks::{Face, Material, ModelFace, Opacity, Part, Shape};

use crate::GameFiles;
use crate::faces::box_corners;

/// The part of the large star picture one block shows, in sixteenths of the picture.
const STAR_PART: [f32; 4] = [0.0, 0.0, 4.0, 4.0];

/// The height of the sheet of an end portal.
const SHEET: f32 = 12.0;

/// The parts of the block of this name; `None` when it is neither or the picture is missing.
pub(super) fn parts(files: &GameFiles, name: &str, light: u8) -> Option<Vec<Part>> {
    let gateway = match name {
        "end_portal" => false,
        "end_gateway" => true,
        _ => return None,
    };
    let stars = ["entity/end_portal/end_portal", "entity/end_portal"]
        .into_iter()
        .find(|key| files.has_texture(key))?;
    let mut face = ModelFace::new(stars);
    face.uv = STAR_PART;
    let material = Material {
        emission: f32::from(light),
        ..Material::plain(Opacity::Opaque)
    };
    Some(vec![if gateway {
        let faces: [Option<ModelFace>; 6] = std::array::from_fn(|i| {
            let mut side = face.clone();
            side.cull = Some(Face::ALL[i]);
            Some(side)
        });
        Part {
            shape: Shape::Box {
                min: [0.0; 3],
                max: [16.0; 3],
                faces,
            },
            material,
        }
    } else {
        let corners = box_corners(Face::Up, [0.0, SHEET, 0.0], [16.0, SHEET, 16.0]);
        Part::quad(corners, face, material)
    }])
}
