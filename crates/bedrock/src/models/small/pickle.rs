//! Sea pickles: one to four small bodies in a cell, open at the top; living ones carry two
//! crossed planes of light shoots.

use blocks::{Face, Material, Model, ModelFace, Opacity, Part};
use world::BlockState;

use super::super::{bool_property, int_property, parts_model, slot_image};
use super::cut;
use crate::blockdata::ResolvedBlock;

/// The low corner (x, z) and the height of each body.
const PICKLES: [([f32; 2], f32); 4] = [
    ([6.0, 6.0], 6.0),
    ([10.0, 9.0], 4.0),
    ([9.0, 2.0], 6.0),
    ([2.0, 9.0], 7.0),
];

/// Where the first of one, two, three or four bodies stands.
const FIRST: [[f32; 2]; 4] = [[6.0, 6.0], [3.0, 4.0], [3.0, 4.0], [3.0, 4.0]];

pub(super) fn model(entry: &ResolvedBlock, state: &BlockState) -> Option<Model> {
    let image = slot_image(entry, Face::North, 0)?;
    let count = int_property(state, "cluster_count", 0).clamp(0, 3) as usize;
    let alive = !bool_property(state, "dead_bit");
    let cutout = Material::plain(Opacity::Cutout);
    let mut parts = Vec::new();
    for (i, (at, h)) in PICKLES.into_iter().take(count + 1).enumerate() {
        let [x, z] = if i == 0 { FIRST[count] } else { at };
        parts.push(cut([x, 0.0, z], [x + 4.0, h, z + 4.0], cutout, |side| {
            let uv = match side {
                Face::Up => [4.0, 1.0, 8.0, 5.0],
                Face::Down => [8.0, 1.0, 12.0, 5.0],
                _ => [4.0, 5.0, 8.0, 5.0 + h],
            };
            Some((image.clone(), uv))
        }));
        // The dark inside, just below the rim.
        let mut dark = ModelFace::new(&image);
        dark.uv = [8.0, 1.0, 12.0, 5.0];
        let y = h - 0.5;
        let corners = [
            [x, y, z],
            [x + 4.0, y, z],
            [x + 4.0, y, z + 4.0],
            [x, y, z + 4.0],
        ];
        parts.push(Part::quad(corners, dark, cutout));
        if !alive {
            continue;
        }
        // Half the width of a shoot, along x and along z.
        let d = std::f32::consts::FRAC_1_SQRT_2;
        for (u, dz) in [(1.0, d), (13.0, -d)] {
            let mut face = ModelFace::new(&image);
            face.uv = [u, 0.0, u + 2.0, 5.0];
            let (mx, mz) = (x + 2.0, z + 2.0);
            let corners = [
                [mx - d, h + 5.0, mz - dz],
                [mx + d, h + 5.0, mz + dz],
                [mx + d, h, mz + dz],
                [mx - d, h, mz - dz],
            ];
            parts.push(Part::quad(corners, face, cutout));
        }
    }
    Some(parts_model(parts))
}

#[cfg(test)]
mod tests {
    use world::PropValue;

    use super::super::super::test_support::{bounds, resolve, state};
    use super::super::test_support::in_cell;
    use super::*;

    #[test]
    fn pickles_follow_the_count_and_the_dead_have_no_shoots() {
        for count in 0..4 {
            for dead in [false, true] {
                let state = state(
                    "sea_pickle",
                    &[
                        ("cluster_count", PropValue::Int(count)),
                        ("dead_bit", PropValue::Bool(dead)),
                    ],
                );
                let model = model(&resolve("sea_pickle").unwrap(), &state).unwrap();
                in_cell(&model);
                let each = if dead { 2 } else { 4 };
                assert_eq!(model.parts.len(), (count as usize + 1) * each);
                assert_eq!(bounds(&model.parts[0]).1[1], 6.0);
            }
        }
    }
}
