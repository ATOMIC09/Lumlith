//! The scene's models prepared for tracing: textures resolved to atlas places, tints to colours.

use blocks::atlas::Atlas;
use blocks::surface::TintColours;
use blocks::{Face, Model, ModelFace, Opacity, Registry, Shape};
use scene::Scene;

/// Where an image sits in level 0 of the atlas, in pixels.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Tex {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// A face ready to be sampled.
#[derive(Debug, Clone)]
pub(crate) struct CFace {
    /// `None` when the image is empty or not in the atlas: the face is magenta.
    pub tex: Option<Tex>,
    pub uv: [f32; 4],
    pub rotation: u16,
    pub overlay: bool,
    pub tint: [u8; 3],
}

#[derive(Debug, Clone)]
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
}

#[derive(Debug, Clone)]
pub(crate) struct CPart {
    pub shape: CShape,
    pub opacity: Opacity,
    /// Light shades the part as if it faced up.
    pub shade_up: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CModel {
    pub parts: Vec<CPart>,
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
    }
}

fn model(m: &Model, atlas: &Atlas, tints: &TintColours) -> CModel {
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
                Shape::Quad { corners, face: mf } => CShape::Quad {
                    corners: *corners,
                    face: face(mf, atlas, tints),
                },
            };
            CPart {
                shape,
                opacity: part.material.opacity,
                shade_up: part.material.shade_up,
            }
        })
        .collect();
    CModel { parts }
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
