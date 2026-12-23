//! Chains: two crossed strips 3 units wide through the middle of the block, over its whole
//! length, along the state's axis.

use blocks::{Face, Material, Model, ModelFace, Opacity, Part};
use world::BlockState;

use super::{parts_model, slot_image, str_property};
use crate::blockdata::{ResolvedBlock, TextureError};

/// The width of a strip, in 1/16 block and in texels: the chain stands in the first columns of
/// its images.
const WIDTH: f32 = 3.0;

/// The two strips of an upright chain, at 45 degrees to the block, each with its own image.
fn parts(images: &[String; 2]) -> Vec<Part> {
    let material = Material::plain(Opacity::Cutout);
    // Half the width, measured along x and along z.
    let d = WIDTH / 2.0 * std::f32::consts::FRAC_1_SQRT_2;
    let (low, high) = (8.0 - d, 8.0 + d);
    [(0, low, high), (1, high, low)]
        .map(|(image, z0, z1)| {
            let mut face = ModelFace::new(&images[image]);
            face.uv = [0.0, 0.0, WIDTH, 16.0];
            let corners = [
                [low, 16.0, z0],
                [high, 16.0, z1],
                [high, 0.0, z1],
                [low, 0.0, z0],
            ];
            Part::quad(corners, face, material)
        })
        .to_vec()
}

/// The model of a chain state; `pillar_axis` (or `axis`) is x, y or z.
pub(super) fn model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    // The iron chain was once called just "chain", and packs may know only that name.
    let entry = match resolve(name) {
        Err(TextureError::UnknownName) if name == "iron_chain" => resolve("chain"),
        found => found,
    }
    .ok()?;
    let images = [
        slot_image(&entry, Face::Up, 0)?,
        slot_image(&entry, Face::North, 0)?,
    ];
    let axis = str_property(state, "pillar_axis").or_else(|| str_property(state, "axis"));
    let up = match axis {
        Some("x") => Face::East,
        Some("z") => Face::South,
        _ => Face::Up,
    };
    parts_model(parts(&images)).turned_up(up)
}

#[cfg(test)]
mod tests {
    use world::PropValue;

    use super::super::test_support::{bounds, resolve, state};
    use super::*;

    #[test]
    fn the_strips_follow_the_axis() {
        for (axis, long) in [("x", 0), ("y", 1), ("z", 2)] {
            let state = state(
                "iron_chain",
                &[("pillar_axis", PropValue::Str(axis.to_string()))],
            );
            let chain = model(&resolve, "iron_chain", &state).unwrap();
            assert_eq!(chain.parts.len(), 2);
            for part in &chain.parts {
                let (min, max) = bounds(part);
                for i in 0..3 {
                    if i == long {
                        assert_eq!((min[i], max[i]), (0.0, 16.0), "{axis}");
                    } else {
                        assert!(min[i] > 6.0 && max[i] < 10.0, "{axis} {min:?} {max:?}");
                    }
                }
            }
        }
    }
}
