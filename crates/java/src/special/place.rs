//! Where a shape stands in its cell: turns, scales and shifts.

use world::BlockState;

use crate::state::property;

/// `p` turned by `degrees` about the line along `axis` (0 x, 1 y, 2 z) through the origin,
/// counted right-handed.
pub(super) fn about(p: [f32; 3], axis: usize, degrees: f32) -> [f32; 3] {
    let (s, c) = degrees.to_radians().sin_cos();
    let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
    let mut out = p;
    out[a] = p[a] * c - p[b] * s;
    out[b] = p[a] * s + p[b] * c;
    out
}

/// A map `p -> m p + t`.
#[derive(Debug, Clone, Copy)]
pub(super) struct Map {
    m: [[f32; 3]; 3],
    t: [f32; 3],
}

impl Map {
    /// The map with these images of the three axes, then moved by `t`.
    pub(super) fn axes([x, y, z]: [[f32; 3]; 3], t: [f32; 3]) -> Map {
        Map {
            m: std::array::from_fn(|r| [x[r], y[r], z[r]]),
            t,
        }
    }

    /// Scales each axis, then moves.
    pub(super) fn scale([x, y, z]: [f32; 3], t: [f32; 3]) -> Map {
        Map::axes([[x, 0.0, 0.0], [0.0, y, 0.0], [0.0, 0.0, z]], t)
    }

    pub(super) fn shift(t: [f32; 3]) -> Map {
        Map::scale([1.0; 3], t)
    }

    /// A turn by `degrees` about the line along `axis` through `pivot`.
    pub(super) fn turn(axis: usize, degrees: f32, pivot: [f32; 3]) -> Map {
        let columns = std::array::from_fn(|c| {
            about(
                std::array::from_fn(|k| f32::from(u8::from(k == c))),
                axis,
                degrees,
            )
        });
        let turned = Map::axes(columns, [0.0; 3]);
        let moved = turned.apply(pivot);
        Map {
            t: std::array::from_fn(|k| pivot[k] - moved[k]),
            ..turned
        }
    }

    pub(super) fn apply(&self, p: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|r| {
            self.m[r][0] * p[0] + self.m[r][1] * p[1] + self.m[r][2] * p[2] + self.t[r]
        })
    }

    /// This map followed by `next`.
    pub(super) fn then(&self, next: Map) -> Map {
        let columns = std::array::from_fn(|c| {
            let column = [self.m[0][c], self.m[1][c], self.m[2][c]];
            let moved = next.apply(column);
            std::array::from_fn(|k| moved[k] - next.t[k])
        });
        Map::axes(columns, next.apply(self.t))
    }
}

/// A turn clockwise seen from above about the middle of the cell.
pub(super) fn clockwise(degrees: f32) -> Map {
    Map::turn(1, -degrees, [8.0; 3])
}

/// The angle of a horizontal direction, clockwise from south.
pub(super) fn angle(facing: &str) -> f32 {
    match facing {
        "west" => 90.0,
        "north" => 180.0,
        "east" => 270.0,
        _ => 0.0,
    }
}

/// The value of `facing`, or what a block has when nothing says.
pub(super) fn facing<'a>(state: &'a BlockState, or: &'static str) -> std::borrow::Cow<'a, str> {
    property(state, "facing").unwrap_or(or.into())
}

/// The angle of a state's `rotation`, in sixteenths of a turn.
pub(super) fn rotation(state: &BlockState) -> f32 {
    crate::state::number(state, "rotation") as f32 * 22.5
}
