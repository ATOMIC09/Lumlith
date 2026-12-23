//! Standing, wall and hanging signs, built with the front on the south and then turned.
//!
//! A hanging sign with `hanging` set is under a ceiling: with two chains, or with `attached_bit`
//! one chain in the form of a V. Without it the sign is on the side of a block, below a bar.

use blocks::{Face, Material, Model, Opacity, Part};
use world::BlockState;

use super::{
    DROPPER_FACES, TURN, Unwrap, bool_property, box_unwrap, entity_box, entity_face, facing_in,
    int_property, rows, spin,
};

/// What a sign block name is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SignKind {
    Standing,
    Wall,
    Hanging,
}

/// The kind of a sign block name and its wood (empty for oak).
pub(crate) fn sign_kind(name: &str) -> Option<(SignKind, &str)> {
    if name == "standing_sign" {
        return Some((SignKind::Standing, ""));
    }
    if name == "wall_sign" {
        return Some((SignKind::Wall, ""));
    }
    [
        ("_standing_sign", SignKind::Standing),
        ("_wall_sign", SignKind::Wall),
        ("_hanging_sign", SignKind::Hanging),
    ]
    .into_iter()
    .find_map(|(suffix, kind)| Some((kind, name.strip_suffix(suffix)?)))
}

/// The entity image of a sign of `wood` (empty for oak).
pub(super) fn sign_image(kind: SignKind, wood: &str) -> Option<String> {
    let wood = if wood == "oak" { "" } else { wood };
    if kind == SignKind::Hanging {
        let wood = match wood {
            "" => "oak",
            "darkoak" => "dark_oak",
            w => w,
        };
        return matches!(
            wood,
            "oak"
                | "spruce"
                | "birch"
                | "jungle"
                | "acacia"
                | "dark_oak"
                | "crimson"
                | "warped"
                | "mangrove"
                | "cherry"
                | "bamboo"
                | "pale_oak"
        )
        .then(|| format!("textures/entity/{wood}_hanging_sign"));
    }
    Some(format!(
        "textures/entity/{}",
        match wood {
            "" => "sign".to_string(),
            "spruce" | "birch" | "jungle" | "acacia" | "darkoak" | "crimson" | "warped" => {
                format!("sign_{wood}")
            }
            "mangrove" | "cherry" | "bamboo" | "pale_oak" => format!("{wood}_sign"),
            _ => return None,
        }
    ))
}

const SIGN_SIZE: (f32, f32) = (64.0, 32.0);
/// The game draws a sign at 2/3 of its image size: the board is this thick.
pub(crate) const SIGN_THICK: f32 = 4.0 / 3.0;

/// The turn of a wall sign or a hanging sign on a wall, in sixteenths: the face the sign looks
/// at is named by `facing_direction` (2 north, 3 south, 4 west, 5 east); the sign stands against
/// the opposite wall (checked with `chunkray attach`).
pub(crate) fn wall_turn(state: &BlockState) -> Option<i32> {
    let front = facing_in(state, &DROPPER_FACES)?;
    Some(4 * TURN.iter().position(|f| *f == front)? as i32)
}

/// Whether a hanging sign hangs from the V chain.
fn v_chain(state: &BlockState) -> bool {
    bool_property(state, "hanging") && bool_property(state, "attached_bit")
}

/// The turn of a sign in sixteenths.
pub(crate) fn sign_turn(kind: SignKind, state: &BlockState) -> Option<i32> {
    let ground = int_property(state, "ground_sign_direction", 0);
    match kind {
        SignKind::Standing => Some(ground),
        SignKind::Wall => wall_turn(state),
        SignKind::Hanging if v_chain(state) => Some(ground),
        SignKind::Hanging => Some(wall_turn(state).unwrap_or(ground)),
    }
}

/// The board, the bar of a sign beside a block, and the chains.
fn hanging_parts(state: &BlockState, image: (&str, (f32, f32))) -> Vec<Part> {
    let frame = (Face::South, Face::Up);
    let mut parts = vec![entity_box(
        ([1.0, 0.0, 7.0], [15.0, 10.0, 9.0]),
        &box_unwrap(0.0, 12.0, 14.0, 10.0, 2.0),
        image,
        frame,
        &|_| true,
    )];
    if !bool_property(state, "hanging") {
        parts.push(entity_box(
            ([0.0, 14.0, 6.0], [16.0, 16.0, 10.0]),
            &box_unwrap(0.0, 0.0, 16.0, 2.0, 4.0),
            image,
            frame,
            &|_| true,
        ));
    }
    // A flat piece of chain from `a` to `b` (x, z), showing the texels from `u`, `width` wide.
    let chain = |a: [f32; 2], b: [f32; 2], u: f32, width: f32| {
        Part::quad(
            [
                [a[0], 16.0, a[1]],
                [b[0], 16.0, b[1]],
                [b[0], 10.0, b[1]],
                [a[0], 10.0, a[1]],
            ],
            entity_face(image.0, image.1, [u, 6.0, u + width, 12.0], 0),
            Material::plain(Opacity::Cutout),
        )
    };
    if v_chain(state) {
        parts.push(chain([2.0, 8.0], [14.0, 8.0], 14.0, 12.0));
    } else {
        // Each chain is two pieces 3 wide that cross at right angles.
        let h = 1.5 * std::f32::consts::FRAC_1_SQRT_2;
        for x in [3.0, 13.0] {
            parts.push(chain([x - h, 8.0 - h], [x + h, 8.0 + h], 0.0, 3.0));
            parts.push(chain([x - h, 8.0 + h], [x + h, 8.0 - h], 6.0, 3.0));
        }
    }
    parts
}

/// The model of a sign.
pub(super) fn sign_model(name: &str, state: &BlockState) -> Option<Model> {
    let (kind, wood) = sign_kind(name)?;
    let key = sign_image(kind, wood)?;
    let image = (key.as_str(), SIGN_SIZE);
    let half = SIGN_THICK / 2.0;
    let turn = sign_turn(kind, state)?;
    let frame = (Face::South, Face::Up);
    let parts = match kind {
        SignKind::Standing => {
            // Board 16 x 8, post 4/3 wide, both centred on the cell.
            let board = box_unwrap(0.0, 0.0, 24.0, 12.0, 2.0);
            let board = Unwrap {
                front: [2.0, 2.0, 26.0, 14.0],
                ..board
            };
            let post = box_unwrap(0.0, 14.0, 2.0, 14.0, 2.0);
            // The post is 8 px tall on screen against 9 1/3: its lowest 12 image rows show.
            let post = Unwrap {
                left: rows(post.left, 2.0, 14.0),
                front: rows(post.front, 2.0, 14.0),
                right: rows(post.right, 2.0, 14.0),
                back: rows(post.back, 2.0, 14.0),
                ..post
            };
            vec![
                entity_box(
                    ([0.0, 8.0, 8.0 - half], [16.0, 16.0, 8.0 + half]),
                    &board,
                    image,
                    frame,
                    &|_| true,
                ),
                entity_box(
                    ([8.0 - half, 0.0, 8.0 - half], [8.0 + half, 8.0, 8.0 + half]),
                    &post,
                    image,
                    frame,
                    &|face| face != Face::Up,
                ),
            ]
        }
        SignKind::Wall => vec![entity_box(
            ([0.0, 4.0, 0.0], [16.0, 12.0, SIGN_THICK]),
            &box_unwrap(0.0, 0.0, 24.0, 12.0, 2.0),
            image,
            frame,
            // The back is against the wall.
            &|face| face != Face::North,
        )],
        SignKind::Hanging => hanging_parts(state, image),
    };
    Some(spin(parts, turn))
}

#[cfg(test)]
mod tests {
    use blocks::Shape;
    use world::PropValue;

    use super::super::test_support::{bounds, state};
    use super::*;

    fn built(hanging: bool, attached: bool) -> Model {
        let state = state(
            "oak_hanging_sign",
            &[
                ("hanging", PropValue::Bool(hanging)),
                ("attached_bit", PropValue::Bool(attached)),
                ("facing_direction", PropValue::Int(3)),
                ("ground_sign_direction", PropValue::Int(4)),
            ],
        );
        sign_model("oak_hanging_sign", &state).unwrap()
    }

    fn quads(model: &Model) -> usize {
        model
            .parts
            .iter()
            .filter(|p| matches!(p.shape, Shape::Quad { .. }))
            .count()
    }

    #[test]
    fn beside_a_block_it_has_a_bar_and_two_crossed_chains() {
        let sign = built(false, false);
        assert_eq!((sign.parts.len(), quads(&sign)), (6, 4));
        assert_eq!(
            bounds(&sign.parts[1]),
            ([0.0, 14.0, 6.0], [16.0, 16.0, 10.0])
        );
        // Chains reach from the board to the top of the cell.
        let (min, max) = bounds(&sign.parts[2]);
        assert_eq!((min[1], max[1]), (10.0, 16.0));
        // `attached_bit` alone changes nothing.
        assert_eq!(built(false, true), sign);
    }

    #[test]
    fn under_a_ceiling_it_has_no_bar() {
        let two = built(true, false);
        assert_eq!((two.parts.len(), quads(&two)), (5, 4));
        // The V chain turns with `ground_sign_direction`: a quarter turn makes it run along z.
        let v = built(true, true);
        assert_eq!((v.parts.len(), quads(&v)), (2, 1));
        let (min, max) = bounds(&v.parts[1]);
        assert!(max[0] - min[0] < 1e-3 && (max[2] - min[2] - 12.0).abs() < 1e-3);
    }
}
