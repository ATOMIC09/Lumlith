//! Chorus plants and chorus flowers.
//!
//! A plant is a core in the middle of the cell with an arm to each connected side. Newer records
//! store the connections; for the others they come from the neighbours ([`computed`]). A flower
//! is a box with a plate on each of its sides and its top.

use blocks::{Face, Material, Model, ModelFace, Opacity, Part};
use world::BlockState;

use super::{
    Cell, bool_property, face_offset, int_property, parts_model, property, short_name, slot_image,
};
use crate::blockdata::{ResolvedBlock, TextureError};

/// The properties that store the connections, in [`Face::ALL`] order.
fn key(side: Face) -> String {
    format!("minecraft:connection_{}", side.name())
}

/// True when the state stores any of its six connections.
pub(super) fn stored(state: &BlockState) -> bool {
    Face::ALL
        .iter()
        .any(|side| property(state, &key(*side)).is_some())
}

/// The connections of a plant from its neighbours, as a context value: bit `i` is set when side
/// `i` of [`Face::ALL`] connects. A plant joins plants and flowers on every side and end stone
/// below it.
pub(super) fn computed<'a>(lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>) -> u32 {
    Face::ALL.iter().enumerate().fold(0, |bits, (i, side)| {
        let (dx, dy, dz) = face_offset(*side);
        let joins = lookup(dx, dy, dz)[0].is_some_and(|other| {
            let name = short_name(&other.name);
            matches!(name, "chorus_plant" | "chorus_flower")
                || (*side == Face::Down && name == "end_stone")
        });
        bits | (u32::from(joins) << i)
    })
}

/// An opaque box showing the part of `image` that matches its place, without the `hidden` faces;
/// faces on the cell side are culled by the neighbour there.
fn piece(image: &str, min: [f32; 3], max: [f32; 3], hidden: &[Face]) -> Part {
    let faces = Face::ALL.map(|face| {
        let axis = match face {
            Face::East | Face::West => 0,
            Face::Up | Face::Down => 1,
            Face::North | Face::South => 2,
        };
        let on_edge = match face {
            Face::East | Face::Up | Face::South => max[axis] == 16.0,
            _ => min[axis] == 0.0,
        };
        let mut f = ModelFace::new(image);
        f.cull = on_edge.then_some(face);
        (!hidden.contains(&face)).then_some(f)
    });
    Part::boxed_placed(min, max, faces, Material::plain(Opacity::Opaque))
}

/// The box from the core (4 to 12) to the cell side `side`.
fn arm(side: Face) -> ([f32; 3], [f32; 3]) {
    let (mut min, mut max) = ([4.0; 3], [12.0; 3]);
    let (dx, dy, dz) = face_offset(side);
    for (axis, step) in [dx, dy, dz].into_iter().enumerate() {
        match step {
            1 => (min[axis], max[axis]) = (12.0, 16.0),
            -1 => (min[axis], max[axis]) = (0.0, 4.0),
            _ => {}
        }
    }
    (min, max)
}

/// The side across the block from `side`.
fn across(side: Face) -> Face {
    match side {
        Face::Up => Face::Down,
        Face::Down => Face::Up,
        Face::North => Face::South,
        Face::South => Face::North,
        Face::East => Face::West,
        Face::West => Face::East,
    }
}

/// The model of a chorus plant; `ctx` gives the connections of a state without stored ones.
pub(super) fn plant(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
    ctx: u32,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let image = slot_image(&entry, Face::Up, 0)?;
    let stored = stored(state);
    let joined: Vec<Face> = Face::ALL
        .into_iter()
        .enumerate()
        .filter(|(i, side)| {
            if stored {
                bool_property(state, &key(*side))
            } else {
                (ctx >> i) & 1 == 1
            }
        })
        .map(|(_, side)| side)
        .collect();
    let mut parts = vec![piece(&image, [4.0; 3], [12.0; 3], &joined)];
    for side in &joined {
        let (min, max) = arm(*side);
        parts.push(piece(&image, min, max, &[across(*side)]));
    }
    Some(parts_model(parts))
}

/// The model of a chorus flower; `age` 5 is the dead one.
pub(super) fn flower(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let dead = int_property(state, "age", 0) >= 5;
    let image = slot_image(&entry, Face::Up, usize::from(dead))?;
    let mut parts = vec![piece(
        &image,
        [2.0, 0.0, 2.0],
        [14.0, 14.0, 14.0],
        &[Face::Up],
    )];
    for (side, min, max) in [
        (Face::Up, [2.0, 14.0, 2.0], [14.0, 16.0, 14.0]),
        (Face::North, [2.0, 2.0, 0.0], [14.0, 14.0, 2.0]),
        (Face::South, [2.0, 2.0, 14.0], [14.0, 14.0, 16.0]),
        (Face::West, [0.0, 2.0, 2.0], [2.0, 14.0, 14.0]),
        (Face::East, [14.0, 2.0, 2.0], [16.0, 14.0, 14.0]),
    ] {
        parts.push(piece(&image, min, max, &[across(side)]));
    }
    Some(parts_model(parts))
}

#[cfg(test)]
mod tests {
    use world::PropValue;

    use super::super::test_support::{bounds, image_of, resolve, resolve_variants, state};
    use super::super::{context_of, needs_neighbours};
    use super::*;

    fn inside(model: &Model) {
        assert!(!model.fallback);
        for part in &model.parts {
            let (min, max) = bounds(part);
            assert!(min.iter().all(|v| *v >= 0.0) && max.iter().all(|v| *v <= 16.0));
        }
    }

    fn connected(sides: u32) -> BlockState {
        let properties: Vec<(String, PropValue)> = Face::ALL
            .iter()
            .enumerate()
            .map(|(i, side)| (key(*side), PropValue::Bool((sides >> i) & 1 == 1)))
            .collect();
        BlockState {
            name: "minecraft:chorus_plant".to_string(),
            properties,
        }
    }

    #[test]
    fn every_connection_has_its_arm() {
        for sides in 0..64 {
            let state = connected(sides);
            assert!(!needs_neighbours(&state));
            let model = plant(&resolve, "chorus_plant", &state, 0).unwrap();
            inside(&model);
            assert_eq!(model.parts.len(), 1 + sides.count_ones() as usize);
            // The core has no face where an arm starts.
            let core = model.parts[0].model_faces().count();
            assert_eq!(core, 6 - sides.count_ones() as usize);
            for part in &model.parts[1..] {
                assert_eq!(part.model_faces().count(), 5);
            }
        }
        for (i, side) in Face::ALL.into_iter().enumerate() {
            // The same arm from the stored property and from the context.
            let stored = plant(&resolve, "chorus_plant", &connected(1 << i), 0).unwrap();
            let bare = state("chorus_plant", &[]);
            let computed = plant(&resolve, "chorus_plant", &bare, 1 << i).unwrap();
            assert_eq!(stored, computed, "{side:?}");
            let (min, max) = bounds(&stored.parts[1]);
            let (dx, dy, dz) = face_offset(side);
            for (axis, step) in [dx, dy, dz].into_iter().enumerate() {
                let want = match step {
                    1 => (12.0, 16.0),
                    -1 => (0.0, 4.0),
                    _ => (4.0, 12.0),
                };
                assert_eq!((min[axis], max[axis]), want, "{side:?}");
            }
        }
    }

    #[test]
    fn a_bare_plant_joins_its_neighbours() {
        let bare = state("minecraft:chorus_plant", &[]);
        assert!(needs_neighbours(&bare));
        let plant_above = state("minecraft:chorus_plant", &[]);
        let flower = state("minecraft:chorus_flower", &[]);
        let stone = state("minecraft:end_stone", &[]);
        let lookup = |dx: i32, dy: i32, dz: i32| -> Cell<'_> {
            let other = match (dx, dy, dz) {
                (0, 1, 0) => Some(&plant_above),
                (0, -1, 0) | (0, 0, 1) => Some(&stone),
                (1, 0, 0) => Some(&flower),
                _ => None,
            };
            [other, None]
        };
        let want = Face::ALL
            .iter()
            .enumerate()
            .filter(|(_, f)| matches!(f, Face::Up | Face::Down | Face::East))
            .fold(0, |bits, (i, _)| bits | (1 << i));
        assert_eq!(context_of(&bare, &lookup), want);
    }

    #[test]
    fn a_flower_has_five_plates_and_dies_at_age_five() {
        for age in 0..6 {
            let state = state("chorus_flower", &[("age", PropValue::Int(age))]);
            let two = |n: &str| resolve_variants(n, 2);
            let model = flower(&two, "chorus_flower", &state).unwrap();
            inside(&model);
            assert_eq!(model.parts.len(), 6);
            let image = format!("chorus_flower_up_{}", usize::from(age == 5));
            assert_eq!(image_of(&model.parts[1], Face::Up), image);
        }
    }
}
