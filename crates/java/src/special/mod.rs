//! Blocks whose shape is in the game's program and not in its files: boxes of our own tables
//! with the game's pictures on them.

mod assemble;
pub(crate) mod banner;
mod book;
mod containers;
mod golem;
mod heads;
pub(crate) mod held;
mod kinds;
pub(crate) mod old_pictures;
mod older;
mod place;
mod portals;
mod standing;
mod text;
mod unwrap;

#[cfg(test)]
mod tests;

use blocks::{Family, Model};
use world::BlockState;

use crate::state::short_name;
use crate::{GameFiles, light};
use unwrap::Layer;

/// The tables of all layers.
const TABLES: [&[Layer]; 5] = [
    containers::CONTAINERS,
    heads::HEADS,
    golem::GOLEM,
    standing::STANDING,
    older::OLDER,
];

/// One side of a box of a layer, in the shape's own frame.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerFace {
    /// The name of the part the box belongs to.
    pub part: &'static str,
    /// The corners in 1/16 block.
    pub corners: [[f32; 3]; 4],
    /// The picture point at each corner, as a fraction of the picture.
    pub uvs: [[f32; 2]; 4],
}

/// The names of the layers.
pub fn layers() -> impl Iterator<Item = &'static str> {
    TABLES.into_iter().flatten().map(|layer| layer.name)
}

fn layer(name: &str) -> Option<&'static Layer> {
    TABLES.into_iter().flatten().find(|l| l.name == name)
}

/// All sides of the boxes of a layer, those without area too.
pub fn faces(name: &str) -> Option<Vec<LayerFace>> {
    let layer = layer(name)?;
    Some(
        layer
            .cubes
            .iter()
            .flat_map(|cube| {
                cube.sides(layer.picture).map(|(_, side)| LayerFace {
                    part: cube.part,
                    corners: side.corners,
                    uvs: side.uvs,
                })
            })
            .collect(),
    )
}

/// The corners, in 1/16 block, of all sides of a state's shape; nothing for one that is not ours.
pub(crate) fn sides(state: &BlockState) -> Vec<[[f32; 3]; 4]> {
    let pieces = kinds::pieces(state, &|_| false).unwrap_or_default();
    assemble::placed(&pieces)
        .iter()
        .map(|p| p.corners)
        .collect()
}

/// The model of a state whose shape the files do not hold; `None` when it is not one of ours or
/// the game lacks a picture it needs.
pub(crate) fn model(files: &GameFiles, state: &BlockState) -> Option<(Family, Model)> {
    let has = |key: &str| files.has_texture(key);
    let light = light::level(state);
    let mut parts = portals::parts(files, short_name(state), light)
        .or_else(|| assemble::parts(files, &kinds::pieces(state, &has)?, light))?;
    parts.extend(text::parts(state));
    let model = Model {
        parts,
        fallback: false,
    };
    Some((Family::Special, model))
}

/// Adds what the files' boxes of a block leave out: the bell, the books and signs' texts.
pub(crate) fn add(files: &GameFiles, state: &BlockState, model: &mut Model) {
    if model.fallback {
        return;
    }
    model.parts.extend(text::parts(state));
    let has = |key: &str| files.has_texture(key);
    if let Some(pieces) = kinds::additions(state, &has)
        && let Some(parts) = assemble::parts(files, &pieces, light::level(state))
    {
        model.parts.extend(parts);
    }
}
