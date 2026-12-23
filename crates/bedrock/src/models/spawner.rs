//! Monster spawners and trial spawners: cages the size of a block. Each side is one cut-out
//! plane, seen from both sides, so that the far walls show from inside through the holes. A trial
//! spawner's images follow `trial_spawner_state` and `ominous`.

use blocks::{Face, Material, Model, ModelFace, Opacity, Part};
use world::BlockState;

use super::{bool_property, int_property, parts_model, slot_image};
use crate::blockdata::{ResolvedBlock, TextureError};

/// The states a trial spawner has; its images list these for the normal one, then again for
/// the ominous one.
const TRIAL_STATES: i32 = 6;

/// The corners of the side `face` of the cell, in the order of a quad seen from outside.
pub(super) fn side_corners(face: Face) -> [[f32; 3]; 4] {
    let (o, s) = (0.0, 16.0);
    match face {
        Face::South => [[o, s, s], [s, s, s], [s, o, s], [o, o, s]],
        Face::North => [[s, s, o], [o, s, o], [o, o, o], [s, o, o]],
        Face::East => [[s, s, s], [s, s, o], [s, o, o], [s, o, s]],
        Face::West => [[o, s, o], [o, s, s], [o, o, s], [o, o, o]],
        Face::Up => [[o, s, o], [s, s, o], [s, s, s], [o, s, s]],
        Face::Down => [[s, o, o], [o, o, o], [o, o, s], [s, o, s]],
    }
}

/// The model of a monster spawner or a trial spawner.
pub(super) fn model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let variant = if name == "trial_spawner" {
        let phase = int_property(state, "trial_spawner_state", 0).clamp(0, TRIAL_STATES - 1);
        let ominous = i32::from(bool_property(state, "ominous"));
        (phase + TRIAL_STATES * ominous) as usize
    } else {
        0
    };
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
    Some(parts_model(parts))
}

#[cfg(test)]
mod tests {
    use world::PropValue;

    use super::super::test_support::{bounds, image_of, resolve_variants, state};
    use super::*;

    fn built(name: &str, phase: i32, ominous: bool) -> Model {
        let state = state(
            name,
            &[
                ("trial_spawner_state", PropValue::Int(phase)),
                ("ominous", PropValue::Bool(ominous)),
            ],
        );
        model(&|n| resolve_variants(n, 12), name, &state).unwrap()
    }

    #[test]
    fn six_cut_out_planes_on_the_sides_of_the_cell() {
        let cage = built("mob_spawner", 0, false);
        assert_eq!(cage.parts.len(), 6);
        for part in &cage.parts {
            assert_eq!(part.material.opacity, Opacity::Cutout);
            let (min, max) = bounds(part);
            // Flat on one side of the cell, spanning it on the two other axes.
            let flat: Vec<usize> = (0..3).filter(|&a| min[a] == max[a]).collect();
            assert_eq!(flat.len(), 1, "{min:?} {max:?}");
            assert!(min[flat[0]] == 0.0 || min[flat[0]] == 16.0);
            assert!((0..3).all(|a| a == flat[0] || (min[a] == 0.0 && max[a] == 16.0)));
        }
    }

    #[test]
    fn state_and_ominous_pick_the_images() {
        for (phase, ominous, variant) in [(0, false, 0), (2, false, 2), (0, true, 6), (4, true, 10)]
        {
            let cage = built("trial_spawner", phase, ominous);
            assert_eq!(
                image_of(&cage.parts[0], Face::Up),
                format!("trial_spawner_up_{variant}")
            );
        }
        let plain = built("mob_spawner", 3, true);
        assert_eq!(image_of(&plain.parts[0], Face::Up), "mob_spawner_up_0");
    }
}
