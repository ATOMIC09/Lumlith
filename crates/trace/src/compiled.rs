//! The scene's models prepared for tracing: textures resolved to atlas places, tints to colours.

use blocks::atlas::Atlas;
use blocks::surface::{TintColours, cross3, dot, liquid_face_area, sub, texel_alpha};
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
    /// The face of a box or liquid part; `None` for a quad.
    pub face: Option<Face>,
    /// The area in blocks squared.
    pub area: f64,
}

/// A run of parts with a box around them: a ray that misses the box skips them all.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CGroup {
    /// The box in 1/16 block, padded by [`GROUP_PAD`].
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// How many parts the group holds, at least 1. The groups follow each other in part order.
    pub count: u32,
}

/// A model with more parts than this has its parts grouped; others are tested one by one.
const GROUP_ABOVE: usize = 16;
/// The most parts of a group.
const GROUP_MAX: usize = 16;
/// The cost of testing one part, in box tests (see `group_parts`).
const PART_COST: f32 = 2.0;
/// How far (1/16 block) a group's box stands off its parts: more than the slack and the rounding
/// with which a part is hit beyond its own corners.
const GROUP_PAD: f32 = 0.02;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct CModel {
    pub parts: Vec<CPart>,
    /// Empty when the model has [`GROUP_ABOVE`] parts or fewer.
    pub groups: Vec<CGroup>,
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

type Bounds = ([f32; 3], [f32; 3]);

const NO_BOUNDS: Bounds = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);

fn add_point((min, max): &mut Bounds, p: [f32; 3]) {
    for k in 0..3 {
        min[k] = min[k].min(p[k]);
        max[k] = max[k].max(p[k]);
    }
}

/// The box around everything of a shape that a ray can hit.
fn bounds(shape: &CShape) -> Bounds {
    let mut b = NO_BOUNDS;
    match shape {
        CShape::Box { min, max, .. } => {
            add_point(&mut b, *min);
            add_point(&mut b, *max);
        }
        // A quad is hit on the parallelogram of corners 0, 1 and 3; corner 2 plays no part.
        CShape::Quad { corners, .. } => {
            let [c0, c1, _, c3] = *corners;
            let far = std::array::from_fn(|k| c1[k] + c3[k] - c0[k]);
            for c in [c0, c1, c3, far] {
                add_point(&mut b, c);
            }
        }
        // A liquid stays inside its cell.
        CShape::Liquid { .. } => {
            add_point(&mut b, [0.0; 3]);
            add_point(&mut b, [16.0; 3]);
        }
    }
    b
}

fn surface_area((min, max): Bounds) -> f32 {
    let d: [f32; 3] = std::array::from_fn(|k| (max[k] - min[k]).max(0.0) + 2.0 * GROUP_PAD);
    d[0] * d[1] + d[1] * d[2] + d[2] * d[0]
}

/// Cuts the parts into runs, in their order, so that the expected work of a ray through the model
/// is least: a box test per run, and `PART_COST` per part of a run whose box the ray meets (taken
/// to be as likely as the box's surface is large). The order of the parts stays.
pub(crate) fn group_parts(parts: &[CPart]) -> Vec<CGroup> {
    if parts.len() <= GROUP_ABOVE {
        return Vec::new();
    }
    let own: Vec<Bounds> = parts.iter().map(|p| bounds(&p.shape)).collect();
    let join = |mut a: Bounds, b: Bounds| {
        add_point(&mut a, b.0);
        add_point(&mut a, b.1);
        a
    };
    let whole = surface_area(own.iter().copied().fold(NO_BOUNDS, join));
    // `best[n]`: the least cost of the first `n` parts, and where its last run starts.
    let mut best = vec![(0.0f32, 0usize); parts.len() + 1];
    for end in 1..=parts.len() {
        let mut run = NO_BOUNDS;
        let mut least = (f32::INFINITY, end - 1);
        for start in (end.saturating_sub(GROUP_MAX)..end).rev() {
            run = join(run, own[start]);
            let inside = PART_COST * (end - start) as f32 * surface_area(run) / whole;
            let cost = best[start].0 + 1.0 + inside;
            if cost < least.0 {
                least = (cost, start);
            }
        }
        best[end] = least;
    }
    let mut groups = Vec::new();
    let mut end = parts.len();
    while end > 0 {
        let start = best[end].1;
        let (min, max) = own[start..end].iter().copied().fold(NO_BOUNDS, join);
        groups.push(CGroup {
            min: min.map(|v| v - GROUP_PAD),
            max: max.map(|v| v + GROUP_PAD),
            count: (end - start) as u32,
        });
        end = start;
    }
    groups.reverse();
    groups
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
        .collect::<Vec<_>>();
    let mut model = CModel {
        groups: group_parts(&parts),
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
        CShape::Liquid { heights, faces, .. } => Face::ALL
            .into_iter()
            .filter_map(|f| {
                let face = faces[f.index()].as_ref()?;
                Some((f64::from(liquid_face_area(heights, f)), face))
            })
            .collect(),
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
            CShape::Box { faces: fs, .. } | CShape::Liquid { faces: fs, .. } => {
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
