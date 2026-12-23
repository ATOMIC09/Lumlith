//! Full cubes whose images depend on a facing: barrels, command blocks and jigsaws with the front
//! towards `facing_direction`, and glazed terracotta, whose pattern turns with it.

use blocks::{Face, Material, Model, Opacity, Shape};
use world::BlockState;

use super::{
    DROPPER_FACES, TURN, bool_property, facing_in, frame_turn, int_property, parts_model, placed,
    slot_image, turn_model,
};
use crate::blockdata::{ResolvedBlock, TextureError};

/// Not named by the game's block list, which gives the lock side the plain side image.
const JIGSAW_LOCK: &str = "textures/blocks/jigsaw_lock";

/// True for the blocks this module builds.
pub(super) fn handles(name: &str) -> bool {
    matches!(
        name,
        "barrel" | "command_block" | "chain_command_block" | "repeating_command_block" | "jigsaw"
    ) || name.ends_with("_glazed_terracotta")
}

/// An opaque full cube; `rotation` turns each image clockwise.
fn cube(images: impl Fn(Face) -> Option<String>, rotation: impl Fn(Face) -> u16) -> Option<Model> {
    let material = Material::plain(Opacity::Opaque);
    let mut part = placed([0.0; 3], [16.0; 3], images, material);
    let Shape::Box { faces, .. } = &mut part.shape else {
        return None;
    };
    for face in Face::ALL {
        faces[face.index()].as_mut()?.rotation = rotation(face);
    }
    Some(parts_model(vec![part]))
}

/// The model of a state of one of the blocks of [`handles`].
pub(super) fn model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let facing = facing_in(state, &DROPPER_FACES);
    if name.ends_with("_glazed_terracotta") {
        let image = slot_image(&entry, Face::Up, 0)?;
        // Facing south, the north and south images lie a quarter turn from the east and west
        // ones, so that the pattern goes on around the edges.
        let model = cube(
            |_| Some(image.clone()),
            |face| match face {
                Face::North | Face::South => 90,
                _ => 0,
            },
        )?;
        let front = facing.filter(|f| TURN.contains(f)).unwrap_or(Face::South);
        let turn = frame_turn((Face::South, Face::Up), (front, Face::Up))?;
        return Some(turn_model(model, &turn));
    }
    // The others are built with the front up, the side images pointing at it, and then turned.
    let front = facing?;
    let vertical = matches!(front, Face::Up | Face::Down);
    let image = |slot: Face, i: usize| slot_image(&entry, slot, i);
    let (top, bottom, side) = match name {
        "barrel" => (
            image(Face::North, usize::from(bool_property(state, "open_bit")))?,
            image(Face::South, 0)?,
            image(Face::East, 0)?,
        ),
        "jigsaw" => (
            image(Face::North, 0)?,
            image(Face::South, 0)?,
            image(Face::East, 0)?,
        ),
        _ => {
            let conditional = bool_property(state, "conditional_bit");
            let side = if conditional { Face::Up } else { Face::East };
            (
                image(Face::North, 0)?,
                image(Face::South, 0)?,
                image(side, 0)?,
            )
        }
    };
    let lock = name == "jigsaw";
    let model = cube(
        |face| {
            Some(match face {
                Face::Up => top.clone(),
                Face::Down => bottom.clone(),
                Face::South if lock => JIGSAW_LOCK.to_string(),
                _ => side.clone(),
            })
        },
        |_| 0,
    )?;
    // The built south face (the jigsaw's lock) ends on top; a vertical front leaves it to the
    // south, and a jigsaw's `rotation` turns it on from there.
    let roll = if !vertical {
        Face::Up
    } else if lock {
        TURN[int_property(state, "rotation", 0).rem_euclid(4) as usize]
    } else {
        Face::South
    };
    let turn = frame_turn((Face::Up, Face::South), (front, roll))?;
    Some(turn_model(model, &turn))
}

#[cfg(test)]
mod tests {
    use blocks::{Face, Shape};
    use world::PropValue;

    use super::super::build_in;
    use super::super::test_support::{resolve_variants, state};

    /// The image and rotation of the six faces; the image is the entry's face and variant.
    fn built(name: &str, props: &[(&str, i32)]) -> Vec<(String, u16)> {
        let props: Vec<_> = props
            .iter()
            .map(|&(k, v)| match k.ends_with("_bit") {
                true => (k, PropValue::Bool(v != 0)),
                false => (k, PropValue::Int(v)),
            })
            .collect();
        let b = build_in(&|n| resolve_variants(n, 2), &state(name, &props), 0);
        assert!(!b.error && b.model.parts.len() == 1, "{name}");
        let Shape::Box { faces, .. } = &b.model.parts[0].shape else {
            panic!("expected a box");
        };
        faces
            .iter()
            .map(|f| {
                let f = f.as_ref().unwrap();
                let image = f.image.trim_start_matches(&format!("{name}_"));
                (image.to_string(), f.rotation)
            })
            .collect()
    }

    fn image(faces: &[(String, u16)], face: Face) -> &str {
        &faces[face.index()].0
    }

    #[test]
    fn barrel_front_follows_the_facing() {
        let up = built("barrel", &[("facing_direction", 1)]);
        assert_eq!(image(&up, Face::Up), "north_0");
        assert_eq!(image(&up, Face::Down), "south_0");
        for f in [Face::North, Face::South, Face::East, Face::West] {
            assert_eq!(up[f.index()], ("east_0".to_string(), 0));
        }
        let open = built("barrel", &[("facing_direction", 1), ("open_bit", 1)]);
        assert_eq!(image(&open, Face::Up), "north_1");
        let east = built("barrel", &[("facing_direction", 5)]);
        assert_eq!(image(&east, Face::East), "north_0");
        assert_eq!(image(&east, Face::West), "south_0");
        // The image tops point east, so the rings go around the east-west axis.
        assert_eq!(east[Face::South.index()], ("east_0".to_string(), 90));
        assert_eq!(east[Face::North.index()], ("east_0".to_string(), 270));
    }

    #[test]
    fn command_block_sides_follow_the_conditional_bit() {
        for (bit, side) in [(0, "east_0"), (1, "up_0")] {
            let props = [("facing_direction", 2), ("conditional_bit", bit)];
            let b = built("command_block", &props);
            assert_eq!(image(&b, Face::North), "north_0");
            assert_eq!(image(&b, Face::South), "south_0");
            for f in [Face::Up, Face::Down, Face::East, Face::West] {
                assert_eq!(image(&b, f), side);
            }
        }
    }

    #[test]
    fn jigsaw_lock_is_on_top_and_turns_when_vertical() {
        let north = built("jigsaw", &[("facing_direction", 2)]);
        assert_eq!(image(&north, Face::North), "north_0");
        assert_eq!(image(&north, Face::Up), super::JIGSAW_LOCK);
        for (rotation, lock) in [(0, Face::South), (1, Face::West), (3, Face::East)] {
            let up = built("jigsaw", &[("facing_direction", 1), ("rotation", rotation)]);
            assert_eq!(image(&up, Face::Up), "north_0");
            assert_eq!(image(&up, lock), super::JIGSAW_LOCK);
        }
    }

    #[test]
    fn glazed_terracotta_turns_with_the_facing() {
        let turned = |d| built("red_glazed_terracotta", &[("facing_direction", d)]);
        // South, west, north, east: the top turns a quarter clockwise at each step.
        for (i, d) in [3, 4, 2, 5].into_iter().enumerate() {
            let top = turned(d)[Face::Up.index()].clone();
            assert_eq!(top, ("up_0".to_string(), 90 * i as u16));
        }
        // The block turns as a whole: the old south image is on the west side.
        let (south, west) = (turned(3), turned(4));
        assert_eq!(west[Face::West.index()], south[Face::South.index()]);
        assert_eq!(south[Face::South.index()].1, 90);
        assert_eq!(south[Face::East.index()].1, 0);
    }
}
