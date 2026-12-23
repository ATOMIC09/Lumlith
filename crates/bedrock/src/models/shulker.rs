//! Closed shulker boxes. The block state holds no direction; in 3D the block entity does.

use blocks::{Face, Model};

use super::{Unwrap, box_unwrap, entity_box, frame_turn, parts_model, rows, turn_model};

/// How far the base lies inside the lid, so that it shows only through the lid's notches.
const INSET: f32 = 0.02;

/// The model of a shulker box of this name, its lid pointing up.
pub(super) fn model(name: &str) -> Model {
    let colour = match name.strip_suffix("_shulker_box") {
        Some("light_gray") => "silver",
        Some(colour) => colour,
        None => "undyed",
    };
    let image = format!("textures/entity/shulker/shulker_{colour}");
    let image = (image.as_str(), (64.0, 64.0));
    let lid = box_unwrap(0.0, 0.0, 16.0, 12.0, 16.0);
    let base = box_unwrap(0.0, 28.0, 16.0, 8.0, 16.0);
    let front = (Face::South, Face::Up);
    parts_model(vec![
        entity_box(([0.0, 4.0, 0.0], [16.0; 3]), &lid, image, front, &|face| {
            face != Face::Down
        }),
        entity_box(
            ([INSET, 0.0, INSET], [16.0 - INSET, 8.0, 16.0 - INSET]),
            &Unwrap {
                left: rows(base.left, 0.0, 8.0),
                ..base
            },
            image,
            front,
            &|face| face != Face::Up,
        ),
    ])
}

/// The model turned so that its lid points along `up`.
pub(crate) fn turned(model: Model, up: Face) -> Model {
    let roll = match up {
        Face::Up => Face::North,
        Face::Down => Face::South,
        _ => Face::Up,
    };
    match frame_turn((Face::Up, Face::North), (up, roll)) {
        Some(turn) => turn_model(model, &turn),
        None => model,
    }
}
