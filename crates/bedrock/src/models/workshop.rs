//! Lecterns, anvils, grindstones, enchanting tables and lightning rods.

use blocks::{Face, Model, Part, tilted_box};
use world::BlockState;

use super::parts::{cut, fit, opaque};
use super::{
    DROPPER_FACES, bool_property, facing_in, facing_model, frame_turn, int_property, parts_model,
    slot_image, str_property, turn_model,
};
use crate::blockdata::{ResolvedBlock, TextureError};

/// The side a `direction` number names: 0 south, 1 west, 2 north, 3 east.
pub(super) fn direction_side(state: &BlockState) -> Face {
    match int_property(state, "direction", 0) {
        1 => Face::West,
        2 => Face::North,
        3 => Face::East,
        _ => Face::South,
    }
}

/// Foot, post and the desk that rises away from the reader, who stands on the named side. The
/// book is left out.
pub(super) fn lectern(state: &BlockState) -> Option<Model> {
    let foot = cut([0.0; 3], [16.0, 2.0, 16.0], opaque(), |face| {
        Some(match face {
            Face::Up => ("lectern_base", [0.0, 0.0, 16.0, 16.0]),
            Face::Down => ("planks_oak", [0.0, 0.0, 16.0, 16.0]),
            _ => ("lectern_base", [0.0, 0.0, 16.0, 2.0]),
        })
    });
    // The post ends inside the desk.
    let post = cut([4.0, 2.0, 4.0], [12.0, 11.5, 12.0], opaque(), |face| {
        Some(match face {
            Face::North => ("lectern_front", [0.0, 3.0, 8.0, 16.0]),
            Face::Up | Face::Down => ("planks_oak", [4.0, 4.0, 12.0, 12.0]),
            _ => ("lectern_sides", [2.0, 3.0, 10.0, 16.0]),
        })
    });
    // Low enough that the tilted desk stays inside its cell.
    let desk = cut([0.0, 9.6, 1.5], [16.0, 13.6, 14.5], opaque(), |face| {
        Some(match face {
            Face::Up => ("lectern_top", [0.0, 1.0, 16.0, 14.0]),
            Face::Down => ("planks_oak", [0.0, 1.0, 16.0, 14.0]),
            Face::East | Face::West => ("lectern_sides", [0.0, 0.0, 13.0, 4.0]),
            _ => ("lectern_sides", [0.0, 0.0, 16.0, 4.0]),
        })
    });
    let mut parts = vec![foot, post];
    let angle = -22.5f32.to_radians();
    parts.extend(tilted_box(&desk, [8.0, 11.6, 8.0], [1.0, 0.0, 0.0], angle));
    facing_model(parts, state)
}

/// Base, waist and head; the long axis of the head lies along the named direction.
pub(super) fn anvil(name: &str, state: &BlockState) -> Option<Model> {
    let top = match name {
        "chipped_anvil" => "anvil_top_damaged_1",
        "damaged_anvil" => "anvil_top_damaged_2",
        _ => "anvil_top_damaged_0",
    };
    let body = |_| "anvil_base";
    let parts = vec![
        fit([2.0, 0.0, 2.0], [14.0, 4.0, 14.0], body),
        fit([4.0, 4.0, 3.0], [12.0, 5.0, 13.0], body),
        fit([6.0, 5.0, 4.0], [10.0, 10.0, 12.0], body),
        fit([3.0, 10.0, 0.0], [13.0, 16.0, 16.0], |face| match face {
            Face::Up => top,
            _ => "anvil_base",
        }),
    ];
    facing_model(parts, state)
}

/// The wheel between two pivots on two legs, which reach to the ground, the ceiling or the wall
/// behind.
pub(super) fn grindstone(state: &BlockState) -> Option<Model> {
    // Built standing, with the front on the south.
    let wheel = cut([4.0, 4.0, 2.0], [12.0, 16.0, 14.0], opaque(), |face| {
        Some(match face {
            Face::East | Face::West => ("grindstone_side", [0.0, 0.0, 12.0, 12.0]),
            _ => ("grindstone_round", [0.0, 0.0, 8.0, 12.0]),
        })
    });
    let mut parts = vec![wheel];
    for (x, outer) in [(2.0, Face::West), (12.0, Face::East)] {
        parts.push(cut(
            [x, 7.0, 5.0],
            [x + 2.0, 13.0, 11.0],
            opaque(),
            move |face| {
                let uv = if face == outer {
                    [0.0, 0.0, 6.0, 6.0]
                } else {
                    [6.0, 0.0, 8.0, 6.0]
                };
                Some(("grindstone_pivot", uv))
            },
        ));
        parts.push(fit([x, 0.0, 6.0], [x + 2.0, 7.0, 10.0], |_| "log_big_oak"));
    }
    let front = direction_side(state);
    let to = match str_property(state, "attachment") {
        Some("hanging") => (Face::Down, front),
        // The legs point back into the wall, away from the front.
        Some("side") => (front, Face::Up),
        _ => (Face::Up, front),
    };
    let turn = frame_turn((Face::Up, Face::South), to)?;
    Some(turn_model(parts_model(parts), &turn))
}

/// A box 12 high; the book is left out.
pub(super) fn enchanting_table() -> Model {
    parts_model(vec![fit([0.0; 3], [16.0, 12.0, 16.0], |face| match face {
        Face::Up => "enchanting_table_top",
        Face::Down => "enchanting_table_bottom",
        _ => "enchanting_table_side",
    })])
}

/// A thin rod with its head at the end the state names; a powered one shines white.
pub(super) fn lightning_rod(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let image = if bool_property(state, "powered_bit") {
        "textures/blocks/lightning_rod_powered".to_string()
    } else {
        slot_image(&resolve(name).ok()?, Face::Up, 0)?
    };
    let part = |min: [f32; 3], max: [f32; 3], side: [f32; 4], end: [f32; 4]| {
        let mut part: Part = super::placed(min, max, |_| Some(image.clone()), opaque());
        if let blocks::Shape::Box { faces, .. } = &mut part.shape {
            for face in Face::ALL {
                if let Some(f) = faces[face.index()].as_mut() {
                    f.uv = match face {
                        Face::Up | Face::Down => end,
                        _ => side,
                    };
                    // Turned with the model, so no face is hidden before it is.
                    f.cull = None;
                }
            }
        }
        part
    };
    let parts = vec![
        part(
            [7.0, 0.0, 7.0],
            [9.0, 12.0, 9.0],
            [0.0, 4.0, 2.0, 16.0],
            [0.0, 4.0, 2.0, 6.0],
        ),
        part(
            [6.0, 12.0, 6.0],
            [10.0, 16.0, 10.0],
            [0.0, 0.0, 4.0, 4.0],
            [0.0, 0.0, 4.0, 4.0],
        ),
    ];
    let facing = facing_in(state, &DROPPER_FACES).unwrap_or(Face::Up);
    let roll = if matches!(facing, Face::Up | Face::Down) {
        Face::North
    } else {
        Face::Up
    };
    let turn = frame_turn((Face::Up, Face::North), (facing, roll))?;
    Some(turn_model(parts_model(parts), &turn))
}
