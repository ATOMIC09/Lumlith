//! The scene's models prepared for tracing: textures resolved to atlas places, tints to colours.

use blocks::atlas::Atlas;
use blocks::surface::{TintColours, cross3, dot, sub, texel_alpha};
use blocks::{Face, Medium, Model, ModelFace, Opacity, Registry, Shape, Tint};
use scene::Scene;

use crate::colour::srgb_table;
use crate::emitter::{CUBE_AREA, EMITTER_C};

/// A texel with alpha below this is see-through on a cut-out or blend part (as in the walk).
const ALPHA_CUT: u8 = 128;

/// Where an image sits in level 0 of the atlas, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Tex {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// A face ready to be sampled.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CFace {
    /// `None` when the image is empty or not in the atlas: the face is magenta.
    pub tex: Option<Tex>,
    pub uv: [f32; 4],
    pub rotation: u16,
    pub overlay: bool,
    pub tint: [u8; 3],
    /// The kind of tint, to pick a column's colour when the tracer has a column grid.
    pub kind: Tint,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CShape {
    Box {
        min: [f32; 3],
        max: [f32; 3],
        faces: [Option<CFace>; 6],
    },
    Quad {
        corners: [[f32; 3]; 4],
        face: CFace,
    },
    /// A liquid column with a sloped top, see [`blocks::Shape::Liquid`].
    Liquid {
        heights: [f32; 4],
        flow: Option<[f32; 2]>,
        faces: [Option<CFace>; 6],
    },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CPart {
    pub shape: CShape,
    pub opacity: Opacity,
    /// The fluid the part holds.
    pub medium: Medium,
    /// The factor on a blend texel's alpha: the biome's water coverage for water, else 1.
    pub coverage_k: f32,
    /// Light shades the part as if it faced up.
    pub shade_up: bool,
    /// The index of refraction (0 for none).
    pub ior: f32,
    /// True when the part gives off light.
    pub emits: bool,
    /// Cast radiance per unit of texel luminance (see `emitter_scale`); 0 for other parts.
    pub cast_scale: f32,
}

/// One emitting face of a model, for aimed rays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct EFace {
    /// The part within the model.
    pub part: u32,
    /// The face of a box part; `None` for a quad.
    pub face: Option<Face>,
    /// The area in blocks squared.
    pub area: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct CModel {
    pub parts: Vec<CPart>,
    /// The faces of the emitting parts (empty when the model gives no usable light).
    pub emit_faces: Vec<EFace>,
    /// The sum of `emit_faces` areas, in blocks squared.
    pub emit_area: f64,
    /// The light level of the model over 15 (0 when it does not emit).
    pub emit_power: f64,
}

fn face(f: &ModelFace, atlas: &Atlas, tints: &TintColours) -> CFace {
    let tex = atlas
        .id(&f.image)
        .filter(|_| !f.image.is_empty())
        .map(|id| {
            let p = atlas.place(id);
            Tex {
                x: p.x,
                y: p.y,
                w: p.w,
                h: p.h,
            }
        });
    CFace {
        tex,
        uv: f.uv,
        rotation: f.rotation,
        overlay: f.overlay.is_some(),
        tint: tints.colour(f.tint),
        kind: f.tint,
    }
}

pub(crate) fn model(m: &Model, atlas: &Atlas, tints: &TintColours) -> CModel {
    let parts = m
        .parts
        .iter()
        .map(|part| {
            let shape = match &part.shape {
                Shape::Box { min, max, faces } => {
                    let mut out: [Option<CFace>; 6] = Default::default();
                    for f in Face::ALL {
                        out[f.index()] = faces[f.index()].as_ref().map(|mf| face(mf, atlas, tints));
                    }
                    CShape::Box {
                        min: *min,
                        max: *max,
                        faces: out,
                    }
                }
                Shape::Liquid {
                    heights,
                    flow,
                    faces,
                } => {
                    let mut out: [Option<CFace>; 6] = Default::default();
                    for f in Face::ALL {
                        out[f.index()] = faces[f.index()].as_ref().map(|mf| face(mf, atlas, tints));
                    }
                    CShape::Liquid {
                        heights: *heights,
                        flow: *flow,
                        faces: out,
                    }
                }
                Shape::Quad { corners, face: mf } => CShape::Quad {
                    corners: *corners,
                    face: face(mf, atlas, tints),
                },
            };
            CPart {
                shape,
                opacity: part.material.opacity,
                medium: part.material.medium,
                coverage_k: if part.material.medium == Medium::Water {
                    tints.water_coverage.clamp(0.0, 1.0)
                } else {
                    1.0
                },
                shade_up: part.material.shade_up,
                ior: part.material.ior,
                emits: part.material.emission > 0.0,
                cast_scale: 0.0,
            }
        })
        .collect();
    let mut model = CModel {
        parts,
        ..CModel::default()
    };
    set_cast_scales(&mut model, m, atlas);
    model
}

/// The area of a part's face in (1/16 block)^2 and the texel region it shows.
fn face_areas(shape: &CShape) -> Vec<(f64, &CFace)> {
    match shape {
        CShape::Box { min, max, faces } => {
            let d: [f64; 3] = std::array::from_fn(|k| f64::from(max[k] - min[k]).max(0.0));
            Face::ALL
                .into_iter()
                .filter_map(|f| {
                    let face = faces[f.index()].as_ref()?;
                    let area = match f {
                        Face::Up | Face::Down => d[0] * d[2],
                        Face::North | Face::South => d[0] * d[1],
                        Face::East | Face::West => d[2] * d[1],
                    };
                    Some((area, face))
                })
                .collect()
        }
        CShape::Quad { corners, face } => {
            let n = cross3(sub(corners[1], corners[0]), sub(corners[3], corners[0]));
            vec![(f64::from(dot(n, n)).sqrt(), face)]
        }
        // A liquid gives off no light.
        CShape::Liquid { .. } => Vec::new(),
    }
}

/// The sums over the texels a face shows: how many cover (are not see-through), the sum of their
/// luminance and how many there are.
fn face_texels(
    face: &CFace,
    opacity: Opacity,
    atlas: &Atlas,
    linear: &[f32; 256],
) -> (f64, f64, f64) {
    let Some(tex) = face.tex else {
        return (0.0, 0.0, 0.0);
    };
    let side_h = tex.h.min(tex.w).max(1);
    let range = |a: f32, b: f32, n: u32| {
        let (lo, hi) = (a.min(b) / 16.0 * n as f32, a.max(b) / 16.0 * n as f32);
        let lo = (lo.floor().max(0.0) as u32).min(n - 1);
        let hi = (hi.ceil().max(0.0) as u32).clamp(lo + 1, n);
        (lo, hi)
    };
    let (x0, x1) = range(face.uv[0], face.uv[2], tex.w);
    let (y0, y1) = range(face.uv[1], face.uv[3], side_h);
    let (mut covered, mut lum, mut total) = (0.0, 0.0, 0.0);
    for y in y0..y1 {
        for x in x0..x1 {
            let at = ((tex.y + y) as usize * atlas.width as usize + (tex.x + x) as usize) * 4;
            let p = &atlas.levels[0][at..at + 4];
            total += 1.0;
            if texel_alpha(opacity, face.overlay, p[3]) >= ALPHA_CUT {
                covered += 1.0;
                lum += luminance([0, 1, 2].map(|k| linear[usize::from(p[k])]));
            }
        }
    }
    (covered, lum, total)
}

/// The Rec.709 luminance of a linear colour.
pub(crate) fn luminance(c: [f32; 3]) -> f64 {
    0.2126 * f64::from(c[0]) + 0.7152 * f64::from(c[1]) + 0.0722 * f64::from(c[2])
}

/// Sets the cast scale of the emitting parts of a model: a bounce ray that hits a texel of
/// luminance `l` receives grey radiance `scale * l` with
/// `scale = C * (level / 15) * A_cube / (A_emit * lum_mean)`, where `A_emit` is the area of the
/// emitting faces that is not see-through and `lum_mean` the mean luminance of their covering
/// texels (weighted by area). Every block of one level then casts the same total light whatever
/// its size, and the brighter texels carry it.
fn set_cast_scales(model: &mut CModel, source: &Model, atlas: &Atlas) {
    let linear = srgb_table();
    let (mut area, mut lum_sum) = (0.0f64, 0.0f64);
    for cp in &model.parts {
        if !cp.emits {
            continue;
        }
        for (a, face) in face_areas(&cp.shape) {
            let (covered, lum, total) = face_texels(face, cp.opacity, atlas, &linear);
            if total > 0.0 {
                area += a * covered / total;
                lum_sum += a * lum / total;
            }
        }
    }
    if area <= 0.0 || lum_sum <= 0.0 {
        return;
    }
    let lum_mean = lum_sum / area;
    let mut power = 0.0f64;
    for (cp, part) in model.parts.iter_mut().zip(&source.parts) {
        if cp.emits {
            let level = f64::from(part.material.emission) / 15.0;
            cp.cast_scale = (EMITTER_C * level * CUBE_AREA / (area * lum_mean)) as f32;
            power = power.max(level);
        }
    }
    // The faces aimed rays sample: every face of an emitting part (see-through texels give 0).
    let mut faces = Vec::new();
    for (pi, cp) in model.parts.iter().enumerate() {
        if !cp.emits {
            continue;
        }
        match &cp.shape {
            CShape::Box { faces: fs, .. } => {
                let areas = face_areas(&cp.shape);
                let mut it = areas.iter();
                for f in Face::ALL {
                    if fs[f.index()].is_some()
                        && let Some((a, _)) = it.next()
                        && *a > 0.0
                    {
                        faces.push(EFace {
                            part: pi as u32,
                            face: Some(f),
                            area: a / 256.0,
                        });
                    }
                }
            }
            CShape::Liquid { .. } => {}
            CShape::Quad { .. } => {
                if let Some((a, _)) = face_areas(&cp.shape).first()
                    && *a > 0.0
                {
                    faces.push(EFace {
                        part: pi as u32,
                        face: None,
                        area: a / 256.0,
                    });
                }
            }
        }
    }
    model.emit_area = faces.iter().map(|f| f.area).sum();
    model.emit_faces = faces;
    model.emit_power = power;
}

/// The models of the scene in scene id order: entry `i` belongs to scene id `i + 1`.
pub(crate) fn compile(
    scene: &Scene,
    registry: &Registry,
    atlas: &Atlas,
    tints: &TintColours,
) -> Vec<CModel> {
    scene
        .models()
        .iter()
        .map(|&id| model(registry.get(id), atlas, tints))
        .collect()
}

/// How many cells of the scene hold a model with an emitting part.
pub(crate) fn emitter_cells(scene: &Scene, models: &[CModel]) -> u64 {
    let counts = scene.cell_counts();
    models
        .iter()
        .enumerate()
        .filter(|(_, m)| m.parts.iter().any(|p| p.emits))
        .map(|(i, _)| counts[i + 1])
        .sum()
}
