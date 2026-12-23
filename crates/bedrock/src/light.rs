//! The light levels of Bedrock blocks: which states give light, and how much (0 to 15).
//!
//! Our own table of the game's levels. A model builder sets the emission of the parts of a state
//! that has a level; a block whose model is still the fallback gets none.

use world::{BlockState, PropValue};

fn bool_of(state: &BlockState, key: &str) -> bool {
    state
        .properties
        .iter()
        .any(|(k, v)| k == key && *v == PropValue::Bool(true))
}

fn str_of<'a>(state: &'a BlockState, key: &str) -> Option<&'a str> {
    state.properties.iter().find_map(|(k, v)| match v {
        PropValue::Str(s) if k == key => Some(s.as_str()),
        _ => None,
    })
}

fn int_of(state: &BlockState, key: &str) -> Option<i32> {
    state.properties.iter().find_map(|(k, v)| match v {
        PropValue::Int(n) if k == key => Some(*n),
        _ => None,
    })
}

/// The light level (0 to 15) a block state gives off; 0 when it gives none.
pub fn light_level(state: &BlockState) -> u8 {
    let name = state.name.strip_prefix("minecraft:").unwrap_or(&state.name);
    // Copper bulbs give light only while lit; waxed ones too.
    let bulb = name.strip_prefix("waxed_").unwrap_or(name);
    match bulb {
        "copper_bulb"
        | "exposed_copper_bulb"
        | "weathered_copper_bulb"
        | "oxidized_copper_bulb" => {
            return if bool_of(state, "lit") {
                match bulb {
                    "copper_bulb" => 15,
                    "exposed_copper_bulb" => 12,
                    "weathered_copper_bulb" => 8,
                    _ => 4,
                }
            } else {
                0
            };
        }
        _ => {}
    }
    // The one candle on a cake.
    if name.ends_with("candle_cake") {
        return if bool_of(state, "lit") { 3 } else { 0 };
    }
    if name.ends_with("candle") {
        // One to four candles in a cell, 3 each.
        let candles = int_of(state, "candles").unwrap_or(0).clamp(0, 3) as u8 + 1;
        return if bool_of(state, "lit") {
            3 * candles
        } else {
            0
        };
    }
    if name.starts_with("cave_vines") {
        return if name.contains("with_berries") { 14 } else { 0 };
    }
    if name.ends_with("copper_lantern") {
        return 15;
    }
    if name == "cauldron" {
        return crate::models::cauldron_light(state);
    }
    match name {
        "glowstone"
        | "sea_lantern"
        | "shroomlight"
        | "ochre_froglight"
        | "verdant_froglight"
        | "pearlescent_froglight"
        | "lit_pumpkin"
        | "lit_redstone_lamp"
        | "lantern"
        | "beacon"
        | "conduit"
        | "end_gateway"
        | "end_portal"
        | "fire"
        | "lava"
        | "flowing_lava" => 15,
        "campfire" => {
            if bool_of(state, "extinguished") {
                0
            } else {
                15
            }
        }
        "torch" | "end_rod" => 14,
        "lit_furnace" | "lit_blast_furnace" | "lit_smoker" => 13,
        "portal" => 11,
        "soul_torch" | "soul_lantern" | "soul_fire" | "crying_obsidian" => 10,
        "soul_campfire" => {
            if bool_of(state, "extinguished") {
                0
            } else {
                10
            }
        }
        "lit_redstone_ore" | "lit_deepslate_redstone_ore" => 9,
        "redstone_torch" | "enchanting_table" | "ender_chest" | "glow_lichen" => 7,
        "sculk_catalyst" => 6,
        "amethyst_cluster" => 5,
        "large_amethyst_bud" => 4,
        "medium_amethyst_bud" => 2,
        "small_amethyst_bud" => 1,
        "sea_pickle" => {
            if bool_of(state, "dead_bit") {
                0
            } else {
                (6 + 3 * int_of(state, "cluster_count").unwrap_or(0).clamp(0, 3)) as u8
            }
        }
        // A trial spawner glows while it waits for players, and more while it is at work.
        "trial_spawner" => match int_of(state, "trial_spawner_state") {
            Some(1) => 4,
            Some(2..=4) => 8,
            _ => 0,
        },
        // A vault glows faintly, and more while it is open for a player.
        "vault" => {
            if str_of(state, "vault_state").is_none_or(|s| s == "inactive") {
                6
            } else {
                12
            }
        }
        "magma" => 3,
        "brown_mushroom"
        | "sculk_sensor"
        | "calibrated_sculk_sensor"
        | "dragon_egg"
        | "end_portal_frame"
        | "brewing_stand" => 1,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(name: &str, props: Vec<(&str, PropValue)>) -> BlockState {
        BlockState {
            name: name.to_string(),
            properties: props.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        }
    }

    #[test]
    fn levels_follow_the_table() {
        assert_eq!(light_level(&st("minecraft:glowstone", vec![])), 15);
        assert_eq!(light_level(&st("torch", vec![])), 14);
        assert_eq!(light_level(&st("unlit_redstone_torch", vec![])), 0);
        assert_eq!(light_level(&st("redstone_torch", vec![])), 7);
        assert_eq!(light_level(&st("stone", vec![])), 0);
        let lit = |name| st(name, vec![("lit", PropValue::Bool(true))]);
        assert_eq!(light_level(&lit("copper_bulb")), 15);
        assert_eq!(light_level(&lit("waxed_exposed_copper_bulb")), 12);
        assert_eq!(light_level(&lit("weathered_copper_bulb")), 8);
        assert_eq!(light_level(&lit("oxidized_copper_bulb")), 4);
        assert_eq!(light_level(&st("copper_bulb", vec![])), 0);
        let candles = |n| {
            st(
                "white_candle",
                vec![
                    ("candles", PropValue::Int(n)),
                    ("lit", PropValue::Bool(true)),
                ],
            )
        };
        assert_eq!(light_level(&candles(0)), 3);
        assert_eq!(light_level(&candles(3)), 12);
        assert_eq!(light_level(&lit("red_candle_cake")), 3);
        assert_eq!(light_level(&st("candle_cake", vec![])), 0);
        assert_eq!(light_level(&st("waxed_copper_lantern", vec![])), 15);
        let camp = |out| st("campfire", vec![("extinguished", PropValue::Bool(out))]);
        assert_eq!(light_level(&camp(false)), 15);
        assert_eq!(light_level(&camp(true)), 0);
        let pickle = |dead, n| {
            st(
                "sea_pickle",
                vec![
                    ("cluster_count", PropValue::Int(n)),
                    ("dead_bit", PropValue::Bool(dead)),
                ],
            )
        };
        assert_eq!(light_level(&pickle(false, 2)), 12);
        assert_eq!(light_level(&pickle(true, 2)), 0);
        assert_eq!(light_level(&st("cave_vines_body_with_berries", vec![])), 14);
        assert_eq!(light_level(&st("cave_vines", vec![])), 0);
        let trial = |n| {
            st(
                "trial_spawner",
                vec![("trial_spawner_state", PropValue::Int(n))],
            )
        };
        assert_eq!([0, 1, 2, 5].map(|n| light_level(&trial(n))), [0, 4, 8, 0]);
        assert_eq!(light_level(&st("calibrated_sculk_sensor", vec![])), 1);
    }
}
