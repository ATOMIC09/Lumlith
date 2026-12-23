//! Stonecutters: a base 9 high with the saw blade standing in the middle of its top. The blade
//! runs along x when the block faces north, and turns with `minecraft:cardinal_direction`.

use blocks::{Face, Material, Model, ModelFace, Opacity, Part};
use world::BlockState;

use super::{facing_model, placed, slot_image};
use crate::blockdata::{ResolvedBlock, TextureError};

/// The model of a stonecutter state.
pub(super) fn model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let top = slot_image(&entry, Face::Up, 0)?;
    let bottom = slot_image(&entry, Face::Down, 0)?;
    // The game's table puts the blade's image on the East and West faces; all four sides of the
    // base show the side image.
    let side = slot_image(&entry, Face::North, 0)?;
    let base = placed(
        [0.0; 3],
        [16.0, 9.0, 16.0],
        |face| {
            Some(match face {
                Face::Up => top.clone(),
                Face::Down => bottom.clone(),
                _ => side.clone(),
            })
        },
        Material::plain(Opacity::Opaque),
    );
    let mut blade = ModelFace::new(slot_image(&entry, Face::East, 0)?);
    blade.uv = [0.0, 9.0, 16.0, 16.0];
    let corners = [
        [0.0, 16.0, 8.0],
        [16.0, 16.0, 8.0],
        [16.0, 9.0, 8.0],
        [0.0, 9.0, 8.0],
    ];
    let blade = Part::quad(corners, blade, Material::plain(Opacity::Cutout));
    facing_model(vec![base, blade], state)
}

#[cfg(test)]
mod tests {
    use world::PropValue;

    use super::super::test_support::{bounds, image_of, resolve, state};
    use super::*;

    #[test]
    fn the_blade_turns_with_the_direction() {
        for (direction, along_x) in [
            ("north", true),
            ("east", false),
            ("south", true),
            ("west", false),
        ] {
            let state = state(
                "stonecutter_block",
                &[(
                    "minecraft:cardinal_direction",
                    PropValue::Str(direction.to_string()),
                )],
            );
            let model = model(&resolve, "stonecutter_block", &state).unwrap();
            assert_eq!(model.parts.len(), 2);
            assert_eq!(bounds(&model.parts[0]), ([0.0; 3], [16.0, 9.0, 16.0]));
            assert_eq!(
                image_of(&model.parts[0], Face::East),
                "stonecutter_block_north"
            );
            let (min, max) = bounds(&model.parts[1]);
            let (long, thin) = if along_x { (0, 2) } else { (2, 0) };
            assert_eq!((min[long], max[long]), (0.0, 16.0), "{direction}");
            assert_eq!((min[thin], max[thin]), (8.0, 8.0), "{direction}");
            assert_eq!((min[1], max[1]), (9.0, 16.0));
        }
    }
}
