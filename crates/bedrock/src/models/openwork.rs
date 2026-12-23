//! Blocks whose images have holes or cover only a part of them, so that a full cube would show
//! black: azaleas, frog spawn, eggs, cakes, the pitcher crop, the dried ghast, and the blocks
//! that are not seen at all.

use blocks::{Face, Material, Model, ModelFace, Opacity, Part, cross};
use world::BlockState;

use super::candle::candle;
use super::{
    bool_property, facing_model, flat_corners, int_property, parts_model, placed, side_corners,
    slot_image, str_property,
};
use crate::blockdata::{ResolvedBlock, TextureError};

/// True for a block with nothing to see.
fn unseen(name: &str) -> bool {
    matches!(
        name,
        "barrier" | "structure_void" | "invisible_bedrock" | "moving_block" | "light_block"
    ) || name
        .strip_prefix("light_block_")
        .is_some_and(|level| level.parse::<u8>().is_ok())
}

/// True for the names [`model`] builds.
pub(super) fn handles(name: &str) -> bool {
    unseen(name)
        || matches!(
            name,
            "azalea"
                | "flowering_azalea"
                | "frog_spawn"
                | "turtle_egg"
                | "sniffer_egg"
                | "cake"
                | "pitcher_crop"
                | "dried_ghast"
        )
        || name.ends_with("candle_cake")
}

/// The model of a state of one of the names of [`handles`].
pub(super) fn model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    if unseen(name) {
        return Some(Model::air());
    }
    let entry = resolve(name).ok()?;
    match name {
        "azalea" | "flowering_azalea" => azalea(&entry),
        "frog_spawn" => {
            let face = ModelFace::new(slot_image(&entry, Face::Up, 0)?);
            Some(parts_model(vec![flat(flat_corners(1.5), face)]))
        }
        "turtle_egg" => turtle_eggs(&entry, state),
        "sniffer_egg" => sniffer_egg(&entry, state),
        "pitcher_crop" => pitcher_crop(&entry, state),
        "dried_ghast" => dried_ghast(&entry, state),
        _ => cake(&entry, name, state),
    }
}

/// A single cut-out quad.
fn flat(corners: [[f32; 3]; 4], face: ModelFace) -> Part {
    Part::quad(corners, face, Material::plain(Opacity::Cutout))
}

/// The two crossed planes of a plant inside the cell.
pub(super) fn planes(image: String) -> impl Iterator<Item = Part> {
    let material = Material {
        shade_up: true,
        ..Material::plain(Opacity::Cutout)
    };
    cross(16.0, &ModelFace::new(image))
        .into_iter()
        .map(move |shape| Part { shape, material })
}

/// An opaque box standing on the floor of the cell, each face with its own part of an image.
fn floor_box(
    min: [f32; 2],
    max: [f32; 3],
    face: impl Fn(Face) -> Option<(String, [f32; 4])>,
) -> Part {
    let mut part = placed(
        [min[0], 0.0, min[1]],
        max,
        |side| face(side).map(|(image, _)| image),
        Material::plain(Opacity::Opaque),
    );
    if let blocks::Shape::Box { faces, .. } = &mut part.shape {
        for side in Face::ALL {
            if let (Some(f), Some((_, uv))) = (faces[side.index()].as_mut(), face(side)) {
                f.uv = uv;
            }
        }
    }
    part
}

fn azalea(entry: &ResolvedBlock) -> Option<Model> {
    let top = slot_image(entry, Face::Up, 0)?;
    let side = slot_image(entry, Face::North, 0)?;
    let mut parts = vec![flat(flat_corners(16.0), ModelFace::new(top.clone()))];
    for wall in [Face::North, Face::South, Face::East, Face::West] {
        parts.push(flat(side_corners(wall, 0.0), ModelFace::new(side.clone())));
    }
    // The underside of the bush, seen from below its hanging edge.
    parts.push(flat(flat_corners(5.0), ModelFace::new(top)));
    parts.extend(planes(slot_image(entry, Face::East, 0)?));
    Some(parts_model(parts))
}

/// One egg of a clutch: where it stands, its size, and the top left corners of its top and side
/// parts in the image.
struct Egg {
    at: [f32; 2],
    size: [f32; 3],
    top: [f32; 2],
    side: [f32; 2],
}

const EGGS: [Egg; 4] = [
    Egg {
        at: [5.0, 4.0],
        size: [4.0, 7.0, 4.0],
        top: [0.0, 0.0],
        side: [1.0, 4.0],
    },
    Egg {
        at: [1.0, 8.0],
        size: [4.0, 4.0, 4.0],
        top: [6.0, 7.0],
        side: [10.0, 11.0],
    },
    Egg {
        at: [10.0, 7.0],
        size: [3.0, 4.0, 3.0],
        top: [5.0, 0.0],
        side: [8.0, 3.0],
    },
    Egg {
        at: [7.0, 10.0],
        size: [4.0, 4.0, 4.0],
        top: [0.0, 0.0],
        side: [0.0, 11.0],
    },
];

/// The image variant for `cracked_state`.
fn cracks(state: &BlockState) -> usize {
    match str_property(state, "cracked_state") {
        Some("cracked") => 1,
        Some("max_cracked") => 2,
        _ => 0,
    }
}

fn turtle_eggs(entry: &ResolvedBlock, state: &BlockState) -> Option<Model> {
    let count = match str_property(state, "turtle_egg_count") {
        Some("two_egg") => 2,
        Some("three_egg") => 3,
        Some("four_egg") => 4,
        _ => 1,
    };
    let image = slot_image(entry, Face::Up, cracks(state))?;
    let parts = EGGS[..count].iter().map(|egg| {
        let [x, z] = egg.at;
        let [w, h, d] = egg.size;
        floor_box([x, z], [x + w, h, z + d], |side| {
            let ([u, v], height) = match side {
                Face::Up | Face::Down => (egg.top, d),
                _ => (egg.side, h),
            };
            Some((image.clone(), [u, v, u + w, v + height]))
        })
    });
    Some(parts_model(parts.collect()))
}

fn sniffer_egg(entry: &ResolvedBlock, state: &BlockState) -> Option<Model> {
    let variant = cracks(state);
    let images = Face::ALL.map(|face| slot_image(entry, face, variant));
    if images.iter().any(Option::is_none) {
        return None;
    }
    let part = floor_box([1.0, 2.0], [15.0, 16.0, 14.0], |side| {
        let uv = match side {
            Face::Up | Face::Down => [0.0, 0.0, 14.0, 12.0],
            Face::North | Face::South => [0.0, 0.0, 14.0, 16.0],
            Face::East | Face::West => [0.0, 0.0, 12.0, 16.0],
        };
        Some((images[side.index()].clone()?, uv))
    });
    Some(parts_model(vec![part]))
}

/// A cake, whole or bitten from the west, or a whole cake with a candle on it.
fn cake(entry: &ResolvedBlock, name: &str, state: &BlockState) -> Option<Model> {
    let bites = if name == "cake" {
        int_property(state, "bite_counter", 0).clamp(0, 6)
    } else {
        0
    };
    // The second image of the west side is the cut.
    let images = Face::ALL.map(|f| slot_image(entry, f, usize::from(f == Face::West && bites > 0)));
    if images.iter().any(Option::is_none) {
        return None;
    }
    // The images are clear around the cake, so each face shows the part that matches its place.
    let mut parts = vec![placed(
        [1.0 + 2.0 * bites as f32, 0.0, 1.0],
        [15.0, 8.0, 15.0],
        |face| images[face.index()].clone(),
        Material::plain(Opacity::Opaque),
    )];
    if let Some(colour) = name.strip_suffix("_cake").filter(|_| name != "cake") {
        let lit = bool_property(state, "lit");
        let mut wax = candle(colour, lit, [8.0, 8.0, 8.0], 6.0);
        // Only the candle gives light, not the cake under it.
        let level = f32::from(crate::light::light_level(state));
        for part in &mut wax {
            part.material.emission = level;
        }
        parts.extend(wax);
    }
    Some(parts_model(parts))
}

/// The lower half is a pod with the plant of its growth above it; the upper half is plant only.
fn pitcher_crop(entry: &ResolvedBlock, state: &BlockState) -> Option<Model> {
    let growth = int_property(state, "growth", 0).clamp(0, 4) as usize;
    if bool_property(state, "upper_block_bit") {
        // The plant reaches the upper cell from growth 3 on.
        return match growth.checked_sub(3) {
            Some(stage) => Some(parts_model(
                planes(slot_image(entry, Face::West, stage)?).collect(),
            )),
            None => Some(Model::air()),
        };
    }
    let images = Face::ALL.map(|face| {
        let slot = match face {
            Face::Up | Face::Down => face,
            _ => Face::North,
        };
        slot_image(entry, slot, 0)
    });
    if images.iter().any(Option::is_none) {
        return None;
    }
    let mut parts = vec![placed(
        [3.0, 0.0, 3.0],
        [13.0, 6.0, 13.0],
        |face| images[face.index()].clone(),
        Material::plain(Opacity::Opaque),
    )];
    if growth > 0 {
        parts.extend(planes(slot_image(entry, Face::South, growth - 1)?));
    }
    Some(parts_model(parts))
}

/// A small box with the face on the side of `minecraft:cardinal_direction`.
fn dried_ghast(entry: &ResolvedBlock, state: &BlockState) -> Option<Model> {
    let variant = int_property(state, "rehydration_level", 0).clamp(0, 3) as usize;
    // Built facing north. The entry's `south` image is the front and `north` the back; `west`
    // is the ghast's own right, which is east when it looks north.
    let images = Face::ALL.map(|face| {
        let slot = match face {
            Face::North => Face::South,
            Face::South => Face::North,
            Face::East => Face::West,
            Face::West => Face::East,
            _ => face,
        };
        slot_image(entry, slot, variant)
    });
    if images.iter().any(Option::is_none) {
        return None;
    }
    let mut parts = vec![floor_box([3.0, 3.0], [13.0, 10.0, 13.0], |side| {
        Some((images[side.index()].clone()?, [0.0, 0.0, 10.0, 10.0]))
    })];
    parts.extend(tentacles(variant));
    facing_model(parts, state)
}

/// The six flat legs of a dried ghast that looks north: two behind it and two on each side. Their
/// image is 32 texels wide and holds the unwraps of boxes 2 x 1 x 3 at the left, one every 4 rows,
/// and of boxes 3 x 1 x 2 beside them, one every 3 rows.
fn tentacles(variant: usize) -> Vec<Part> {
    let image = format!(
        "textures/blocks/dried_ghast_state_{}_tentacles",
        variant + 1
    );
    // A part of the image in texels as `uv`.
    let half = |r: [f32; 4]| r.map(|v| v / 2.0);
    let leg = |min: [f32; 2], max: [f32; 2], rects: [[f32; 4]; 6]| {
        let mut part = floor_box(min, [max[0], 1.0, max[1]], |side| {
            Some((image.clone(), half(rects[side.index()])))
        });
        part.material.opacity = Opacity::Opaque;
        part
    };
    let back = |x: f32, v: f32| {
        let rects = Face::ALL.map(|side| match side {
            Face::Up => [3.0, v, 5.0, v + 3.0],
            Face::Down => [5.0, v, 7.0, v + 3.0],
            Face::West => [0.0, v + 3.0, 3.0, v + 4.0],
            Face::North => [3.0, v + 3.0, 5.0, v + 4.0],
            Face::East => [5.0, v + 3.0, 8.0, v + 4.0],
            Face::South => [8.0, v + 3.0, 10.0, v + 4.0],
        });
        leg([x, 13.0], [x + 2.0, 16.0], rects)
    };
    let beside = |x: f32, z: f32, v: f32| {
        let rects = Face::ALL.map(|side| match side {
            Face::Up => [12.0, v, 15.0, v + 2.0],
            Face::Down => [15.0, v, 18.0, v + 2.0],
            Face::West => [10.0, v + 2.0, 12.0, v + 3.0],
            Face::North => [12.0, v + 2.0, 15.0, v + 3.0],
            Face::East => [15.0, v + 2.0, 17.0, v + 3.0],
            Face::South => [17.0, v + 2.0, 20.0, v + 3.0],
        });
        leg([x, z], [x + 3.0, z + 2.0], rects)
    };
    vec![
        back(5.0, 0.0),
        back(9.0, 4.0),
        beside(13.0, 5.0, 0.0),
        beside(13.0, 9.0, 3.0),
        beside(0.0, 5.0, 6.0),
        beside(0.0, 9.0, 9.0),
    ]
}

#[cfg(test)]
mod tests {
    use blocks::Shape;
    use world::PropValue;

    use super::super::test_support::{bounds, image_of, resolve, resolve_variants, state};
    use super::*;

    fn built(name: &str, properties: &[(&str, PropValue)]) -> Model {
        let state = state(name, properties);
        let four = |n: &str| resolve_variants(n, 4);
        let model = model(&four, name, &state).unwrap();
        for part in &model.parts {
            let (min, max) = bounds(part);
            assert!(min.iter().all(|v| *v >= 0.0), "{name} {min:?}");
            assert!(max.iter().all(|v| *v <= 16.0), "{name} {max:?}");
            for face in part.model_faces() {
                let uv = face.uv;
                assert!(uv.iter().all(|v| (0.0..=16.0).contains(v)), "{name} {uv:?}");
            }
        }
        model
    }

    fn uv(part: &Part, side: Face) -> [f32; 4] {
        let Shape::Box { faces, .. } = &part.shape else {
            panic!("a box");
        };
        faces[side.index()].as_ref().unwrap().uv
    }

    fn text(s: &str) -> PropValue {
        PropValue::Str(s.to_string())
    }

    #[test]
    fn unseen_blocks_have_no_parts() {
        for name in [
            "barrier",
            "structure_void",
            "light_block",
            "light_block_0",
            "light_block_15",
            "invisible_bedrock",
            "moving_block",
        ] {
            assert!(handles(name), "{name}");
            let model = model(&resolve, name, &state(name, &[])).unwrap();
            assert!(model.parts.is_empty() && !model.fallback, "{name}");
        }
        assert!(!handles("light_blue_candle"));
    }

    #[test]
    fn an_azalea_has_a_top_four_sides_an_underside_and_a_plant() {
        let model = built("azalea", &[]);
        assert_eq!(model.parts.len(), 8);
        assert_eq!(bounds(&model.parts[0]).0[1], 16.0);
        assert_eq!(bounds(&model.parts[5]).0[1], 5.0);
        assert_eq!(image_of(&model.parts[0], Face::Up), "azalea_up_0");
        assert_eq!(image_of(&model.parts[1], Face::Up), "azalea_north_0");
        assert_eq!(image_of(&model.parts[7], Face::Up), "azalea_east_0");
    }

    #[test]
    fn frog_spawn_lies_low() {
        let model = built("frog_spawn", &[]);
        assert_eq!(model.parts.len(), 1);
        assert_eq!(
            bounds(&model.parts[0]),
            ([0.0, 1.5, 0.0], [16.0, 1.5, 16.0])
        );
    }

    #[test]
    fn turtle_eggs_follow_the_count_and_the_cracks() {
        for (i, count) in ["one_egg", "two_egg", "three_egg", "four_egg"]
            .into_iter()
            .enumerate()
        {
            let model = built("turtle_egg", &[("turtle_egg_count", text(count))]);
            assert_eq!(model.parts.len(), i + 1);
        }
        let model = built("turtle_egg", &[("cracked_state", text("max_cracked"))]);
        assert_eq!(image_of(&model.parts[0], Face::Up), "turtle_egg_up_2");
        assert_eq!(uv(&model.parts[0], Face::North), [1.0, 4.0, 5.0, 11.0]);
    }

    #[test]
    fn a_sniffer_egg_uses_the_painted_part_of_each_side() {
        let model = built("sniffer_egg", &[("cracked_state", text("cracked"))]);
        let part = &model.parts[0];
        assert_eq!(bounds(part), ([1.0, 0.0, 2.0], [15.0, 16.0, 14.0]));
        assert_eq!(uv(part, Face::North), [0.0, 0.0, 14.0, 16.0]);
        assert_eq!(uv(part, Face::East), [0.0, 0.0, 12.0, 16.0]);
        assert_eq!(image_of(part, Face::West), "sniffer_egg_west_1");
    }

    #[test]
    fn bites_move_the_west_side_and_show_the_cut() {
        for n in 0..7 {
            let model = built("cake", &[("bite_counter", PropValue::Int(n))]);
            let part = &model.parts[0];
            let west = 1.0 + 2.0 * n as f32;
            assert_eq!(bounds(part), ([west, 0.0, 1.0], [15.0, 8.0, 15.0]));
            let cut = usize::from(n > 0);
            assert_eq!(image_of(part, Face::West), format!("cake_west_{cut}"));
            assert_eq!(uv(part, Face::South), [west, 8.0, 15.0, 16.0]);
        }
    }

    #[test]
    fn a_candle_cake_carries_its_candle() {
        for (name, lit, image) in [
            ("candle_cake", false, "textures/blocks/candles/candle"),
            (
                "red_candle_cake",
                true,
                "textures/blocks/candles/red_candle_lit",
            ),
        ] {
            let model = built(name, &[("lit", PropValue::Bool(lit))]);
            // The cake, the body of the candle and the two planes of the wick.
            assert_eq!(model.parts.len(), 4);
            assert_eq!(bounds(&model.parts[1]), ([7.0, 8.0, 7.0], [9.0, 14.0, 9.0]));
            assert_eq!(image_of(&model.parts[1], Face::North), image);
            let level = if lit { 3.0 } else { 0.0 };
            assert_eq!(model.parts[0].material.emission, 0.0);
            for part in &model.parts[1..] {
                assert_eq!(part.material.emission, level);
            }
            assert_eq!(bounds(&model.parts[2]).1[1], 15.0);
        }
    }

    #[test]
    fn a_pitcher_crop_grows_from_its_pod_into_the_upper_half() {
        let at = |growth, upper| {
            built(
                "pitcher_crop",
                &[
                    ("growth", PropValue::Int(growth)),
                    ("upper_block_bit", PropValue::Bool(upper)),
                ],
            )
        };
        assert_eq!(at(0, false).parts.len(), 1);
        let grown = at(2, false);
        assert_eq!(grown.parts.len(), 3);
        assert_eq!(image_of(&grown.parts[1], Face::Up), "pitcher_crop_south_1");
        assert_eq!(at(2, true).parts.len(), 0);
        let upper = at(4, true);
        assert_eq!(upper.parts.len(), 2);
        assert_eq!(image_of(&upper.parts[0], Face::Up), "pitcher_crop_west_1");
    }

    #[test]
    fn a_dried_ghast_looks_along_its_direction() {
        for (direction, front) in [
            ("north", Face::North),
            ("east", Face::East),
            ("south", Face::South),
            ("west", Face::West),
        ] {
            let model = built(
                "dried_ghast",
                &[
                    ("minecraft:cardinal_direction", text(direction)),
                    ("rehydration_level", PropValue::Int(3)),
                ],
            );
            let part = &model.parts[0];
            assert_eq!(bounds(part), ([3.0, 0.0, 3.0], [13.0, 10.0, 13.0]));
            assert_eq!(image_of(part, front), "dried_ghast_south_3");
            // Six legs on the ground, none in front.
            assert_eq!(model.parts.len(), 7);
            let (axis, edge) = match front {
                Face::North => (2, 0.0),
                Face::South => (2, 16.0),
                Face::West => (0, 0.0),
                _ => (0, 16.0),
            };
            for leg in &model.parts[1..] {
                let (min, max) = bounds(leg);
                assert_eq!((min[1], max[1]), (0.0, 1.0));
                assert!(min[axis] != edge && max[axis] != edge, "{direction}");
                assert_eq!(
                    image_of(leg, Face::Up),
                    "textures/blocks/dried_ghast_state_4_tentacles"
                );
            }
        }
    }
}
