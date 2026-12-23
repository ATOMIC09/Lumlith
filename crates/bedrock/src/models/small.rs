//! The small blocks: lanterns, candles, end rods, sea pickles, cocoa, cactus, scaffolding and
//! the two pots. The plant of a flower pot comes from its block entity (see `details`).

mod cocoa;
mod frame;
mod lantern;
mod pickle;
mod pots;
mod rod;

use blocks::{Face, Material, Model, ModelFace, Part, Shape};
use world::BlockState;

use super::candle;
use crate::blockdata::{ResolvedBlock, TextureError};

pub(super) use lantern::handles as is_lantern;

/// True for the names [`model`] builds.
pub(super) fn handles(name: &str) -> bool {
    matches!(
        name,
        "end_rod"
            | "sea_pickle"
            | "cocoa"
            | "cactus"
            | "scaffolding"
            | "flower_pot"
            | "decorated_pot"
    ) || name.ends_with("candle")
        || is_lantern(name)
}

/// The model of a state of one of the names of [`handles`].
pub(super) fn model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    match name {
        "end_rod" => rod::model(&resolve(name).ok()?, state),
        "sea_pickle" => pickle::model(&resolve(name).ok()?, state),
        "cocoa" => cocoa::model(&resolve(name).ok()?, state),
        "cactus" => frame::cactus(&resolve(name).ok()?),
        "scaffolding" => frame::scaffolding(&resolve(name).ok()?),
        "flower_pot" => pots::flower_pot(&resolve(name).ok()?),
        "decorated_pot" => Some(pots::decorated_pot()),
        _ if is_lantern(name) => lantern::model(resolve, name, state),
        _ => Some(candle::model(name, state)),
    }
}

/// A box with the image and the part of it (`u0 v0 u1 v1`) that `face` gives for each side; a
/// side it gives nothing for has no face. Sides on the cell boundary cull.
fn cut(
    min: [f32; 3],
    max: [f32; 3],
    material: Material,
    face: impl Fn(Face) -> Option<(String, [f32; 4])>,
) -> Part {
    let faces = Face::ALL.map(|side| {
        let (image, uv) = face(side)?;
        let mut f = ModelFace::new(image);
        f.uv = uv;
        Some(f)
    });
    let mut part = Part::boxed(min, max, faces, material);
    cull_edges(&mut part);
    part
}

/// Lets the faces on the cell boundary cull against the neighbour on that side.
fn cull_edges(part: &mut Part) {
    let Shape::Box { min, max, faces } = &mut part.shape else {
        return;
    };
    for side in Face::ALL {
        let on_edge = match side {
            Face::Up => max[1] == 16.0,
            Face::Down => min[1] == 0.0,
            Face::North => min[2] == 0.0,
            Face::South => max[2] == 16.0,
            Face::East => max[0] == 16.0,
            Face::West => min[0] == 0.0,
        };
        if let Some(f) = faces[side.index()].as_mut() {
            f.cull = on_edge.then_some(side);
        }
    }
}

#[cfg(test)]
mod test_support {
    use blocks::{Model, Part};

    use super::super::test_support::bounds;

    /// Every part of a real model lies in its cell and shows parts inside its images.
    pub(super) fn in_cell(model: &Model) {
        assert!(!model.fallback && !model.parts.is_empty());
        for part in &model.parts {
            let (min, max) = bounds(part);
            assert!(min.iter().all(|v| *v >= -1e-3), "{min:?}");
            assert!(max.iter().all(|v| *v <= 16.0 + 1e-3), "{max:?}");
            for face in Part::model_faces(part) {
                let uv = face.uv;
                assert!(uv.iter().all(|v| (0.0..=16.0).contains(v)), "{uv:?}");
            }
        }
    }
}
