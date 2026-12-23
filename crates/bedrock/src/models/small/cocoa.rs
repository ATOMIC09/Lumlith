//! Cocoa: a pod hanging by a stalk on the side of a log; `direction` names that side.

use blocks::{Face, Material, Model, ModelFace, Opacity, Part};
use world::BlockState;

use super::super::{int_property, slot_image, spin};
use super::cut;
use crate::blockdata::ResolvedBlock;

/// The width, height and the width of the top image of the pod at each `age`.
const PODS: [(f32, f32, f32); 3] = [(4.0, 5.0, 4.0), (6.0, 7.0, 6.0), (8.0, 9.0, 7.0)];

/// Built with the log to the south, then turned.
pub(super) fn model(entry: &ResolvedBlock, state: &BlockState) -> Option<Model> {
    let age = int_property(state, "age", 0).clamp(0, 2) as usize;
    let image = slot_image(entry, Face::North, age)?;
    let (w, h, top) = PODS[age];
    let pod = cut(
        [8.0 - w / 2.0, 12.0 - h, 15.0 - w],
        [8.0 + w / 2.0, 12.0, 15.0],
        Material::plain(Opacity::Opaque),
        |side| {
            let uv = match side {
                Face::Up | Face::Down => [0.0, 0.0, top, top],
                _ => [15.0 - w, 4.0, 15.0, 4.0 + h],
            };
            Some((image.clone(), uv))
        },
    );
    // The image's stalk rises to the right, towards the log.
    let mut face = ModelFace::new(image);
    face.uv = [12.0, 0.0, 16.0, 4.0];
    let corners = [
        [8.0, 16.0, 12.0],
        [8.0, 16.0, 16.0],
        [8.0, 12.0, 16.0],
        [8.0, 12.0, 12.0],
    ];
    let stalk = Part::quad(corners, face, Material::plain(Opacity::Cutout));
    let direction = int_property(state, "direction", 0).rem_euclid(4);
    Some(spin(vec![pod, stalk], direction * 4))
}

#[cfg(test)]
mod tests {
    use world::PropValue;

    use super::super::super::test_support::{bounds, resolve_variants, state};
    use super::super::test_support::in_cell;
    use super::*;

    #[test]
    fn the_pod_hangs_on_the_side_of_the_direction() {
        let entry = resolve_variants("cocoa", 3).unwrap();
        for age in 0..3 {
            // The axis to the log and where the pod's far end lies on it.
            for (direction, axis, high) in
                [(0, 2, true), (1, 0, false), (2, 2, false), (3, 0, true)]
            {
                let state = state(
                    "cocoa",
                    &[
                        ("age", PropValue::Int(age)),
                        ("direction", PropValue::Int(direction)),
                    ],
                );
                let model = model(&entry, &state).unwrap();
                in_cell(&model);
                let (min, max) = bounds(&model.parts[0]);
                let at = if high { max[axis] } else { min[axis] };
                let want = if high { 15.0 } else { 1.0 };
                assert!((at - want).abs() < 1e-3, "{direction} {min:?} {max:?}");
                let (min, max) = bounds(&model.parts[1]);
                let log = if high { max[axis] } else { min[axis] };
                let edge = if high { 16.0 } else { 0.0 };
                assert!((log - edge).abs() < 1e-3, "{direction}");
                let image = &model.parts[1].model_faces().next().unwrap().image;
                assert_eq!(image, &format!("cocoa_north_{age}"));
            }
        }
    }
}
