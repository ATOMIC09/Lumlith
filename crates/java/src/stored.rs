//! A stored block state or item name, of any version, as today's.

use world::{BlockState, PropValue};

use crate::defaults;
use crate::nbt::Tag;

/// Before this data version (1.13 to 1.13.2) `stone_slab` is today's `smooth_stone_slab`.
const STONE_SLAB_FROM: i32 = 1802;
/// Before this data version (1.16) a wire without a connection along one axis did not reach
/// out along the other.
const WIRE_SIDES_FROM: i32 = 2529;

/// Blocks that always stand in water.
const ALWAYS_WET: [&str; 5] = [
    "minecraft:seagrass",
    "minecraft:tall_seagrass",
    "minecraft:kelp",
    "minecraft:kelp_plant",
    "minecraft:bubble_column",
];

type Properties = Vec<(String, String)>;

/// Today's name of a block of this data version.
fn block_name(name: &str, version: i32) -> &str {
    match name {
        "minecraft:grass" => "minecraft:short_grass",
        "minecraft:grass_path" => "minecraft:dirt_path",
        "minecraft:chain" => "minecraft:iron_chain",
        "minecraft:sign" => "minecraft:oak_sign",
        "minecraft:wall_sign" => "minecraft:oak_wall_sign",
        "minecraft:stone_slab" if version < STONE_SLAB_FROM => "minecraft:smooth_stone_slab",
        "minecraft:cave_air" | "minecraft:void_air" => "minecraft:air",
        other => other,
    }
}

/// Today's name of an item of this data version, with or without the namespace.
pub(crate) fn item_name(name: &str, version: i32) -> &str {
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    match short {
        "cactus_green" => "green_dye",
        "dandelion_yellow" => "yellow_dye",
        "rose_red" => "red_dye",
        "scute" => "turtle_scute",
        "pottery_shard_archer" => "archer_pottery_sherd",
        "pottery_shard_arms_up" => "arms_up_pottery_sherd",
        "pottery_shard_prize" => "prize_pottery_sherd",
        "pottery_shard_skull" => "skull_pottery_sherd",
        "zombie_pigman_spawn_egg" => "zombified_piglin_spawn_egg",
        // The other renames are those of the blocks of the same names.
        "grass" => "short_grass",
        "grass_path" => "dirt_path",
        "chain" => "iron_chain",
        "sign" => "oak_sign",
        "stone_slab" if version < STONE_SLAB_FROM => "smooth_stone_slab",
        other => other,
    }
}

fn get<'a>(properties: &'a Properties, key: &str) -> Option<&'a str> {
    let found = properties.iter().find(|(k, _)| k == key);
    found.map(|(_, v)| v.as_str())
}

/// Turns values that are no longer written into today's, and the name with them.
fn modern<'a>(name: &'a str, properties: &mut Properties, version: i32) -> &'a str {
    const SIDES: [&str; 4] = ["north", "east", "south", "west"];
    let Some(short) = name.strip_prefix("minecraft:") else {
        return name;
    };
    match short {
        _ if short.ends_with("_wall") => {
            for (key, value) in properties.iter_mut() {
                if SIDES.contains(&key.as_str()) {
                    match value.as_str() {
                        "true" => "low".clone_into(value),
                        "false" => "none".clone_into(value),
                        _ => {}
                    }
                }
            }
        }
        "cauldron" => {
            let level = get(properties, "level").map(str::to_owned);
            match level.as_deref() {
                Some("0") => properties.retain(|(k, _)| k != "level"),
                Some("1" | "2" | "3") => return "minecraft:water_cauldron",
                _ => {}
            }
        }
        "jigsaw" => {
            let orientation = get(properties, "facing").and_then(|facing| {
                Some(match facing {
                    "down" => "down_south",
                    "up" => "up_north",
                    "north" => "north_up",
                    "south" => "south_up",
                    "west" => "west_up",
                    "east" => "east_up",
                    _ => return None,
                })
            });
            if let Some(orientation) = orientation {
                properties.retain(|(k, _)| k != "facing");
                properties.push(("orientation".to_owned(), orientation.to_owned()));
            }
        }
        "creaking_heart" => {
            if let Some(active) = get(properties, "active") {
                let state = if active == "true" {
                    "awake"
                } else {
                    "uprooted"
                };
                properties.retain(|(k, _)| k != "active");
                properties.push(("creaking_heart_state".to_owned(), state.to_owned()));
            }
        }
        "redstone_wire" if version < WIRE_SIDES_FROM => {
            let none = |key| get(properties, key).is_none_or(|v| v == "none");
            // Both judged on the old values.
            let across = none("north") && none("south");
            let along = none("east") && none("west");
            for (key, value) in properties.iter_mut() {
                let turned = match key.as_str() {
                    "east" | "west" => across,
                    "north" | "south" => along,
                    _ => false,
                };
                if turned && value == "none" {
                    "side".clone_into(value);
                }
            }
        }
        _ => {}
    }
    name
}

/// A palette entry as a state of today, and whether water stands in its cell; `None` when it is
/// damaged.
///
/// An entry is a name alone (the block's default state), `{id, properties}`, or up to 26.2
/// `{Name, Properties}`.
pub(crate) fn state(entry: &Tag, version: i32) -> Option<(BlockState, bool)> {
    let (name, stored) = match (entry.as_str(), entry.get("id")) {
        (Some(name), _) => (name, None),
        (None, Some(id)) => (id.as_str()?, entry.get("properties")),
        (None, None) => (entry.get("Name")?.as_str()?, entry.get("Properties")),
    };
    let mut properties = Vec::new();
    if let Some(stored) = stored {
        for (key, value) in stored.as_compound()? {
            properties.push((key.clone(), value.as_str()?.to_owned()));
        }
    }
    let name = block_name(name, version);
    let name = modern(name, &mut properties, version);
    // What is not stored has the block's default.
    if let Some(short) = name.strip_prefix("minecraft:") {
        for key in defaults::properties(short) {
            if get(&properties, key).is_none() {
                let value = defaults::value(short, key);
                properties.push((key.to_owned(), value.to_owned()));
            }
        }
    }
    // Water is the cell's, not the state's. The sea pickle alone looks and shines otherwise
    // when it is dry, so a dry one keeps the property.
    let mut wet = ALWAYS_WET.contains(&name);
    wet |= get(&properties, "waterlogged") == Some("true");
    let dry_pickle =
        name == "minecraft:sea_pickle" && get(&properties, "waterlogged") == Some("false");
    let properties = properties
        .into_iter()
        .filter(|(key, _)| key != "waterlogged" || dry_pickle)
        .map(|(key, value)| (key, PropValue::Str(value)))
        .collect();
    Some((BlockState::new(name, properties), wet))
}

#[cfg(test)]
#[path = "stored_tests.rs"]
mod tests;
