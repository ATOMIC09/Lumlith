//! Faces that can be moved and turned freely before they become the parts of a model.

use blocks::surface::{dot, sub};
use blocks::{Face, Material, Medium, ModelFace, Opacity, Part, Shape};

use crate::GameFiles;
use crate::faces::{box_corners, normal_of, region};

/// How far a face may lie from an edge of the cell and still count as on it, in 1/16 block.
const ON: f32 = 1e-3;

/// One face: corners as seen from outside (top left first, clockwise) and the picture point at
/// each, in texels of a 16-texel picture.
#[derive(Debug, Clone)]
pub(crate) struct Quad {
    pub(crate) corners: [[f32; 3]; 4],
    pub(crate) uvs: [[f32; 2]; 4],
    /// Picture, tint and overlay; its `uv` and `rotation` are replaced by `uvs`.
    pub(crate) face: ModelFace,
    pub(crate) material: Material,
}

/// The picture points of the region `u0 v0 u1 v1`, not turned.
pub(crate) fn rect([u0, v0, u1, v1]: [f32; 4]) -> [[f32; 2]; 4] {
    [[u0, v0], [u1, v0], [u1, v1], [u0, v1]]
}

/// What the picture's own alpha asks for.
pub(crate) fn opacity(files: &GameFiles, image: &str) -> Opacity {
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

/// A face showing `uvs` of the picture, with the opacity the picture asks for.
pub(crate) fn quad(
    files: &GameFiles,
    image: &str,
    corners: [[f32; 3]; 4],
    uvs: [[f32; 2]; 4],
) -> Quad {
    Quad {
        corners,
        uvs,
        face: ModelFace::new(image),
        material: Material {
            opacity: opacity(files, image),
            emission: 0.0,
            medium: Medium::None,
            shade_up: false,
            ior: 0.0,
        },
    }
}

/// A map `p -> m p + t`; only turns, positive scales and shifts, so that fronts stay fronts.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Affine {
    m: [[f32; 3]; 3],
    t: [f32; 3],
}

impl Affine {
    pub(crate) fn scale(by: f32) -> Affine {
        let mut m = [[0.0; 3]; 3];
        for (k, row) in m.iter_mut().enumerate() {
            row[k] = by;
        }
        Affine { m, t: [0.0; 3] }
    }

    pub(crate) fn shift(t: [f32; 3]) -> Affine {
        Affine {
            t,
            ..Affine::scale(1.0)
        }
    }

    /// The right-handed turn by `degrees` about the axis (0 x, 1 y, 2 z) through the origin.
    pub(crate) fn turn(axis: usize, degrees: f32) -> Affine {
        let (s, c) = degrees.to_radians().sin_cos();
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut out = Affine::scale(1.0);
        out.m[a][a] = c;
        out.m[b][b] = c;
        out.m[a][b] = -s;
        out.m[b][a] = s;
        out
    }

    pub(crate) fn apply(&self, p: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|r| dot(self.m[r], p) + self.t[r])
    }

    /// This map followed by `next`.
    pub(crate) fn then(&self, next: Affine) -> Affine {
        let m = std::array::from_fn(|r| {
            std::array::from_fn(|c| (0..3).map(|k| next.m[r][k] * self.m[k][c]).sum())
        });
        Affine {
            m,
            t: next.apply(self.t),
        }
    }

    /// The quad with its corners mapped.
    pub(crate) fn quad(&self, mut q: Quad) -> Quad {
        q.corners = q.corners.map(|p| self.apply(p));
        q
    }

    /// All quads mapped.
    pub(crate) fn all(&self, quads: Vec<Quad>) -> Vec<Quad> {
        quads.into_iter().map(|q| self.quad(q)).collect()
    }
}

/// The faces of a part; a liquid has none that can be moved.
pub(crate) fn of_part(part: &Part) -> Vec<Quad> {
    let turned = |face: &ModelFace| {
        let picture = rect(face.uv);
        let quarters = usize::from(face.rotation / 90);
        std::array::from_fn(|i| picture[(i + 4 - quarters) % 4])
    };
    let make = |corners, face: &ModelFace| Quad {
        corners,
        uvs: turned(face),
        face: ModelFace {
            cull: None,
            ..face.clone()
        },
        material: part.material,
    };
    match &part.shape {
        Shape::Box { min, max, faces } => Face::ALL
            .into_iter()
            .filter_map(|side| {
                let face = faces[side.index()].as_ref()?;
                Some(make(box_corners(side, *min, *max), face))
            })
            .collect(),
        Shape::Quad { corners, face } => vec![make(*corners, face)],
        Shape::Liquid { .. } => Vec::new(),
    }
}

/// True unless the points lie wholly outside the cell; what only touches it from outside does.
pub(crate) fn in_cell(points: &[[f32; 3]]) -> bool {
    (0..3).all(|k| {
        let low = points.iter().map(|p| p[k]).fold(f32::MAX, f32::min);
        let high = points.iter().map(|p| p[k]).fold(f32::MIN, f32::max);
        let flat = high - low <= ON;
        if flat {
            high >= -ON && low <= 16.0 + ON
        } else {
            high > ON && low < 16.0 - ON
        }
    })
}

/// The side of a face square to the axes, with the box it spans.
fn square(corners: &[[f32; 3]; 4]) -> Option<(Face, [f32; 3], [f32; 3])> {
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
    let wide = |to: usize| {
        let edge = sub(corners[to], corners[0]);
        dot(edge, edge) > 1e-4
    };
    (wide(1) && wide(3) && corners.iter().all(at_an_end)).then_some((side, min, max))
}

/// The quads as parts: square ones as faces of boxes, the others as they are.
pub(crate) fn parts(quads: Vec<Quad>) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    for mut q in quads {
        q.corners = q
            .corners
            .map(|c| c.map(|v| (v * 10_000.0).round() / 10_000.0 + 0.0));
        let face = |uvs: [[f32; 2]; 4]| {
            let (uv, rotation) = region(&uvs);
            ModelFace {
                uv,
                rotation,
                ..q.face.clone()
            }
        };
        let Some((side, min, max)) = square(&q.corners) else {
            parts.push(Part::quad(q.corners, face(q.uvs), q.material));
            continue;
        };
        let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-2);
        let uvs = box_corners(side, min, max).map(|c| {
            let at = q.corners.iter().position(|&have| near(have, c));
            q.uvs[at.unwrap_or(0)]
        });
        let slot = side.index();
        let open = parts.iter_mut().find_map(|p| match &mut p.shape {
            Shape::Box {
                min: a,
                max: b,
                faces,
            } if *a == min && *b == max && p.material == q.material => {
                Some(&mut faces[slot]).filter(|f| f.is_none())
            }
            _ => None,
        });
        match open {
            Some(empty) => *empty = Some(face(uvs)),
            None => {
                let mut faces: [Option<ModelFace>; 6] = Default::default();
                faces[slot] = Some(face(uvs));
                parts.push(Part::boxed(min, max, faces, q.material));
            }
        }
    }
    parts
}
