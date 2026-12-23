//! The cactus, whose sides stand inside the cell so that the spines stick out over the corners,
//! and the scaffolding: a lid on four legs with a frame under it.

use blocks::{Face, Material, Model, ModelFace, Opacity, Part};

use super::super::{flat_corners, parts_model, placed, side_corners, slot_image};
use crate::blockdata::ResolvedBlock;

/// A cut-out quad showing the whole image of one slot.
fn quad(entry: &ResolvedBlock, slot: Face, corners: [[f32; 3]; 4]) -> Option<Part> {
    let face = ModelFace::new(slot_image(entry, slot, 0)?);
    Some(Part::quad(corners, face, Material::plain(Opacity::Cutout)))
}

pub(super) fn cactus(entry: &ResolvedBlock) -> Option<Model> {
    let mut parts = vec![
        quad(entry, Face::Up, flat_corners(16.0))?,
        quad(entry, Face::Down, flat_corners(0.0))?,
    ];
    for side in [Face::North, Face::South, Face::East, Face::West] {
        parts.push(quad(entry, side, side_corners(side, 1.0))?);
    }
    Some(parts_model(parts))
}

pub(super) fn scaffolding(entry: &ResolvedBlock) -> Option<Model> {
    let images = Face::ALL.map(|face| slot_image(entry, face, 0));
    if images.iter().any(Option::is_none) {
        return None;
    }
    // The lid covers the tops of the legs and of the frame.
    let mut parts = vec![quad(entry, Face::Up, flat_corners(16.0))?];
    let cutout = Material::plain(Opacity::Cutout);
    let mut add = |min: [f32; 3], max: [f32; 3], ends: &[Face]| {
        parts.push(placed(
            min,
            max,
            |face| {
                (face != Face::Up && !ends.contains(&face))
                    .then(|| images[face.index()].clone())
                    .flatten()
            },
            cutout,
        ));
    };
    for x in [0.0, 14.0] {
        for z in [0.0, 14.0] {
            add([x, 0.0, z], [x + 2.0, 16.0, z + 2.0], &[]);
        }
    }
    for at in [0.0, 14.0] {
        add(
            [2.0, 14.0, at],
            [14.0, 16.0, at + 2.0],
            &[Face::East, Face::West],
        );
        add(
            [at, 14.0, 2.0],
            [at + 2.0, 16.0, 14.0],
            &[Face::North, Face::South],
        );
    }
    Some(parts_model(parts))
}

#[cfg(test)]
mod tests {
    use super::super::super::test_support::{bounds, image_of, resolve};
    use super::super::test_support::in_cell;
    use super::*;

    #[test]
    fn a_cactus_has_its_sides_one_inside_the_cell() {
        let model = cactus(&resolve("cactus").unwrap()).unwrap();
        in_cell(&model);
        assert_eq!(model.parts.len(), 6);
        assert_eq!(
            bounds(&model.parts[2]),
            ([0.0, 0.0, 1.0], [16.0, 16.0, 1.0])
        );
        assert_eq!(image_of(&model.parts[2], Face::Up), "cactus_north");
        assert_eq!(image_of(&model.parts[0], Face::Up), "cactus_up");
    }

    #[test]
    fn scaffolding_is_a_lid_four_legs_and_a_frame() {
        let model = scaffolding(&resolve("scaffolding").unwrap()).unwrap();
        in_cell(&model);
        assert_eq!(model.parts.len(), 9);
        assert_eq!(image_of(&model.parts[0], Face::Up), "scaffolding_up");
        assert_eq!(bounds(&model.parts[1]), ([0.0; 3], [2.0, 16.0, 2.0]));
    }
}
