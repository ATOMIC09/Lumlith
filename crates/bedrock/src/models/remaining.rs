//! Which of the small special modules builds a name.

use blocks::Model;
use world::BlockState;

use super::{bell, heads, portals, relics, shulker, vessels, workshop};
use crate::blockdata::{ResolvedBlock, TextureError};

/// True for the names [`model`] builds.
pub(super) fn handles(name: &str) -> bool {
    matches!(
        name,
        "composter"
            | "cauldron"
            | "brewing_stand"
            | "lectern"
            | "bell"
            | "anvil"
            | "chipped_anvil"
            | "damaged_anvil"
            | "grindstone"
            | "enchanting_table"
            | "heavy_core"
            | "dragon_egg"
            | "conduit"
            | "portal"
            | "end_portal"
            | "end_gateway"
    ) || name.ends_with("lightning_rod")
        || name.ends_with("shulker_box")
        || heads::handles(name)
}

/// The model of a state of one of the names of [`handles`].
pub(super) fn model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    Some(match name {
        "composter" => vessels::composter(state),
        "cauldron" => return vessels::cauldron(resolve, state),
        "brewing_stand" => vessels::brewing_stand(state),
        "lectern" => return workshop::lectern(state),
        "bell" => bell::model(state),
        "anvil" | "chipped_anvil" | "damaged_anvil" => return workshop::anvil(name, state),
        "grindstone" => return workshop::grindstone(state),
        "enchanting_table" => workshop::enchanting_table(),
        "heavy_core" => relics::heavy_core(),
        "dragon_egg" => relics::dragon_egg(),
        "conduit" => relics::conduit(),
        "portal" => portals::nether(state),
        "end_portal" => portals::end(),
        "end_gateway" => portals::gateway(),
        _ if name.ends_with("lightning_rod") => {
            return workshop::lightning_rod(resolve, name, state);
        }
        _ if name.ends_with("shulker_box") => shulker::model(name),
        // Without its block entity the old name shows a skeleton's head.
        _ => heads::model(
            heads::named(name).unwrap_or(heads::Kind::Skeleton),
            state,
            heads::UNSTORED_TURN,
        ),
    })
}

#[cfg(test)]
mod tests {
    use blocks::{Face, Medium, Part, Shape};
    use world::PropValue;

    use super::super::build_with;
    use super::super::test_support::{bounds, image_of, resolve, state};
    use super::*;

    fn text(s: &str) -> PropValue {
        PropValue::Str(s.to_string())
    }

    /// The model of a state, real and inside its cell, with image parts inside their images.
    fn built(name: &str, properties: &[(&str, PropValue)]) -> Model {
        let built = build_with(&resolve, &state(name, properties));
        assert!(
            !built.model.fallback && !built.error,
            "{name} {properties:?}"
        );
        for part in &built.model.parts {
            let (min, max) = bounds(part);
            assert!(
                min.iter().all(|v| *v >= -0.01) && max.iter().all(|v| *v <= 16.01),
                "{name} {properties:?} {min:?} {max:?}"
            );
            for face in part.model_faces() {
                assert!(
                    face.uv.iter().all(|v| (0.0..=16.0).contains(v)),
                    "{name} {:?}",
                    face.uv
                );
            }
        }
        built.model
    }

    /// The lowest and highest corner of all parts.
    fn span(parts: &[Part]) -> ([f32; 3], [f32; 3]) {
        parts
            .iter()
            .map(bounds)
            .fold(([f32::MAX; 3], [f32::MIN; 3]), |(lo, hi), (min, max)| {
                (
                    std::array::from_fn(|a| lo[a].min(min[a])),
                    std::array::from_fn(|a| hi[a].max(max[a])),
                )
            })
    }

    #[test]
    fn every_state_is_a_real_model_inside_its_cell() {
        let int = PropValue::Int;
        for level in 0..=8 {
            built("composter", &[("composter_fill_level", int(level))]);
        }
        for liquid in ["water", "lava", "powder_snow"] {
            for level in 0..=6 {
                let properties = [
                    ("cauldron_liquid", text(liquid)),
                    ("fill_level", int(level)),
                ];
                built("cauldron", &properties);
            }
        }
        for side in ["north", "south", "east", "west"] {
            let properties = [("minecraft:cardinal_direction", text(side))];
            for name in ["lectern", "anvil", "chipped_anvil", "damaged_anvil"] {
                built(name, &properties);
            }
        }
        for attachment in ["standing", "hanging", "side", "multiple"] {
            for direction in 0..4 {
                let properties = [
                    ("attachment", text(attachment)),
                    ("direction", int(direction)),
                ];
                built("bell", &properties);
                built("grindstone", &properties);
            }
        }
        for bits in 0..8 {
            let slot = |i| PropValue::Bool(bits & (1 << i) != 0);
            built(
                "brewing_stand",
                &[
                    ("brewing_stand_slot_a_bit", slot(0)),
                    ("brewing_stand_slot_b_bit", slot(1)),
                    ("brewing_stand_slot_c_bit", slot(2)),
                ],
            );
        }
        for facing in 0..6 {
            let properties = [("facing_direction", int(facing))];
            for name in [
                "lightning_rod",
                "waxed_oxidized_lightning_rod",
                "skull",
                "skeleton_skull",
                "wither_skeleton_skull",
                "zombie_head",
                "creeper_head",
                "player_head",
                "piglin_head",
                "dragon_head",
            ] {
                built(name, &properties);
            }
        }
        for name in [
            "enchanting_table",
            "heavy_core",
            "dragon_egg",
            "conduit",
            "end_portal",
            "end_gateway",
            "undyed_shulker_box",
            "light_gray_shulker_box",
            "red_shulker_box",
        ] {
            built(name, &[]);
        }
        for axis in ["x", "z", "unknown"] {
            built("portal", &[("portal_axis", text(axis))]);
        }
    }

    #[test]
    fn composters_and_cauldrons_fill_up() {
        let top = |m: &Model| bounds(m.parts.last().unwrap()).1[1];
        let composter = |level| {
            built(
                "composter",
                &[("composter_fill_level", PropValue::Int(level))],
            )
        };
        assert_eq!(composter(0).parts.len(), 5);
        assert_eq!(top(&composter(1)), 3.0);
        assert_eq!(top(&composter(7)), 15.0);
        let ready = composter(8);
        assert_eq!(top(&ready), 15.0);
        assert!(image_of(ready.parts.last().unwrap(), Face::Up).ends_with("compost_ready"));

        let cauldron = |liquid: &str, level| {
            let properties = [
                ("cauldron_liquid", text(liquid)),
                ("fill_level", PropValue::Int(level)),
            ];
            built("cauldron", &properties)
        };
        let empty = cauldron("lava", 0);
        assert!(empty.parts.iter().all(|p| p.material.emission == 0.0));
        assert_eq!(top(&cauldron("water", 6)), 15.0);
        assert_eq!(top(&cauldron("water", 3)), 9.5);
        let water = cauldron("water", 6).parts.pop().unwrap();
        assert_eq!(water.material.medium, Medium::Water);
        let lava = cauldron("lava", 6);
        // Only the lava shines, not the iron.
        let shining: Vec<_> = lava
            .parts
            .iter()
            .filter(|p| p.material.emission > 0.0)
            .collect();
        assert_eq!(shining.len(), 1);
        assert_eq!(shining[0].material.medium, Medium::Lava);
        let light = |liquid: &str, level| {
            crate::light::light_level(&state(
                "cauldron",
                &[
                    ("cauldron_liquid", text(liquid)),
                    ("fill_level", PropValue::Int(level)),
                ],
            ))
        };
        assert_eq!(
            [light("lava", 1), light("lava", 0), light("water", 6)],
            [15, 0, 0]
        );
    }

    #[test]
    fn brewing_stand_arms_show_their_bottles() {
        let properties = [("brewing_stand_slot_a_bit", PropValue::Bool(true))];
        let model = built("brewing_stand", &properties);
        let arms: Vec<[f32; 4]> = model.parts[4..]
            .iter()
            .map(|p| p.model_faces().next().unwrap().uv)
            .collect();
        assert_eq!(arms[0], [0.0, 0.0, 8.0, 16.0]);
        assert_eq!(arms[1], [16.0, 0.0, 8.0, 16.0]);
    }

    #[test]
    fn rods_grindstones_and_bells_turn() {
        // Down, up, north, south, west, east: the head is at that end.
        for (facing, axis, at) in [
            (0, 1, 0.0),
            (1, 1, 16.0),
            (2, 2, 0.0),
            (3, 2, 16.0),
            (4, 0, 0.0),
            (5, 0, 16.0),
        ] {
            let properties = [("facing_direction", PropValue::Int(facing))];
            let model = built("lightning_rod", &properties);
            let (min, max) = bounds(&model.parts[1]);
            assert!(
                min[axis] == at || max[axis] == at,
                "{facing} {min:?} {max:?}"
            );
        }
        let grindstone = |attachment: &str, direction| {
            let properties = [
                ("attachment", text(attachment)),
                ("direction", PropValue::Int(direction)),
            ];
            built("grindstone", &properties)
        };
        assert_eq!(span(&grindstone("standing", 0).parts).0[1], 0.0);
        assert_eq!(span(&grindstone("hanging", 0).parts).1[1], 16.0);
        // Direction 1 looks west, so the legs reach the wall on the east.
        assert_eq!(span(&grindstone("side", 1).parts).1[0], 16.0);
        let side = built(
            "bell",
            &[
                ("attachment", text("side")),
                ("direction", PropValue::Int(1)),
            ],
        );
        assert_eq!(span(&side.parts[2..]).1[0], 16.0);
    }

    #[test]
    fn anvils_and_portals_follow_their_axis() {
        let head = |side: &str| {
            let properties = [("minecraft:cardinal_direction", text(side))];
            bounds(built("anvil", &properties).parts.last().unwrap())
        };
        assert_eq!(head("north"), ([3.0, 10.0, 0.0], [13.0, 16.0, 16.0]));
        assert_eq!(head("east"), ([0.0, 10.0, 3.0], [16.0, 16.0, 13.0]));
        for (axis, thin) in [("x", 2), ("z", 0)] {
            let model = built("portal", &[("portal_axis", text(axis))]);
            let (min, max) = bounds(&model.parts[0]);
            assert_eq!((min[thin], max[thin]), (6.0, 10.0));
            assert_eq!(model.parts[0].model_faces().count(), 2);
            assert_eq!(model.parts[0].material.emission, 11.0);
        }
    }

    #[test]
    fn heads_stand_or_hang_and_look_their_way() {
        let head =
            |name: &str, facing| built(name, &[("facing_direction", PropValue::Int(facing))]);
        let ground = head("creeper_head", 1);
        assert_eq!(
            bounds(&ground.parts[0]),
            ([4.0, 0.0, 4.0], [12.0, 8.0, 12.0])
        );
        // On a wall the head hangs against the side away from where it looks.
        let wall = head("creeper_head", 2);
        assert_eq!(
            bounds(&wall.parts[0]),
            ([4.0, 4.0, 8.0], [12.0, 12.0, 16.0])
        );
        let Shape::Box { faces, .. } = &wall.parts[0].shape else {
            panic!("a box");
        };
        // The face of the head is the front of the unwrap, on the north.
        assert_eq!(faces[Face::North.index()].as_ref().unwrap().uv[0], 2.0);
        assert!(image_of(&head("skull", 1).parts[0], Face::Up).ends_with("skeleton"));
    }

    #[test]
    fn a_shulker_box_fills_its_cell_in_its_colour() {
        let model = built("light_gray_shulker_box", &[]);
        assert_eq!(span(&model.parts), ([0.0; 3], [16.0; 3]));
        assert!(image_of(&model.parts[0], Face::Up).ends_with("shulker_silver"));
    }
}
