//! Bamboo: a thin or thick stalk in the middle of the cell, with two crossed planes of leaves.
//!
//! The stem image holds the four sides of the stalk as columns 3 texels wide from its left edge,
//! and the two end caps as small squares at its right.

use blocks::{Face, Material, Model, ModelFace, Opacity, Part, Rgb, Shape, Tint};
use world::BlockState;

use super::openwork::planes;
use super::{parts_model, slot_image, str_property};
use crate::blockdata::{ResolvedBlock, TextureError};

/// The stalk; `width` is 2 (thin) or 3 (thick).
fn stalk(image: &str, width: f32) -> Part {
    let (low, high) = (8.0 - width / 2.0, 8.0 + width / 2.0);
    let faces = Face::ALL.map(|face| {
        let mut f = ModelFace::new(image);
        let column = |u: f32| [u, 0.0, u + width, 16.0];
        let cap = |v: f32| [13.0, v, 13.0 + width, v + width];
        f.uv = match face {
            Face::North => column(0.0),
            Face::East => column(3.0),
            Face::South => column(6.0),
            Face::West => column(9.0),
            Face::Up => cap(0.0),
            Face::Down => cap(4.0),
        };
        f.cull = matches!(face, Face::Up | Face::Down).then_some(face);
        Some(f)
    });
    Part::boxed(
        [low, 0.0, low],
        [high, 16.0, high],
        faces,
        Material::plain(Opacity::Opaque),
    )
}

/// The tint of the leaves: the game shows them half as bright as their picture, in every light.
const LEAF_TINT: Tint = Tint::Fixed(Rgb([128; 3]));

/// The model of a bamboo state.
pub(super) fn model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let width = match str_property(state, "bamboo_stalk_thickness") {
        Some("thick") => 3.0,
        _ => 2.0,
    };
    // The block's entry lists the stem on its north side, the small leaves on its south side
    // and the large ones on top.
    let mut parts = vec![stalk(&slot_image(&entry, Face::North, 0)?, width)];
    let leaves = match str_property(state, "bamboo_leaf_size") {
        Some("small_leaves") => Some(Face::South),
        Some("large_leaves") => Some(Face::Up),
        _ => None,
    };
    if let Some(slot) = leaves {
        parts.extend(planes(slot_image(&entry, slot, 0)?).map(|mut part| {
            if let Shape::Quad { face, .. } = &mut part.shape {
                face.tint = LEAF_TINT;
            }
            part
        }));
    }
    Some(parts_model(parts))
}

#[cfg(test)]
mod tests {
    use world::PropValue;

    use super::super::test_support::{bounds, image_of, resolve, state};
    use super::*;

    fn built(thickness: &str, leaves: &str) -> Model {
        let text = |s: &str| PropValue::Str(s.to_string());
        let state = state(
            "bamboo",
            &[
                ("bamboo_stalk_thickness", text(thickness)),
                ("bamboo_leaf_size", text(leaves)),
            ],
        );
        model(&resolve, "bamboo", &state).unwrap()
    }

    #[test]
    fn every_state_stays_inside_its_cell() {
        for (thickness, width) in [("thin", 2.0), ("thick", 3.0)] {
            for (leaves, image) in [
                ("no_leaves", None),
                ("small_leaves", Some("bamboo_south")),
                ("large_leaves", Some("bamboo_up")),
            ] {
                let model = built(thickness, leaves);
                assert!(!model.fallback);
                let (min, max) = bounds(&model.parts[0]);
                assert_eq!((max[0] - min[0], max[2] - min[2]), (width, width));
                assert_eq!((min[1], max[1]), (0.0, 16.0));
                assert_eq!(model.parts.len(), if image.is_some() { 3 } else { 1 });
                for part in &model.parts[1..] {
                    assert_eq!(Some(image_of(part, Face::Up)), image);
                    assert!(part.model_faces().all(|f| f.tint == LEAF_TINT));
                }
                assert!(model.parts[0].model_faces().all(|f| f.tint == Tint::None));
                for part in &model.parts {
                    let (min, max) = bounds(part);
                    assert!(min.iter().all(|v| *v >= 0.0) && max.iter().all(|v| *v <= 16.0));
                }
            }
        }
    }

    #[test]
    fn the_stalk_shows_its_columns_and_caps() {
        for (thickness, w) in [("thin", 2.0), ("thick", 3.0)] {
            let model = built(thickness, "no_leaves");
            let uv: Vec<[f32; 4]> = model.parts[0].model_faces().map(|f| f.uv).collect();
            assert!(uv.contains(&[13.0, 0.0, 13.0 + w, w]), "{uv:?}");
            assert!(uv.contains(&[13.0, 4.0, 13.0 + w, 4.0 + w]), "{uv:?}");
            for u in [0.0, 3.0, 6.0, 9.0] {
                assert!(uv.contains(&[u, 0.0, u + w, 16.0]), "{uv:?}");
            }
        }
    }
}
