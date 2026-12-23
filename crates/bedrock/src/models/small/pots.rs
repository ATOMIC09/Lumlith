//! The flower pot, empty but for its earth, and the decorated pot without its sherds and without
//! the neck, which would reach above the cell.

use blocks::{Face, Material, Model, Opacity};

use super::super::{parts_model, placed, slot_image};
use super::cut;
use crate::blockdata::ResolvedBlock;

const EARTH: &str = "textures/blocks/dirt";
const DECORATED_SIDE: &str = "textures/blocks/decorated_pot_side";
const DECORATED_BASE: &str = "textures/blocks/decorated_pot_base";

/// Four walls one thick around the earth.
pub(super) fn flower_pot(entry: &ResolvedBlock) -> Option<Model> {
    let image = slot_image(entry, Face::North, 0)?;
    let opaque = Material::plain(Opacity::Opaque);
    let mut parts: Vec<_> = [
        ([5.0, 5.0], [11.0, 6.0]),
        ([5.0, 10.0], [11.0, 11.0]),
        ([5.0, 6.0], [6.0, 10.0]),
        ([10.0, 6.0], [11.0, 10.0]),
    ]
    .into_iter()
    .map(|([x0, z0], [x1, z1])| {
        placed(
            [x0, 0.0, z0],
            [x1, 6.0, z1],
            |_| Some(image.clone()),
            opaque,
        )
    })
    .collect();
    parts.push(placed(
        [6.0, 0.0, 6.0],
        [10.0, 4.0, 10.0],
        |face| match face {
            Face::Up => Some(EARTH.to_string()),
            Face::Down => Some(image.clone()),
            _ => None,
        },
        opaque,
    ));
    Some(parts_model(parts))
}

/// The body; the top shows the opening.
pub(super) fn decorated_pot() -> Model {
    let body = cut(
        [1.0, 0.0, 1.0],
        [15.0, 16.0, 15.0],
        Material::plain(Opacity::Opaque),
        |side| {
            // The base image is 32 texels wide: its two squares, in halves.
            Some(match side {
                Face::Up => (DECORATED_BASE.to_string(), [0.0, 6.5, 7.0, 13.5]),
                Face::Down => (DECORATED_BASE.to_string(), [7.0, 6.5, 14.0, 13.5]),
                _ => (DECORATED_SIDE.to_string(), [1.0, 0.0, 15.0, 16.0]),
            })
        },
    );
    parts_model(vec![body])
}

#[cfg(test)]
mod tests {
    use super::super::super::test_support::{bounds, image_of, resolve};
    use super::super::test_support::in_cell;
    use super::*;

    #[test]
    fn a_flower_pot_has_four_walls_and_earth() {
        let model = flower_pot(&resolve("flower_pot").unwrap()).unwrap();
        in_cell(&model);
        assert_eq!(model.parts.len(), 5);
        assert_eq!(image_of(&model.parts[4], Face::Up), EARTH);
        assert_eq!(bounds(&model.parts[4]).1[1], 4.0);
    }

    #[test]
    fn a_decorated_pot_shows_its_base_on_top() {
        let model = decorated_pot();
        in_cell(&model);
        assert_eq!(
            bounds(&model.parts[0]),
            ([1.0, 0.0, 1.0], [15.0, 16.0, 15.0])
        );
        assert_eq!(image_of(&model.parts[0], Face::Up), DECORATED_BASE);
        assert_eq!(image_of(&model.parts[0], Face::East), DECORATED_SIDE);
    }
}
