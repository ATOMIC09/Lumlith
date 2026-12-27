//! The names players know, for blocks and biomes whose ids say something else.
//!
//! The tables are our own, typed as facts: the names the game shows, or the ones players use
//! where it shows none. The list with its reasons is `docs/names.md`. Every name that is not
//! here is made from the words of the id.

use world::{BlockState, PropValue};

use crate::biome_names::biome_name;

/// Block ids without `minecraft:` and their names, in id order.
const BLOCKS: &[(&str, &str)] = &[
    ("amethyst_block", "Block of amethyst"),
    ("azalea_leaves_flowered", "Flowering azalea leaves"),
    ("bamboo_block", "Block of bamboo"),
    ("brick_block", "Bricks"),
    ("candle_cake", "Cake with candle"),
    ("cave_vines_body_with_berries", "Cave vines"),
    ("cave_vines_head_with_berries", "Cave vines"),
    ("coal_block", "Block of coal"),
    ("copper_block", "Block of copper"),
    ("darkoak_standing_sign", "Dark oak sign"),
    ("darkoak_wall_sign", "Dark oak wall sign"),
    ("daylight_detector_inverted", "Daylight detector"),
    ("deadbush", "Dead bush"),
    ("deepslate_lapis_ore", "Deepslate lapis lazuli ore"),
    ("diamond_block", "Block of diamond"),
    ("dirt_with_roots", "Rooted dirt"),
    ("double_plant", "Tall plant"),
    ("emerald_block", "Block of emerald"),
    ("end_brick_stairs", "End stone brick stairs"),
    ("end_bricks", "End stone bricks"),
    ("fence_gate", "Oak fence gate"),
    ("flowing_lava", "Lava"),
    ("flowing_water", "Water"),
    ("frame", "Item frame"),
    ("frog_spawn", "Frogspawn"),
    ("glow_frame", "Glow item frame"),
    ("gold_block", "Block of gold"),
    ("golden_rail", "Powered rail"),
    ("grass", "Grass block"),
    ("grass_path", "Dirt path"),
    ("hardened_clay", "Terracotta"),
    ("hay_block", "Hay bale"),
    ("iron_block", "Block of iron"),
    ("jigsaw", "Jigsaw block"),
    ("lapis_block", "Block of lapis lazuli"),
    ("lapis_ore", "Lapis lazuli ore"),
    ("lit_blast_furnace", "Blast furnace"),
    ("lit_deepslate_redstone_ore", "Deepslate redstone ore"),
    ("lit_furnace", "Furnace"),
    ("lit_pumpkin", "Jack o'lantern"),
    ("lit_redstone_lamp", "Redstone lamp"),
    ("lit_redstone_ore", "Redstone ore"),
    ("lit_smoker", "Smoker"),
    ("magma", "Magma block"),
    ("melon_block", "Melon"),
    ("mob_spawner", "Monster spawner"),
    ("monster_egg", "Infested stone"),
    ("nether_brick", "Nether bricks"),
    ("netherite_block", "Block of netherite"),
    ("normal_stone_double_slab", "Stone double slab"),
    ("normal_stone_slab", "Stone slab"),
    ("normal_stone_stairs", "Stone stairs"),
    ("noteblock", "Note block"),
    ("piston_arm_collision", "Piston head"),
    ("portal", "Nether portal"),
    ("powered_comparator", "Comparator"),
    ("powered_repeater", "Repeater"),
    ("prismarine_bricks_stairs", "Prismarine brick stairs"),
    ("quartz_block", "Block of quartz"),
    ("quartz_ore", "Nether quartz ore"),
    ("raw_copper_block", "Block of raw copper"),
    ("raw_gold_block", "Block of raw gold"),
    ("raw_iron_block", "Block of raw iron"),
    ("red_nether_brick", "Red nether bricks"),
    ("redstone_block", "Block of redstone"),
    ("redstone_wire", "Redstone dust"),
    ("reeds", "Sugar cane"),
    ("resin_block", "Block of resin"),
    ("silver_glazed_terracotta", "Light gray glazed terracotta"),
    ("slime", "Slime block"),
    ("small_dripleaf_block", "Small dripleaf"),
    ("smooth_quartz", "Smooth quartz block"),
    ("snow", "Snow block"),
    ("snow_layer", "Snow"),
    ("stained_hardened_clay", "Terracotta"),
    ("standing_banner", "Banner"),
    ("standing_sign", "Oak sign"),
    ("sticky_piston_arm_collision", "Sticky piston head"),
    ("stone_stairs", "Cobblestone stairs"),
    ("stonebrick", "Stone bricks"),
    ("stonecutter_block", "Stonecutter"),
    ("stripped_bamboo_block", "Block of stripped bamboo"),
    ("tallgrass", "Short grass"),
    ("trapdoor", "Oak trapdoor"),
    ("trip_wire", "String"),
    ("undyed_shulker_box", "Shulker box"),
    ("unlit_redstone_torch", "Redstone torch"),
    ("unpowered_comparator", "Comparator"),
    ("unpowered_repeater", "Repeater"),
    ("vine", "Vines"),
    ("wall_sign", "Oak wall sign"),
    ("waterlily", "Lily pad"),
    ("waxed_copper", "Waxed block of copper"),
    ("web", "Cobweb"),
    ("wooden_button", "Oak button"),
    ("wooden_door", "Oak door"),
    ("wooden_pressure_plate", "Oak pressure plate"),
    ("yellow_flower", "Dandelion"),
];

/// An id that stands for several blocks: the property that holds the kind, and the names.
struct Kinds {
    id: &'static str,
    property: &'static str,
    /// Stored kinds and their names, in kind order.
    names: &'static [(&'static str, &'static str)],
}

/// The ids of old chunks that stand for several blocks, in id order.
const KINDS: &[Kinds] = &[
    Kinds {
        id: "dirt",
        property: "dirt_type",
        names: &[("coarse", "Coarse dirt")],
    },
    Kinds {
        id: "double_plant",
        property: "double_plant_type",
        names: &[
            ("fern", "Large fern"),
            ("grass", "Tall grass"),
            ("paeonia", "Peony"),
            ("rose", "Rose bush"),
            ("sunflower", "Sunflower"),
            ("syringa", "Lilac"),
        ],
    },
    Kinds {
        id: "prismarine",
        property: "prismarine_block_type",
        names: &[("bricks", "Prismarine bricks"), ("dark", "Dark prismarine")],
    },
    Kinds {
        id: "sand",
        property: "sand_type",
        names: &[("red", "Red sand")],
    },
    Kinds {
        id: "stone_block_slab",
        property: "stone_slab_type",
        names: &[
            ("brick", "Brick slab"),
            ("cobblestone", "Cobblestone slab"),
            ("nether_brick", "Nether brick slab"),
            ("quartz", "Quartz slab"),
            ("sandstone", "Sandstone slab"),
            ("smooth_stone", "Smooth stone slab"),
            ("stone_brick", "Stone brick slab"),
        ],
    },
    Kinds {
        id: "stone_block_slab4",
        property: "stone_slab_type_4",
        names: &[
            ("cut_red_sandstone", "Cut red sandstone slab"),
            ("cut_sandstone", "Cut sandstone slab"),
            ("mossy_stone_brick", "Mossy stone brick slab"),
            ("smooth_quartz", "Smooth quartz slab"),
            ("stone", "Stone slab"),
        ],
    },
    Kinds {
        id: "stonebrick",
        property: "stone_brick_type",
        names: &[
            ("chiseled", "Chiseled stone bricks"),
            ("cracked", "Cracked stone bricks"),
            ("default", "Stone bricks"),
            ("mossy", "Mossy stone bricks"),
            ("smooth", "Stone bricks"),
        ],
    },
    Kinds {
        id: "tallgrass",
        property: "tall_grass_type",
        names: &[
            ("default", "Short grass"),
            ("fern", "Fern"),
            ("snow", "Fern"),
            ("tall", "Short grass"),
        ],
    },
];

/// Internal biome names and the names players use, in order of the internal name.
const BIOMES: &[(&str, &str)] = &[
    ("birch_forest_hills_mutated", "Tall birch hills"),
    ("birch_forest_mutated", "Old growth birch forest"),
    ("cold_beach", "Snowy beach"),
    ("cold_taiga", "Snowy taiga"),
    ("cold_taiga_hills", "Snowy taiga hills"),
    ("cold_taiga_mutated", "Snowy taiga mountains"),
    ("desert_mutated", "Desert lakes"),
    ("extreme_hills", "Windswept hills"),
    ("extreme_hills_edge", "Mountain edge"),
    ("extreme_hills_mutated", "Windswept gravelly hills"),
    ("extreme_hills_plus_trees", "Windswept forest"),
    ("extreme_hills_plus_trees_mutated", "Gravelly mountains+"),
    ("forest_hills", "Wooded hills"),
    ("hell", "Nether wastes"),
    ("ice_mountains", "Snowy mountains"),
    ("ice_plains", "Snowy plains"),
    ("ice_plains_spikes", "Ice spikes"),
    ("jungle_edge", "Sparse jungle"),
    ("jungle_edge_mutated", "Modified jungle edge"),
    ("jungle_mutated", "Modified jungle"),
    ("legacy_frozen_ocean", "Frozen ocean"),
    ("mega_taiga", "Old growth pine taiga"),
    ("mega_taiga_hills", "Giant tree taiga hills"),
    ("mesa", "Badlands"),
    ("mesa_bryce", "Eroded badlands"),
    ("mesa_plateau", "Badlands plateau"),
    ("mesa_plateau_mutated", "Modified badlands plateau"),
    ("mesa_plateau_stone", "Wooded badlands"),
    (
        "mesa_plateau_stone_mutated",
        "Modified wooded badlands plateau",
    ),
    ("mushroom_island", "Mushroom fields"),
    ("mushroom_island_shore", "Mushroom field shore"),
    ("redwood_taiga_hills_mutated", "Giant spruce taiga hills"),
    ("redwood_taiga_mutated", "Old growth spruce taiga"),
    ("roofed_forest", "Dark forest"),
    ("roofed_forest_mutated", "Dark forest hills"),
    ("savanna_mutated", "Windswept savanna"),
    ("savanna_plateau_mutated", "Shattered savanna plateau"),
    ("soulsand_valley", "Soul sand valley"),
    ("stone_beach", "Stony shore"),
    ("swampland", "Swamp"),
    ("swampland_mutated", "Swamp hills"),
    ("taiga_mutated", "Taiga mountains"),
    ("the_end", "The End"),
];

/// The name of a block for people: of its stored kind, of its id, or the words of its id.
pub fn block(state: &BlockState) -> String {
    let id = state.name.strip_prefix("minecraft:").unwrap_or(&state.name);
    if let Some(kind) = crate::plant_moves::flower(state) {
        return words(kind);
    }
    if let Some(name) = of_kind(id, state).or_else(|| find(BLOCKS, id)) {
        return name.to_string();
    }
    // The groups below are the game's own, not those of another namespace.
    if !id.contains(':')
        && let Some(name) = of_group(id)
    {
        return name;
    }
    words(id)
}

/// The name of a numeric biome id for people, `None` for an id the table of ids does not have.
pub fn biome(id: i32) -> Option<String> {
    let internal = biome_name(id)?;
    Some(find(BIOMES, internal).map_or_else(|| words(internal), str::to_string))
}

/// The name a sorted table has for a key.
fn find(table: &[(&str, &'static str)], key: &str) -> Option<&'static str> {
    let at = table.binary_search_by_key(&key, |&(k, _)| k).ok()?;
    Some(table[at].1)
}

/// The name of the kind stored with a block, if its id has kinds and this one is known.
fn of_kind(id: &str, state: &BlockState) -> Option<&'static str> {
    let kinds = KINDS.iter().find(|k| k.id == id)?;
    let (_, value) = state.properties.iter().find(|p| p.0 == kinds.property)?;
    match value {
        PropValue::Str(kind) => find(kinds.names, kind),
        _ => None,
    }
}

/// The name of an id of a group whose members are all named in the same way.
fn of_group(id: &str) -> Option<String> {
    if let Some(wood) = id.strip_suffix("_standing_sign") {
        Some(format!("{} sign", words(wood)))
    } else if let Some(colour) = id.strip_suffix("_candle_cake") {
        Some(format!("Cake with {} candle", colour.replace('_', " ")))
    } else {
        let state = id.strip_suffix("double_cut_copper_slab")?;
        Some(words(&format!("{state}cut_copper_double_slab")))
    }
}

/// An id in words: "oak_planks" is "Oak planks".
fn words(id: &str) -> String {
    let words = id.replace('_', " ");
    let mut letters = words.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => words,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::biome_names::BIOME_NAMES;

    fn state(name: &str) -> BlockState {
        BlockState::new(format!("minecraft:{name}"), vec![])
    }

    fn with_kind(name: &str, property: &str, kind: &str) -> BlockState {
        let value = PropValue::Str(kind.into());
        BlockState::new(format!("minecraft:{name}"), vec![(property.into(), value)])
    }

    fn sorted<'a>(keys: impl IntoIterator<Item = &'a str>) -> bool {
        let keys: Vec<_> = keys.into_iter().collect();
        keys.windows(2).all(|w| w[0] < w[1])
    }

    #[test]
    fn the_tables_are_sorted_and_without_doubles() {
        assert!(sorted(BLOCKS.iter().map(|e| e.0)));
        assert!(sorted(BIOMES.iter().map(|e| e.0)));
        assert!(sorted(KINDS.iter().map(|k| k.id)));
        for kinds in KINDS {
            assert!(sorted(kinds.names.iter().map(|e| e.0)), "{}", kinds.id);
        }
    }

    #[test]
    fn no_row_says_what_the_words_of_its_id_say() {
        for &(id, name) in BLOCKS {
            assert_ne!(name, words(id));
            assert_ne!(Some(name), of_group(id).as_deref(), "{id}");
        }
        for &(internal, name) in BIOMES {
            assert_ne!(name, words(internal));
            assert!(BIOME_NAMES.iter().any(|e| e.1 == internal), "{internal}");
        }
        for kinds in KINDS {
            for &(_, name) in kinds.names {
                assert_ne!(name, words(kinds.id));
            }
        }
    }

    #[test]
    fn blocks_have_the_names_players_know() {
        for (id, name) in [
            ("web", "Cobweb"),
            ("trip_wire", "String"),
            ("snow", "Snow block"),
            ("snow_layer", "Snow"),
            ("lit_pumpkin", "Jack o'lantern"),
            ("standing_sign", "Oak sign"),
            ("cherry_standing_sign", "Cherry sign"),
            ("pale_oak_standing_sign", "Pale oak sign"),
            ("darkoak_standing_sign", "Dark oak sign"),
            ("candle_cake", "Cake with candle"),
            ("light_blue_candle_cake", "Cake with light blue candle"),
            ("double_cut_copper_slab", "Cut copper double slab"),
            (
                "waxed_exposed_double_cut_copper_slab",
                "Waxed exposed cut copper double slab",
            ),
            ("oak_planks", "Oak planks"),
            ("tripwire_hook", "Tripwire hook"),
        ] {
            assert_eq!(block(&state(id)), name, "{id}");
        }
        assert_eq!(block(&BlockState::new("stone", vec![])), "Stone");
        let other = BlockState::new("made:red_candle_cake", vec![]);
        assert_eq!(block(&other), "Made:red candle cake");
        assert_eq!(block(&BlockState::new("", vec![])), "");
    }

    #[test]
    fn the_stored_kind_names_an_old_block() {
        for (id, property, kind, name) in [
            ("tallgrass", "tall_grass_type", "fern", "Fern"),
            ("double_plant", "double_plant_type", "syringa", "Lilac"),
            (
                "stonebrick",
                "stone_brick_type",
                "mossy",
                "Mossy stone bricks",
            ),
            (
                "prismarine",
                "prismarine_block_type",
                "dark",
                "Dark prismarine",
            ),
            (
                "prismarine",
                "prismarine_block_type",
                "default",
                "Prismarine",
            ),
            ("sand", "sand_type", "red", "Red sand"),
            ("sand", "sand_type", "normal", "Sand"),
            (
                "stone_block_slab4",
                "stone_slab_type_4",
                "stone",
                "Stone slab",
            ),
            // Unknown kinds.
            ("tallgrass", "tall_grass_type", "new", "Short grass"),
            ("double_plant", "double_plant_type", "new", "Tall plant"),
            ("stonebrick", "stone_brick_type", "new", "Stone bricks"),
            (
                "stone_block_slab",
                "stone_slab_type",
                "new",
                "Stone block slab",
            ),
        ] {
            assert_eq!(block(&with_kind(id, property, kind)), name, "{id} {kind}");
        }
        // Missing kinds.
        assert_eq!(block(&state("tallgrass")), "Short grass");
        assert_eq!(block(&state("double_plant")), "Tall plant");
        assert_eq!(block(&state("stonebrick")), "Stone bricks");
        assert_eq!(block(&state("dirt")), "Dirt");
    }

    #[test]
    fn every_biome_id_has_a_name() {
        for &(id, _) in BIOME_NAMES {
            assert!(biome(id).is_some_and(|name| !name.is_empty()), "{id}");
        }
        for (id, name) in [
            (1, "Plains"),
            (3, "Windswept hills"),
            (8, "Nether wastes"),
            (9, "The End"),
            (10, "Frozen ocean"),
            (178, "Soul sand valley"),
            (192, "Cherry grove"),
        ] {
            assert_eq!(biome(id).as_deref(), Some(name), "{id}");
        }
        assert_eq!(biome(50), None);
    }
}
