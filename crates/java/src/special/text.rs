//! The quads with the texts of a sign, just before its board on each side.

use blocks::{Material, ModelFace, Opacity, Part};
use world::BlockState;

use super::place::{Map, angle, clockwise, facing, rotation};
use crate::state::{property, short_name};
use crate::text::{self, Board};
use crate::things::{DATA, Data};

/// The sides of the texts of a sign's state; none when it says nothing.
pub(super) fn parts(state: &BlockState) -> Vec<Part> {
    let name = short_name(state);
    let turn = || angle(&facing(state, "north"));
    // The middle of the front text and the board's middle in z, in 1/16 block, on a sign that
    // is not turned; a font pixel; and the turn.
    let (board, middle, centre, pixel, turned) = if name.ends_with("_wall_hanging_sign") {
        (Board::Hanging, [8.0, 4.88, 9.168], 8.0, 0.225, turn())
    } else if name.ends_with("_hanging_sign") {
        (
            Board::Hanging,
            [8.0, 4.88, 9.168],
            8.0,
            0.225,
            rotation(state),
        )
    } else if name.ends_with("_wall_sign") {
        let middle = [8.0, 40.0 / 3.0 - 5.0, 1.0 + 0.7472];
        (Board::Sign, middle, 1.0, 1.0 / 6.0, turn())
    } else if name.ends_with("_sign") {
        let middle = [8.0, 40.0 / 3.0, 8.0 + 0.7472];
        (Board::Sign, middle, 8.0, 1.0 / 6.0, rotation(state))
    } else {
        return Vec::new();
    };
    let data = property(state, DATA).and_then(|d| Data::from_text(&d));
    let Some(Data::Sign { front, back }) = data else {
        return Vec::new();
    };
    let [wide, high] = board.size().map(|v| v as f32 * pixel / 2.0);
    let [x, y, z] = middle;
    // Top left, top right, bottom right and bottom left as the front's reader sees them.
    let corners = [
        [x - wide, y + high, z],
        [x + wide, y + high, z],
        [x + wide, y - high, z],
        [x - wide, y - high, z],
    ];
    let behind = Map::turn(1, 180.0, [x, y, centre]);
    let sides = [(front, Map::shift([0.0; 3])), (back, behind)];
    sides
        .into_iter()
        .filter(|(side, _)| text::says(side))
        .map(|(side, map)| {
            let map: Map = map.then(clockwise(turned));
            let corners = corners.map(|c| map.apply(c));
            let face = ModelFace::new(text::key(board, &side));
            Part::quad(corners, face, Material::plain(Opacity::Cutout))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::things::{Run, Side};
    use blocks::Shape;
    use world::PropValue;

    fn state(name: &str, key: &str, value: &str, back: bool) -> BlockState {
        let mut side = Side::default();
        side.lines[0].push(Run {
            text: "a".to_owned(),
            ..Run::default()
        });
        let data = Data::Sign {
            back: if back { side.clone() } else { Side::default() },
            front: side,
        };
        let string = |v: &str| PropValue::Str(v.to_owned());
        BlockState::new(
            format!("minecraft:{name}"),
            vec![
                (key.to_owned(), string(value)),
                (DATA.to_owned(), string(&data.to_text())),
            ],
        )
    }

    /// The middle of every quad.
    fn middles(state: &BlockState) -> Vec<[f32; 3]> {
        parts(state)
            .iter()
            .map(|p| {
                let Shape::Quad { corners, .. } = &p.shape else {
                    panic!("no quad");
                };
                std::array::from_fn(|k| {
                    let sum: f32 = corners.iter().map(|c| c[k]).sum();
                    (sum / 4.0 * 1000.0).round() / 1000.0
                })
            })
            .collect()
    }

    #[test]
    fn texts_lie_before_the_boards() {
        let standing = state("oak_sign", "rotation", "0", true);
        assert_eq!(
            middles(&standing),
            [[8.0, 13.333, 8.747], [8.0, 13.333, 7.253]]
        );
        let turned = state("oak_sign", "rotation", "4", false);
        assert_eq!(middles(&turned), [[7.253, 13.333, 8.0]]);
        let wall = state("oak_wall_sign", "facing", "south", false);
        assert_eq!(middles(&wall), [[8.0, 8.333, 1.747]]);
        let hung = state("oak_wall_hanging_sign", "facing", "north", false);
        assert_eq!(middles(&hung), [[8.0, 4.88, 6.832]]);
        let other = state("stone", "rotation", "0", true);
        assert!(parts(&other).is_empty());
    }
}
