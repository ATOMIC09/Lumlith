//! Our own table of the light the blocks give off.

use world::BlockState;

use crate::state::{is_true, number, property, short_name};

/// The light level, 0 to 15, of a state.
pub fn level(state: &BlockState) -> u8 {
    let name = short_name(state);
    let lit = |level: u8| if is_true(state, "lit") { level } else { 0 };
    match name {
        "lava"
        | "fire"
        | "glowstone"
        | "jack_o_lantern"
        | "lava_cauldron"
        | "end_portal"
        | "beacon"
        | "sea_lantern"
        | "end_gateway"
        | "conduit"
        | "lantern"
        | "shroomlight"
        | "ochre_froglight"
        | "verdant_froglight"
        | "pearlescent_froglight" => 15,
        "redstone_lamp" | "campfire" => lit(15),
        "torch" | "wall_torch" | "copper_torch" | "copper_wall_torch" | "end_rod" => 14,
        "cave_vines" | "cave_vines_plant" if is_true(state, "berries") => 14,
        "furnace" | "smoker" | "blast_furnace" => lit(13),
        "nether_portal" => 11,
        "soul_fire" | "soul_torch" | "soul_wall_torch" | "soul_lantern" | "crying_obsidian" => 10,
        "soul_campfire" => lit(10),
        "redstone_ore" | "deepslate_redstone_ore" => lit(9),
        "redstone_torch" | "redstone_wall_torch" => lit(7),
        "enchanting_table" | "ender_chest" => 7,
        "glow_lichen" => {
            let sides = ["up", "down", "north", "south", "east", "west"];
            if sides.iter().any(|side| is_true(state, side)) {
                7
            } else {
                0
            }
        }
        "sculk_catalyst" => 6,
        "amethyst_cluster" => 5,
        "large_amethyst_bud" | "ice_crystal" => 4,
        "magma_block" => 3,
        "medium_amethyst_bud" | "firefly_bush" => 2,
        "small_amethyst_bud"
        | "brewing_stand"
        | "brown_mushroom"
        | "dragon_egg"
        | "end_portal_frame"
        | "sculk_sensor"
        | "calibrated_sculk_sensor" => 1,
        "light" => number(state, "level").min(15) as u8,
        "respawn_anchor" => [0, 3, 7, 11, 15][number(state, "charges").min(4) as usize],
        // The world reader takes `waterlogged` out of the state, so a pickle counts as wet
        // unless the state says it is dry.
        "sea_pickle" => {
            if property(state, "waterlogged").is_some_and(|v| v == "false") {
                0
            } else {
                3 + 3 * number(state, "pickles").clamp(1, 4) as u8
            }
        }
        "trial_spawner" => match property(state, "trial_spawner_state").as_deref() {
            Some("waiting_for_players") => 4,
            Some("active" | "waiting_for_reward_ejection" | "ejecting_reward") => 8,
            _ => 0,
        },
        "vault" => match property(state, "vault_state").as_deref() {
            Some("inactive") => 6,
            _ => 12,
        },
        _ => by_ending(state, name),
    }
}

/// The levels of the blocks that come in many kinds.
fn by_ending(state: &BlockState, name: &str) -> u8 {
    if name.ends_with("copper_lantern") {
        15
    } else if name == "candle_cake" || name.ends_with("_candle_cake") {
        if is_true(state, "lit") { 3 } else { 0 }
    } else if name == "candle" || name.ends_with("_candle") {
        if is_true(state, "lit") {
            3 * number(state, "candles").clamp(1, 4) as u8
        } else {
            0
        }
    } else if name.ends_with("copper_bulb") && is_true(state, "lit") {
        match name.trim_start_matches("waxed_") {
            "copper_bulb" => 15,
            "exposed_copper_bulb" => 12,
            "weathered_copper_bulb" => 8,
            "oxidized_copper_bulb" => 4,
            _ => 0,
        }
    } else {
        0
    }
}
