//! The faces of one element where they are after all turns, with their place in the picture.

use blocks::Face;

use crate::models::{Element, ElementFace};

/// One face in the cell: its corners as seen from outside (top left, top right, bottom right,
/// bottom left of the face, by the convention on [`blocks::ModelFace`]) and the picture point at
/// each of them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Placed {
    pub(crate) corners: [[f32; 3]; 4],
    pub(crate) uvs: [[f32; 2]; 4],
    /// The side the face looks to and the box it belongs to, when the element is square to the
    /// axes; `None` for a quad.
    pub(crate) in_box: Option<(Face, [f32; 3], [f32; 3])>,
    /// True when the element has no thickness.
    pub(crate) thin: bool,
}

type Matrix = [[f32; 3]; 3];

/// How far from 0 a matrix entry may be and still count as 0.
const SQUARE: f32 = 1e-5;

fn apply(m: &Matrix, v: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|r| m[r][0] * v[0] + m[r][1] * v[1] + m[r][2] * v[2])
}

fn times(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}

/// The right-handed turn by `degrees` about the positive axis (0 x, 1 y, 2 z).
fn about(axis: usize, degrees: f32) -> Matrix {
    let (s, c) = degrees.to_radians().sin_cos();
    let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
    let mut m = [[0.0; 3]; 3];
    m[axis][axis] = 1.0;
    m[a][a] = c;
    m[b][b] = c;
    m[a][b] = -s;
    m[b][a] = s;
    m
}

/// Turns about x, then y, then z.
fn turns(degrees: [f32; 3]) -> Matrix {
    times(
        &about(2, degrees[2]),
        &times(&about(1, degrees[1]), &about(0, degrees[0])),
    )
}

/// The turn of a choice: `x: 90` turns up to north and `y: 90` north to east, so each angle goes
/// the other way round than a right-handed one. `z` is taken to do the same.
fn choice_turn(turn: [i32; 3]) -> Matrix {
    turns(turn.map(|d| -d as f32)).map(|row| row.map(f32::round))
}

/// The direction a side of the block has after the turn of a choice.
pub(crate) fn turned(side: Face, turn: [i32; 3]) -> Face {
    facing(apply(&choice_turn(turn), blocks::surface::normal(side)))
}

/// The direction nearest to a vector.
fn facing(v: [f32; 3]) -> Face {
    let normal = Face::ALL.map(|f| dot(blocks::surface::normal(f), v));
    let mut best = 0;
    for i in 1..6 {
        if normal[i] > normal[best] {
            best = i;
        }
    }
    Face::ALL[best]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    blocks::surface::dot(a, b)
}

/// The corners of a face of the box from `min` to `max`, in the order of [`Placed::corners`].
pub(crate) fn box_corners(face: Face, min: [f32; 3], max: [f32; 3]) -> [[f32; 3]; 4] {
    let [x0, y0, z0] = min;
    let [x1, y1, z1] = max;
    match face {
        Face::South => [[x0, y1, z1], [x1, y1, z1], [x1, y0, z1], [x0, y0, z1]],
        Face::North => [[x1, y1, z0], [x0, y1, z0], [x0, y0, z0], [x1, y0, z0]],
        Face::East => [[x1, y1, z1], [x1, y1, z0], [x1, y0, z0], [x1, y0, z1]],
        Face::West => [[x0, y1, z0], [x0, y1, z1], [x0, y0, z1], [x0, y0, z0]],
        Face::Up => [[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]],
        Face::Down => [[x1, y0, z0], [x0, y0, z0], [x0, y0, z1], [x1, y0, z1]],
    }
}

/// The point of the picture a face of this side shows at a place when the file gives no `uv`.
fn picture_point(side: Face, [x, y, z]: [f32; 3]) -> [f32; 2] {
    match side {
        Face::North => [16.0 - x, 16.0 - y],
        Face::South => [x, 16.0 - y],
        Face::West => [z, 16.0 - y],
        Face::East => [16.0 - z, 16.0 - y],
        Face::Up => [x, z],
        Face::Down => [x, 16.0 - z],
    }
}

/// The place on a side of the cell that shows the picture point; the reverse of
/// [`picture_point`].
fn cell_point(side: Face, [u, v]: [f32; 2]) -> [f32; 3] {
    match side {
        Face::North => [16.0 - u, 16.0 - v, 0.0],
        Face::South => [u, 16.0 - v, 16.0],
        Face::West => [0.0, 16.0 - v, u],
        Face::East => [16.0, 16.0 - v, 16.0 - u],
        Face::Up => [u, 16.0, v],
        Face::Down => [u, 0.0, 16.0 - v],
    }
}

/// The picture points of a face at its corners, before any turn.
fn corner_uvs(face: &ElementFace, corners: &[[f32; 3]; 4]) -> [[f32; 2]; 4] {
    // The bottom's picture is turned by 180 degrees against the convention of the corners.
    let half = if face.side == Face::Down { 2 } else { 0 };
    let [u0, v0, u1, v1] = face.uv.unwrap_or_else(|| {
        let a = picture_point(face.side, corners[half]);
        let b = picture_point(face.side, corners[(half + 2) % 4]);
        [a[0], a[1], b[0], b[1]]
    });
    let picture = [[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
    // A picture turned clockwise shows its corner `i - quarters` at the face's corner `i`.
    let quarters = usize::from(face.rotation / 90);
    std::array::from_fn(|i| picture[(i + half + 4 - quarters) % 4])
}

/// The `uv` and `rotation` of [`blocks::ModelFace`] that give these picture points; of the two
/// ways to say it, the one whose `uv` runs forwards along u.
pub(crate) fn region(uvs: &[[f32; 2]; 4]) -> ([f32; 4], u16) {
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    let mut k = usize::from(!(near(uvs[0][1], uvs[1][1]) && near(uvs[0][0], uvs[3][0])));
    if uvs[k][0] > uvs[(k + 2) % 4][0] {
        k += 2;
    }
    let (first, third) = (uvs[k], uvs[(k + 2) % 4]);
    ([first[0], first[1], third[0], third[1]], k as u16 * 90)
}

/// Rounds away the noise of the turns.
fn snap(p: [f32; 3]) -> [f32; 3] {
    p.map(|v| (v * 10_000.0).round() / 10_000.0 + 0.0)
}

fn has_area(c: &[[f32; 3]; 4]) -> bool {
    use blocks::surface::{cross3, sub};
    let n = cross3(sub(c[1], c[0]), sub(c[3], c[0]));
    dot(n, n) > 1e-8
}

/// The faces of an element turned by itself and then by the choice, each with the element's face
/// it came from.
pub(crate) fn place(
    element: &Element,
    turn: [i32; 3],
    uvlock: bool,
) -> Vec<(&ElementFace, Placed)> {
    let (from, to) = (element.from, element.to);
    let thin_axis = (0..3).find(|&a| from[a] == to[a]);

    // The element's own turn: p' = own * (p - origin) + origin.
    let (own, origin) = match &element.turn {
        Some(t) => {
            let mut scale = [1.0f32; 3];
            for axis in 0..3 {
                let cos = t.angles[axis].to_radians().cos().abs();
                if t.rescale && t.angles[axis] != 0.0 && cos > 1e-3 {
                    for other in (0..3).filter(|&o| o != axis) {
                        scale[other] /= cos;
                    }
                }
            }
            let mut m = turns(t.angles);
            for row in &mut m {
                for (v, s) in row.iter_mut().zip(scale) {
                    *v *= s;
                }
            }
            (m, t.origin)
        }
        None => (about(0, 0.0), [0.0; 3]),
    };
    let choice = choice_turn(turn);
    let whole = times(&choice, &own);
    let square = (0..3).all(|c| (0..3).filter(|&r| whole[r][c].abs() > SQUARE).count() == 1);
    // The origin moves with the choice's turn about the middle of the block.
    let moved_origin = apply(&choice, origin.map(|v| v - 8.0)).map(|v| v + 8.0);
    let map = |p: [f32; 3]| {
        let d = std::array::from_fn(|k| p[k] - origin[k]);
        let r = apply(&whole, d);
        snap(std::array::from_fn(|k| r[k] + moved_origin[k]))
    };
    let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for i in 0..8 {
        let p = map(std::array::from_fn(|a| {
            if i >> a & 1 == 0 { from[a] } else { to[a] }
        }));
        for k in 0..3 {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }

    let mut out = Vec::new();
    for face in &element.faces {
        let start = box_corners(face.side, from, to);
        if !has_area(&start) {
            continue;
        }
        let mut uvs = corner_uvs(face, &start);
        if uvlock {
            let new_side = facing(apply(&choice, blocks::surface::normal(face.side)));
            uvs = uvs.map(|uv| {
                let p = cell_point(face.side, uv).map(|v| v - 8.0);
                picture_point(new_side, apply(&choice, p).map(|v| v + 8.0))
            });
        }
        let corners = start.map(map);
        let placed = if square {
            let side = facing(apply(&whole, blocks::surface::normal(face.side)));
            let ordered = box_corners(side, min, max);
            let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-3);
            let uvs = ordered.map(|c| {
                let at = corners.iter().position(|&have| near(have, c));
                uvs[at.unwrap_or(0)]
            });
            Placed {
                corners: ordered,
                uvs,
                in_box: Some((side, min, max)),
                thin: thin_axis.is_some(),
            }
        } else {
            Placed {
                corners,
                uvs,
                in_box: None,
                thin: thin_axis.is_some(),
            }
        };
        out.push((face, placed));
    }

    // A quad is seen from both sides: of a flat element's two faces one is enough. The one that
    // looks more upwards is kept (the front of a sunflower), else the one on the positive side.
    if !square
        && let Some(axis) = thin_axis
        && out
            .iter()
            .filter(|(f, _)| plane_axis(f.side) == axis)
            .count()
            == 2
    {
        let rank = |(f, p): &(&ElementFace, Placed)| {
            let up = (normal_of(&p.corners)[1] * 1000.0).round() as i32;
            (up, blocks::surface::plane(f.side).1)
        };
        let pair: Vec<usize> = (0..out.len())
            .filter(|&i| plane_axis(out[i].0.side) == axis)
            .collect();
        let drop = if rank(&out[pair[0]]) >= rank(&out[pair[1]]) {
            pair[1]
        } else {
            pair[0]
        };
        out.remove(drop);
    }
    out
}

fn plane_axis(face: Face) -> usize {
    blocks::surface::plane(face).0
}

/// The unit normal of the front of a face with these corners.
pub(crate) fn normal_of(c: &[[f32; 3]; 4]) -> [f32; 3] {
    use blocks::surface::{cross3, sub};
    let n = cross3(sub(c[3], c[0]), sub(c[1], c[0]));
    let len = dot(n, n).sqrt().max(1e-12);
    n.map(|v| v / len)
}
