//! Joins what shows in a cell beside its block to the block's model.

use blocks::{Family, Model, Part, Shape};
use world::{BlockState, PropValue};

use crate::GameFiles;
use crate::build::own_model;
use crate::hung;
use crate::nudge;
use crate::quad::{Affine, Quad, in_cell, parts};
use crate::stand;
use crate::state::property;
use crate::things::{ARMOR_STAND, DATA, Data, ITEM_FRAME, PAINTING, SHOWS, Shown, shown_from_text};

/// The model of a cell: the block's own (`own`, not asked for air) with the parts of all that
/// shows in the cell. What cannot be built is left out. `moved` is the move of the cell's block,
/// which what stands above or below it in one piece takes too.
pub(crate) fn joined(
    files: &GameFiles,
    state: &BlockState,
    moved: u32,
    own: impl FnOnce() -> (Family, Model),
) -> (Family, Model) {
    let air = state.name == world::AIR;
    let shown = property(state, SHOWS).and_then(|t| shown_from_text(&t));
    let shelf = state.name.ends_with("_shelf");
    if !air && shown.is_none() && !shelf {
        return own();
    }
    let (family, mut model) = if air {
        (Family::Special, Model::air())
    } else {
        own()
    };
    if shelf
        && let Some(Data::Shelf { items, bottom }) =
            property(state, DATA).and_then(|t| Data::from_text(&t))
    {
        model
            .parts
            .extend(entity(hung::shelf(files, state, &items, bottom), [0; 3]));
    }
    for thing in shown.unwrap_or_default() {
        let quads = match thing.name.as_str() {
            ITEM_FRAME => hung::frame(files, &thing.properties),
            PAINTING => hung::painting(files, &thing.properties),
            ARMOR_STAND => stand::stand(files, &thing.properties),
            name if name.starts_with("lumlith:") => Vec::new(),
            _ => {
                model.parts.extend(block(files, &thing, moved));
                continue;
            }
        };
        model.parts.extend(entity(quads, thing.at));
    }
    if air && model.parts.is_empty() {
        return (Family::Air, Model::air());
    }
    (family, model)
}

/// How far the cell of a thing lies from the cell it shows in, in 1/16 block.
fn offset(at: [i32; 3]) -> [f32; 3] {
    at.map(|v| v as f32 * 16.0)
}

/// The parts of an entity's faces that reach into the cell.
fn entity(quads: Vec<Quad>, at: [i32; 3]) -> Vec<Part> {
    let moved = Affine::shift(offset(at)).all(quads);
    parts(moved.into_iter().filter(|q| in_cell(&q.corners)).collect())
}

/// The parts of a block that reaches into the cell from its own.
fn block(files: &GameFiles, thing: &Shown, moved: u32) -> Vec<Part> {
    let properties = thing
        .properties
        .iter()
        .map(|(k, v)| (k.clone(), PropValue::Str(v.clone())))
        .collect();
    let state = BlockState::new(thing.name.clone(), properties);
    if state.is_air() || state.name == world::AIR {
        return Vec::new();
    }
    // A plant moves by x and z, so one from above or below stands where the cell's own does.
    let column = thing.at[0] == 0 && thing.at[2] == 0;
    let choice = if column { moved << nudge::SHIFT } else { 0 };
    let (_, model) = own_model(files, &state, choice);
    if model.fallback {
        return Vec::new();
    }
    let by = offset(thing.at);
    let shifted = |p: [f32; 3]| std::array::from_fn(|k| p[k] + by[k]);
    model
        .parts
        .into_iter()
        .filter_map(|mut part| {
            let ends = match &mut part.shape {
                Shape::Box { min, max, faces } => {
                    (*min, *max) = (shifted(*min), shifted(*max));
                    faces.iter_mut().flatten().for_each(|f| f.cull = None);
                    vec![*min, *max]
                }
                Shape::Quad { corners, .. } => {
                    *corners = corners.map(shifted);
                    corners.to_vec()
                }
                Shape::Liquid { .. } => return None,
            };
            // A side on the edge of the cell is left to the block's own cell.
            let flat_on_edge = (0..3).any(|k| {
                ends.iter()
                    .all(|p| p[k] == ends[0][k] && (p[k] == 0.0 || p[k] == 16.0))
            });
            (in_cell(&ends) && !flat_on_edge).then_some(part)
        })
        .collect()
}

#[cfg(test)]
#[path = "shown_tests.rs"]
mod tests;
