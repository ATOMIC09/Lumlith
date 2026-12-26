//! Placed sides made into the parts of a model.

use blocks::surface::{dot, sub};
use blocks::{Face, Material, Medium, ModelFace, Opacity, Part, Shape};

use super::kinds::Piece;
use super::layer;
use crate::GameFiles;
use crate::clear::{Holes, holes};
use crate::faces::{box_corners, normal_of, region};

/// Sides narrower than this, in 1/16 block, are the edges of paper-thin boxes. They cannot be
/// seen, and their strip of picture is too narrow to be shown as itself.
const NARROWEST: f32 = 0.01;

/// One side where it is in the cell.
#[derive(Debug, Clone)]
pub(super) struct Placed {
    #[cfg_attr(not(test), allow(dead_code))] // The tests tell the parts apart.
    pub(super) part: &'static str,
    pub(super) image: String,
    pub(super) corners: [[f32; 3]; 4],
    pub(super) uvs: [[f32; 2]; 4],
    /// A flat part that looks the same from both sides and is one quad.
    flat: bool,
    /// The number of the box the side belongs to, among all boxes of the pieces.
    cube: usize,
    /// The box has a thickness in every direction, so it has an inside.
    hollow: bool,
}

/// The sides with an area that the pieces show, in the cell.
pub(super) fn placed(pieces: &[Piece]) -> Vec<Placed> {
    let mut out = Vec::new();
    let mut boxes = 0;
    for piece in pieces {
        let Some(layer) = layer(piece.layer) else {
            continue;
        };
        for cube in layer.cubes {
            if !(piece.takes)(cube.part) {
                continue;
            }
            let flat = cube.size[2] == 0.0;
            let hollow = cube.size.iter().all(|&s| s != 0.0);
            boxes += 1;
            for (number, side) in cube.sides(layer.picture) {
                // Of a flat part the front at its low z stands for both sides.
                if flat && number != 3 {
                    continue;
                }
                let corners = side.corners.map(|p| {
                    let p = piece.map.apply((piece.pose)(cube.part).apply(p));
                    p.map(|v| (v * 10_000.0).round() / 10_000.0 + 0.0)
                });
                let wide = |to: usize| {
                    let edge = sub(corners[to], corners[0]);
                    dot(edge, edge) > NARROWEST * NARROWEST
                };
                if wide(1) && wide(3) {
                    out.push(Placed {
                        part: cube.part,
                        image: piece.image.clone(),
                        corners,
                        uvs: side.uvs,
                        flat,
                        cube: boxes,
                        hollow,
                    });
                }
            }
        }
    }
    out
}

/// What the picture's own alpha asks for.
fn opacity(files: &GameFiles, image: &str) -> Opacity {
    files.parsed.opacities.get(image, || {
        let Ok(picture) = files.texture(image) else {
            return Opacity::Opaque;
        };
        let mut found = Opacity::Opaque;
        for p in picture.pixels.as_chunks::<4>().0 {
            match p[3] {
                255 => {}
                0 => found = Opacity::Cutout,
                _ => return Opacity::Blend,
            }
        }
        found
    })
}

/// The side of the cell a face square to the axes looks to, with the box it spans. A face that
/// looks along an axis but is turned in its plane is not square.
pub(super) fn square(corners: &[[f32; 3]; 4]) -> Option<(Face, [f32; 3], [f32; 3])> {
    let normal = normal_of(corners);
    let side = Face::ALL
        .into_iter()
        .find(|&f| dot(blocks::surface::normal(f), normal) > 0.9999)?;
    let min: [f32; 3] =
        std::array::from_fn(|k| corners.iter().map(|c| c[k]).fold(f32::MAX, f32::min));
    let max: [f32; 3] =
        std::array::from_fn(|k| corners.iter().map(|c| c[k]).fold(f32::MIN, f32::max));
    let at_an_end =
        |c: &[f32; 3]| (0..3).all(|k| (c[k] - min[k]).abs() < 1e-2 || (c[k] - max[k]).abs() < 1e-2);
    corners.iter().all(at_an_end).then_some((side, min, max))
}

/// The inside of every side of a box that can be seen through the holes of another of its
/// sides; the game draws such boxes from both sides.
pub(super) fn insides(files: &GameFiles, sides: &[Placed]) -> Vec<Placed> {
    let found: Vec<Holes> = sides
        .iter()
        .map(|s| holes(files, &s.image, &s.uvs))
        .collect();
    sides
        .iter()
        .enumerate()
        .filter(|&(i, side)| {
            side.hollow
                // A side that is no box face is a quad, which is seen from both sides already.
                && square(&side.corners).is_some()
                && found[i] != Holes::All
                && (0..sides.len())
                    .any(|j| j != i && sides[j].cube == side.cube && found[j] == Holes::Some)
        })
        .map(|(_, side)| {
            let mut inside = side.clone();
            inside.corners.reverse();
            inside.uvs.reverse();
            inside
        })
        .collect()
}

/// The parts of the pieces; `None` when a picture is missing.
pub(super) fn parts(files: &GameFiles, pieces: &[Piece], light: u8) -> Option<Vec<Part>> {
    if !pieces.iter().all(|p| files.has_texture(&p.image)) {
        return None;
    }
    let mut parts: Vec<Part> = Vec::new();
    let mut sides = placed(pieces);
    sides.extend(insides(files, &sides));
    for side in sides {
        let material = Material {
            opacity: opacity(files, &side.image),
            emission: f32::from(light),
            medium: Medium::None,
            shade_up: false,
            ior: 0.0,
        };
        let face = |uvs: [[f32; 2]; 4]| {
            let (uv, rotation) = region(&uvs.map(|p| p.map(|v| v * 16.0)));
            let mut face = ModelFace::new(side.image.clone());
            face.uv = uv;
            face.rotation = rotation;
            face
        };
        match square(&side.corners).filter(|_| !side.flat) {
            Some((to, min, max)) => {
                let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-2);
                let uvs = box_corners(to, min, max).map(|c| {
                    let at = side.corners.iter().position(|&have| near(have, c));
                    side.uvs[at.unwrap_or(0)]
                });
                let slot = to.index();
                let open = parts.iter_mut().find_map(|p| match &mut p.shape {
                    Shape::Box {
                        min: a,
                        max: b,
                        faces,
                    } if *a == min && *b == max && p.material == material => {
                        Some(&mut faces[slot]).filter(|f| f.is_none())
                    }
                    _ => None,
                });
                match open {
                    Some(empty) => *empty = Some(face(uvs)),
                    None => {
                        let mut faces: [Option<ModelFace>; 6] = Default::default();
                        faces[slot] = Some(face(uvs));
                        parts.push(Part {
                            shape: Shape::Box { min, max, faces },
                            material,
                        });
                    }
                }
            }
            None => parts.push(Part::quad(side.corners, face(side.uvs), material)),
        }
    }
    Some(parts)
}
