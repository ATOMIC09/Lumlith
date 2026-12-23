//! Fire and soul fire standing on the ground: a flame plane along each side of the block and two
//! crossed pairs of leaning planes in the middle, one pair along x and one along z.

use blocks::{Face, Material, Model, ModelFace, Opacity, Part};

use super::{parts_model, slot_image};
use crate::blockdata::{ResolvedBlock, TextureError};

/// How far the side planes stand inside the block, so that they do not lie on a neighbour's face.
const INSET: f32 = 0.25;
/// Where the leaning planes stand on the ground; each reaches the other one's place at the top.
const LEAN: [f32; 2] = [5.0, 11.0];
/// The first painted row of the flame images. The rows above are left off, so that the flames
/// reach the top of the block; in the game they stand about that high or a little higher.
const FIRST_ROW: f32 = 3.0;

/// The planes of a fire made of the two images of its flames.
fn parts(images: &[String; 2]) -> Vec<Part> {
    let material = Material::plain(Opacity::Cutout);
    let plane = |image: usize, along_x: bool, bottom: f32, top: f32| {
        // A point of the plane: `t` runs along it, `across` is its place on the other axis.
        let point = |t: f32, y: f32, across: f32| {
            if along_x {
                [t, y, across]
            } else {
                [across, y, t]
            }
        };
        let corners = [
            point(0.0, 16.0, top),
            point(16.0, 16.0, top),
            point(16.0, 0.0, bottom),
            point(0.0, 0.0, bottom),
        ];
        let mut face = ModelFace::new(&images[image]);
        face.uv = [0.0, FIRST_ROW, 16.0, 16.0];
        Part::quad(corners, face, material)
    };
    let mut parts = Vec::new();
    for (along_x, image) in [(true, 0), (false, 1)] {
        for side in [INSET, 16.0 - INSET] {
            parts.push(plane(image, along_x, side, side));
        }
        parts.push(plane(0, along_x, LEAN[0], LEAN[1]));
        parts.push(plane(1, along_x, LEAN[1], LEAN[0]));
    }
    parts
}

/// The model of a fire or soul fire block.
pub(super) fn model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let images = [
        slot_image(&entry, Face::Up, 0)?,
        slot_image(&entry, Face::Down, 0)?,
    ];
    Some(parts_model(parts(&images)))
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{bounds, resolve};
    use super::*;

    #[test]
    fn eight_cut_out_planes_inside_the_block() {
        for name in ["fire", "soul_fire"] {
            let fire = model(&resolve, name).unwrap();
            assert_eq!(fire.parts.len(), 8);
            for part in &fire.parts {
                assert_eq!(part.material.opacity, Opacity::Cutout);
                let (min, max) = bounds(part);
                assert!(min.iter().all(|v| *v >= 0.0), "{min:?}");
                assert!(max.iter().all(|v| *v <= 16.0), "{max:?}");
                assert_eq!((min[1], max[1]), (0.0, 16.0));
            }
        }
    }
}
