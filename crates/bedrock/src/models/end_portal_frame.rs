//! End portal frames: a box 13 high and, with `end_portal_eye_bit`, the eye on top of it.
//! `minecraft:cardinal_direction` turns the images of the top.

use blocks::{Face, Material, Model, ModelFace, Opacity, Part};
use world::BlockState;

use super::{bool_property, facing_model, placed, slot_image};
use crate::blockdata::{ResolvedBlock, TextureError};

const EYE: &str = "textures/blocks/endframe_eye";

/// The model of an end portal frame state.
pub(super) fn model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let images = Face::ALL.map(|face| slot_image(&entry, face, 0));
    if images.iter().any(Option::is_none) {
        return None;
    }
    let material = Material::plain(Opacity::Opaque);
    let mut parts = vec![placed(
        [0.0; 3],
        [16.0, 13.0, 16.0],
        |face| images[face.index()].clone(),
        material,
    )];
    if bool_property(state, "end_portal_eye_bit") {
        // The eye image holds the sides of the eye in its upper rows and the top below them.
        let faces = Face::ALL.map(|face| {
            let uv = match face {
                Face::Up => [4.0, 4.0, 12.0, 12.0],
                Face::Down => return None,
                _ => [4.0, 0.0, 12.0, 3.0],
            };
            let mut f = ModelFace::new(EYE);
            f.uv = uv;
            f.cull = (face == Face::Up).then_some(Face::Up);
            Some(f)
        });
        parts.push(Part::boxed(
            [4.0, 13.0, 4.0],
            [12.0, 16.0, 12.0],
            faces,
            material,
        ));
    }
    facing_model(parts, state)
}

#[cfg(test)]
mod tests {
    use blocks::Shape;
    use world::PropValue;

    use super::super::test_support::{bounds, image_of, resolve, state};
    use super::*;

    fn built(eye: bool, direction: &str) -> Model {
        let state = state(
            "end_portal_frame",
            &[
                ("end_portal_eye_bit", PropValue::Bool(eye)),
                (
                    "minecraft:cardinal_direction",
                    PropValue::Str(direction.to_string()),
                ),
            ],
        );
        model(&resolve, "end_portal_frame", &state).unwrap()
    }

    #[test]
    fn the_eye_comes_with_its_bit() {
        assert_eq!(built(false, "north").parts.len(), 1);
        let with = built(true, "north");
        assert_eq!(with.parts.len(), 2);
        assert_eq!(bounds(&with.parts[0]), ([0.0; 3], [16.0, 13.0, 16.0]));
        assert_eq!(
            bounds(&with.parts[1]),
            ([4.0, 13.0, 4.0], [12.0, 16.0, 12.0])
        );
        assert_eq!(image_of(&with.parts[1], Face::Up), EYE);
    }

    #[test]
    fn the_direction_turns_the_top() {
        let rotation = |direction| {
            let Shape::Box { faces, .. } = &built(false, direction).parts[0].shape else {
                panic!("a box");
            };
            faces[Face::Up.index()].as_ref().unwrap().rotation
        };
        let turns = ["north", "east", "south", "west"].map(rotation);
        assert_eq!(turns, [0, 90, 180, 270]);
    }
}
