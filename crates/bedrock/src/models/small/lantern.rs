//! Lanterns: a small body with a neck and a piece of chain, standing or hanging. Only the body
//! and the neck give light.

use blocks::{Face, Material, Model, ModelFace, Opacity, Part};
use world::BlockState;

use super::super::{bool_property, parts_model, slot_image};
use super::cut;
use crate::blockdata::{ResolvedBlock, TextureError};

/// True for `lantern`, `soul_lantern` and the copper lanterns.
pub(in super::super) fn handles(name: &str) -> bool {
    name == "lantern" || (name.ends_with("_lantern") && name != "sea_lantern")
}

/// The two crossed planes of the chain from `low` to `high`, showing `rows` rows of the image.
fn chain(image: &str, low: f32, high: f32) -> [Part; 2] {
    let d = 1.5 * std::f32::consts::FRAC_1_SQRT_2;
    let (near, far) = (8.0 - d, 8.0 + d);
    [[near, far], [far, near]].map(|[z0, z1]| {
        let mut face = ModelFace::new(image);
        face.uv = [11.0, 1.0, 14.0, 1.0 + high - low];
        let corners = [
            [near, high, z0],
            [far, high, z1],
            [far, low, z1],
            [near, low, z0],
        ];
        Part::quad(corners, face, Material::plain(Opacity::Cutout))
    })
}

/// The model of a lantern; `hanging` lifts it off the floor on a chain to the ceiling.
pub(super) fn model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name)
        .or_else(|e| name.strip_prefix("waxed_").map_or(Err(e), resolve))
        .ok()?;
    let image = slot_image(&entry, Face::North, 0)?;
    let hanging = bool_property(state, "hanging");
    let floor = if hanging { 1.0 } else { 0.0 };
    let opaque = Material::plain(Opacity::Opaque);
    let body = cut(
        [5.0, floor, 5.0],
        [11.0, floor + 7.0, 11.0],
        opaque,
        |side| {
            let uv = match side {
                Face::Up | Face::Down => [0.0, 9.0, 6.0, 15.0],
                _ => [0.0, 2.0, 6.0, 9.0],
            };
            Some((image.clone(), uv))
        },
    );
    let neck = cut(
        [6.0, floor + 7.0, 6.0],
        [10.0, floor + 9.0, 10.0],
        opaque,
        |side| {
            let uv = match side {
                Face::Down => return None,
                Face::Up => [1.0, 10.0, 5.0, 14.0],
                _ => [1.0, 0.0, 5.0, 2.0],
            };
            Some((image.clone(), uv))
        },
    );
    let level = f32::from(crate::light::light_level(state));
    let mut parts = vec![body, neck];
    for part in &mut parts {
        part.material.emission = level;
    }
    let top = if hanging { 16.0 } else { floor + 11.0 };
    parts.extend(chain(&image, floor + 9.0, top));
    Some(parts_model(parts))
}

#[cfg(test)]
mod tests {
    use world::PropValue;

    use super::super::super::test_support::{bounds, image_of, resolve, state};
    use super::super::test_support::in_cell;
    use super::*;

    #[test]
    fn a_lantern_stands_or_hangs_and_its_chain_is_dark() {
        for (name, level) in [("lantern", 15.0), ("soul_lantern", 10.0)] {
            for hanging in [false, true] {
                let state = state(name, &[("hanging", PropValue::Bool(hanging))]);
                let model = model(&resolve, name, &state).unwrap();
                in_cell(&model);
                assert_eq!(model.parts.len(), 4);
                let floor = if hanging { 1.0 } else { 0.0 };
                assert_eq!(bounds(&model.parts[0]).0, [5.0, floor, 5.0]);
                assert_eq!(model.parts[0].material.emission, level);
                assert_eq!(model.parts[1].material.emission, level);
                for part in &model.parts[2..] {
                    assert_eq!(part.material.emission, 0.0);
                    assert_eq!(bounds(part).1[1], if hanging { 16.0 } else { 11.0 });
                    assert_eq!(image_of(part, Face::Up), format!("{name}_north"));
                }
            }
        }
    }
}
