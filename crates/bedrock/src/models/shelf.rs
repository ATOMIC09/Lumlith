//! Shelves: a back board and two shelf boards against one side of the block, open to the front,
//! with three places between them. `minecraft:cardinal_direction` names the side the front looks
//! to. While `powered_bit` is set the middle of the back shows the image of the piece that
//! `powered_shelf_type` joins the shelf as.

use blocks::{Face, Material, Model, ModelFace, Opacity, Part};
use world::BlockState;

use super::{bool_property, facing_model, int_property, slot_image};
use crate::blockdata::{ResolvedBlock, TextureError};

/// Where the shelf boards start and end, from the front; the back board starts behind them.
const BOARD_FRONT: f32 = 11.0;
const BACK_FRONT: f32 = 13.0;

/// Top left texel of the middle strip (16 x 8 texels) of the 32 x 32 image, per state.
const PLAIN: [f32; 2] = [0.0, 4.0];
/// The powered strips, by `powered_shelf_type`: not joined, right end, middle and left end.
const POWERED: [[f32; 2]; 4] = [[16.0, 24.0], [16.0, 16.0], [0.0, 24.0], [0.0, 16.0]];

/// A face showing the texels `rect` of the shelf image (32 x 32).
fn face(image: &str, rect: [f32; 4]) -> ModelFace {
    let mut face = ModelFace::new(image);
    face.uv = rect.map(|v| v / 2.0);
    face
}

/// One board, built facing north. `front` is the texel region on its front; the other faces take
/// the back quadrant of the image (to the right of the front one).
fn board(image: &str, min: [f32; 3], max: [f32; 3], front: [f32; 4]) -> Part {
    let (v0, v1) = (16.0 - max[1], 16.0 - min[1]);
    let faces = Face::ALL.map(|side| {
        let rect = match side {
            Face::North => front,
            Face::South => [32.0 - max[0], v0, 32.0 - min[0], v1],
            Face::East => [32.0 - max[2], v0, 32.0 - min[2], v1],
            Face::West => [16.0 + min[2], v0, 16.0 + max[2], v1],
            // The plain planks of the back quadrant, from its fifth row on.
            Face::Up | Face::Down => [
                16.0 + min[0],
                min[2] - BOARD_FRONT + 4.0,
                16.0 + max[0],
                max[2] - BOARD_FRONT + 4.0,
            ],
        };
        let mut f = face(image, rect);
        // Faces on the cell boundary are hidden by a full neighbour.
        let on_edge = match side {
            Face::Up => max[1] == 16.0,
            Face::Down => min[1] == 0.0,
            Face::North => min[2] == 0.0,
            Face::South => max[2] == 16.0,
            Face::East => max[0] == 16.0,
            Face::West => min[0] == 0.0,
        };
        f.cull = on_edge.then_some(side);
        Some(f)
    });
    Part::boxed(min, max, faces, Material::plain(Opacity::Opaque))
}

/// The model of a shelf state.
pub(super) fn model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let image = slot_image(&resolve(name).ok()?, Face::Up, 0)?;
    let [u, v] = if bool_property(state, "powered_bit") {
        POWERED[int_property(state, "powered_shelf_type", 0).clamp(0, 3) as usize]
    } else {
        PLAIN
    };
    let parts = vec![
        // The upper and lower boards reach from their front edge to the back of the cell.
        board(
            &image,
            [0.0, 12.0, BOARD_FRONT],
            [16.0; 3],
            [0.0, 0.0, 16.0, 4.0],
        ),
        board(
            &image,
            [0.0, 0.0, BOARD_FRONT],
            [16.0, 4.0, 16.0],
            [0.0, 12.0, 16.0, 16.0],
        ),
        // Between them the back board lies further back.
        board(
            &image,
            [0.0, 4.0, BACK_FRONT],
            [16.0, 12.0, 16.0],
            [u, v, u + 16.0, v + 8.0],
        ),
    ];
    facing_model(parts, state)
}

#[cfg(test)]
mod tests {
    use blocks::Shape;
    use world::PropValue;

    use super::super::test_support::{bounds, resolve, state};
    use super::*;

    fn built(direction: &str, powered: bool, kind: i32) -> Model {
        let state = state(
            "oak_shelf",
            &[
                (
                    "minecraft:cardinal_direction",
                    PropValue::Str(direction.to_string()),
                ),
                ("powered_bit", PropValue::Bool(powered)),
                ("powered_shelf_type", PropValue::Int(kind)),
            ],
        );
        model(&resolve, "oak_shelf", &state).unwrap()
    }

    /// The texel region on the front of the middle board of a shelf that looks north.
    fn middle(model: &Model) -> [f32; 4] {
        let Shape::Box { faces, .. } = &model.parts[2].shape else {
            panic!("a box");
        };
        faces[Face::North.index()]
            .as_ref()
            .unwrap()
            .uv
            .map(|v| v * 2.0)
    }

    #[test]
    fn two_boards_and_a_back_that_lies_further_in() {
        let shelf = built("north", false, 0);
        let all: Vec<_> = shelf.parts.iter().map(bounds).collect();
        assert_eq!(
            all,
            [
                ([0.0, 12.0, 11.0], [16.0, 16.0, 16.0]),
                ([0.0, 0.0, 11.0], [16.0, 4.0, 16.0]),
                ([0.0, 4.0, 13.0], [16.0, 12.0, 16.0]),
            ]
        );
    }

    #[test]
    fn the_back_stands_opposite_the_front() {
        for (direction, min, max) in [
            ("south", [0.0, 4.0, 0.0], [16.0, 12.0, 3.0]),
            ("east", [0.0, 4.0, 0.0], [3.0, 12.0, 16.0]),
            ("west", [13.0, 4.0, 0.0], [16.0, 12.0, 16.0]),
        ] {
            assert_eq!(bounds(&built(direction, false, 0).parts[2]), (min, max));
        }
    }

    #[test]
    fn power_and_type_pick_the_middle_strip() {
        assert_eq!(middle(&built("north", false, 2)), [0.0, 4.0, 16.0, 12.0]);
        for (kind, at) in [
            (0, [16.0, 24.0]),
            (1, [16.0, 16.0]),
            (2, [0.0, 24.0]),
            (3, [0.0, 16.0]),
        ] {
            let rect = middle(&built("north", true, kind));
            assert_eq!(rect, [at[0], at[1], at[0] + 16.0, at[1] + 8.0]);
        }
    }
}
