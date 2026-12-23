//! Heavy cores, dragon eggs and conduits.

use blocks::{Face, Model, Opacity};

use super::parts::{cut, fit, opaque};
use super::{box_unwrap, entity_box, parts_model};

/// A small heavy cube on the ground.
pub(super) fn heavy_core() -> Model {
    parts_model(vec![cut(
        [4.0, 0.0, 4.0],
        [12.0, 8.0, 12.0],
        opaque(),
        |face| {
            let uv = match face {
                Face::Up => [0.0, 0.0, 8.0, 8.0],
                Face::Down => [8.0, 0.0, 16.0, 8.0],
                _ => [0.0, 8.0, 8.0, 16.0],
            };
            Some(("heavy_core", uv))
        },
    )])
}

/// The layers of the egg from the ground up: top of the layer and its width.
const EGG: [(f32, f32); 8] = [
    (1.0, 10.0),
    (3.0, 12.0),
    (8.0, 14.0),
    (11.0, 12.0),
    (13.0, 10.0),
    (14.0, 8.0),
    (15.0, 6.0),
    (16.0, 4.0),
];

/// A stack of centred boxes, widest low down.
pub(super) fn dragon_egg() -> Model {
    let mut low = 0.0;
    let parts = EGG.map(|(high, width)| {
        let (a, b) = (8.0 - width / 2.0, 8.0 + width / 2.0);
        let part = fit([a, low, a], [b, high, b], |_| "dragon_egg");
        low = high;
        part
    });
    parts_model(parts.to_vec())
}

/// A small box unwrapped from the conduit's base image.
pub(super) fn conduit() -> Model {
    let mut part = entity_box(
        ([5.0; 3], [11.0; 3]),
        &box_unwrap(0.0, 0.0, 6.0, 6.0, 6.0),
        ("textures/blocks/conduit_base", (24.0, 12.0)),
        (Face::South, Face::Up),
        &|_| true,
    );
    part.material.opacity = Opacity::Opaque;
    parts_model(vec![part])
}
