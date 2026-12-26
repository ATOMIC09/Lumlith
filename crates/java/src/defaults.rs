//! Which properties the game's blocks have, and their values in a block's default state.
//!
//! A stored state need not name them all: from 26.3 on a block in its default state is its name
//! alone, and older chunks lack the properties a block got later.

use std::collections::HashMap;
use std::sync::OnceLock;

/// The properties of the blocks named after them. A name is exact or `*` and an ending; an exact
/// name goes before every ending, and the endings are tried in the order written here.
const TABLE: &[(&str, &str)] = &[
    ("", "bamboo_sapling sea_lantern"),
    // Shapes made of a material.
    ("type waterlogged", "*_slab"),
    ("facing half shape waterlogged", "*_stairs"),
    ("east north south up waterlogged west", "*_wall"),
    ("east north south waterlogged west", "*_fence *_pane *_bars"),
    ("facing in_wall open powered", "*_fence_gate"),
    ("facing half hinge open powered", "*_door"),
    ("facing half open powered waterlogged", "*_trapdoor"),
    ("face facing powered", "lever *_button"),
    (
        "power",
        "target light_weighted_pressure_plate heavy_weighted_pressure_plate",
    ),
    ("powered", "*_pressure_plate"),
    // Signs, banners and heads; the wall forms first.
    (
        "facing waterlogged",
        "*_wall_hanging_sign *_wall_sign *_coral_wall_fan *_amethyst_bud amethyst_cluster \
         big_dripleaf_stem ender_chest ice_crystal ladder",
    ),
    ("attached rotation waterlogged", "*_hanging_sign"),
    ("rotation waterlogged", "*_sign"),
    (
        "facing",
        "*_wall_banner *_glazed_terracotta shulker_box *_shulker_box anvil *_anvil \
         attached_melon_stem attached_pumpkin_stem carved_pumpkin jack_o_lantern loom stonecutter \
         end_rod wall_torch *_wall_torch",
    ),
    ("rotation", "*_banner"),
    ("facing powered", "observer *_wall_head *_wall_skull"),
    (
        "facing powered waterlogged",
        "lightning_rod *_lightning_rod",
    ),
    (
        "powered rotation",
        "creeper_head dragon_head piglin_head player_head zombie_head *_skull",
    ),
    // Wood, plants and ground.
    ("distance persistent waterlogged", "*_leaves"),
    (
        "axis",
        "*_log *_wood *_hyphae *_froglight bamboo_block stripped_bamboo_block basalt \
         polished_basalt bone_block calcite_pillar purpur_pillar quartz_pillar deepslate \
         infested_deepslate hay_block muddy_mangrove_roots nether_portal crimson_stem warped_stem \
         stripped_crimson_stem stripped_warped_stem",
    ),
    (
        "stage",
        "acacia_sapling birch_sapling cherry_sapling dark_oak_sapling jungle_sapling oak_sapling \
         pale_oak_sapling poplar_sapling spruce_sapling",
    ),
    (
        "age",
        "beetroots brittle_ice cactus carrots chorus_flower frosted_ice kelp melon_stem \
         nether_wart potatoes pumpkin_stem sugar_cane sweet_berry_bush torchflower_crop \
         twisting_vines weeping_vines wheat",
    ),
    (
        "half",
        "large_fern lilac peony pitcher_plant rose_bush sunflower tall_grass tall_seagrass",
    ),
    ("snowy", "grass_block mycelium podzol"),
    ("age leaves stage", "bamboo"),
    ("age facing", "cocoa shelf_mushroom"),
    ("age berries", "cave_vines"),
    ("berries", "cave_vines_plant"),
    ("age hanging stage waterlogged", "mangrove_propagule"),
    ("age half", "pitcher_crop"),
    ("facing half waterlogged", "small_dripleaf"),
    ("facing tilt waterlogged", "big_dripleaf"),
    ("facing flower_amount", "pink_petals wildflowers"),
    ("facing segment_amount", "leaf_litter"),
    ("moisture", "farmland"),
    ("layers", "snow"),
    ("tip", "pale_hanging_moss"),
    ("bottom east north south west", "pale_moss_carpet"),
    (
        "thickness vertical_direction waterlogged",
        "pointed_dripstone sulfur_spike",
    ),
    (
        "attached thickness vertical_direction waterlogged",
        "icicle",
    ),
    (
        "down east north south up west",
        "brown_mushroom_block red_mushroom_block mushroom_stem chorus_plant",
    ),
    (
        "down east north south up waterlogged west",
        "glow_lichen resin_clump sculk_vein",
    ),
    ("east north south up west", "vine"),
    ("age east north south up west", "fire"),
    ("dusted", "suspicious_gravel suspicious_sand"),
    ("eggs hatch", "turtle_egg"),
    ("hatch", "sniffer_egg"),
    // Water, corals and what may stand in it.
    (
        "level",
        "water lava composter water_cauldron powder_snow_cauldron",
    ),
    ("level waterlogged", "light"),
    ("drag", "bubble_column"),
    (
        "waterlogged",
        "*_coral *_coral_fan barrier conduit *_grate hanging_roots heavy_core mangrove_roots",
    ),
    ("pickles waterlogged", "sea_pickle"),
    // Lights and furniture.
    ("candles lit waterlogged", "candle *_candle"),
    (
        "lit",
        "candle_cake *_candle_cake redstone_ore deepslate_redstone_ore redstone_lamp redstone_torch",
    ),
    ("lit powered", "copper_bulb *_copper_bulb"),
    ("hanging waterlogged", "lantern *_lantern"),
    ("axis waterlogged", "*_chain"),
    ("facing occupied part", "*_bed"),
    ("facing type waterlogged", "chest *_chest"),
    ("facing powered side_chain waterlogged", "*_shelf"),
    ("facing open", "barrel"),
    ("bites", "cake"),
    ("copper_golem_pose facing waterlogged", "*_golem_statue"),
    ("cracked facing waterlogged", "decorated_pot"),
    ("facing hydration waterlogged", "dried_ghast"),
    // Workplaces and machines.
    (
        "facing lit",
        "furnace blast_furnace smoker redstone_wall_torch",
    ),
    (
        "facing lit signal_fire waterlogged",
        "campfire soul_campfire",
    ),
    ("facing honey_level", "bee_nest beehive"),
    ("facing has_book powered", "lectern"),
    (
        "facing slot_0_occupied slot_1_occupied slot_2_occupied slot_3_occupied slot_4_occupied slot_5_occupied",
        "chiseled_bookshelf",
    ),
    ("face facing", "grindstone"),
    ("attachment facing powered", "bell"),
    ("has_bottle_0 has_bottle_1 has_bottle_2", "brewing_stand"),
    ("has_record playlist_mode", "jukebox"),
    ("instrument note powered", "note_block"),
    ("eye facing", "end_portal_frame"),
    ("charges", "respawn_anchor"),
    ("unstable", "tnt"),
    ("shape waterlogged", "rail"),
    (
        "powered shape waterlogged",
        "powered_rail detector_rail activator_rail",
    ),
    ("facing triggered", "dispenser dropper"),
    ("enabled facing", "hopper"),
    ("crafting orientation triggered", "crafter"),
    ("conditional facing", "command_block *_command_block"),
    ("orientation", "jigsaw"),
    ("mode", "structure_block test_block"),
    ("extended facing", "piston sticky_piston"),
    ("facing short type", "piston_head"),
    ("facing type", "moving_piston"),
    ("east north power south west", "redstone_wire"),
    ("delay facing locked powered", "repeater"),
    ("facing mode powered", "comparator"),
    ("inverted power", "daylight_detector"),
    ("attached facing powered", "tripwire_hook"),
    (
        "attached disarmed east north powered south west",
        "tripwire",
    ),
    (
        "facing power sculk_sensor_phase waterlogged",
        "calibrated_sculk_sensor",
    ),
    ("power sculk_sensor_phase waterlogged", "sculk_sensor"),
    ("can_summon shrieking waterlogged", "sculk_shrieker"),
    ("bloom", "sculk_catalyst"),
    ("ominous trial_spawner_state", "trial_spawner"),
    ("facing ominous vault_state", "vault"),
    ("axis creaking_heart_state natural", "creaking_heart"),
    ("bottom distance waterlogged", "scaffolding"),
    ("potent_sulfur_state", "potent_sulfur"),
];

/// The table by name, and the endings in their order.
type Index = (
    HashMap<&'static str, &'static str>,
    Vec<(&'static str, &'static str)>,
);

fn index() -> &'static Index {
    static INDEX: OnceLock<Index> = OnceLock::new();
    INDEX.get_or_init(|| {
        let (mut exact, mut endings) = (HashMap::new(), Vec::new());
        for (properties, names) in TABLE {
            for name in names.split_whitespace() {
                match name.strip_prefix('*') {
                    Some(end) => endings.push((end, *properties)),
                    None => {
                        exact.insert(name, *properties);
                    }
                }
            }
        }
        (exact, endings)
    })
}

/// The properties of a block of the game, named without the namespace; none for an unknown one.
pub(crate) fn properties(block: &str) -> impl Iterator<Item = &'static str> {
    let (exact, endings) = index();
    let found = exact.get(block).copied().or_else(|| {
        let ending = endings.iter().find(|(end, _)| block.ends_with(end));
        ending.map(|(_, properties)| *properties)
    });
    found.unwrap_or_default().split_whitespace()
}

/// The blocks facing six ways that grow or stand on something, so they face up.
fn faces_up(block: &str) -> bool {
    block.ends_with("shulker_box")
        || block.ends_with("lightning_rod")
        || block.ends_with("_amethyst_bud")
        || matches!(block, "amethyst_cluster" | "end_rod" | "ice_crystal")
}

/// The value the property has in the default state of the block.
pub(crate) fn value(block: &str, property: &str) -> &'static str {
    let yes = |is: bool| if is { "true" } else { "false" };
    let mushroom = block.ends_with("_mushroom_block") || block == "mushroom_stem";
    match property {
        // Numbers.
        "distance" => "7",
        "candles" | "delay" | "eggs" | "flower_amount" | "layers" | "pickles"
        | "segment_amount" => "1",
        "level" if block.ends_with("_cauldron") => "1",
        "level" if block == "light" => "15",
        "rotation" if block.ends_with("_head") || block.ends_with("_skull") => "0",
        "rotation" => "8",
        "age" | "bites" | "charges" | "dusted" | "hatch" | "honey_level" | "hydration"
        | "level" | "moisture" | "note" | "power" | "stage" => "0",
        // True or false.
        "bottom" => yes(block != "scaffolding"),
        "drag" | "enabled" | "tip" => "true",
        "up" => yes(!matches!(
            block,
            "chorus_plant" | "fire" | "glow_lichen" | "resin_clump" | "sculk_vein" | "vine"
        )),
        "lit" => yes(matches!(
            block,
            "campfire" | "soul_campfire" | "redstone_torch" | "redstone_wall_torch"
        )),
        "down" => yes(mushroom),
        "east" | "north" | "south" | "west" if mushroom => "true",
        "waterlogged" => yes(block.contains("coral") || matches!(block, "conduit" | "sea_pickle")),
        // Words. The sides of walls, wire and the moss carpet hold words, those of fences true
        // or false.
        "east" | "north" | "south" | "west"
            if block.ends_with("_wall")
                || matches!(block, "redstone_wire" | "pale_moss_carpet") =>
        {
            "none"
        }
        "axis" if block == "nether_portal" => "x",
        "axis" => "y",
        "facing" if faces_up(block) => "up",
        "facing" if block == "hopper" => "down",
        "facing" if block == "observer" => "south",
        "facing" => "north",
        "face" => "wall",
        "half" if block.ends_with("_stairs") || block.ends_with("_trapdoor") => "bottom",
        "half" => "lower",
        "type" if block.ends_with("_slab") => "bottom",
        "type" if block.ends_with("chest") => "single",
        "type" => "normal",
        "shape" if block.ends_with("rail") => "north_south",
        "shape" => "straight",
        "hinge" => "left",
        "part" => "foot",
        "orientation" => "north_up",
        "attachment" => "floor",
        "mode" if block == "comparator" => "compare",
        "mode" if block == "test_block" => "start",
        "mode" => "load",
        "copper_golem_pose" => "standing",
        "creaking_heart_state" => "uprooted",
        "instrument" => "harp",
        "leaves" | "tilt" => "none",
        "potent_sulfur_state" => "dry",
        "side_chain" => "unconnected",
        "sculk_sensor_phase" | "trial_spawner_state" | "vault_state" => "inactive",
        "thickness" => "tip",
        "vertical_direction" => "up",
        _ => "false",
    }
}
