//! Sculk sensors, calibrated sculk sensors and sculk shriekers.
//!
//! A sensor is a half block with a tendril standing on each corner, turned so that it looks out
//! over that corner. The calibrated one has its own top, an amethyst crystal in the middle and its
//! input on the side away from its `minecraft:cardinal_direction`. A shrieker is a half block
//! with a low ring of cut-out sides and tips standing on it.

use blocks::{Face, Material, Model, ModelFace, Opacity, Part};
use world::BlockState;

use super::{facing_model, int_property, parts_model, placed, slot_image};
use crate::blockdata::{ResolvedBlock, TextureError};

const TENDRIL_INACTIVE: &str = "textures/blocks/sculk_sensor_tendril_inactive";
const TENDRIL_ACTIVE: &str = "textures/blocks/sculk_sensor_tendril_active";
const AMETHYST: &str = "textures/blocks/calibrated_sculk_sensor_amethyst";
const INNER_TOP: &str = "textures/blocks/sculk_shrieker_inner_top";
const CAN_SUMMON_TOP: &str = "textures/blocks/sculk_shrieker_can_summon_inner_top";

/// How far a tendril's middle stands from the two edges of its corner.
const TENDRIL_INSET: f32 = 3.0;

/// An upright cut-out quad 8 wide on the line through `middle` (x, z) along `along` (a unit
/// vector), from y 8 to 16, showing the region `uv` of `image`.
fn upright(image: &str, uv: [f32; 4], middle: [f32; 2], along: [f32; 2]) -> Part {
    let end = |k: f32| [middle[0] + along[0] * k, middle[1] + along[1] * k];
    let (a, b) = (end(-4.0), end(4.0));
    let mut face = ModelFace::new(image);
    face.uv = uv;
    let corners = [
        [a[0], 16.0, a[1]],
        [b[0], 16.0, b[1]],
        [b[0], 8.0, b[1]],
        [a[0], 8.0, a[1]],
    ];
    Part::quad(corners, face, Material::plain(Opacity::Cutout))
}

/// The four tendrils of a sensor; `phase` 1 is the active one.
fn tendrils(phase: i32) -> impl Iterator<Item = Part> {
    let image = if phase == 1 {
        TENDRIL_ACTIVE
    } else {
        TENDRIL_INACTIVE
    };
    let (near, far) = (TENDRIL_INSET, 16.0 - TENDRIL_INSET);
    let d = std::f32::consts::FRAC_1_SQRT_2;
    // Each runs across the diagonal of its corner.
    [
        ([near, near], [d, -d]),
        ([far, near], [d, d]),
        ([far, far], [-d, d]),
        ([near, far], [-d, -d]),
    ]
    .into_iter()
    .map(move |(middle, along)| upright(image, [4.0, 8.0, 12.0, 16.0], middle, along))
}

/// The half block under a sensor or a shrieker; `top` is the image of its upper face.
fn base(entry: &ResolvedBlock, top: &str) -> Option<Part> {
    let images: [Option<String>; 6] = Face::ALL.map(|face| {
        if face == Face::Up {
            Some(top.to_string())
        } else {
            slot_image(entry, face, 0)
        }
    });
    if images.iter().any(Option::is_none) {
        return None;
    }
    Some(placed(
        [0.0; 3],
        [16.0, 8.0, 16.0],
        |face| images[face.index()].clone(),
        Material::plain(Opacity::Opaque),
    ))
}

/// The model of a sculk sensor or a calibrated one.
pub(super) fn sensor(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let mut parts = vec![base(&entry, &slot_image(&entry, Face::Up, 0)?)?];
    parts.extend(tendrils(int_property(state, "sculk_sensor_phase", 0)));
    if name != "calibrated_sculk_sensor" {
        return Some(parts_model(parts));
    }
    // The crystal: two crossed planes. Its image is painted from row 4 down, 12 rows that are
    // squeezed into the 8 units above the base, since a part cannot leave its cell.
    let d = std::f32::consts::FRAC_1_SQRT_2;
    for along in [[d, d], [d, -d]] {
        parts.push(upright(AMETHYST, [4.0, 4.0, 12.0, 16.0], [8.0, 8.0], along));
    }
    facing_model(parts, state)
}

/// The model of a sculk shrieker; `can_summon` changes the image inside.
pub(super) fn shrieker(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let inner = if super::bool_property(state, "can_summon") {
        CAN_SUMMON_TOP
    } else {
        INNER_TOP
    };
    let mut parts = vec![base(&entry, inner)?];
    let cutout = Material::plain(Opacity::Cutout);
    // The sides are single planes, so that the far tips are seen from inside too.
    let side = slot_image(&entry, Face::North, 0)?;
    let (low, high) = (1.0, 15.0);
    for [a, b] in [
        [[high, low], [low, low]],
        [[low, low], [low, high]],
        [[low, high], [high, high]],
        [[high, high], [high, low]],
    ] {
        let mut face = ModelFace::new(&side);
        face.uv = [1.0, 1.0, 15.0, 8.0];
        let corners = [
            [a[0], 15.0, a[1]],
            [b[0], 15.0, b[1]],
            [b[0], 8.0, b[1]],
            [a[0], 8.0, a[1]],
        ];
        parts.push(Part::quad(corners, face, cutout));
    }
    let mut top = ModelFace::new(slot_image(&entry, Face::Up, 0)?);
    top.uv = [low, low, high, high];
    let corners = [
        [low, 15.0, low],
        [high, 15.0, low],
        [high, 15.0, high],
        [low, 15.0, high],
    ];
    parts.push(Part::quad(corners, top, cutout));
    Some(parts_model(parts))
}

#[cfg(test)]
mod tests {
    use world::PropValue;

    use super::super::test_support::{bounds, image_of, resolve, state};
    use super::*;

    fn built(name: &str, direction: &str, phase: i32) -> Model {
        let state = state(
            name,
            &[
                (
                    "minecraft:cardinal_direction",
                    PropValue::Str(direction.to_string()),
                ),
                ("sculk_sensor_phase", PropValue::Int(phase)),
            ],
        );
        sensor(&resolve, name, &state).unwrap()
    }

    #[test]
    fn a_sensor_is_a_half_block_with_four_tendrils() {
        for (phase, image) in [
            (0, TENDRIL_INACTIVE),
            (1, TENDRIL_ACTIVE),
            (2, TENDRIL_INACTIVE),
        ] {
            let model = built("sculk_sensor", "north", phase);
            assert_eq!(model.parts.len(), 5);
            assert_eq!(bounds(&model.parts[0]), ([0.0; 3], [16.0, 8.0, 16.0]));
            for part in &model.parts[1..] {
                assert_eq!(part.material.opacity, Opacity::Cutout);
                assert_eq!(image_of(part, Face::North), image);
                let (min, max) = bounds(part);
                assert_eq!((min[1], max[1]), (8.0, 16.0));
                assert!(min.iter().all(|v| *v >= 0.0), "{min:?}");
                assert!(max.iter().all(|v| *v <= 16.0), "{max:?}");
            }
        }
    }

    #[test]
    fn the_calibrated_input_faces_away_from_the_direction() {
        for (direction, input) in [
            ("north", Face::South),
            ("east", Face::West),
            ("south", Face::North),
            ("west", Face::East),
        ] {
            let model = built("calibrated_sculk_sensor", direction, 0);
            // The base, four tendrils and the two planes of the crystal.
            assert_eq!(model.parts.len(), 7);
            assert_eq!(
                image_of(&model.parts[0], input),
                "calibrated_sculk_sensor_south",
                "{direction}"
            );
            assert_eq!(image_of(&model.parts[6], Face::North), AMETHYST);
        }
    }

    #[test]
    fn a_shrieker_has_a_ring_and_its_inner_top() {
        for (can, inner) in [(false, INNER_TOP), (true, CAN_SUMMON_TOP)] {
            let state = state("sculk_shrieker", &[("can_summon", PropValue::Bool(can))]);
            let model = shrieker(&resolve, "sculk_shrieker", &state).unwrap();
            assert_eq!(model.parts.len(), 6);
            assert_eq!(image_of(&model.parts[0], Face::Up), inner);
            for part in &model.parts[1..] {
                let (min, max) = bounds(part);
                assert!(min[0] >= 1.0 && max[0] <= 15.0 && max[1] == 15.0);
            }
        }
    }
}
