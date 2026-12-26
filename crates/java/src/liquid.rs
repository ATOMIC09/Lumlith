//! Water and lava: the game's files give them no boxes, so their shape is made here.

use blocks::liquid::{self, Around};
use blocks::{Face, Family, Material, Medium, Model, ModelFace, Opacity, Part, Shape, Tint};
use scene::Cell;
use world::BlockState;

use crate::state::{property, short_name};

/// The index of refraction of water.
const WATER_IOR: f32 = 1.33;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Liquid {
    Water,
    Lava,
}

/// The liquid a state is; a bubble column is still water.
pub(crate) fn kind(state: &BlockState) -> Option<Liquid> {
    match short_name(state) {
        "water" | "bubble_column" => Some(Liquid::Water),
        "lava" => Some(Liquid::Lava),
        _ => None,
    }
}

/// 0 for a source, 1 to 7 for flowing, 8 and more for falling.
fn depth(state: &BlockState) -> i32 {
    property(state, "level")
        .and_then(|v| v.parse::<i32>().ok())
        .map_or(0, |v| v.clamp(0, 15))
}

/// The level of the liquid `of` in a cell (layer 0 first), if it holds any.
fn level_in(cell: Cell<'_>, of: Liquid) -> Option<u32> {
    cell.iter()
        .flatten()
        .find(|s| kind(s) == Some(of))
        .map(|s| liquid::level(depth(s)))
}

/// The context ([`liquid::context`]) of a liquid state. A cell counts as empty when it is air
/// in both layers; the liquid above a cell may be in either layer.
pub(crate) fn context<'a>(state: &BlockState, lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>) -> u32 {
    let Some(of) = kind(state) else {
        return 0;
    };
    let above = |dx: i32, dz: i32| level_in(lookup(dx, 1, dz), of).is_some();
    liquid::context(liquid::level(depth(state)), above(0, 0), |dx, dz| {
        let cell = lookup(dx, 0, dz);
        if let Some(level) = level_in(cell, of) {
            Around::Liquid {
                level,
                above: above(dx, dz),
            }
        } else if cell.iter().flatten().all(|s| s.is_air()) {
            Around::Empty
        } else {
            Around::Other
        }
    })
}

/// The flowing pictures are two blocks wide, so a side of a block shows half of one in each
/// direction. The top of a sloped column is scaled by the renderers already.
fn halve_sides(part: &mut Part) {
    let faces = match &mut part.shape {
        Shape::Box { faces, .. } | Shape::Liquid { faces, .. } => faces,
        Shape::Quad { .. } => return,
    };
    for side in [Face::North, Face::South, Face::East, Face::West] {
        if let Some(face) = faces[side.index()].as_mut() {
            face.uv = face.uv.map(|v| v / 2.0);
        }
    }
}

/// The model of a liquid state in its context; `None` for any other state.
pub(crate) fn model(state: &BlockState, context: u32) -> Option<(Family, Model)> {
    let of = kind(state)?;
    let lava = of == Liquid::Lava;
    let (still, flow) = if lava {
        ("block/lava_still", "block/lava_flow")
    } else {
        ("block/water_still", "block/water_flow")
    };
    let faces = Face::ALL.map(|side| {
        let image = if matches!(side, Face::Up | Face::Down) {
            still
        } else {
            flow
        };
        let mut face = ModelFace::new(image);
        face.tint = if lava { Tint::None } else { Tint::Water };
        face
    });
    let material = Material {
        opacity: if lava {
            Opacity::Opaque
        } else {
            Opacity::Blend
        },
        emission: if lava { 15.0 } else { 0.0 },
        medium: if lava { Medium::Lava } else { Medium::Water },
        shade_up: false,
        ior: if lava { 0.0 } else { WATER_IOR },
    };
    let mut part = liquid::part(context, depth(state), faces, material);
    halve_sides(&mut part);
    let model = Model {
        parts: vec![part],
        fallback: false,
    };
    Some((Family::Liquid, model))
}
