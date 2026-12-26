//! The boxes of the items the game's program draws in a hand: the shield and the trident.

use super::unwrap::{Layer, cube};
use crate::GameFiles;
use crate::quad::{Quad, quad};

/// The plate, whose front with the pattern is at its low z, and the handle behind it.
const SHIELD: Layer = Layer {
    name: "shield",
    picture: [64.0, 64.0],
    cubes: &[
        cube("plate", [-6.0, -11.0, -2.0], [12.0, 22.0, 1.0], [0.0, 0.0]),
        cube("handle", [-1.0, -3.0, -1.0], [2.0, 6.0, 6.0], [26.0, 0.0]),
    ],
};

/// The pole, its base and the three spikes.
const TRIDENT: Layer = Layer {
    name: "trident",
    picture: [32.0, 32.0],
    cubes: &[
        cube("pole", [-0.5, 2.0, -0.5], [1.0, 25.0, 1.0], [0.0, 6.0]),
        cube("base", [-1.5, 0.0, -0.5], [3.0, 2.0, 1.0], [4.0, 0.0]),
        cube(
            "left_spike",
            [-2.5, -3.0, -0.5],
            [1.0, 4.0, 1.0],
            [4.0, 3.0],
        ),
        cube(
            "middle_spike",
            [-0.5, -4.0, -0.5],
            [1.0, 4.0, 1.0],
            [0.0, 0.0],
        ),
        cube(
            "right_spike",
            [1.5, -3.0, -0.5],
            [1.0, 4.0, 1.0],
            [4.0, 3.0],
        )
        .mirrored(),
    ],
};

/// The faces of a layer in the item's own space, where y and z are turned round.
fn faces(files: &GameFiles, layer: &Layer, image: &str) -> Vec<Quad> {
    if !files.has_texture(image) {
        return Vec::new();
    }
    layer
        .cubes
        .iter()
        .flat_map(|c| c.sides(layer.picture))
        .map(|(_, side)| {
            let corners = side.corners.map(|[x, y, z]| [x, -y, -z]);
            let uvs = side.uvs.map(|p| p.map(|v| v * 16.0));
            quad(files, image, corners, uvs)
        })
        .collect()
}

/// The shield showing this picture; nothing when the game lacks it.
pub(crate) fn shield(files: &GameFiles, image: &str) -> Vec<Quad> {
    faces(files, &SHIELD, image)
}

/// The trident; nothing when the game lacks its picture.
pub(crate) fn trident(files: &GameFiles) -> Vec<Quad> {
    let image = ["entity/trident/trident", "entity/trident"]
        .into_iter()
        .find(|p| files.has_texture(p));
    image.map_or_else(Vec::new, |image| faces(files, &TRIDENT, image))
}

#[cfg(test)]
#[path = "held_tests.rs"]
mod tests;
