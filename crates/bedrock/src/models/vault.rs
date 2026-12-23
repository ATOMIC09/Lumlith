//! Vaults: a cage the size of the block, one cut-out plane per side, so that the far walls show
//! from inside. The images follow `vault_state` and `ominous`, and the front lies on the side
//! `minecraft:cardinal_direction` names.

use blocks::{Face, Material, Model, ModelFace, Opacity, Part};
use world::BlockState;

use super::spawner::side_corners;
use super::{bool_property, facing_model, slot_image, str_property};
use crate::blockdata::{ResolvedBlock, TextureError};

/// The values of `vault_state` in the order the images list them.
const STATES: [&str; 4] = ["inactive", "active", "unlocking", "ejecting"];

/// The model of a vault state. It is built with the front on the north, then turned.
pub(super) fn model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    // The images list the four states, then the four again for the ominous vault.
    let phase = str_property(state, "vault_state")
        .and_then(|s| STATES.iter().position(|v| *v == s))
        .unwrap_or(0);
    let variant = phase + STATES.len() * usize::from(bool_property(state, "ominous"));
    let material = Material::plain(Opacity::Cutout);
    let parts = Face::ALL
        .into_iter()
        .map(|face| {
            let image = slot_image(&entry, face, variant)?;
            Some(Part::quad(
                side_corners(face),
                ModelFace::new(image),
                material,
            ))
        })
        .collect::<Option<Vec<Part>>>()?;
    facing_model(parts, state)
}

#[cfg(test)]
mod tests {
    use world::PropValue;

    use super::super::test_support::{bounds, image_of, resolve_variants, state};
    use super::*;

    fn built(phase: &str, ominous: bool, direction: &str) -> Model {
        let state = state(
            "vault",
            &[
                ("vault_state", PropValue::Str(phase.to_string())),
                ("ominous", PropValue::Bool(ominous)),
                (
                    "minecraft:cardinal_direction",
                    PropValue::Str(direction.to_string()),
                ),
            ],
        );
        model(&|n| resolve_variants(n, 8), "vault", &state).unwrap()
    }

    #[test]
    fn six_cut_out_planes_on_the_sides_of_the_cell() {
        let vault = built("inactive", false, "north");
        assert_eq!(vault.parts.len(), 6);
        for part in &vault.parts {
            assert_eq!(part.material.opacity, Opacity::Cutout);
            let (min, max) = bounds(part);
            let flat: Vec<usize> = (0..3).filter(|&a| min[a] == max[a]).collect();
            assert_eq!(flat.len(), 1, "{min:?} {max:?}");
            assert!((0..3).all(|a| a == flat[0] || (min[a] == 0.0 && max[a] == 16.0)));
        }
    }

    #[test]
    fn state_and_ominous_pick_the_images() {
        for (phase, ominous, variant) in [
            ("inactive", false, 0),
            ("active", false, 1),
            ("ejecting", false, 3),
            ("unlocking", true, 6),
        ] {
            let vault = built(phase, ominous, "north");
            assert_eq!(
                image_of(&vault.parts[0], Face::Up),
                format!("vault_up_{variant}")
            );
        }
    }

    #[test]
    fn the_direction_turns_the_front() {
        for (direction, axis, at) in [
            ("north", 2, 0.0),
            ("south", 2, 16.0),
            ("west", 0, 0.0),
            ("east", 0, 16.0),
        ] {
            let vault = built("inactive", false, direction);
            let front = vault
                .parts
                .iter()
                .find(|p| image_of(p, Face::Up).starts_with("vault_north"))
                .unwrap();
            let (min, max) = bounds(front);
            assert!(
                (min[axis] - at).abs() < 1e-3 && (max[axis] - at).abs() < 1e-3,
                "{direction}"
            );
        }
    }
}
