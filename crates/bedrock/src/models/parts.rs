//! Boxes and single faces over named block images, for the small special blocks.

use blocks::{Face, Material, ModelFace, Opacity, Part, Shape};

use super::placed;

/// The key of a block image.
pub(super) fn block_image(name: &str) -> String {
    format!("textures/blocks/{name}")
}

/// The solid material of most parts.
pub(super) fn opaque() -> Material {
    Material::plain(Opacity::Opaque)
}

/// The material of a part whose image has holes.
pub(super) fn cutout() -> Material {
    Material::plain(Opacity::Cutout)
}

/// A box whose faces show the part of their image that matches their place.
pub(super) fn fit(min: [f32; 3], max: [f32; 3], image: impl Fn(Face) -> &'static str) -> Part {
    placed(min, max, |face| Some(block_image(image(face))), opaque())
}

/// A box that shows on each face a chosen image and part of it; `None` leaves the face out.
pub(super) fn cut(
    min: [f32; 3],
    max: [f32; 3],
    material: Material,
    face: impl Fn(Face) -> Option<(&'static str, [f32; 4])>,
) -> Part {
    let mut part = placed(min, max, |f| face(f).map(|(i, _)| block_image(i)), material);
    if let Shape::Box { faces, .. } = &mut part.shape {
        for side in Face::ALL {
            if let (Some(f), Some((_, uv))) = (faces[side.index()].as_mut(), face(side)) {
                f.uv = uv;
            }
        }
    }
    part
}

/// A level quad at height `y` over x and z from `lo` to `hi`, seen from above.
pub(super) fn level(y: f32, lo: f32, hi: f32, face: ModelFace, material: Material) -> Part {
    Part::quad(
        [[lo, y, lo], [hi, y, lo], [hi, y, hi], [lo, y, hi]],
        face,
        material,
    )
}
