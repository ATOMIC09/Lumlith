//! Families and models of Bedrock block states: which shape family a block name belongs to, and
//! the model of a state in the families that are built so far (cubes, leaves, liquids, slabs,
//! stairs, snow layers, carpets, paths, farmland, plants, flat covers, rails, fences, walls, panes
//! and bars, fence gates, torches, buttons, pressure plates, levers, tripwire hooks, doors,
//! trapdoors, coral wall fans, campfires, fire, chains, sculk sensors and shriekers,
//! stonecutters, end portal frames, daylight detectors, spawners, beacons, vaults, shelves, item
//! frames, banners and straw beds). Newer groups have a module of their own under `models/`.
//!
//! Every other family gets the fallback model until its shapes are written.
//!
//! A few shapes depend on the neighbouring cells (a stair's corner or a fence's or string's connections when
//! the state does not store them, a liquid under the same liquid, a door's other half, a locked
//! repeater). [`needs_neighbours`] tells which
//! states those are,
//! [`cell_context`] turns a lookup of the neighbouring cells into a small value, and
//! [`build_in`] builds the model of a state in that context.
//!
//! Texture orientation follows the convention written on `blocks::ModelFace`: the image top is
//! towards +y on the four side faces; on Up and Down its vertical direction runs along z (top
//! towards North). Rotations are clockwise as seen from outside the block. These are our own
//! rules, checked on the model sheet (`lumlith models`).

mod bamboo;
mod banner;
mod beacon;
mod bell;
mod campfire;
mod candle;
mod chain;
mod chiseled_bookshelf;
mod chorus;
mod daylight;
mod double_chest;
mod dripleaf;
mod end_portal_frame;
mod fire;
mod fronts;
pub(crate) mod heads;
mod hook;
mod item_frame;
mod openwork;
mod parts;
mod portals;
mod relics;
mod remaining;
mod sculk;
mod shelf;
pub(crate) mod shulker;
mod signs;
mod small;
mod spawner;
mod stonecutter;
mod straw_bed;
mod vault;
mod vessels;
mod workshop;

pub(crate) use double_chest::{double_chest_half, is_double_chest};
use signs::sign_model;
pub(crate) use signs::{SIGN_THICK, SignKind, sign_kind, sign_turn, wall_turn};
pub(crate) use vessels::cauldron_light;

use std::collections::{BTreeMap, HashMap};

use blocks::sheet::{Texture, View, draw_model};
use blocks::surface::liquid_flow;
use blocks::{
    Context, Face, Family, Material, Medium, Model, ModelFace, ModelId, Opacity, Part, Registry,
    Rgb, Shape, TextureVariant, Tint, crop, cross, model_of, tilted_box,
};
use world::{BlockState, PropValue};

use crate::blockdata::{ResolvedBlock, TextureError, block_entry};
use crate::census::{Census, PairCount, state_text};
use crate::packs::PackStack;
use crate::packs::RgbaImage;
use crate::view_data;

const CROPS: &[&str] = &[
    "wheat",
    "carrots",
    "potatoes",
    "beetroot",
    "melon_stem",
    "pumpkin_stem",
    "nether_wart",
    "sweet_berry_bush",
    "torchflower_crop",
];

const DOUBLE_PLANTS: &[&str] = &[
    "tall_grass",
    "double_plant",
    "sunflower",
    "large_fern",
    "peony",
    "rose_bush",
    "lilac",
    "tall_dry_grass",
    "pitcher_plant",
];

const CROSS_PLANTS: &[&str] = &[
    "short_grass",
    "tallgrass",
    "fern",
    "seagrass",
    "kelp",
    "deadbush",
    "bush",
    "poppy",
    "dandelion",
    "golden_dandelion",
    "yellow_flower",
    "red_flower",
    "oxeye_daisy",
    "cornflower",
    "azure_bluet",
    "allium",
    "blue_orchid",
    "lily_of_the_valley",
    "wither_rose",
    "torchflower",
    "sapling",
    "crimson_roots",
    "warped_roots",
    "hanging_roots",
    "nether_sprouts",
    "crimson_fungus",
    "warped_fungus",
    "brown_mushroom",
    "red_mushroom",
    "reeds",
    "short_dry_grass",
    "firefly_bush",
    "weeping_vines",
    "twisting_vines",
    "pale_hanging_moss",
    "pointed_dripstone",
    "sulfur_spike",
    "amethyst_cluster",
    "mangrove_propagule",
    "spore_blossom",
    "cactus_flower",
    "bamboo_sapling",
    "web",
];

const FLAT_COVERS: &[&str] = &[
    "vine",
    "glow_lichen",
    "sculk_vein",
    "leaf_litter",
    "pink_petals",
    "wildflowers",
    "waterlily",
    "ladder",
    "resin_clump",
    "redstone_wire",
    "trip_wire",
];

const SPECIALS: &[&str] = &[
    "skull",
    "skeleton_skull",
    "wither_skeleton_skull",
    "dragon_head",
    "decorated_pot",
    "flower_pot",
    "lantern",
    "soul_lantern",
    "end_rod",
    "candle",
    "sea_pickle",
    "cocoa",
    "bamboo",
    "cactus",
    "scaffolding",
    "cauldron",
    "brewing_stand",
    "lectern",
    "bell",
    "anvil",
    "chipped_anvil",
    "damaged_anvil",
    "grindstone",
    "composter",
    "end_portal",
    "end_gateway",
    "portal",
    "enchanting_table",
    "cake",
    "unpowered_repeater",
    "powered_repeater",
    "unpowered_comparator",
    "powered_comparator",
    "lightning_rod",
    "heavy_core",
    "dragon_egg",
    "big_dripleaf",
    "farmland",
    "grass_path",
    "chorus_plant",
    "chorus_flower",
    "conduit",
    "undyed_shulker_box",
    "small_dripleaf_block",
];

/// The name without a `minecraft:` prefix.
fn short_name(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// `^(dead_)?(tube|brain|bubble|fire|horn)_coral(_fan)?$`
fn is_coral(name: &str) -> bool {
    let name = name.strip_prefix("dead_").unwrap_or(name);
    let name = name.strip_suffix("_fan").unwrap_or(name);
    name.strip_suffix("_coral")
        .is_some_and(|kind| matches!(kind, "tube" | "brain" | "bubble" | "fire" | "horn"))
}

/// The family given by the name rules alone (rules 1 to 23); `None` when no rule matches.
pub fn rule_family(name: &str) -> Option<Family> {
    let n = short_name(name);
    let ends = |s: &str| n.ends_with(s);
    let has = |s: &str| n.contains(s);
    let one_of = |list: &[&str]| list.contains(&n);

    let family = if n == "air" {
        Family::Air
    } else if matches!(
        n,
        "water" | "flowing_water" | "lava" | "flowing_lava" | "bubble_column"
    ) {
        Family::Liquid
    } else if has("slab") {
        Family::Slab
    } else if has("stairs") {
        Family::Stairs
    } else if ends("_wall") {
        Family::Wall
    } else if has("fence_gate") {
        Family::FenceGate
    } else if ends("fence") {
        Family::Fence
    } else if ends("pane") || ends("_bars") {
        Family::PaneBars
    } else if ends("trapdoor") {
        Family::Trapdoor
    } else if ends("door") {
        Family::Door
    } else if ends("torch") {
        Family::Torch
    } else if ends("carpet") {
        Family::Carpet
    } else if has("snow_layer") {
        Family::SnowLayer
    } else if ends("rail") {
        Family::Rail
    } else if has("leaves") {
        Family::Leaves
    } else if one_of(CROPS) {
        Family::Crop
    } else if one_of(DOUBLE_PLANTS) {
        Family::DoublePlant
    } else if one_of(CROSS_PLANTS)
        || ends("_tulip")
        || ends("_sapling")
        || ends("eyeblossom")
        || n.starts_with("cave_vines")
        || ends("_amethyst_bud")
        || is_coral(n)
    {
        Family::CrossPlant
    } else if one_of(FLAT_COVERS) {
        Family::FlatCover
    } else if ends("coral_wall_fan") {
        Family::WallFan
    } else if ends("sign") || ends("banner") {
        Family::SignBanner
    } else if ends("button") || ends("pressure_plate") || matches!(n, "lever" | "tripwire_hook") {
        Family::ButtonPlateLever
    } else if matches!(
        n,
        "piston" | "sticky_piston" | "piston_arm_collision" | "sticky_piston_arm_collision"
    ) {
        Family::Piston
    } else if matches!(n, "observer" | "dispenser" | "dropper" | "crafter") {
        Family::FacingCube
    } else if n == "hopper" {
        Family::Hopper
    } else if matches!(
        n,
        "unpowered_repeater" | "powered_repeater" | "unpowered_comparator" | "powered_comparator"
    ) {
        Family::RedstoneGate
    } else if matches!(n, "bed" | "straw_bed") {
        Family::Bed
    } else if n == "chest" || ends("_chest") {
        Family::Chest
    } else if matches!(n, "campfire" | "soul_campfire") {
        Family::Campfire
    } else if matches!(n, "fire" | "soul_fire") {
        Family::Fire
    } else if n == "chain" || ends("_chain") {
        Family::Chain
    } else if matches!(
        n,
        "sculk_sensor" | "calibrated_sculk_sensor" | "sculk_shrieker"
    ) {
        Family::Sculk
    } else if n == "stonecutter_block" {
        Family::Stonecutter
    } else if n == "end_portal_frame" {
        Family::EndPortalFrame
    } else if matches!(n, "daylight_detector" | "daylight_detector_inverted") {
        Family::DaylightDetector
    } else if matches!(n, "mob_spawner" | "trial_spawner") {
        Family::Spawner
    } else if n == "beacon" {
        Family::Beacon
    } else if n == "vault" {
        Family::Vault
    } else if ends("_shelf") {
        Family::Shelf
    } else if matches!(n, "frame" | "glow_frame") {
        Family::ItemFrame
    } else if openwork::handles(n)
        || one_of(SPECIALS)
        || ends("candle")
        || (ends("_lantern") && n != "sea_lantern")
        || ends("lightning_rod")
        || ends("shulker_box")
        || ends("_head")
    {
        Family::Special
    } else {
        return None;
    };
    Some(family)
}

/// The family of a block name (with or without `minecraft:`), using the packs for rule 24.
///
/// A name is Unknown when no `blocks.json` key matches it; a matching name whose textures fail
/// is still a Cube.
pub fn family_of(stack: &PackStack, name: &str) -> Family {
    rule_family(name).unwrap_or_else(|| match block_entry(stack, name) {
        Err(TextureError::UnknownName) => Family::Unknown,
        _ => Family::Cube,
    })
}

/// A model with its family, and whether a Cube or Leaves state failed to get its textures.
#[derive(Debug, Clone, PartialEq)]
pub struct Built {
    /// The family of the name.
    pub family: Family,
    /// The model (the fallback when nothing builds the name or the textures failed).
    pub model: Model,
    /// True when a state of a built family fell back because its textures failed to resolve.
    pub error: bool,
}

/// The family and model of a state, without neighbour context.
pub fn build_model(stack: &PackStack, state: &BlockState) -> (Family, Model) {
    build_model_in(stack, state, 0)
}

/// The family and model of a state in the context `ctx` of [`context_of`].
pub fn build_model_in(stack: &PackStack, state: &BlockState, ctx: u32) -> (Family, Model) {
    if view_data::marked(state) {
        return view_data::model(stack, state, ctx);
    }
    let built = build_from(stack, state, ctx);
    (built.family, built.model)
}

/// [`build_in`] over the packs, with the shapes that come from the game's files.
fn build_from(stack: &PackStack, state: &BlockState, ctx: u32) -> Built {
    let mut built = build_in(&|name| block_entry(stack, name), state, ctx);
    if heads::named(short_name(&state.name)) == Some(heads::Kind::Dragon)
        && let Some(shape) = stack.dragon_head()
    {
        built.model = heads::dragon(shape, state);
    }
    built
}

/// Like [`build_model`] over any texture lookup, with the error flag.
pub fn build_with(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    state: &BlockState,
) -> Built {
    build_in(resolve, state, 0)
}

/// Like [`build_with`] in the context `ctx` of [`context_of`]: the corner of a stair without a
/// stored one, a liquid that fills its cell, a joined door or a locked repeater. Context 0 is the model of the state alone.
pub fn build_in(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    state: &BlockState,
    ctx: u32,
) -> Built {
    let mut built = build_plain(resolve, state, ctx);
    // A state that gives light makes all parts of its real model emit (a fallback never does).
    // Campfires, beacons, lanterns, candle cakes and cauldrons are left alone: only some of their
    // parts give light, and they set those themselves.
    let level = crate::light::light_level(state);
    if level > 0
        && !built.model.fallback
        && !matches!(built.family, Family::Campfire | Family::Beacon)
        && !small::is_lantern(short_name(&state.name))
        && !short_name(&state.name).ends_with("candle_cake")
        && short_name(&state.name) != "cauldron"
    {
        for part in &mut built.model.parts {
            part.material.emission = f32::from(level);
        }
    }
    built
}

/// The family and model of a state without the light it gives off.
fn build_plain(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    state: &BlockState,
    ctx: u32,
) -> Built {
    let name = short_name(&state.name);
    let ok = |family, model| Built {
        family,
        model,
        error: false,
    };
    let mut resolved = None;
    let family = match rule_family(name) {
        Some(f) => f,
        None => {
            let r = resolve(name);
            let family = match &r {
                Err(TextureError::UnknownName) => Family::Unknown,
                _ => Family::Cube,
            };
            resolved = Some(r);
            family
        }
    };
    match family {
        Family::Air => ok(family, Model::air()),
        Family::Cube if fronts::handles(name) => {
            shaped(family, fronts::model(resolve, name, state))
        }
        Family::Cube if name == "chiseled_bookshelf" => {
            shaped(family, chiseled_bookshelf::model(resolve, name, state))
        }
        Family::Cube | Family::Leaves => {
            let entry = resolved.unwrap_or_else(|| resolve(name));
            match entry
                .ok()
                .and_then(|e| solid_model(name, family, state, &e))
            {
                Some(model) => ok(family, model),
                None => Built {
                    family,
                    model: Model::fallback(),
                    error: true,
                },
            }
        }
        Family::Liquid | Family::SnowLayer | Family::Carpet => {
            shaped(family, shaped_model(resolve, name, family, state, ctx))
        }
        Family::Special if matches!(name, "farmland" | "grass_path") => {
            shaped(family, shaped_model(resolve, name, family, state, ctx))
        }
        Family::Special if remaining::handles(name) => {
            shaped(family, remaining::model(resolve, name, state))
        }
        Family::Special if openwork::handles(name) => {
            shaped(family, openwork::model(resolve, name, state))
        }
        Family::Special if small::handles(name) => {
            shaped(family, small::model(resolve, name, state))
        }
        Family::Special if name == "bamboo" => shaped(family, bamboo::model(resolve, name, state)),
        Family::Special if name == "chorus_plant" => {
            shaped(family, chorus::plant(resolve, name, state, ctx))
        }
        Family::Special if name == "chorus_flower" => {
            shaped(family, chorus::flower(resolve, name, state))
        }
        Family::Special if name == "big_dripleaf" => shaped(family, dripleaf::big(state)),
        Family::Special if name == "small_dripleaf_block" => shaped(family, dripleaf::small(state)),
        Family::Slab => match upgrade_slab(state) {
            Some(slab) => shaped(family, slab_model(resolve, &slab)),
            // An old name or type that has no new name stays fallback; it is not a texture error.
            None => ok(family, Model::fallback()),
        },
        Family::Stairs => shaped(family, stairs_model(resolve, name, state, ctx)),
        Family::CrossPlant | Family::DoublePlant | Family::Crop => {
            shaped(family, plant_model(resolve, name, family, state))
        }
        Family::FlatCover | Family::Rail => shaped(family, flat_model(resolve, name, state, ctx)),
        Family::Fence => shaped(family, fence_model(resolve, name, state, ctx)),
        Family::PaneBars => shaped(family, pane_model(resolve, name, state, ctx)),
        Family::Wall => shaped(family, wall_model(resolve, name, state)),
        Family::FenceGate => shaped(family, gate_model(resolve, name, state)),
        Family::Torch => shaped(family, torch_model(resolve, name, state)),
        Family::ButtonPlateLever => shaped(family, attached_model(resolve, name, state)),
        Family::Door => shaped(family, door_model(resolve, name, state, ctx)),
        Family::Trapdoor => shaped(family, trapdoor_model(resolve, name, state)),
        Family::WallFan => shaped(family, wall_fan_model(resolve, name, state)),
        Family::Piston => shaped(family, piston_model(name, state, ctx)),
        Family::FacingCube => shaped(family, facing_cube_model(resolve, name, state)),
        Family::Hopper => shaped(family, hopper_model(resolve, state)),
        Family::RedstoneGate => shaped(family, redstone_gate_model(resolve, name, state, ctx)),
        Family::Bed if name == "straw_bed" => shaped(family, straw_bed::model(state)),
        Family::Bed => shaped(family, bed_model(state)),
        Family::Chest => shaped(family, chest_model(name, state)),
        Family::Campfire => shaped(family, campfire::model(resolve, name, state)),
        Family::Fire => shaped(family, fire::model(resolve, name)),
        Family::Chain => shaped(family, chain::model(resolve, name, state)),
        Family::Sculk if name == "sculk_shrieker" => {
            shaped(family, sculk::shrieker(resolve, name, state))
        }
        Family::Sculk => shaped(family, sculk::sensor(resolve, name, state)),
        Family::Stonecutter => shaped(family, stonecutter::model(resolve, name, state)),
        Family::EndPortalFrame => shaped(family, end_portal_frame::model(resolve, name, state)),
        Family::DaylightDetector => shaped(family, daylight::model(resolve, name)),
        Family::Spawner => shaped(family, spawner::model(resolve, name, state)),
        Family::Beacon => shaped(
            family,
            beacon::model(resolve, name, crate::light::light_level(state)),
        ),
        Family::Vault => shaped(family, vault::model(resolve, name, state)),
        Family::Shelf => shaped(family, shelf::model(resolve, name, state)),
        Family::ItemFrame => shaped(family, item_frame::model(resolve, name, state)),
        Family::SignBanner if name.ends_with("banner") => {
            shaped(family, banner::model(name, state))
        }
        Family::SignBanner => shaped(family, sign_model(name, state)),
        _ => ok(family, Model::fallback()),
    }
}

/// The result of a low-box family: the model, or the fallback with the error flag.
fn shaped(family: Family, model: Option<Model>) -> Built {
    match model {
        Some(model) => Built {
            family,
            model,
            error: false,
        },
        None => Built {
            family,
            model: Model::fallback(),
            error: true,
        },
    }
}

/// The value of a property.
fn property<'a>(state: &'a BlockState, key: &str) -> Option<&'a PropValue> {
    state
        .properties
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
}

/// The side faces in the order a block turns: the front moves South, West, North, East.
const TURN: [Face; 4] = [Face::South, Face::West, Face::North, Face::East];

/// The place in [`TURN`] of the side that holds the front image in a cube's block entry.
fn front_slot(name: &str) -> usize {
    match name {
        "loom" => 2,
        "lit_furnace" | "lit_blast_furnace" | "lit_smoker" => 3,
        _ => 0,
    }
}

/// For each face of the model: the face of the entry whose texture goes there, and the
/// clockwise rotation in degrees.
fn orientation(name: &str, state: &BlockState) -> [(Face, u16); 6] {
    let mut map = Face::ALL.map(|f| (f, 0u16));
    match property(state, "pillar_axis") {
        // The y axis of the block lies along x: the entry's caps go on East and West, and its
        // side textures (grain along y) are turned so the grain runs along x.
        Some(PropValue::Str(axis)) if axis == "x" => {
            map[Face::Up.index()] = (Face::West, 90);
            map[Face::Down.index()] = (Face::East, 90);
            map[Face::North.index()] = (Face::North, 90);
            map[Face::South.index()] = (Face::South, 90);
            map[Face::East.index()] = (Face::Up, 0);
            map[Face::West.index()] = (Face::Down, 0);
            return map;
        }
        // The y axis lies along z. Up and Down already have their vertical direction along z,
        // so only East and West are turned.
        Some(PropValue::Str(axis)) if axis == "z" => {
            map[Face::Up.index()] = (Face::North, 0);
            map[Face::Down.index()] = (Face::South, 0);
            map[Face::East.index()] = (Face::East, 90);
            map[Face::West.index()] = (Face::West, 90);
            map[Face::North.index()] = (Face::Down, 0);
            map[Face::South.index()] = (Face::Up, 0);
            return map;
        }
        _ => {}
    }
    let turns = match (
        property(state, "minecraft:cardinal_direction"),
        property(state, "direction"),
    ) {
        (Some(PropValue::Str(s)), _) => match s.as_str() {
            "west" => 1,
            "north" => 2,
            "east" => 3,
            _ => 0,
        },
        (_, Some(PropValue::Int(n))) if (0..4).contains(n) => *n as usize,
        _ => 0,
    };
    // The front goes to the side the state names, and the other sides with it.
    let front = front_slot(name);
    for i in 0..4 {
        map[TURN[(i + turns) % 4].index()] = (TURN[(i + front) % 4], 0);
    }
    if turns > 0 {
        // Up and Down turn by the same angle, whichever slot holds the front. Down is seen from
        // below, so its image turns the other way round.
        let angle = 90 * turns as u16;
        map[Face::Up.index()] = (Face::Up, angle);
        map[Face::Down.index()] = (Face::Down, (360 - angle) % 360);
    }
    map
}

fn is_mushroom(name: &str) -> bool {
    matches!(
        name,
        "red_mushroom_block" | "brown_mushroom_block" | "mushroom_stem"
    )
}

fn leaf_tint(name: &str) -> Tint {
    match name {
        "birch_leaves" => Tint::Birch,
        "spruce_leaves" => Tint::Evergreen,
        "cherry_leaves" | "azalea_leaves" | "azalea_leaves_flowered" | "pale_oak_leaves" => {
            Tint::None
        }
        _ => Tint::Foliage,
    }
}

fn cube_tint(name: &str, face: Face, variant: &TextureVariant) -> Tint {
    if (name == "grass_block" && face == Face::Up) || variant.overlay.is_some() {
        Tint::Grass
    } else if let Some(colour) = variant.tint {
        Tint::Fixed(colour)
    } else {
        Tint::None
    }
}

/// The index of refraction of a cube that reflects and bends light: glass 1.5, ice 1.31.
fn cube_ior(name: &str) -> f32 {
    if name == "glass" || name.ends_with("stained_glass") || name == "tinted_glass" {
        1.5
    } else if name == "ice" {
        1.31
    } else {
        0.0
    }
}

fn cube_opacity(name: &str) -> Opacity {
    if name == "glass"
        || name.ends_with("stained_glass")
        || matches!(name, "tinted_glass" | "ice" | "slime" | "honey_block")
    {
        Opacity::Blend
    } else if name == "mangrove_roots" || name.ends_with("copper_grate") {
        Opacity::Cutout
    } else {
        Opacity::Opaque
    }
}

/// The model of a Cube or Leaves state; `None` when a face has no texture variant.
fn solid_model(
    name: &str,
    family: Family,
    state: &BlockState,
    entry: &ResolvedBlock,
) -> Option<Model> {
    let orient = if family == Family::Cube {
        orientation(name, state)
    } else {
        Face::ALL.map(|f| (f, 0u16))
    };
    let bits = match property(state, "huge_mushroom_bits") {
        Some(PropValue::Int(n)) if is_mushroom(name) && *n >= 0 => *n as usize,
        _ => 0,
    };
    let mut faces = Vec::with_capacity(6);
    for face in Face::ALL {
        let (source, rotation) = orient[face.index()];
        let texture = entry.textures.face(source);
        let variant = texture
            .variants
            .get(bits)
            .or_else(|| texture.variants.first())?;
        let tint = if family == Family::Leaves {
            leaf_tint(name)
        } else {
            cube_tint(name, face, variant)
        };
        let mut f = ModelFace::new(variant.image.clone());
        f.overlay = variant.overlay;
        f.rotation = rotation;
        f.tint = tint;
        f.isotropic = texture.isotropic;
        faces.push(f);
    }
    let faces: [ModelFace; 6] = faces.try_into().ok()?;
    let opacity = if family == Family::Leaves {
        Opacity::Cutout
    } else {
        cube_opacity(name)
    };
    let material = Material {
        ior: cube_ior(name),
        ..Material::plain(opacity)
    };
    Some(Model::cube(faces, material))
}

/// Redstone wire tint for a signal (0 to 15), fitted to measurements of the game's
/// screenshots (brightest texels): signal 0 gives (75, 0, 0), 12 gives (220, 0, 0),
/// 13 gives (230, 6, 0), 14 gives (240, 27, 0) and 15 gives (251, 49, 0).
/// Fit: red = round(75 + 11.75 s), green = max(0, round(21.5 (s - 12.7))), blue = 0.
fn redstone_wire_colour(signal: i32) -> Rgb {
    let s = signal as f32;
    let red = (75.0 + 11.75 * s).round().clamp(0.0, 255.0);
    let green = (21.5 * (s - 12.7)).round().clamp(0.0, 255.0);
    Rgb([red as u8, green as u8, 0])
}

/// An Int property, or `default` when it is missing or not an Int.
fn int_property(state: &BlockState, key: &str, default: i32) -> i32 {
    match property(state, key) {
        Some(PropValue::Int(n)) => *n,
        _ => default,
    }
}

/// The model of a liquid, snow layer, carpet, path or farmland state; `None` when its textures
/// fail to resolve.
fn shaped_model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    family: Family,
    state: &BlockState,
    ctx: u32,
) -> Option<Model> {
    let opaque = Material::plain(Opacity::Opaque);
    let own_culls = Face::ALL.map(Some);
    match family {
        Family::Liquid => {
            // A bubble column is drawn as still water: its own textures are bubble animations.
            let bubbles = name == "bubble_column";
            let name = if bubbles { "water" } else { name };
            let depth = liquid_depth(state);
            // A liquid under the same liquid fills its cell.
            let height = if ctx == LIQUID_FULL {
                16.0
            } else {
                liquid_height(depth)
            };
            let mut culls = own_culls;
            // A surface below the top of the cell is never hidden by the block above.
            if height < 16.0 {
                culls[Face::Up.index()] = None;
            }
            let lava = name.contains("lava");
            let (material, tint) = if lava {
                (
                    Material {
                        opacity: Opacity::Opaque,
                        emission: 0.0,
                        medium: Medium::Lava,
                        shade_up: false,
                        ior: 0.0,
                    },
                    Tint::None,
                )
            } else {
                (
                    Material {
                        opacity: Opacity::Blend,
                        emission: 0.0,
                        medium: Medium::Water,
                        shade_up: false,
                        ior: 1.33,
                    },
                    Tint::Water,
                )
            };
            let entry = resolve(name).ok()?;
            let mut model = low_box(name, &entry, height, culls, material, 0, Some(tint))?;
            // A liquid cell with a context of corners: the same faces on a sloped column.
            if ctx != 0 && ctx != LIQUID_FULL {
                let part = model.parts.pop()?;
                let Shape::Box { faces, .. } = part.shape else {
                    return None;
                };
                let faces = faces.map(|f| {
                    f.map(|mut f| {
                        f.uv = [0.0, 0.0, 16.0, 16.0];
                        f.cull = None;
                        f
                    })
                });
                let heights = liquid_corner_heights(ctx);
                let flow = liquid_flow(&heights);
                let mut faces = faces;
                // A sloped top shows the flowing image, turned downhill.
                if flow.is_some() {
                    let side = faces[Face::North.index()].as_ref().map(|f| f.image.clone());
                    if let (Some(up), Some(image)) = (faces[Face::Up.index()].as_mut(), side) {
                        up.image = image;
                    }
                }
                model.parts.push(Part {
                    shape: Shape::Liquid {
                        heights,
                        flow,
                        faces,
                    },
                    material: part.material,
                });
            }
            Some(model)
        }
        Family::SnowLayer => {
            let layers = int_property(state, "height", 0).clamp(0, 7);
            let mut culls = own_culls;
            if layers < 7 {
                culls[Face::Up.index()] = None;
            }
            let entry = resolve(name).ok()?;
            let height = 2.0 * (layers + 1) as f32;
            low_box(name, &entry, height, culls, opaque, 0, None)
        }
        Family::Carpet => {
            let mut culls = [None; 6];
            culls[Face::Down.index()] = Some(Face::Down);
            let entry = resolve(name).ok()?;
            low_box(name, &entry, 1.0, culls, opaque, 0, None)
        }
        _ => {
            // Path and farmland.
            let mut culls = own_culls;
            culls[Face::Up.index()] = None;
            // The first variant of the top is the wet one.
            let up_variant =
                if name == "farmland" && int_property(state, "moisturized_amount", 0) != 7 {
                    1
                } else {
                    0
                };
            let entry = resolve(name).ok()?;
            low_box(name, &entry, 15.0, culls, opaque, up_variant, None)
        }
    }
}

/// The height in 1/16 block of a liquid with this `liquid_depth` (0 to 15): a falling liquid (8 to
/// 15) fills the cell; otherwise a source (0) is highest and depth 7 is lowest.
fn liquid_height(depth: i32) -> f32 {
    if depth >= 8 {
        16.0
    } else {
        16.0 * (8 - depth) as f32 / 9.0
    }
}

/// One box from the floor of the cell up to `height`, with the textures of `entry`.
///
/// `culls` is the cull direction of each face. `up_variant` picks the variant of the Up texture
/// (the first when it does not exist; other faces use the first). `tint` replaces the tint rule
/// of the texture when given. Side faces show the part of the image that matches the box.
fn low_box(
    name: &str,
    entry: &ResolvedBlock,
    height: f32,
    culls: [Option<Face>; 6],
    material: Material,
    up_variant: usize,
    tint: Option<Tint>,
) -> Option<Model> {
    let mut faces = Vec::with_capacity(6);
    for face in Face::ALL {
        let texture = entry.textures.face(face);
        let index = if face == Face::Up { up_variant } else { 0 };
        let variant = texture
            .variants
            .get(index)
            .or_else(|| texture.variants.first())?;
        let mut f = ModelFace::new(variant.image.clone());
        f.overlay = variant.overlay;
        f.tint = tint.unwrap_or_else(|| cube_tint(name, face, variant));
        f.isotropic = texture.isotropic;
        f.cull = culls[face.index()];
        if !matches!(face, Face::Up | Face::Down) {
            f.uv = [0.0, 16.0 - height, 16.0, 16.0];
        }
        faces.push(Some(f));
    }
    Some(Model {
        parts: vec![Part::boxed(
            [0.0; 3],
            [16.0, height, 16.0],
            faces.try_into().ok()?,
            material,
        )],
        fallback: false,
    })
}

/// The context of a liquid that fills its cell because the same liquid is in the cell above.
const LIQUID_FULL: u32 = 1;

/// The level of a state of the liquid `kind`: 8 minus its depth for a depth below 8, 9 for a
/// falling liquid and 8 for a bubble column; `None` for any other state. Its height is
/// 16 * level / 9.
fn liquid_level(state: &BlockState, kind: LiquidKind) -> Option<u32> {
    if liquid_kind(&state.name) != Some(kind) {
        return None;
    }
    Some(match liquid_depth(state) {
        d @ 0..=7 => 8 - d as u32,
        _ => 9,
    })
}

/// The level of the liquid `kind` in a cell (layer 0 first), if it holds any.
fn cell_liquid_level(cell: Cell<'_>, kind: LiquidKind) -> Option<u32> {
    cell.iter().flatten().find_map(|s| liquid_level(s, kind))
}

/// The context of a state of the liquid `kind` that is not under water: one byte per top corner (north-west,
/// north-east, south-east, south-west from the low byte up), 0 when the surface is flat at the
/// cell's own height. Each byte is `(count - 1) << 6 | sum` of the levels of the `count` cells of this
/// liquid around the corner, or 9 when one of them has it above (the corner is at 16). An empty
/// cell (air in both layers) counts as the liquid at level 0; solid cells, the other liquid and
/// other cells are ignored.
fn liquid_corner_context<'a>(
    state: &BlockState,
    kind: LiquidKind,
    lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>,
) -> u32 {
    let Some(own) = liquid_level(state, kind) else {
        return 0;
    };
    let has_liquid_above = |dx: i32, dz: i32| {
        lookup(dx, 1, dz)
            .iter()
            .flatten()
            .any(|s| liquid_kind(&s.name) == Some(kind))
    };
    if has_liquid_above(0, 0) {
        return if own < 9 { LIQUID_FULL } else { 0 };
    }
    // The level of the liquid in each of the 3 x 3 columns around the cell, and whether it has
    // the liquid above it (looked up only where there is some), indexed [dz + 1][dx + 1].
    let mut levels = [[None::<(u32, bool)>; 3]; 3];
    levels[1][1] = Some((own, false));
    for dz in -1..=1i32 {
        for dx in -1..=1i32 {
            if (dx, dz) != (0, 0)
                && let Some(level) = cell_liquid_level(lookup(dx, 0, dz), kind)
            {
                levels[(dz + 1) as usize][(dx + 1) as usize] =
                    Some((level, has_liquid_above(dx, dz)));
            } else if (dx, dz) != (0, 0)
                && lookup(dx, 0, dz)
                    .iter()
                    .flatten()
                    .all(|s| short_name(&s.name) == "air")
            {
                levels[(dz + 1) as usize][(dx + 1) as usize] = Some((0, false));
            }
        }
    }
    let (mut context, mut flat) = (0u32, true);
    for (i, (sx, sz)) in [(-1, -1), (1, -1), (1, 1), (-1, 1)].into_iter().enumerate() {
        let around = [(0, 0), (sx, 0), (0, sz), (sx, sz)]
            .map(|(dx, dz)| levels[(dz + 1) as usize][(dx + 1) as usize]);
        let (mut sum, mut count, mut raised) = (0u32, 0u32, false);
        for &(level, above) in around.iter().flatten() {
            sum += level;
            count += 1;
            raised |= above;
        }
        let (byte, num, den) = if raised {
            (9, 9, 1)
        } else {
            (((count - 1) << 6) | sum, sum, count)
        };
        flat &= num == own * den;
        context |= byte << (8 * i);
    }
    if flat { 0 } else { context }
}

/// The corner heights (1/16 block) of a context made by [`liquid_corner_context`].
fn liquid_corner_heights(context: u32) -> [f32; 4] {
    std::array::from_fn(|i| {
        let byte = (context >> (8 * i)) & 0xff;
        let (count, sum) = ((byte >> 6) + 1, byte & 0x3f);
        if sum == 9 && count == 1 {
            16.0
        } else {
            16.0 * sum as f32 / (9 * count) as f32
        }
    })
}

/// The old stone slab names that were split into one name per material, with their type
/// property. The new single slab is `<type>_slab`; the new double slab is `<type>_double_slab`.
const OLD_SLAB_TYPES: &[&str] = &[
    "stone_brick",
    "smooth_stone",
    "cobblestone",
    "brick",
    "sandstone",
    "quartz",
    "nether_brick",
];

/// The types of `stone_block_slab4` and the single slab name each one became.
const OLD_SLAB4_TYPES: &[(&str, &str)] = &[
    ("mossy_stone_brick", "mossy_stone_brick_slab"),
    ("stone", "normal_stone_slab"),
    ("smooth_quartz", "smooth_quartz_slab"),
    ("cut_sandstone", "cut_sandstone_slab"),
    ("cut_red_sandstone", "cut_red_sandstone_slab"),
];

/// The types of `stone_block_slab2` and the material of the slab each one became.
const OLD_SLAB2_TYPES: &[(&str, &str)] = &[
    ("red_sandstone", "red_sandstone"),
    ("purpur", "purpur"),
    ("prismarine_rough", "prismarine"),
    ("prismarine_dark", "dark_prismarine"),
    ("prismarine_brick", "prismarine_brick"),
    ("mossy_cobblestone", "mossy_cobblestone"),
    ("smooth_sandstone", "smooth_sandstone"),
    ("red_nether_brick", "red_nether_brick"),
];

/// The types of `stone_block_slab3`; each is also the material of the slab it became.
const OLD_SLAB3_TYPES: &[&str] = &[
    "end_stone_brick",
    "smooth_red_sandstone",
    "polished_andesite",
    "andesite",
    "diorite",
    "polished_diorite",
    "granite",
    "polished_granite",
];

/// The state of a slab under its current name: the old `stone_block_slab` names become one name
/// per material (keeping the other properties, dropping the type). Current names stay as they
/// are; `None` for an old name with a type that has no new name.
pub fn upgrade_slab(state: &BlockState) -> Option<BlockState> {
    let name = short_name(&state.name);
    let (key, new_name) = match name {
        "stone_block_slab" | "double_stone_block_slab" => {
            let kind = str_property(state, "stone_slab_type")?;
            if !OLD_SLAB_TYPES.contains(&kind) {
                return None;
            }
            let suffix = if name == "stone_block_slab" {
                "slab"
            } else {
                "double_slab"
            };
            ("stone_slab_type", format!("minecraft:{kind}_{suffix}"))
        }
        "stone_block_slab2" | "double_stone_block_slab2" => {
            let kind = str_property(state, "stone_slab_type_2")?;
            let (_, new) = OLD_SLAB2_TYPES.iter().find(|(k, _)| *k == kind)?;
            ("stone_slab_type_2", old_slab_name(name, new))
        }
        "stone_block_slab3" | "double_stone_block_slab3" => {
            let kind = str_property(state, "stone_slab_type_3")?;
            if !OLD_SLAB3_TYPES.contains(&kind) {
                return None;
            }
            ("stone_slab_type_3", old_slab_name(name, kind))
        }
        "stone_block_slab4" | "double_stone_block_slab4" => {
            let kind = str_property(state, "stone_slab_type_4")?;
            let (_, new) = OLD_SLAB4_TYPES.iter().find(|(k, _)| *k == kind)?;
            let material = new.trim_end_matches("_slab");
            ("stone_slab_type_4", old_slab_name(name, material))
        }
        _ => return Some(state.clone()),
    };
    let properties = state
        .properties
        .iter()
        .filter(|(k, _)| k != key)
        .cloned()
        .collect();
    Some(BlockState::new(new_name, properties))
}

/// The current name of the slab of `material` that the old name `old` held, single or double.
fn old_slab_name(old: &str, material: &str) -> String {
    let suffix = if old.starts_with("double_") {
        "double_slab"
    } else {
        "slab"
    };
    format!("minecraft:{material}_{suffix}")
}

/// The faces of a box of a slab or stair, with the textures of `entry`.
///
/// A face on the boundary of the cell is culled in its own direction; a face inside the cell is
/// not. The faces in `hidden` are left out. `None` when a face has no texture.
fn box_faces(
    name: &str,
    entry: &ResolvedBlock,
    min: [f32; 3],
    max: [f32; 3],
    hidden: &[Face],
) -> Option<[Option<ModelFace>; 6]> {
    box_faces_by(name, entry, min, max, hidden, &|face| face)
}

/// Like [`box_faces`], but the texture of each face comes from the slot `slot(face)` of the entry.
fn box_faces_by(
    name: &str,
    entry: &ResolvedBlock,
    min: [f32; 3],
    max: [f32; 3],
    hidden: &[Face],
    slot: &dyn Fn(Face) -> Face,
) -> Option<[Option<ModelFace>; 6]> {
    box_faces_variant(name, entry, min, max, hidden, slot, 0)
}

/// Like [`box_faces_by`], showing variant `variant` of each slot (the first when it has fewer).
fn box_faces_variant(
    name: &str,
    entry: &ResolvedBlock,
    min: [f32; 3],
    max: [f32; 3],
    hidden: &[Face],
    slot: &dyn Fn(Face) -> Face,
    variant: usize,
) -> Option<[Option<ModelFace>; 6]> {
    let mut faces: [Option<ModelFace>; 6] = Default::default();
    for face in Face::ALL {
        if hidden.contains(&face) {
            continue;
        }
        let texture = entry.textures.face(slot(face));
        let variant = texture
            .variants
            .get(variant)
            .or_else(|| texture.variants.first())?;
        let mut f = ModelFace::new(variant.image.clone());
        f.overlay = variant.overlay;
        f.tint = cube_tint(name, face, variant);
        f.isotropic = texture.isotropic;
        let on_boundary = match face {
            Face::Up => max[1] == 16.0,
            Face::Down => min[1] == 0.0,
            Face::North => min[2] == 0.0,
            Face::South => max[2] == 16.0,
            Face::East => max[0] == 16.0,
            Face::West => min[0] == 0.0,
        };
        f.cull = on_boundary.then_some(face);
        faces[face.index()] = Some(f);
    }
    Some(faces)
}

/// The model of a slab state under its current name; `None` when its textures fail to resolve.
fn slab_model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    state: &BlockState,
) -> Option<Model> {
    let name = short_name(&state.name);
    let entry = resolve(name).ok()?;
    let (y0, y1) = if name.contains("double_slab") {
        (0.0, 16.0)
    } else if str_property(state, "minecraft:vertical_half") == Some("top") {
        (8.0, 16.0)
    } else {
        (0.0, 8.0)
    };
    let (min, max) = ([0.0, y0, 0.0], [16.0, y1, 16.0]);
    let faces = box_faces(name, &entry, min, max, &[])?;
    Some(Model {
        parts: vec![Part::boxed_placed(
            min,
            max,
            faces,
            Material::plain(Opacity::Opaque),
        )],
        fallback: false,
    })
}

/// The corner of a stair: how much of its high side is there.
///
/// Left and right are seen from above, looking towards the high side: left of a side is that side
/// turned counter-clockwise (north, west, south, east).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Corner {
    /// Straight: the whole high half.
    None,
    /// Only the quarter of the high half on the left.
    OuterLeft,
    /// Only the quarter of the high half on the right.
    OuterRight,
    /// The high half and the quarter behind it on the left.
    InnerLeft,
    /// The high half and the quarter behind it on the right.
    InnerRight,
}

impl Corner {
    /// Every corner, in the order of [`Corner::index`].
    pub const ALL: [Corner; 5] = [
        Corner::None,
        Corner::OuterLeft,
        Corner::OuterRight,
        Corner::InnerLeft,
        Corner::InnerRight,
    ];

    /// The position in [`Corner::ALL`]; this is also the context value of a stair.
    pub fn index(self) -> usize {
        self as usize
    }

    /// The name the game stores in `minecraft:corner`.
    pub fn name(self) -> &'static str {
        match self {
            Corner::None => "none",
            Corner::OuterLeft => "outer_left",
            Corner::OuterRight => "outer_right",
            Corner::InnerLeft => "inner_left",
            Corner::InnerRight => "inner_right",
        }
    }

    /// The corner with this stored name.
    pub fn from_name(name: &str) -> Option<Corner> {
        Corner::ALL.into_iter().find(|c| c.name() == name)
    }
}

/// The two layers of a cell, layer 0 first; `None` is air (or nothing stored).
pub type Cell<'a> = [Option<&'a BlockState>; 2];

/// The side face turned counter-clockwise as seen from above; other faces stay.
fn left_of(face: Face) -> Face {
    match face {
        Face::North => Face::West,
        Face::West => Face::South,
        Face::South => Face::East,
        Face::East => Face::North,
        other => other,
    }
}

/// The opposite face.
fn opposite(face: Face) -> Face {
    match face {
        Face::Up => Face::Down,
        Face::Down => Face::Up,
        Face::North => Face::South,
        Face::South => Face::North,
        Face::East => Face::West,
        Face::West => Face::East,
    }
}

/// The side face turned clockwise as seen from above; other faces stay.
fn right_of(face: Face) -> Face {
    opposite(left_of(face))
}

/// The offset (x, y, z) of the neighbour on `face`: East is +x, Up is +y, South is +z.
pub fn face_offset(face: Face) -> (i32, i32, i32) {
    match face {
        Face::Up => (0, 1, 0),
        Face::Down => (0, -1, 0),
        Face::North => (0, 0, -1),
        Face::South => (0, 0, 1),
        Face::East => (1, 0, 0),
        Face::West => (-1, 0, 0),
    }
}

/// True when two side faces lie on different axes.
fn perpendicular(a: Face, b: Face) -> bool {
    let along_x = |f: Face| matches!(f, Face::East | Face::West);
    along_x(a) != along_x(b)
}

/// The side a stair rises towards (`weirdo_direction`: 0 east, 1 west, 2 south, 3 north).
fn stair_facing(state: &BlockState) -> Option<Face> {
    match property(state, "weirdo_direction") {
        Some(PropValue::Int(0)) => Some(Face::East),
        Some(PropValue::Int(1)) => Some(Face::West),
        Some(PropValue::Int(2)) => Some(Face::South),
        Some(PropValue::Int(3)) => Some(Face::North),
        _ => None,
    }
}

/// The corner a stair state stores in `minecraft:corner`; `None` when it stores none.
pub fn stored_corner(state: &BlockState) -> Option<Corner> {
    property(state, "minecraft:corner")?;
    Some(
        str_property(state, "minecraft:corner")
            .and_then(Corner::from_name)
            .unwrap_or(Corner::None),
    )
}

/// The side a layer-0 state rises towards, when it is a stair with the given `upside_down_bit`.
fn matching_stair(cell: Cell, upside_down: bool) -> Option<Face> {
    let state = cell[0]?;
    if rule_family(&state.name) != Some(Family::Stairs)
        || bool_property(state, "upside_down_bit") != upside_down
    {
        return None;
    }
    stair_facing(state)
}

/// The corner of a stair from its neighbours; [`Corner::None`] for anything that is not a stair.
///
/// `lookup(dx, dy, dz)` gives the cell at that offset (East is +x, Up is +y, South is +z). Only
/// layer 0 of the four side neighbours is looked at. With F the side the stair rises towards
/// (the block `B` there, the block `R` on the opposite side), and a matching stair meaning a stair
/// with the same `upside_down_bit`:
///
/// 1. `B` a matching stair rising across ours: outer, to the side `B` rises towards; unless the
///    cell on the opposite side of ours is a matching stair that rises as ours does.
/// 2. `R` a matching stair rising across ours: inner, to the side `R` rises towards; unless the
///    cell on that side of ours is a matching stair that rises as ours does.
/// 3. Otherwise straight.
pub fn computed_corner<'a>(
    state: &BlockState,
    lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>,
) -> Corner {
    if rule_family(&state.name) != Some(Family::Stairs) {
        return Corner::None;
    }
    let Some(facing) = stair_facing(state) else {
        return Corner::None;
    };
    let upside_down = bool_property(state, "upside_down_bit");
    let at = |face: Face| {
        let (dx, dy, dz) = face_offset(face);
        matching_stair(lookup(dx, dy, dz), upside_down)
    };
    let side_of = |toward: Face| {
        if toward == left_of(facing) {
            (Corner::OuterLeft, Corner::InnerLeft)
        } else {
            (Corner::OuterRight, Corner::InnerRight)
        }
    };
    if let Some(b) = at(facing).filter(|b| perpendicular(*b, facing))
        && at(opposite(b)) != Some(facing)
    {
        return side_of(b).0;
    }
    if let Some(r) = at(opposite(facing)).filter(|r| perpendicular(*r, facing))
        && at(r) != Some(facing)
    {
        return side_of(r).1;
    }
    Corner::None
}

/// The kind of liquid of a block name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LiquidKind {
    Water,
    Lava,
}

fn liquid_kind(name: &str) -> Option<LiquidKind> {
    match short_name(name) {
        "water" | "flowing_water" | "bubble_column" => Some(LiquidKind::Water),
        "lava" | "flowing_lava" => Some(LiquidKind::Lava),
        _ => None,
    }
}

/// The sides a fence, pane or bars can connect on, in the order of the context bits (bit 0 is
/// North, then South, East, West).
const CONNECTION_SIDES: [Face; 4] = [Face::North, Face::South, Face::East, Face::West];

/// The stored properties that tell whether a fence or pane connects on each of
/// [`CONNECTION_SIDES`].
const CONNECTION_KEYS: [&str; 4] = [
    "minecraft:connection_north",
    "minecraft:connection_south",
    "minecraft:connection_east",
    "minecraft:connection_west",
];

/// The connections a fence, pane or bars state stores, in [`CONNECTION_SIDES`] order; `None` when
/// it stores none of the four properties. A side whose property is missing does not connect.
pub fn stored_connections(state: &BlockState) -> Option<[bool; 4]> {
    if CONNECTION_KEYS
        .iter()
        .all(|key| property(state, key).is_none())
    {
        return None;
    }
    Some(CONNECTION_KEYS.map(|key| bool_property(state, key)))
}

/// The connections as a context value: bit `i` is set when side `i` of [`CONNECTION_SIDES`]
/// connects.
fn connection_bits(connections: [bool; 4]) -> u8 {
    connections
        .iter()
        .enumerate()
        .fold(0, |bits, (i, on)| bits | (u8::from(*on) << i))
}

/// The connections of a fence or pane: the stored ones, else those in the context `ctx`.
fn connections_of(state: &BlockState, ctx: u32) -> [bool; 4] {
    stored_connections(state).unwrap_or_else(|| std::array::from_fn(|i| (ctx >> i) & 1 == 1))
}

/// Blocks of the Cube family that a fence or pane does not join.
const NOT_SOLID: &[&str] = &[
    "pumpkin",
    "carved_pumpkin",
    "lit_pumpkin",
    "melon_block",
    "barrier",
];

/// True for a block a fence or pane joins: a cube other than the excluded ones. A name that no
/// name rule claims is a cube (or unknown, which is rare enough to count as one here).
fn is_solid(name: &str) -> bool {
    let n = short_name(name);
    (rule_family(n).is_none() || n == "crafter")
        && !NOT_SOLID.contains(&n)
        && !n.ends_with("shulker_box")
}

/// True for the nether brick fence, the only fence of its own group.
fn is_nether_fence(name: &str) -> bool {
    short_name(name) == "nether_brick_fence"
}

/// The side a fence gate faces, as the Int `direction` stores it: 0 south, 1 west, 2 north, 3 east.
///
/// Most records store it as the Str `minecraft:cardinal_direction` instead; a state with neither
/// faces south.
pub fn gate_direction(state: &BlockState) -> i32 {
    if let Some(PropValue::Int(n)) = property(state, "direction") {
        return n.rem_euclid(4);
    }
    match str_property(state, "minecraft:cardinal_direction") {
        Some("west") => 1,
        Some("north") => 2,
        Some("east") => 3,
        _ => 0,
    }
}

/// True when a fence gate state runs along the axis of `side`: a gate facing south or north
/// (`direction` 0 or 2) runs along x, one facing west or east (1 or 3) along z.
fn gate_runs_along(gate: &BlockState, side: Face) -> bool {
    let along_x = matches!(side, Face::East | Face::West);
    match gate_direction(gate) {
        0 | 2 => along_x,
        1 | 3 => !along_x,
        _ => false,
    }
}

/// True when the fence, pane or bars `state` connects towards `side` to the block `other`.
fn joins(state: &BlockState, side: Face, other: Option<&BlockState>) -> bool {
    let Some(other) = other else {
        return false;
    };
    let Some(family) = rule_family(&other.name) else {
        return is_solid(&other.name);
    };
    match rule_family(&state.name) {
        Some(Family::Fence) => match family {
            Family::Fence => is_nether_fence(&state.name) == is_nether_fence(&other.name),
            Family::FenceGate => gate_runs_along(other, side),
            _ => false,
        },
        Some(Family::PaneBars) => matches!(family, Family::PaneBars | Family::Wall),
        _ => false,
    }
}

/// The connections of a fence, pane or bars state from its neighbours, in [`CONNECTION_SIDES`]
/// order (North, South, East, West); all false for any other state.
///
/// `lookup(dx, dy, dz)` gives the cell at that offset; only layer 0 of the four side neighbours is
/// looked at. A fence connects to a fence of its own group (wooden, or the nether brick fence), to
/// a fence gate that runs along that side, and to a solid block; a pane or bars connects to
/// panes, bars, walls and solid blocks. Solid means a cube, except pumpkins, melons, barriers
/// and shulker boxes.
pub fn computed_connections<'a>(
    state: &BlockState,
    lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>,
) -> [bool; 4] {
    if !matches!(
        rule_family(&state.name),
        Some(Family::Fence | Family::PaneBars)
    ) {
        return [false; 4];
    }
    CONNECTION_SIDES.map(|side| {
        let (dx, dy, dz) = face_offset(side);
        joins(state, side, lookup(dx, dy, dz)[0])
    })
}

/// True for the states whose model depends on the neighbouring cells: stairs without a stored
/// corner, fences, panes, strings and chorus plants without stored connections, water and lava, piston bases, doors and
/// repeaters.
pub fn needs_neighbours(state: &BlockState) -> bool {
    match rule_family(&state.name) {
        Some(Family::Liquid) => true,
        Some(Family::Stairs) => property(state, "minecraft:corner").is_none(),
        Some(Family::Fence | Family::PaneBars) => stored_connections(state).is_none(),
        Some(Family::FlatCover) => {
            short_name(&state.name) == "trip_wire" && stored_connections(state).is_none()
        }
        Some(Family::Piston) => piston_role(&state.name).is_some_and(|(arm, _)| !arm),
        Some(Family::Door) => true,
        Some(Family::RedstoneGate) => is_repeater(&state.name),
        Some(Family::Special) => {
            short_name(&state.name) == "chorus_plant" && !chorus::stored(state)
        }
        _ => false,
    }
}

/// The context value of one state (0 when its neighbours change nothing): the corner of a stair
/// without a stored one ([`Corner::index`]), the connections of a fence, pane or string without stored
/// ones (bit 0 North, 1 South, 2 East, 3 West), for a liquid 1 when it is not full height and has
/// the same liquid above, else its sloped corners (see [`liquid_corner_context`]), 1 for a piston
/// base that is extended (see [`piston_extended`]), the connections of a chorus plant without stored
/// ones (bit `i` for side `i` of [`Face::ALL`]), the open, hinge and direction of a door whose other half
/// is there (see [`door_context`]), or 1 for a locked repeater.
///
/// `lookup(dx, dy, dz)` gives the cell at that offset from the state's own cell.
pub fn context_of<'a>(state: &BlockState, lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>) -> u32 {
    if !needs_neighbours(state) {
        return 0;
    }
    match rule_family(&state.name) {
        Some(Family::Liquid) => {
            liquid_kind(&state.name).map_or(0, |kind| liquid_corner_context(state, kind, lookup))
        }
        Some(Family::Stairs) => computed_corner(state, lookup).index() as u32,
        Some(Family::Fence | Family::PaneBars) => {
            u32::from(connection_bits(computed_connections(state, lookup)))
        }
        // Only a string without stored connections gets here.
        Some(Family::FlatCover) => u32::from(connection_bits(string_connections(lookup))),
        Some(Family::Piston) => u32::from(piston_extended(state, lookup)),
        Some(Family::Door) => door_context(state, lookup),
        Some(Family::RedstoneGate) => u32::from(repeater_locked(state, lookup)),
        // Only a chorus plant without stored connections gets here.
        Some(Family::Special) => chorus::computed(lookup),
        _ => 0,
    }
}

/// The context of a cell: [`context_of`] for each of its layers.
pub fn cell_context<'a>(
    layer0: &BlockState,
    layer1: Option<&BlockState>,
    lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>,
) -> Context {
    Context {
        layer0: context_of(layer0, lookup),
        layer1: layer1.map_or(0, |s| context_of(s, lookup)),
    }
}

/// The `liquid_depth` of a liquid state (0 for a bubble column and for a missing property).
fn liquid_depth(state: &BlockState) -> i32 {
    if short_name(&state.name) == "bubble_column" {
        0
    } else {
        int_property(state, "liquid_depth", 0).clamp(0, 15)
    }
}

/// A rectangle of the cell seen from above, in 1/16 block.
#[derive(Clone, Copy)]
struct Rect {
    x: [f32; 2],
    z: [f32; 2],
}

impl Rect {
    /// The half of the cell on `side`; the whole cell for Up and Down.
    fn half(side: Face) -> Rect {
        let mut r = Rect {
            x: [0.0, 16.0],
            z: [0.0, 16.0],
        };
        match side {
            Face::East => r.x = [8.0, 16.0],
            Face::West => r.x = [0.0, 8.0],
            Face::South => r.z = [8.0, 16.0],
            Face::North => r.z = [0.0, 8.0],
            Face::Up | Face::Down => {}
        }
        r
    }

    /// The quarter of the cell where the halves on `a` and `b` overlap.
    fn quarter(a: Face, b: Face) -> Rect {
        let (a, b) = (Rect::half(a), Rect::half(b));
        Rect {
            x: [a.x[0].max(b.x[0]), a.x[1].min(b.x[1])],
            z: [a.z[0].max(b.z[0]), a.z[1].min(b.z[1])],
        }
    }
}

/// The model of a stair state; `None` when its textures fail to resolve.
///
/// The corner is the stored one, else the one in `ctx`. A bottom stair is a slab (y 0 to 8) with
/// the high boxes (y 8 to 16) on it; an upside-down stair is the same turned over.
fn stairs_model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
    ctx: u32,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let facing = stair_facing(state).unwrap_or(Face::East);
    let corner = stored_corner(state).unwrap_or_else(|| {
        Corner::ALL
            .get(ctx as usize)
            .copied()
            .unwrap_or(Corner::None)
    });
    let upside_down = bool_property(state, "upside_down_bit");
    // Heights of a box that is `lo` to `hi` on a bottom stair.
    let flip = |lo: f32, hi: f32| {
        if upside_down {
            (16.0 - hi, 16.0 - lo)
        } else {
            (lo, hi)
        }
    };
    let (left, right) = (left_of(facing), right_of(facing));
    let side = if matches!(corner, Corner::OuterLeft | Corner::InnerLeft) {
        left
    } else {
        right
    };
    // The high boxes as rectangles, each with the side whose face is hidden by another box.
    let rects: Vec<(Rect, Option<Face>)> = match corner {
        Corner::None => vec![(Rect::half(facing), None)],
        Corner::OuterLeft | Corner::OuterRight => vec![(Rect::quarter(facing, side), None)],
        Corner::InnerLeft | Corner::InnerRight => vec![
            (Rect::half(facing), None),
            (Rect::quarter(opposite(facing), side), Some(facing)),
        ],
    };
    let material = Material::plain(Opacity::Opaque);
    let mut parts = Vec::with_capacity(1 + rects.len());
    let (y0, y1) = flip(0.0, 8.0);
    let (min, max) = ([0.0, y0, 0.0], [16.0, y1, 16.0]);
    let faces = box_faces(name, &entry, min, max, &[])?;
    parts.push(Part::boxed_placed(min, max, faces, material));
    // The face of a high box that rests on the slab is inside the stair.
    let on_slab = if upside_down { Face::Up } else { Face::Down };
    let (y0, y1) = flip(8.0, 16.0);
    for (rect, covered) in rects {
        let (min, max) = ([rect.x[0], y0, rect.z[0]], [rect.x[1], y1, rect.z[1]]);
        let mut hidden = vec![on_slab];
        hidden.extend(covered);
        let faces = box_faces(name, &entry, min, max, &hidden)?;
        parts.push(Part::boxed_placed(min, max, faces, material));
    }
    Some(Model {
        parts,
        fallback: false,
    })
}

/// The low and high corners of a box on the axis of `side`: `along` is its range along that axis
/// (x for East and West, z for North and South), `across` its range on the other horizontal axis
/// and `y` its height range.
fn side_box(side: Face, along: [f32; 2], across: [f32; 2], y: [f32; 2]) -> ([f32; 3], [f32; 3]) {
    if matches!(side, Face::East | Face::West) {
        ([along[0], y[0], across[0]], [along[1], y[1], across[1]])
    } else {
        ([across[0], y[0], along[0]], [across[1], y[1], along[1]])
    }
}

/// The span along the axis of `side` of an arm that reaches the cell edge on `side`: it starts at
/// `inner_high` for East and South, and ends at `inner_low` for West and North.
fn arm_span(side: Face, inner_low: f32, inner_high: f32) -> [f32; 2] {
    match side {
        Face::East | Face::South => [inner_high, 16.0],
        _ => [0.0, inner_low],
    }
}

/// One box of a connected shape: low corner, high corner, the faces left out, and the entry slot
/// that each face takes its texture from.
type Piece<'a> = ([f32; 3], [f32; 3], Vec<Face>, &'a dyn Fn(Face) -> Face);

/// A model of one part per piece, all of `material`; `None` when a face has no texture.
fn box_model(
    name: &str,
    entry: &ResolvedBlock,
    pieces: &[Piece],
    material: Material,
) -> Option<Model> {
    let mut parts = Vec::with_capacity(pieces.len());
    for (min, max, hidden, slot) in pieces {
        let faces = box_faces_by(name, entry, *min, *max, hidden, slot)?;
        parts.push(Part::boxed_placed(*min, *max, faces, material));
    }
    Some(Model {
        parts,
        fallback: false,
    })
}

/// The model of a fence state: a post and, towards each connected side, two bars. The
/// connections are the stored ones, else those in `ctx`. `None` when its textures fail.
fn fence_model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
    ctx: u32,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let same = |face: Face| face;
    let mut pieces: Vec<Piece> = vec![([6.0, 0.0, 6.0], [10.0, 16.0, 10.0], Vec::new(), &same)];
    for (side, on) in CONNECTION_SIDES.into_iter().zip(connections_of(state, ctx)) {
        if !on {
            continue;
        }
        // The bars start at the post: x or z 10 to 16 (or 0 to 6) along the side.
        let along = arm_span(side, 6.0, 10.0);
        for y in [[6.0, 9.0], [12.0, 15.0]] {
            let (min, max) = side_box(side, along, [7.0, 9.0], y);
            pieces.push((min, max, vec![opposite(side)], &same));
        }
    }
    // Some fence textures (bamboo) have holes.
    box_model(name, &entry, &pieces, Material::plain(Opacity::Cutout))
}

/// The model of a pane or bars state: a centre post and, towards each connected side, an arm.
/// The broad faces (and the post's four sides) show the North slot of the entry and the thin
/// edges the East slot. The
/// connections are the stored ones, else those in `ctx`. `None` when its textures fail.
fn pane_model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
    ctx: u32,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    // The post shows the large-face texture on its four sides and the edge on its top and bottom.
    let post_slot = |face: Face| {
        if matches!(face, Face::Up | Face::Down) {
            Face::East
        } else {
            Face::North
        }
    };
    let broad_x = |face: Face| {
        // An arm along x has its broad faces on North and South.
        if matches!(face, Face::North | Face::South) {
            Face::North
        } else {
            Face::East
        }
    };
    let broad_z = |face: Face| {
        if matches!(face, Face::East | Face::West) {
            Face::North
        } else {
            Face::East
        }
    };
    let connections = connections_of(state, ctx);
    let covered: Vec<Face> = CONNECTION_SIDES
        .into_iter()
        .zip(connections)
        .filter_map(|(side, on)| on.then_some(side))
        .collect();
    let mut pieces: Vec<Piece> = vec![(
        [7.0, 0.0, 7.0],
        [9.0, 16.0, 9.0],
        covered.clone(),
        &post_slot,
    )];
    for side in covered {
        let along = arm_span(side, 7.0, 9.0);
        let (min, max) = side_box(side, along, [7.0, 9.0], [0.0, 16.0]);
        let slot: &dyn Fn(Face) -> Face = if matches!(side, Face::East | Face::West) {
            &broad_x
        } else {
            &broad_z
        };
        pieces.push((min, max, vec![opposite(side)], slot));
    }
    let opacity = if name.contains("stained_glass") {
        Opacity::Blend
    } else {
        Opacity::Cutout
    };
    let material = Material {
        ior: if name == "glass_pane" || name.ends_with("stained_glass_pane") {
            1.5
        } else {
            0.0
        },
        ..Material::plain(opacity)
    };
    box_model(name, &entry, &pieces, material)
}

/// The height of a wall arm of the given `wall_connection_type` value; `None` for no arm.
fn wall_arm_height(kind: &str) -> Option<f32> {
    match kind {
        "short" => Some(14.0),
        "tall" => Some(16.0),
        _ => None,
    }
}

/// The model of a wall state: a post when `wall_post_bit` is set (or missing) and an arm of
/// 14 or 16 high on each side that is `short` or `tall`. `None` when its textures fail.
fn wall_model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let same = |face: Face| face;
    let post = property(state, "wall_post_bit").is_none() || bool_property(state, "wall_post_bit");
    let kinds = [
        "wall_connection_type_north",
        "wall_connection_type_south",
        "wall_connection_type_east",
        "wall_connection_type_west",
    ]
    .map(|key| str_property(state, key).and_then(wall_arm_height));
    let mut pieces: Vec<Piece> = Vec::new();
    if post {
        pieces.push(([4.0, 0.0, 4.0], [12.0, 16.0, 12.0], Vec::new(), &same));
    }
    for (i, side) in CONNECTION_SIDES.into_iter().enumerate() {
        let Some(height) = kinds[i] else {
            continue;
        };
        // With a post the arm starts at the post; without one it starts at the cell centre.
        let along = if post {
            arm_span(side, 4.0, 12.0)
        } else {
            arm_span(side, 8.0, 8.0)
        };
        let (min, max) = side_box(side, along, [5.0, 11.0], [0.0, height]);
        // The end towards the centre is inside the post, or against the arm on the other side
        // when that one is as high.
        let opposite_index = CONNECTION_SIDES
            .iter()
            .position(|s| *s == opposite(side))
            .unwrap_or(i);
        let hidden = if post || kinds[opposite_index] == Some(height) {
            vec![opposite(side)]
        } else {
            Vec::new()
        };
        pieces.push((min, max, hidden, &same));
    }
    box_model(name, &entry, &pieces, Material::plain(Opacity::Opaque))
}

/// The model of a fence gate state: two posts, two rails and two short uprights, closed or open
/// (`open_bit`), 3/16 lower when `in_wall_bit` is set. `direction` is the side the gate faces:
/// 0 south, 1 west, 2 north, 3 east. A closed gate runs across that axis; an open one swings its
/// two halves towards the facing side. `None` when its textures fail.
fn gate_model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let same = |face: Face| face;
    let direction = gate_direction(state);
    let open = bool_property(state, "open_bit");
    let drop = if bool_property(state, "in_wall_bit") {
        3.0
    } else {
        0.0
    };
    // The gate is built running along x, facing +z, and turned afterwards. `a` is the coordinate
    // along the gate (x), `b` the one across it (z).
    let along_x = direction % 2 == 0;
    let towards_positive = matches!(direction, 0 | 3);
    // (a range, b range, y range, hidden faces)
    type GateBox = ([f32; 2], [f32; 2], [f32; 2], Vec<Face>);
    let mut boxes: Vec<GateBox> = Vec::new();
    for a in [[0.0, 2.0], [14.0, 16.0]] {
        boxes.push((a, [7.0, 9.0], [5.0, 16.0], Vec::new()));
    }
    if open {
        // Each leaf runs from its post, at distance 1 to 7 from the gate's centre line, towards
        // the facing side; its upright sits at the far end.
        let across = |from: f32, to: f32| {
            let (p, q) = if towards_positive {
                (8.0 + from, 8.0 + to)
            } else {
                (8.0 - to, 8.0 - from)
            };
            [p, q]
        };
        // The face of a leaf that touches its post.
        let at_post = if towards_positive {
            Face::North
        } else {
            Face::South
        };
        for a in [[0.0, 2.0], [14.0, 16.0]] {
            for y in [[6.0, 9.0], [12.0, 15.0]] {
                boxes.push((a, across(1.0, 7.0), y, vec![at_post]));
            }
            boxes.push((a, across(5.0, 7.0), [9.0, 12.0], vec![Face::Up, Face::Down]));
        }
    } else {
        for y in [[6.0, 9.0], [12.0, 15.0]] {
            boxes.push(([2.0, 14.0], [7.0, 9.0], y, vec![Face::West, Face::East]));
        }
        boxes.push((
            [6.0, 8.0],
            [7.0, 9.0],
            [9.0, 12.0],
            vec![Face::Up, Face::Down, Face::East],
        ));
        boxes.push((
            [8.0, 10.0],
            [7.0, 9.0],
            [9.0, 12.0],
            vec![Face::Up, Face::Down, Face::West],
        ));
    }
    let pieces: Vec<Piece> = boxes
        .into_iter()
        .map(|(a, b, y, hidden)| {
            let y = [y[0] - drop, y[1] - drop];
            if along_x {
                ([a[0], y[0], b[0]], [a[1], y[1], b[1]], hidden, &same as _)
            } else {
                // Turned a quarter: x and z swap, so West and North, East and South swap.
                let hidden = hidden
                    .into_iter()
                    .map(|f| match f {
                        Face::West => Face::North,
                        Face::North => Face::West,
                        Face::East => Face::South,
                        Face::South => Face::East,
                        other => other,
                    })
                    .collect();
                ([b[0], y[0], a[0]], [b[1], y[1], a[1]], hidden, &same as _)
            }
        })
        .collect();
    box_model(name, &entry, &pieces, Material::plain(Opacity::Cutout))
}

/// A box lying against `side` of the cell: `depth` is its range measured inwards from that side,
/// `u` and `v` its ranges across it. On a wall `u` is the horizontal range along the wall (x for
/// North and South, z for East and West) and `v` is y; on the floor and ceiling `u` is x and `v` z.
fn against(side: Face, depth: [f32; 2], u: [f32; 2], v: [f32; 2]) -> ([f32; 3], [f32; 3]) {
    let n = match side {
        Face::East | Face::South | Face::Up => [16.0 - depth[1], 16.0 - depth[0]],
        _ => depth,
    };
    match side {
        Face::West | Face::East => ([n[0], v[0], u[0]], [n[1], v[1], u[1]]),
        Face::North | Face::South => ([u[0], v[0], n[0]], [u[1], v[1], n[1]]),
        Face::Up | Face::Down => ([u[0], n[0], v[0]], [u[1], n[1], v[1]]),
    }
}

/// A box part whose faces all show variant `variant` of the `slot` texture of `entry`.
fn slot_part(
    name: &str,
    entry: &ResolvedBlock,
    (min, max): ([f32; 3], [f32; 3]),
    slot: Face,
    variant: usize,
    material: Material,
) -> Option<Part> {
    let faces = box_faces_variant(name, entry, min, max, &[], &|_| slot, variant)?;
    Some(Part::boxed_placed(min, max, faces, material))
}

/// A model of the given parts.
fn parts_model(parts: Vec<Part>) -> Model {
    Model {
        parts,
        fallback: false,
    }
}

/// The side of the cell that holds a torch with this `torch_facing_direction` (the name is the
/// side it stands against); `top`, `unknown` and anything else mean it stands on the block below.
fn torch_side(state: &BlockState) -> Face {
    match str_property(state, "torch_facing_direction") {
        Some("north") => Face::North,
        Some("south") => Face::South,
        Some("east") => Face::East,
        Some("west") => Face::West,
        _ => Face::Down,
    }
}

/// The angle a wall torch and a lever handle lean, in radians.
const TORCH_LEAN: f32 = 22.5 * std::f32::consts::PI / 180.0;
const LEVER_LEAN: f32 = std::f32::consts::FRAC_PI_4;

/// A torch stick (a box with the image `image`): every face shows the part of the torch image
/// where the stick is drawn, for a stick of `height` pixels (its top is at image row 6).
fn stick_part(image: &str, min: [f32; 3], max: [f32; 3], with_bottom: bool) -> Part {
    let faces = Face::ALL.map(|face| {
        if face == Face::Down && !with_bottom {
            return None;
        }
        let mut f = ModelFace::new(image);
        let height = max[1] - min[1];
        f.uv = match face {
            Face::Up => [7.0, 6.0, 9.0, 8.0],
            Face::Down => [7.0, 14.0, 9.0, 16.0],
            _ => [7.0, 6.0, 9.0, 6.0 + height],
        };
        // Faces on the cell boundary cull against the neighbour on that side.
        let on_edge = match face {
            Face::Up => max[1] == 16.0,
            Face::Down => min[1] == 0.0,
            Face::North => min[2] == 0.0,
            Face::South => max[2] == 16.0,
            Face::East => max[0] == 16.0,
            Face::West => min[0] == 0.0,
        };
        f.cull = on_edge.then_some(face);
        Some(f)
    });
    Part::boxed(min, max, faces, Material::plain(Opacity::Cutout))
}

/// The ring of red pixels around the head of a lit redstone torch whose stick is `min` to `max`;
/// empty for any other image. Each side of the stick goes on as a sheet in its own plane with
/// what the image shows left, right and above of it. Each piece is a flat box with one face, so
/// that it can be turned or leaned like the stick before [`as_quads`] makes it a quad.
fn red_ring(image: &str, min: [f32; 3], max: [f32; 3]) -> Vec<Part> {
    if image != TORCH_ON {
        return Vec::new();
    }
    let sides = [Face::North, Face::South, Face::West, Face::East];
    // The image rectangles beside the head (two columns) and above it.
    let pieces = [
        [6.0, 5.0, 7.0, 9.0],
        [9.0, 5.0, 10.0, 9.0],
        [7.0, 5.0, 9.0, 6.0],
    ];
    sides
        .into_iter()
        .flat_map(|side| pieces.map(|uv| (side, uv)))
        .map(|(side, uv)| {
            // The axis the image columns run along, whether they run upwards on it, and the
            // plane of the side on the other axis.
            let (along, forward, across, plane) = match side {
                Face::North => (0, false, 2, min[2]),
                Face::South => (0, true, 2, max[2]),
                Face::West => (2, true, 0, min[0]),
                _ => (2, false, 0, max[0]),
            };
            let (mut low, mut high) = (min, max);
            (low[across], high[across]) = (plane, plane);
            // Column 7 and row 6 are the stick's first column and its top.
            (low[along], high[along]) = if forward {
                (min[along] + uv[0] - 7.0, min[along] + uv[2] - 7.0)
            } else {
                (max[along] - uv[2] + 7.0, max[along] - uv[0] + 7.0)
            };
            (low[1], high[1]) = (max[1] - (uv[3] - 6.0), max[1] - (uv[1] - 6.0));
            let mut face = ModelFace::new(image);
            face.uv = uv;
            let mut faces: [Option<ModelFace>; 6] = Default::default();
            faces[side.index()] = Some(face);
            Part::boxed(low, high, faces, Material::plain(Opacity::Cutout))
        })
        .collect()
}

/// The faces of boxes as quads, turned by `angle` about `axis` through `pivot`.
fn as_quads(boxes: &[Part], pivot: [f32; 3], axis: [f32; 3], angle: f32) -> Vec<Part> {
    boxes
        .iter()
        .flat_map(|b| tilted_box(b, pivot, axis, angle))
        .collect()
}

/// The model of a torch state: a 2 x 10 x 2 stick upright on the floor, or leaning 22.5 degrees
/// away from its wall side with the middle of its bottom end on the wall at about y 3.1. Every face
/// shows the part of the torch image where the torch is drawn.
fn torch_model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let image = slot_image(&entry, Face::North, 0)?;
    let side = torch_side(state);
    if side == Face::Down {
        let (min, max) = against(side, [0.0, 10.0], [7.0, 9.0], [7.0, 9.0]);
        let mut parts = vec![stick_part(&image, min, max, true)];
        let ring = red_ring(&image, min, max);
        parts.extend(as_quads(&ring, [8.0; 3], [0.0, 1.0, 0.0], 0.0));
        return Some(parts_model(parts));
    }
    let (min, max) = against(side, [0.0, 2.0], [7.0, 9.0], [3.5, 13.5]);
    let stick = stick_part(&image, min, max, true);
    // Turn about the bottom edge on the wall; the top moves away from the wall.
    let (pivot, axis, angle) = match side {
        Face::North => ([8.0, 3.5, 0.0], [1.0, 0.0, 0.0], TORCH_LEAN),
        Face::South => ([8.0, 3.5, 16.0], [1.0, 0.0, 0.0], -TORCH_LEAN),
        Face::East => ([16.0, 3.5, 8.0], [0.0, 0.0, 1.0], TORCH_LEAN),
        _ => ([0.0, 3.5, 8.0], [0.0, 0.0, 1.0], -TORCH_LEAN),
    };
    let mut parts = tilted_box(&stick, pivot, axis, angle);
    parts.extend(as_quads(&red_ring(&image, min, max), pivot, axis, angle));
    // Push the stick into the wall until the middle of its bottom end, half its width times the
    // cosine of the lean out, is on the wall. A ray only meets what is inside the torch's own
    // cell, so the part in the wall is cut off at the wall plane.
    let (x, y, z) = face_offset(side);
    let shift = [x, y, z].map(|v| v as f32 * TORCH_LEAN.cos());
    for part in &mut parts {
        if let Shape::Quad { corners, .. } = &mut part.shape {
            for corner in corners {
                *corner = std::array::from_fn(|k| corner[k] + shift[k]);
            }
        }
    }
    Some(parts_model(parts))
}

/// The side of the cell that holds a button with this `facing_direction` (0 hangs from the ceiling,
/// 1 stands on the floor, 2 to 5 are on the south, north, east and west walls).
fn button_side(facing: i32) -> Face {
    match facing {
        0 => Face::Up,
        2 => Face::South,
        3 => Face::North,
        4 => Face::East,
        5 => Face::West,
        _ => Face::Down,
    }
}

/// The side that holds a lever with this `lever_direction`, and whether the base of a lever on the
/// floor or ceiling is long along z (its handle swings along z). On the floor and ceiling the axis
/// in the name is the other one: `*_north_south` swings along x, `*_east_west` along z. A lever on
/// a wall is named by the way it points, so the wall is on the other side.
fn lever_placement(state: &BlockState) -> (Face, bool) {
    match str_property(state, "lever_direction") {
        Some("east") => (Face::West, true),
        Some("west") => (Face::East, true),
        Some("south") => (Face::North, true),
        Some("north") => (Face::South, true),
        Some("up_east_west") => (Face::Down, true),
        Some("down_north_south") => (Face::Up, false),
        Some("down_east_west") => (Face::Up, true),
        // up_north_south, and anything unknown.
        _ => (Face::Down, false),
    }
}

/// The side a lever handle on the floor or ceiling leans to when it is on, for a base that is long
/// along z (the handle leans along z) or along x; off leans the other way. One constant per axis.
/// The x one is proven (`up_north_south` off leans west); the z one is not.
const LEVER_ON_LEAN_Z: Face = Face::South;
const LEVER_ON_LEAN_X: Face = Face::East;

/// The unit direction the free end of a lever handle leans to. On a wall it leans up when off and
/// down when on; on the floor or ceiling along the base's long axis, see [`LEVER_ON_LEAN_Z`].
fn lever_lean(side: Face, along_z: bool, on: bool) -> [f32; 3] {
    let towards = if matches!(side, Face::Up | Face::Down) {
        let on_side = if along_z {
            LEVER_ON_LEAN_Z
        } else {
            LEVER_ON_LEAN_X
        };
        if on { on_side } else { opposite(on_side) }
    } else if on {
        Face::Down
    } else {
        Face::Up
    };
    let (x, y, z) = face_offset(towards);
    [x as f32, y as f32, z as f32]
}

/// The side that holds a tripwire hook with this `direction` (0 north, 1 east, 2 south, 3 west).
fn hook_side(direction: i32) -> Face {
    match direction.rem_euclid(4) {
        0 => Face::North,
        1 => Face::East,
        2 => Face::South,
        _ => Face::West,
    }
}

/// The model of a button, pressure plate, lever or tripwire hook state; `None` when its textures
/// fail to resolve.
fn attached_model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let opaque = Material::plain(Opacity::Opaque);
    let cutout = Material::plain(Opacity::Cutout);
    // Every state of these blocks has one texture key (except the lever and the hook, which pick
    // a slot per part), so any slot will do.
    let any = Face::North;
    if name == "lever" {
        let (side, along_z) = lever_placement(state);
        // The base is 6 x 8 x 3; on the floor and ceiling its long side runs along the handle.
        let (u, v) = if matches!(side, Face::Up | Face::Down) && !along_z {
            ([4.0, 12.0], [5.0, 11.0])
        } else {
            ([5.0, 11.0], [4.0, 12.0])
        };
        // The base shows the East slot, the handle the others.
        let base = slot_part(
            name,
            &entry,
            against(side, [0.0, 3.0], u, v),
            Face::East,
            0,
            opaque,
        )?;
        // The handle is 2 x 2 x 10 and turns about the centre of the base, 1 px in from the
        // holding surface, along the base's long axis.
        let handle = slot_part(
            name,
            &entry,
            against(side, [1.0, 11.0], [7.0, 9.0], [7.0, 9.0]),
            Face::Up,
            0,
            cutout,
        )?;
        let (pivot, _) = against(side, [1.0, 1.0], [8.0, 8.0], [8.0, 8.0]);
        let on = bool_property(state, "open_bit");
        let lean = lever_lean(side, along_z, on);
        let into: [f32; 3] = {
            let (x, y, z) = face_offset(side);
            [-x as f32, -y as f32, -z as f32]
        };
        let axis = [
            into[1] * lean[2] - into[2] * lean[1],
            into[2] * lean[0] - into[0] * lean[2],
            into[0] * lean[1] - into[1] * lean[0],
        ];
        let mut parts = vec![base];
        parts.extend(tilted_box(&handle, pivot, axis, LEVER_LEAN));
        return Some(parts_model(parts));
    }
    if name == "tripwire_hook" {
        return hook::model(resolve, name, state);
    }
    if name.ends_with("pressure_plate") {
        let height = if int_property(state, "redstone_signal", 0) > 0 {
            0.5
        } else {
            1.0
        };
        let (min, max) = ([1.0, 0.0, 1.0], [15.0, height, 15.0]);
        let plate = slot_part(name, &entry, (min, max), any, 0, opaque)?;
        return Some(parts_model(vec![plate]));
    }
    // A button: 6 x 4, 2 deep (1 deep when pressed), centred on its side.
    let side = button_side(int_property(state, "facing_direction", 1));
    let depth = if bool_property(state, "button_pressed_bit") {
        1.0
    } else {
        2.0
    };
    let button = slot_part(
        name,
        &entry,
        against(side, [0.0, depth], [5.0, 11.0], [6.0, 10.0]),
        any,
        0,
        opaque,
    )?;
    Some(parts_model(vec![button]))
}

/// The wooden doors that share the keys `door_lower` and `door_upper`, in the order of those
/// keys' variants. Every other door has a key of its own with one variant.
const WOODEN_DOORS: [&str; 7] = [
    "wooden_door",
    "spruce_door",
    "birch_door",
    "jungle_door",
    "acacia_door",
    "dark_oak_door",
    "iron_door",
];

/// The side of the cell a closed door stands on, for its direction (0 south, 1 west, 2 north,
/// 3 east, as [`gate_direction`] reads it).
///
/// The data shows the door plane running along z for south and north and along x for west and
/// east, so the door stands on the east or west side for south and north, and on the north or
/// south side for west and east. Which of the two it is, is our rule: the side a quarter turn
/// clockwise (seen from above) from the direction. To be checked against the game.
fn door_closed_side(direction: i32) -> Face {
    match direction.rem_euclid(4) {
        0 => Face::West,
        1 => Face::North,
        2 => Face::East,
        _ => Face::South,
    }
}

// The bits of a door context; any joined door has `DOOR_JOINED` set, so it is never 0.
const DOOR_JOINED: u32 = 1;
const DOOR_OPEN: u32 = 2;
const DOOR_HINGE: u32 = 4;
/// The direction sits above the three flag bits.
const DOOR_DIRECTION_SHIFT: u32 = 3;

/// The context of a door half: 0 without its other half (same name, the other `upper_block_bit`,
/// in either layer of the cell above or below), else the joined door. Each half stores only part
/// of the truth: open and direction are read from the lower half, the hinge from the upper.
fn door_context<'a>(state: &BlockState, lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>) -> u32 {
    let upper = bool_property(state, "upper_block_bit");
    let other = lookup(0, if upper { -1 } else { 1 }, 0)
        .into_iter()
        .flatten()
        .find(|s| {
            short_name(&s.name) == short_name(&state.name)
                && bool_property(s, "upper_block_bit") != upper
        });
    let Some(other) = other else {
        return 0;
    };
    let (low, high) = if upper {
        (other, state)
    } else {
        (state, other)
    };
    let mut ctx = DOOR_JOINED | ((gate_direction(low) as u32) << DOOR_DIRECTION_SHIFT);
    if bool_property(low, "open_bit") {
        ctx |= DOOR_OPEN;
    }
    if bool_property(high, "door_hinge_bit") {
        ctx |= DOOR_HINGE;
    }
    ctx
}

/// The model of a door state: a 3-thick box over a full face, closed on [`door_closed_side`], or
/// open on the side a quarter turn clockwise from it (counter-clockwise when the hinge bit is
/// set). The lower half shows the Down slot, the upper half the North slot. The two broad faces
/// mirror each other, so that the hinges of the image are at the same end on both. Open, hinge and direction come from the context of [`door_context`], or from the
/// state alone in context 0. `None` when its textures fail to resolve.
fn door_model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
    ctx: u32,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let (direction, hinge, open) = if ctx & DOOR_JOINED != 0 {
        (
            (ctx >> DOOR_DIRECTION_SHIFT) as i32,
            ctx & DOOR_HINGE != 0,
            ctx & DOOR_OPEN != 0,
        )
    } else {
        (
            gate_direction(state),
            bool_property(state, "door_hinge_bit"),
            bool_property(state, "open_bit"),
        )
    };
    let closed = door_closed_side(direction);
    let side = if !open {
        closed
    } else if hinge {
        left_of(closed)
    } else {
        right_of(closed)
    };
    let slot = if bool_property(state, "upper_block_bit") {
        Face::North
    } else {
        Face::Down
    };
    let variant = WOODEN_DOORS.iter().position(|n| *n == name).unwrap_or(0);
    let mut part = slot_part(
        name,
        &entry,
        against(side, [0.0, 3.0], [0.0, 16.0], [0.0, 16.0]),
        slot,
        variant,
        Material::plain(Opacity::Cutout),
    )?;
    // The end of the plane with the hinges: towards the open side when closed, and towards the
    // closed side when open.
    let swing = if hinge {
        left_of(closed)
    } else {
        right_of(closed)
    };
    let hinge_end = if open { closed } else { swing };
    if let Shape::Box { faces, .. } = &mut part.shape {
        if hinge {
            for f in faces.iter_mut().flatten() {
                f.uv = [16.0 - f.uv[0], f.uv[1], 16.0 - f.uv[2], f.uv[3]];
            }
        }
        // The image has its hinges on the left; `right_of(face)` is the left of a viewer.
        for face in [side, opposite(side)] {
            if let Some(f) = faces[face.index()].as_mut() {
                let (from, to) = if right_of(face) == hinge_end {
                    (0.0, 16.0)
                } else {
                    (16.0, 0.0)
                };
                (f.uv[0], f.uv[2]) = (from, to);
            }
        }
    }
    Some(parts_model(vec![part]))
}

/// The side an open trapdoor with this `direction` stands against (0 west, 1 east, 2 north,
/// 3 south).
fn trapdoor_side(direction: i32) -> Face {
    match direction.rem_euclid(4) {
        0 => Face::West,
        1 => Face::East,
        2 => Face::North,
        _ => Face::South,
    }
}

/// The model of a trapdoor state: a 3-thick slab on the floor of the cell (the top when
/// `upside_down_bit` is set), or, open, a 3-thick full face against [`trapdoor_side`].
fn trapdoor_model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let side = if bool_property(state, "open_bit") {
        trapdoor_side(int_property(state, "direction", 0))
    } else if bool_property(state, "upside_down_bit") {
        Face::Up
    } else {
        Face::Down
    };
    let part = slot_part(
        name,
        &entry,
        against(side, [0.0, 3.0], [0.0, 16.0], [0.0, 16.0]),
        Face::North,
        0,
        Material::plain(Opacity::Cutout),
    )?;
    Some(parts_model(vec![part]))
}

/// The side that holds a coral wall fan with this `coral_direction`.
fn fan_side(direction: i32) -> Face {
    match direction.rem_euclid(4) {
        0 => Face::East,
        1 => Face::West,
        2 => Face::South,
        _ => Face::North,
    }
}

/// The model of a coral wall fan state: one quad as wide as the cell, leaning out from its holding
/// side (y 4 at the side, y 12 and 8 out from it). `None` when its textures fail to resolve.
fn wall_fan_model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let side = fan_side(int_property(state, "coral_direction", 0));
    let (face, _) = flat_face(&entry, Face::Up)?;
    // The corners of the full face on the side, seen from inside the cell; the top two move out
    // from the side to the middle of the cell and up to y 12, the bottom two stay on the side.
    let mut corners = side_corners(side, 0.0);
    let out = matches!(side, Face::East | Face::West);
    for (i, c) in corners.iter_mut().enumerate() {
        c[1] = if i < 2 { 12.0 } else { 4.0 };
        if i < 2 {
            c[if out { 0 } else { 2 }] = 8.0;
        }
    }
    let part = Part::quad(corners, face, Material::plain(Opacity::Cutout));
    Some(parts_model(vec![part]))
}

/// A texture slot and variant index chosen for a plant.
struct Pick {
    /// The face of the `blocks.json` entry whose variants are used.
    slot: Face,
    /// The variant index (clamped to the list; the first variant when it does not exist).
    variant: usize,
}

impl Pick {
    fn new(slot: Face, variant: usize) -> Pick {
        Pick { slot, variant }
    }
}

/// A Str property, if present.
fn str_property<'a>(state: &'a BlockState, key: &str) -> Option<&'a str> {
    match property(state, key) {
        Some(PropValue::Str(s)) => Some(s),
        _ => None,
    }
}

/// A Bool property; false when missing or of another type.
fn bool_property(state: &BlockState, key: &str) -> bool {
    matches!(property(state, key), Some(PropValue::Bool(true)))
}

/// `growth * n / divisor` as an index below `n` (a negative growth counts as 0).
fn growth_index(growth: i32, n: usize, divisor: usize) -> usize {
    (growth.max(0) as usize * n / divisor).min(n.saturating_sub(1))
}

fn is_amethyst(name: &str) -> bool {
    name == "amethyst_cluster" || name.ends_with("_amethyst_bud")
}

/// The face the `minecraft:block_face` property names; up when missing or unknown.
fn block_face(state: &BlockState) -> Face {
    match str_property(state, "minecraft:block_face") {
        Some("down") => Face::Down,
        Some("north") => Face::North,
        Some("south") => Face::South,
        Some("east") => Face::East,
        Some("west") => Face::West,
        _ => Face::Up,
    }
}

/// The texture slot and variant of a plant state, by our own rules (see the task notes in the
/// decisions log); `count` gives the number of variants of a slot, for the growth rules.
fn plant_pick(name: &str, state: &BlockState, count: &dyn Fn(Face) -> usize) -> Pick {
    let up = Pick::new(Face::Up, 0);
    let growth = int_property(state, "growth", 0);
    match name {
        "tallgrass" => {
            let index = match str_property(state, "tall_grass_type") {
                Some("tall") => 1,
                Some("fern") => 2,
                Some("snow") => 3,
                _ => 0,
            };
            Pick::new(Face::Up, index)
        }
        "seagrass" => Pick::new(
            match str_property(state, "sea_grass_type") {
                Some("double_bot") => Face::Down,
                Some("double_top") => Face::North,
                _ => Face::Up,
            },
            0,
        ),
        "kelp" => Pick::new(Face::North, 0),
        "pointed_dripstone" | "sulfur_spike" => {
            let slot = match str_property(state, "dripstone_thickness") {
                Some("tip") => Face::North,
                Some("frustum") => Face::Down,
                Some("middle") => Face::South,
                Some("merge") => Face::West,
                _ => Face::Up,
            };
            // The lists are [hanging, standing].
            Pick::new(slot, usize::from(!bool_property(state, "hanging")))
        }
        "cave_vines_body_with_berries" | "cave_vines_head_with_berries" => Pick::new(Face::Up, 1),
        "mangrove_propagule" => Pick::new(Face::Up, usize::from(bool_property(state, "hanging"))),
        "pale_hanging_moss" => Pick::new(Face::Up, usize::from(bool_property(state, "tip"))),
        "sapling" => {
            let kinds = ["oak", "spruce", "birch", "jungle", "acacia", "dark_oak"];
            let index = str_property(state, "sapling_type")
                .and_then(|t| kinds.iter().position(|k| *k == t))
                .unwrap_or(0);
            Pick::new(Face::Up, index)
        }
        "double_plant" | "tall_grass" | "large_fern" | "sunflower" | "lilac" | "rose_bush"
        | "peony" | "tall_dry_grass" | "pitcher_plant" => {
            let slot = if bool_property(state, "upper_block_bit") {
                Face::Up
            } else {
                Face::Down
            };
            let kinds = ["sunflower", "syringa", "grass", "fern", "rose", "paeonia"];
            let index = match str_property(state, "double_plant_type") {
                Some(t) if name == "double_plant" => {
                    kinds.iter().position(|k| *k == t).unwrap_or(0)
                }
                _ => 0,
            };
            Pick::new(slot, index)
        }
        "wheat" | "carrots" | "potatoes" | "beetroot" => {
            Pick::new(Face::Up, growth_index(growth, count(Face::Up), 8))
        }
        "nether_wart" => {
            let age = int_property(state, "age", 0);
            Pick::new(Face::Up, growth_index(age, count(Face::Up), 4))
        }
        "torchflower_crop" => Pick::new(Face::Up, growth_index(growth, count(Face::Up), 8)),
        "sweet_berry_bush" => Pick::new(
            match growth {
                ..=0 => Face::Down,
                1 => Face::Up,
                2 => Face::North,
                _ => Face::South,
            },
            0,
        ),
        _ => up,
    }
}

/// The tint of a plant state (first guesses, to be checked against screenshots).
fn plant_tint(name: &str, state: &BlockState, variant: &TextureVariant) -> Tint {
    let grass = match name {
        "short_grass" | "fern" | "tall_grass" | "large_fern" | "reeds" | "bush" => true,
        "tallgrass" => str_property(state, "tall_grass_type") != Some("snow"),
        "double_plant" => matches!(
            str_property(state, "double_plant_type"),
            Some("grass" | "fern")
        ),
        _ => false,
    };
    if grass {
        return Tint::Grass;
    }
    if matches!(name, "melon_stem" | "pumpkin_stem") {
        let g = int_property(state, "growth", 0).clamp(0, 7) as u8;
        return Tint::Fixed(Rgb([g * 32, 255 - g * 8, g * 4]));
    }
    variant.tint.map_or(Tint::None, Tint::Fixed)
}

/// The model of a plant state (cross, crop or double plant); `None` when its textures fail to
/// resolve or the chosen slot has no variant.
fn plant_model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    family: Family,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let count = |face: Face| entry.textures.face(face).variants.len();
    let pick = plant_pick(name, state, &count);
    let texture = entry.textures.face(pick.slot);
    let variant = texture
        .variants
        .get(pick.variant)
        .or_else(|| texture.variants.first())?;
    let mut face = ModelFace::new(variant.image.clone());
    face.tint = plant_tint(name, state, variant);
    face.isotropic = texture.isotropic;
    // Upright plants are lit as if facing up; amethyst clusters are not plants.
    let material = Material {
        shade_up: !is_amethyst(name),
        ..Material::plain(Opacity::Cutout)
    };
    if family == Family::Crop
        && matches!(
            name,
            "wheat" | "carrots" | "potatoes" | "beetroot" | "nether_wart"
        )
    {
        return Some(model_of(crop(&face), material));
    }
    let height = if matches!(name, "melon_stem" | "pumpkin_stem") {
        let growth = int_property(state, "growth", 0).clamp(0, 7);
        2.0 * (growth + 1) as f32
    } else {
        16.0
    };
    if name == "pitcher_plant" {
        return pitcher_plant(&entry, pick.slot, material);
    }
    let model = model_of(cross(height, &face), material);
    if is_amethyst(name) {
        model.turned_up(block_face(state))
    } else {
        Some(model)
    }
}

/// A grown pitcher plant. Its lower image leaves 5 rows free at the bottom, so the plant stands
/// that much lower: the lower cell ends with the foot of the upper image.
fn pitcher_plant(entry: &ResolvedBlock, half: Face, material: Material) -> Option<Model> {
    // The crossed planes of a half's image: its rows `v0` to `v1` between the heights `y`.
    let planes = |slot: Face, [y0, y1]: [f32; 2], [v0, v1]: [f32; 2]| {
        let image = entry.textures.face(slot).variants.first()?.image.clone();
        Some(cross(16.0, &ModelFace::new(image)).map(|mut shape| {
            if let Shape::Quad { corners, face } = &mut shape {
                *corners = corners.map(|[x, y, z]| [x, if y > 0.0 { y1 } else { y0 }, z]);
                face.uv = [0.0, v0, 16.0, v1];
            }
            Part { shape, material }
        }))
    };
    let mut parts = planes(half, [0.0, 11.0], [0.0, 11.0])?.to_vec();
    if half == Face::Down {
        // The upper image's lowest 5 rows.
        parts.extend(planes(Face::Up, [11.0, 16.0], [11.0, 16.0])?);
    }
    Some(Model {
        parts,
        fallback: false,
    })
}

/// How far a flat cover is set in from the side of its cell, in 1/16 block.
const INSET: f32 = 0.4;

/// The corners of a full 16 x 16 quad parallel to `side` of the cell, `inset` away from it.
///
/// The quad is seen from inside the cell: its image top is towards +y on the four sides and
/// towards North on Up and Down. So on South the image `u` runs along -x, as it does on the North
/// face of a block seen from outside. Corners are in the order top-left, top-right, bottom-right,
/// bottom-left as that viewer sees them, so the front side faces into the cell.
fn side_corners(side: Face, inset: f32) -> [[f32; 3]; 4] {
    let far = 16.0 - inset;
    match side {
        Face::South => [
            [16.0, 16.0, far],
            [0.0, 16.0, far],
            [0.0, 0.0, far],
            [16.0, 0.0, far],
        ],
        Face::North => [
            [0.0, 16.0, inset],
            [16.0, 16.0, inset],
            [16.0, 0.0, inset],
            [0.0, 0.0, inset],
        ],
        Face::East => [
            [far, 16.0, 0.0],
            [far, 16.0, 16.0],
            [far, 0.0, 16.0],
            [far, 0.0, 0.0],
        ],
        Face::West => [
            [inset, 16.0, 16.0],
            [inset, 16.0, 0.0],
            [inset, 0.0, 0.0],
            [inset, 0.0, 16.0],
        ],
        // Seen from below, looking up.
        Face::Up => [
            [16.0, far, 0.0],
            [0.0, far, 0.0],
            [0.0, far, 16.0],
            [16.0, far, 16.0],
        ],
        // Seen from above, looking down.
        Face::Down => [
            [0.0, inset, 0.0],
            [16.0, inset, 0.0],
            [16.0, inset, 16.0],
            [0.0, inset, 16.0],
        ],
    }
}

/// The corners of a horizontal quad at height `y`, seen from above with North at the image top.
fn flat_corners(y: f32) -> [[f32; 3]; 4] {
    side_corners(Face::Down, y)
}

/// How high in 1/16 block a rail lies above what carries it, as redstone wire does.
const RAIL_Y: f32 = 0.25;

/// The corners of a quad that rises one block towards `high` (a side face): from [`RAIL_Y`] at
/// the low edge to one block more at the high edge. The image top is at the high edge; the viewer is above.
fn slope_corners(high: Face) -> [[f32; 3]; 4] {
    let (lo, hi) = (RAIL_Y, 16.0 + RAIL_Y);
    match high {
        Face::East => [
            [16.0, hi, 0.0],
            [16.0, hi, 16.0],
            [0.0, lo, 16.0],
            [0.0, lo, 0.0],
        ],
        Face::West => [
            [0.0, hi, 16.0],
            [0.0, hi, 0.0],
            [16.0, lo, 0.0],
            [16.0, lo, 16.0],
        ],
        Face::North => [
            [0.0, hi, 0.0],
            [16.0, hi, 0.0],
            [16.0, lo, 16.0],
            [0.0, lo, 16.0],
        ],
        _ => [
            [16.0, hi, 16.0],
            [0.0, hi, 16.0],
            [0.0, lo, 0.0],
            [16.0, lo, 0.0],
        ],
    }
}

/// The side of the cell that holds a ladder with this `facing_direction` (2 north, 3 south,
/// 4 west, 5 east is the way it faces; it sits on the opposite side). Anything else: South.
fn ladder_side(facing: i32) -> Face {
    match facing {
        3 => Face::North,
        4 => Face::East,
        5 => Face::West,
        _ => Face::South,
    }
}

/// The sides a vine has leaves on: bit 1 South, 2 West, 4 North, 8 East; no bit set means it
/// hangs from the block above.
fn vine_sides(bits: i32) -> Vec<Face> {
    let sides: Vec<Face> = [
        (1, Face::South),
        (2, Face::West),
        (4, Face::North),
        (8, Face::East),
    ]
    .into_iter()
    .filter(|(bit, _)| bits & bit != 0)
    .map(|(_, side)| side)
    .collect();
    if sides.is_empty() {
        vec![Face::Up]
    } else {
        sides
    }
}

/// The sides of a multi-face block (glow lichen, sculk vein, resin clump): bit 1 Down, 2 Up,
/// 4 South, 8 West, 16 North, 32 East.
fn multi_face_sides(bits: i32) -> Vec<Face> {
    [
        (1, Face::Down),
        (2, Face::Up),
        (4, Face::South),
        (8, Face::West),
        (16, Face::North),
        (32, Face::East),
    ]
    .into_iter()
    .filter(|(bit, _)| bits & bit != 0)
    .map(|(_, side)| side)
    .collect()
}

/// The clockwise turn of a ground cover for its `minecraft:cardinal_direction`, as seen from
/// above (the same turns as the Up face of a block with a front).
fn cover_rotation(state: &BlockState) -> u16 {
    match str_property(state, "minecraft:cardinal_direction") {
        Some("west") => 90,
        Some("north") => 180,
        Some("east") => 270,
        _ => 0,
    }
}

/// The face of a flat quad showing variant 0 of the `slot` texture, and that variant's tint
/// colour.
fn flat_face(entry: &ResolvedBlock, slot: Face) -> Option<(ModelFace, Option<Rgb>)> {
    let texture = entry.textures.face(slot);
    let variant = texture.variants.first()?;
    let mut face = ModelFace::new(variant.image.clone());
    face.isotropic = texture.isotropic;
    Some((face, variant.tint))
}

/// The height of a strand of string and its two edges across, in 1/16 block. A string on the
/// ground or tied to hooks lies the same way.
const STRING_Y: f32 = 3.5;
const STRING_EDGES: [f32; 2] = [7.75, 8.25];

/// One quad of a strand along x or z, between two ends `[x or z, height]`, the lower coordinate
/// first. Along x the image runs towards east with its first row on the north side; along z it
/// runs towards north with its first row on the west side.
fn strand(along_x: bool, [a, ya]: [f32; 2], [b, yb]: [f32; 2], face: &ModelFace) -> Shape {
    let [lo, hi] = STRING_EDGES;
    let corners = if along_x {
        [[a, ya, lo], [b, yb, lo], [b, yb, hi], [a, ya, hi]]
    } else {
        [[lo, yb, b], [lo, ya, a], [hi, ya, a], [hi, yb, b]]
    };
    Shape::Quad {
        corners,
        face: face.clone(),
    }
}

/// The strands of a string joined on `sides` (North, South, East, West). A strand is one quad per
/// quarter of the cell, as each quarter shows the whole width of the two rows of `face`.
///
/// Each joined side reaches the middle. A single joined side goes one quarter further, and a
/// string joined nowhere crosses the cell from north to south.
fn string_strands(face: &ModelFace, sides: [bool; 4]) -> Vec<Shape> {
    let [n, s, e, w] = sides;
    // The quarters drawn, from low to high x and z.
    let mut along_x = [w, w, e, e];
    let mut along_z = [n, n, s, s];
    match sides.iter().filter(|on| **on).count() {
        0 => along_z = [true; 4],
        1 => {
            along_x[1] |= e;
            along_x[2] |= w;
            along_z[1] |= s;
            along_z[2] |= n;
        }
        _ => {}
    }
    let y = STRING_Y;
    let mut shapes = Vec::new();
    for quarter in 0..4 {
        let a = quarter as f32 * 4.0;
        let b = a + 4.0;
        if along_x[quarter] {
            shapes.push(strand(true, [a, y], [b, y], face));
        }
        if along_z[quarter] {
            shapes.push(strand(false, [a, y], [b, y], face));
        }
    }
    shapes
}

/// The sides a string without stored connections joins, in [`CONNECTION_SIDES`] order: those with
/// a string, or with a hook that faces this one (it is held on the side of its cell away from it).
fn string_connections<'a>(lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>) -> [bool; 4] {
    CONNECTION_SIDES.map(|side| {
        let (dx, dy, dz) = face_offset(side);
        lookup(dx, dy, dz)[0].is_some_and(|other| match short_name(&other.name) {
            "trip_wire" => true,
            "tripwire_hook" => hook_side(int_property(other, "direction", 0)) == side,
            _ => false,
        })
    })
}

/// The model of a flat cover or rail state; `None` when its textures fail to resolve.
fn flat_model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
    ctx: u32,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let material = Material::plain(Opacity::Cutout);
    let one = |corners: [[f32; 3]; 4], face: ModelFace| Model {
        parts: vec![Part::quad(corners, face, material)],
        fallback: false,
    };
    match name {
        "rail" | "golden_rail" | "detector_rail" | "activator_rail" => {
            let direction = int_property(state, "rail_direction", 0);
            let curve = name == "rail" && (6..=9).contains(&direction);
            let slot = if name == "rail" {
                if curve { Face::Up } else { Face::Down }
            } else if bool_property(state, "rail_data_bit") {
                Face::Up
            } else {
                Face::Down
            };
            let (mut face, _) = flat_face(&entry, slot)?;
            let corners = match direction {
                1 => {
                    face.rotation = 90;
                    flat_corners(RAIL_Y)
                }
                2 => slope_corners(Face::East),
                3 => slope_corners(Face::West),
                4 => slope_corners(Face::North),
                5 => slope_corners(Face::South),
                6..=9 if curve => {
                    face.rotation = 90 * (direction as u16 - 6);
                    flat_corners(RAIL_Y)
                }
                _ => flat_corners(RAIL_Y),
            };
            Some(one(corners, face))
        }
        "redstone_wire" => {
            // A side is connected when it is `side` or `up`; a missing property counts as none.
            let state_of = |key: &str| str_property(state, key).unwrap_or("none");
            let keys = [
                ("redstone_north", Face::North),
                ("redstone_south", Face::South),
                ("redstone_east", Face::East),
                ("redstone_west", Face::West),
            ];
            let linked = |side: Face| {
                let key = keys.iter().find(|(_, f)| *f == side).map(|(k, _)| *k);
                key.is_some_and(|k| state_of(k) != "none")
            };
            let (n, s_, e, w) = (
                linked(Face::North),
                linked(Face::South),
                linked(Face::East),
                linked(Face::West),
            );
            let signal = int_property(state, "redstone_signal", 0).clamp(0, 15);
            let tint = Tint::Fixed(redstone_wire_colour(signal));
            // A flat quad over x0..x1, z0..z1 showing the same region of the image.
            let flat = |mut face: ModelFace, x: [f32; 2], z: [f32; 2]| {
                face.uv = [x[0], z[0], x[1], z[1]];
                let y = 0.25;
                Shape::Quad {
                    corners: [
                        [x[0], y, z[0]],
                        [x[1], y, z[0]],
                        [x[1], y, z[1]],
                        [x[0], y, z[1]],
                    ],
                    face,
                }
            };
            let count = [n, s_, e, w].iter().filter(|c| **c).count();
            let mut shapes: Vec<Shape> = Vec::new();
            let (mut line, _) = flat_face(&entry, Face::Down)?;
            line.tint = tint;
            let (mut cross, _) = flat_face(&entry, Face::Up)?;
            cross.tint = tint;
            let whole = [0.0, 16.0];
            if count == 0 {
                shapes.push(flat(cross, whole, whole));
            } else if count == 1 || (count == 2 && n == s_) || (count == 2 && e == w) {
                // The line image runs east-west at rotation 0.
                if n || s_ {
                    line.rotation = 90;
                }
                shapes.push(flat(line.clone(), whole, whole));
            } else {
                let (lo, hi) = (5.0, 11.0);
                shapes.push(flat(cross.clone(), [lo, hi], [lo, hi]));
                if n {
                    shapes.push(flat(cross.clone(), [lo, hi], [0.0, lo]));
                }
                if s_ {
                    shapes.push(flat(cross.clone(), [lo, hi], [hi, 16.0]));
                }
                if w {
                    shapes.push(flat(cross.clone(), [0.0, lo], [lo, hi]));
                }
                if e {
                    shapes.push(flat(cross.clone(), [hi, 16.0], [lo, hi]));
                }
            }
            // Wire climbing a wall: a vertical line against that side.
            let mut vertical = line.clone();
            vertical.rotation = 90;
            for (key, side) in keys {
                if state_of(key) == "up" {
                    shapes.push(Shape::Quad {
                        corners: side_corners(side, 0.25),
                        face: vertical.clone(),
                    });
                }
            }
            Some(model_of(shapes, material))
        }
        "trip_wire" => {
            let (mut face, _) = flat_face(&entry, Face::Up)?;
            face.isotropic = false;
            // A string tied to hooks shows the next two rows of the image.
            let row = if bool_property(state, "attached_bit") {
                2.0
            } else {
                0.0
            };
            face.uv = [0.0, row, 16.0, row + 2.0];
            let shapes = string_strands(&face, connections_of(state, ctx));
            Some(model_of(shapes, material))
        }
        "waterlily" => {
            let (mut face, tint) = flat_face(&entry, Face::Up)?;
            face.tint = tint.map_or(Tint::None, Tint::Fixed);
            Some(one(flat_corners(INSET), face))
        }
        "leaf_litter" | "pink_petals" | "wildflowers" => {
            let (mut face, _) = flat_face(&entry, Face::Up)?;
            face.rotation = cover_rotation(state);
            if name == "leaf_litter" {
                face.tint = Tint::DryFoliage;
            }
            Some(one(flat_corners(INSET), face))
        }
        "ladder" => {
            let side = ladder_side(int_property(state, "facing_direction", 2));
            let (face, _) = flat_face(&entry, Face::Up)?;
            Some(one(side_corners(side, INSET), face))
        }
        // Vines, glow lichen, sculk veins and resin clumps: one quad per side.
        _ => {
            let (mut face, _) = flat_face(&entry, Face::Up)?;
            let sides = if name == "vine" {
                face.tint = Tint::Foliage;
                vine_sides(int_property(state, "vine_direction_bits", 0))
            } else {
                multi_face_sides(int_property(state, "multi_face_direction_bits", 0))
            };
            Some(model_of(
                sides.into_iter().map(|side| Shape::Quad {
                    corners: side_corners(side, INSET),
                    face: face.clone(),
                }),
                material,
            ))
        }
    }
}

/// One census state with its model.
#[derive(Debug, Clone, PartialEq)]
pub struct StateRow {
    /// The state as text (see `census::state_text`).
    pub state: String,
    /// Blocks of the state, both layers.
    pub blocks: u64,
    /// The family of the name.
    pub family: Family,
    /// True when the model is the fallback.
    pub fallback: bool,
    /// True when a state of a built family failed to get its textures.
    pub error: bool,
    /// The model id in the registry used by the run.
    pub model: ModelId,
}

/// Builds the model of every census state (air included), in census order.
pub fn coverage(stack: &PackStack, census: &Census) -> Vec<StateRow> {
    coverage_with(&|name| block_entry(stack, name), census)
}

/// Like [`coverage`] over any texture lookup.
pub fn coverage_with(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    census: &Census,
) -> Vec<StateRow> {
    coverage_models(resolve, census).0
}

/// Like [`coverage_with`], and also returns the registry that holds the models of the rows.
pub fn coverage_models(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    census: &Census,
) -> (Vec<StateRow>, Registry) {
    coverage_built(&|state| build_with(resolve, state), census)
}

fn coverage_built(
    build: &dyn Fn(&BlockState) -> Built,
    census: &Census,
) -> (Vec<StateRow>, Registry) {
    let mut registry = Registry::new();
    let rows = census
        .states
        .iter()
        .map(|s| {
            let mut error = false;
            let model = registry.model(&s.state, |state| {
                let built = build(state);
                error = built.error;
                (built.family, built.model)
            });
            StateRow {
                state: state_text(&s.state),
                blocks: s.layer0 + s.layer1,
                family: registry.family(model),
                fallback: registry.get(model).fallback,
                error,
                model,
            }
        })
        .collect();
    (rows, registry)
}

/// The totals of one family.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FamilyTotals {
    /// The family.
    pub family: Family,
    /// Distinct states.
    pub states: usize,
    /// Blocks.
    pub blocks: u64,
    /// States with the fallback model.
    pub fallback_states: usize,
}

impl FamilyTotals {
    /// `real`, `fallback`, or `mixed` when only some states fell back.
    pub fn kind(&self) -> &'static str {
        match self.fallback_states {
            0 => "real",
            n if n == self.states => "fallback",
            _ => "mixed",
        }
    }
}

/// The counts of a coverage run; air is left out of every number.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Summary {
    /// Blocks that are not air.
    pub non_air_blocks: u64,
    /// One entry per family present, most blocks first, ties by family name.
    pub families: Vec<FamilyTotals>,
    /// States with a real model.
    pub real_states: usize,
    /// Blocks with a real model.
    pub real_blocks: u64,
    /// States with the fallback model.
    pub fallback_states: usize,
    /// Blocks with the fallback model.
    pub fallback_blocks: u64,
    /// States of built families whose textures failed.
    pub error_states: usize,
    /// Blocks of those states.
    pub error_blocks: u64,
}

/// Counts the rows of [`coverage`].
pub fn summarize(rows: &[StateRow]) -> Summary {
    let mut s = Summary::default();
    let mut by_family: BTreeMap<Family, FamilyTotals> = BTreeMap::new();
    for row in rows.iter().filter(|r| r.family != Family::Air) {
        s.non_air_blocks += row.blocks;
        if row.fallback {
            s.fallback_states += 1;
            s.fallback_blocks += row.blocks;
        } else {
            s.real_states += 1;
            s.real_blocks += row.blocks;
        }
        if row.error {
            s.error_states += 1;
            s.error_blocks += row.blocks;
        }
        let t = by_family.entry(row.family).or_insert(FamilyTotals {
            family: row.family,
            states: 0,
            blocks: 0,
            fallback_states: 0,
        });
        t.states += 1;
        t.blocks += row.blocks;
        t.fallback_states += usize::from(row.fallback);
    }
    s.families = by_family.into_values().collect();
    s.families.sort_by(|a, b| {
        b.blocks
            .cmp(&a.blocks)
            .then_with(|| a.family.name().cmp(b.family.name()))
    });
    s
}

/// The number of distinct models among `rows`.
pub fn distinct_models(rows: &[StateRow]) -> usize {
    let mut ids: Vec<ModelId> = rows.iter().map(|r| r.model).collect();
    ids.sort();
    ids.dedup();
    ids.len()
}

/// The non-air rows, most blocks first, ties by state text.
pub fn sorted_rows(rows: &[StateRow]) -> Vec<&StateRow> {
    let mut list: Vec<&StateRow> = rows.iter().filter(|r| r.family != Family::Air).collect();
    list.sort_by(|a, b| b.blocks.cmp(&a.blocks).then_with(|| a.state.cmp(&b.state)));
    list
}

/// The tab-separated table: a header, then one line per non-air state (see [`sorted_rows`]).
///
/// Columns: state, blocks, family, `model` or `fallback`.
pub fn table_text(rows: &[StateRow]) -> String {
    let mut out = String::from("state\tblocks\tfamily\tkind\n");
    for r in sorted_rows(rows) {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            r.state,
            r.blocks,
            r.family.name(),
            if r.fallback { "fallback" } else { "model" }
        ));
    }
    out
}

/// The tab-separated table of the fallback states: a header, then the non-air states with the
/// fallback model, most blocks first, ties by state text.
///
/// Columns: state, blocks, family.
pub fn fallback_table_text(rows: &[StateRow]) -> String {
    let mut out = String::from(
        "state	blocks	family
",
    );
    for r in sorted_rows(rows).into_iter().filter(|r| r.fallback) {
        out.push_str(&format!(
            "{}	{}	{}
",
            r.state,
            r.blocks,
            r.family.name()
        ));
    }
    out
}

/// One cell pair with the kind of its combined model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairRow {
    /// The layer-0 state as text.
    pub layer0: String,
    /// The layer-1 state as text.
    pub layer1: String,
    /// Cells with this pair.
    pub cells: u64,
    /// True when the combined model is the fallback.
    pub fallback: bool,
}

/// Builds the combined model of every pair, in the order given.
pub fn pair_rows(stack: &PackStack, pairs: &[PairCount]) -> Vec<PairRow> {
    pair_rows_with(&|name| block_entry(stack, name), pairs)
}

/// Like [`pair_rows`] over any texture lookup.
pub fn pair_rows_with(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    pairs: &[PairCount],
) -> Vec<PairRow> {
    pair_rows_in(resolve, pairs, &mut Registry::new())
}

/// Like [`pair_rows_with`], building the combined models in `registry` (which may already hold
/// the state models, as returned by [`coverage_models`]).
pub fn pair_rows_in(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    pairs: &[PairCount],
    registry: &mut Registry,
) -> Vec<PairRow> {
    pairs
        .iter()
        .map(|p| {
            let id = registry.cell(&p.layer0, Some(&p.layer1), |state| {
                let built = build_with(resolve, state);
                (built.family, built.model)
            });
            PairRow {
                layer0: state_text(&p.layer0),
                layer1: state_text(&p.layer1),
                cells: p.cells,
                fallback: registry.get(id).fallback,
            }
        })
        .collect()
}

/// The counts of a list of pair rows.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PairSummary {
    /// Distinct pairs.
    pub pairs: usize,
    /// Cells with a pair.
    pub cells: u64,
    /// Pairs with a real combined model.
    pub real_pairs: usize,
    /// Cells of those pairs.
    pub real_cells: u64,
    /// Pairs with the fallback.
    pub fallback_pairs: usize,
    /// Cells of those pairs.
    pub fallback_cells: u64,
}

/// Counts pair rows.
pub fn summarize_pairs(rows: &[PairRow]) -> PairSummary {
    let mut s = PairSummary::default();
    for r in rows {
        s.pairs += 1;
        s.cells += r.cells;
        if r.fallback {
            s.fallback_pairs += 1;
            s.fallback_cells += r.cells;
        } else {
            s.real_pairs += 1;
            s.real_cells += r.cells;
        }
    }
    s
}

/// The tab-separated pair table: a header, then one line per row in the order given.
///
/// Columns: layer 0, layer 1, cells, `model` or `fallback`.
pub fn pairs_table_text(rows: &[PairRow]) -> String {
    let mut out = String::from("layer0\tlayer1\tcells\tkind\n");
    for r in rows {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            r.layer0,
            r.layer1,
            r.cells,
            if r.fallback { "fallback" } else { "model" }
        ));
    }
    out
}

/// Which states a model sheet shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SheetSelection {
    /// The states of a family, by its snake_case name.
    Family(String),
    /// All states of a block name, with or without `minecraft:`.
    Name(String),
}

impl SheetSelection {
    /// The text used in the output file names: the family, or the name without `minecraft:`.
    pub fn label(&self) -> &str {
        match self {
            SheetSelection::Family(f) => f,
            SheetSelection::Name(n) => short_name(n),
        }
    }
}

/// A drawn model sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelSheet {
    /// The number of tiles.
    pub tiles: usize,
    /// The PNG file.
    pub png: Vec<u8>,
    /// The index table: tile, row, column, blocks, state.
    pub table: String,
}

/// The pixel size of one view in a tile.
const VIEW_SIZE: u32 = 64;
/// The gap between views, between tiles and around the sheet.
const GAP: u32 = 4;
/// Tiles per row.
const PER_ROW: usize = 8;
/// The background of the sheet.
const BACKGROUND: u8 = 128;

/// The block name of a state text (`minecraft:oak_log[...]`), without `minecraft:`.
fn row_name(state: &str) -> &str {
    short_name(state.split('[').next().unwrap_or(state))
}

/// Builds the models of the census, picks the states of `selection` (most blocks first, ties by
/// state text, at most `limit`) and draws them: two views per tile, 8 tiles per row.
pub fn model_sheet(
    stack: &PackStack,
    census: &Census,
    selection: &SheetSelection,
    limit: usize,
) -> Result<ModelSheet, String> {
    let (rows, registry) = coverage_built(&|state| build_from(stack, state, 0), census);
    let load = |key: &str| {
        let image = stack.image(key).ok()?;
        Some(Texture {
            width: image.width,
            height: image.height,
            pixels: image.pixels,
        })
    };
    sheet_with(&rows, &registry, selection, limit, &load)
}

/// Like [`model_sheet`] over built rows and any texture loader.
pub fn sheet_with(
    rows: &[StateRow],
    registry: &Registry,
    selection: &SheetSelection,
    limit: usize,
    texture: &dyn Fn(&str) -> Option<Texture>,
) -> Result<ModelSheet, String> {
    let family = match selection {
        SheetSelection::Family(f) => Some(
            Family::from_name(f)
                .ok_or_else(|| format!("'{f}' is not a family name (for example cube, leaves)"))?,
        ),
        SheetSelection::Name(_) => None,
    };
    let chosen: Vec<&StateRow> = sorted_rows(rows)
        .into_iter()
        .filter(|r| match (&family, selection) {
            (Some(f), _) => r.family == *f,
            (None, SheetSelection::Name(n)) => row_name(&r.state) == short_name(n),
            _ => false,
        })
        .take(limit)
        .collect();
    if chosen.is_empty() {
        return Err(format!("no states to draw for '{}'", selection.label()));
    }

    // Decode each image once for the whole sheet.
    let mut cache: HashMap<String, Option<Texture>> = HashMap::new();
    for row in &chosen {
        for part in &registry.get(row.model).parts {
            for face in part.model_faces() {
                if !face.image.is_empty() && !cache.contains_key(&face.image) {
                    cache.insert(face.image.clone(), texture(&face.image));
                }
            }
        }
    }
    let cached = |key: &str| cache.get(key).cloned().flatten();

    let n = chosen.len();
    let cols = n.min(PER_ROW);
    let tile_rows = n.div_ceil(PER_ROW);
    let tile_w = 2 * VIEW_SIZE + GAP;
    let width = GAP + cols as u32 * (tile_w + GAP);
    let height = GAP + tile_rows as u32 * (VIEW_SIZE + GAP);
    let pixel = [BACKGROUND, BACKGROUND, BACKGROUND, 255];
    let mut pixels = pixel.repeat(width as usize * height as usize);
    let mut table = String::from("tile\trow\tcolumn\tblocks\tstate\n");
    for (i, row) in chosen.iter().enumerate() {
        let (r, c) = (i / PER_ROW, i % PER_ROW);
        table.push_str(&format!("{i}\t{r}\t{c}\t{}\t{}\n", row.blocks, row.state));
        let model = registry.get(row.model);
        for (k, view) in [View::SouthEast, View::NorthWest].into_iter().enumerate() {
            let tile = draw_model(model, view, VIEW_SIZE, &cached);
            let x0 = GAP + c as u32 * (tile_w + GAP) + k as u32 * (VIEW_SIZE + GAP);
            let y0 = GAP + r as u32 * (VIEW_SIZE + GAP);
            blend_onto(&mut pixels, width, &tile, x0, y0);
        }
    }
    let png = RgbaImage {
        width,
        height,
        pixels,
    }
    .encode_png()?;
    Ok(ModelSheet {
        tiles: n,
        png,
        table,
    })
}

/// Draws a square RGBA tile over the opaque image `dst` (of `width` pixels per row) at (`x0`, `y0`).
fn blend_onto(dst: &mut [u8], width: u32, tile: &[u8], x0: u32, y0: u32) {
    let side = (tile.len() / 4).isqrt();
    for y in 0..side {
        for x in 0..side {
            let s = (y * side + x) * 4;
            let d = ((y0 as usize + y) * width as usize + x0 as usize + x) * 4;
            let a = u32::from(tile[s + 3]);
            for k in 0..3 {
                let mixed = u32::from(tile[s + k]) * a + u32::from(dst[d + k]) * (255 - a);
                dst[d + k] = ((mixed + 127) / 255) as u8;
            }
        }
    }
}

// ---- Pistons, facing cubes and hoppers ----

/// The faces a piston's Int `facing_direction` names, by value (0 down, 1 up, 2 south, 3 north,
/// 4 east, 5 west).
const PISTON_FACES: [Face; 6] = [
    Face::Down,
    Face::Up,
    Face::South,
    Face::North,
    Face::East,
    Face::West,
];

/// The faces the Int `facing_direction` of a dispenser, dropper or hopper names, by value (0 down,
/// 1 up, 2 north, 3 south, 4 west, 5 east).
const DROPPER_FACES: [Face; 6] = [
    Face::Down,
    Face::Up,
    Face::North,
    Face::South,
    Face::West,
    Face::East,
];

/// The face an Int `facing_direction` names in `table`; `None` when it is missing or out of range.
fn facing_in(state: &BlockState, table: &[Face; 6]) -> Option<Face> {
    match property(state, "facing_direction") {
        Some(PropValue::Int(n)) if (0..6).contains(n) => Some(table[*n as usize]),
        _ => None,
    }
}

/// The side an item frame looks to.
pub(crate) fn frame_front(state: &BlockState) -> Option<Face> {
    facing_in(state, &DROPPER_FACES)
}

/// The side `minecraft:cardinal_direction` names: the front of a chest or shelf.
pub(crate) fn cardinal_front(state: &BlockState) -> Option<Face> {
    str_property(state, "minecraft:cardinal_direction").and_then(face_named)
}

/// The side a piston or piston arm state faces.
pub fn piston_facing(state: &BlockState) -> Option<Face> {
    facing_in(state, &PISTON_FACES)
}

/// For a piston family block name: whether it is an arm, and whether it is of the sticky kind.
pub fn piston_role(name: &str) -> Option<(bool, bool)> {
    match short_name(name) {
        "piston" => Some((false, false)),
        "sticky_piston" => Some((false, true)),
        "piston_arm_collision" => Some((true, false)),
        "sticky_piston_arm_collision" => Some((true, true)),
        _ => None,
    }
}

/// True when `state` is a piston base whose front cell holds the arm of its kind with the same
/// facing (the game stores no "extended" state). `lookup(dx, dy, dz)` gives the cell at that
/// offset; either layer may hold the arm.
pub fn piston_extended<'a>(state: &BlockState, lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>) -> bool {
    let Some((false, sticky)) = piston_role(&state.name) else {
        return false;
    };
    let Some(facing) = piston_facing(state) else {
        return false;
    };
    let (dx, dy, dz) = face_offset(facing);
    lookup(dx, dy, dz)
        .iter()
        .flatten()
        .any(|s| piston_role(&s.name) == Some((true, sticky)) && piston_facing(s) == Some(facing))
}

/// A turn of the block about its centre, as the images of the x, y and z axes.
type Turn = [[i32; 3]; 3];

/// The unit vector of a face (x east, y up, z south).
fn axis(face: Face) -> [i32; 3] {
    let (x, y, z) = face_offset(face);
    [x, y, z]
}

/// The face a unit vector points at.
fn face_along(v: [i32; 3]) -> Face {
    Face::ALL
        .into_iter()
        .find(|f| axis(*f) == v)
        .unwrap_or(Face::Up)
}

fn dot(a: [i32; 3], b: [i32; 3]) -> i32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross_product(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The turn that takes the frame `from` (a front face and a perpendicular top face) onto the
/// frame `to`; `None` when either pair is not perpendicular.
fn frame_turn(from: (Face, Face), to: (Face, Face)) -> Option<Turn> {
    let (f1, f2) = (axis(from.0), axis(from.1));
    let (t1, t2) = (axis(to.0), axis(to.1));
    if dot(f1, f2) != 0 || dot(t1, t2) != 0 {
        return None;
    }
    let (f3, t3) = (cross_product(f1, f2), cross_product(t1, t2));
    // The image of axis k is the sum of the target vectors weighted by the frame's k components.
    Some(std::array::from_fn(|k| {
        std::array::from_fn(|c| t1[c] * f1[k] + t2[c] * f2[k] + t3[c] * f3[k])
    }))
}

fn turn_vector(turn: &Turn, v: [i32; 3]) -> [i32; 3] {
    std::array::from_fn(|c| (0..3).map(|k| v[k] * turn[k][c]).sum())
}

/// Turns a point of the block (0 to 16) about the block centre.
fn turn_by(turn: &Turn, p: [f32; 3]) -> [f32; 3] {
    let p = p.map(|v| v - 8.0);
    std::array::from_fn(|c| (0..3).map(|k| p[k] * turn[k][c] as f32).sum::<f32>() + 8.0)
}

/// The directions of the image top and of the image right (`u`) on a face, as the convention on
/// [`ModelFace`] puts them.
fn image_axes(face: Face) -> ([i32; 3], [i32; 3]) {
    let up = [0, 1, 0];
    match face {
        Face::South => (up, [1, 0, 0]),
        Face::North => (up, [-1, 0, 0]),
        Face::East => (up, [0, 0, -1]),
        Face::West => (up, [0, 0, 1]),
        Face::Up => ([0, 0, -1], [1, 0, 0]),
        Face::Down => ([0, 0, -1], [-1, 0, 0]),
    }
}

/// Where the top of an image points on a face once the image is turned clockwise by `rotation`.
fn image_top(face: Face, rotation: u16) -> [i32; 3] {
    let (top, right) = image_axes(face);
    match (rotation / 90) % 4 {
        0 => top,
        1 => right,
        2 => top.map(|v| -v),
        _ => right.map(|v| -v),
    }
}

/// The model of boxes turned about the block centre: the geometry, the face each image lands on,
/// the image rotation that keeps the image's orientation, and the culling sides. A part that is
/// not a box is kept as it is.
fn turn_model(model: Model, turn: &Turn) -> Model {
    let parts = model
        .parts
        .into_iter()
        .map(|part| {
            let Shape::Box { min, max, faces } = part.shape else {
                return part;
            };
            let (a, b) = (turn_by(turn, min), turn_by(turn, max));
            let mut turned: [Option<ModelFace>; 6] = Default::default();
            for face in Face::ALL {
                let Some(mut f) = faces[face.index()].clone() else {
                    continue;
                };
                let to = face_along(turn_vector(turn, axis(face)));
                let want = turn_vector(turn, image_top(face, f.rotation));
                f.rotation = (0..4u16)
                    .map(|k| k * 90)
                    .find(|r| image_top(to, *r) == want)
                    .unwrap_or(0);
                f.cull = f.cull.map(|c| face_along(turn_vector(turn, axis(c))));
                turned[to.index()] = Some(f);
            }
            Part {
                shape: Shape::Box {
                    min: std::array::from_fn(|i| a[i].min(b[i])),
                    max: std::array::from_fn(|i| a[i].max(b[i])),
                    faces: turned,
                },
                material: part.material,
            }
        })
        .collect();
    Model {
        parts,
        fallback: model.fallback,
    }
}

/// A placed box (see [`Part::boxed_placed`]) whose faces on the cell boundary cull against the
/// neighbour on that side.
fn placed(
    min: [f32; 3],
    max: [f32; 3],
    images: impl Fn(Face) -> Option<String>,
    material: Material,
) -> Part {
    let faces = Face::ALL.map(|face| images(face).map(ModelFace::new));
    let mut part = Part::boxed_placed(min, max, faces, material);
    if let Shape::Box { faces, .. } = &mut part.shape {
        for face in Face::ALL {
            let on_edge = match face {
                Face::Up => max[1] == 16.0,
                Face::Down => min[1] == 0.0,
                Face::North => min[2] == 0.0,
                Face::South => max[2] == 16.0,
                Face::East => max[0] == 16.0,
                Face::West => min[0] == 0.0,
            };
            if let Some(f) = faces[face.index()].as_mut() {
                f.cull = on_edge.then_some(face);
            }
        }
    }
    part
}

const PISTON_TOP: &str = "textures/blocks/piston_top_normal";
const PISTON_TOP_STICKY: &str = "textures/blocks/piston_top_sticky";
const PISTON_SIDE: &str = "textures/blocks/piston_side";
const PISTON_BOTTOM: &str = "textures/blocks/piston_bottom";
const PISTON_INNER: &str = "textures/blocks/piston_inner";

/// The model of a piston, sticky piston or arm state. It is built facing up and turned to the
/// facing; `ctx` 1 is a base whose arm stands in front of it ([`piston_extended`]).
fn piston_model(name: &str, state: &BlockState, ctx: u32) -> Option<Model> {
    let (arm, sticky) = piston_role(name)?;
    let facing = piston_facing(state)?;
    let head = if sticky {
        PISTON_TOP_STICKY
    } else {
        PISTON_TOP
    };
    let material = Material::plain(Opacity::Opaque);
    let img = |s: &str| Some(s.to_string());
    let sides = |face: Face| match face {
        Face::Up | Face::Down => None,
        _ => img(PISTON_SIDE),
    };
    let parts = if arm {
        // The head plate on the facing side, and the rod from the back of the cell to the plate.
        let plate = |face: Face| match face {
            Face::Up => img(head),
            Face::Down => img(PISTON_TOP),
            _ => img(PISTON_SIDE),
        };
        vec![
            placed([0.0, 12.0, 0.0], [16.0, 16.0, 16.0], plate, material),
            placed([6.0, 0.0, 6.0], [10.0, 12.0, 10.0], sides, material),
        ]
    } else if ctx != 0 {
        // Extended: the base is 12 px deep with its inner face to the front, and a stub of the
        // rod fills the rest of the cell.
        let body = |face: Face| match face {
            Face::Up => img(PISTON_INNER),
            Face::Down => img(PISTON_BOTTOM),
            _ => img(PISTON_SIDE),
        };
        vec![
            placed([0.0; 3], [16.0, 12.0, 16.0], body, material),
            placed([6.0, 12.0, 6.0], [10.0, 16.0, 10.0], sides, material),
        ]
    } else {
        let body = |face: Face| match face {
            Face::Up => img(head),
            Face::Down => img(PISTON_BOTTOM),
            _ => img(PISTON_SIDE),
        };
        vec![placed([0.0; 3], [16.0; 3], body, material)]
    };
    // The side images have their head end (the wooden strip) at the image top, so facing up needs
    // no rotation. Any roll about the facing will do; horizontal facings keep the top up.
    let roll = if matches!(facing, Face::Up | Face::Down) {
        Face::North
    } else {
        Face::Up
    };
    let turn = frame_turn((Face::Up, Face::North), (facing, roll))?;
    Some(turn_model(parts_model(parts), &turn))
}

/// The turn that takes a block built facing north with its top up to one whose front is on
/// `front`; a vertical front keeps the built top on the south (front up) or north (front down).
fn front_turn(front: Face) -> Option<Turn> {
    let top = match front {
        Face::Up => Face::South,
        Face::Down => Face::North,
        _ => Face::Up,
    };
    frame_turn((Face::North, Face::Up), (front, top))
}

/// The side a face name (`up`, `north`, ...) names.
fn face_named(name: &str) -> Option<Face> {
    Face::ALL.into_iter().find(|f| f.name() == name)
}

/// The image of variant `i` (or the first) of the texture a block entry gives to `slot`.
fn slot_image(entry: &ResolvedBlock, slot: Face, i: usize) -> Option<String> {
    let texture = entry.textures.face(slot);
    Some(
        texture
            .variants
            .get(i)
            .or(texture.variants.first())?
            .image
            .clone(),
    )
}

/// The model of parts built facing north, turned to the state's `minecraft:cardinal_direction`.
/// Boxes keep their images upright (see [`turn_model`]); quads take theirs with them.
fn facing_model(parts: Vec<Part>, state: &BlockState) -> Option<Model> {
    let front = str_property(state, "minecraft:cardinal_direction")
        .and_then(face_named)
        .unwrap_or(Face::North);
    let turn = frame_turn((Face::North, Face::Up), (front, Face::Up))?;
    let mut model = turn_model(parts_model(parts), &turn);
    for part in &mut model.parts {
        if let Shape::Quad { corners, .. } = &mut part.shape {
            *corners = corners.map(|c| turn_by(&turn, c));
        }
    }
    Some(model)
}

/// The model of an observer, dispenser, dropper or crafter. It is built with the front on the
/// north and the top up, then turned so the front lies on the facing side.
fn facing_cube_model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let image = |slot: Face, i: usize| slot_image(&entry, slot, i);
    let material = Material::plain(Opacity::Opaque);
    // Each face gets the image of one entry slot (and variant), from the front's point of view.
    let (slots, turn): ([Option<(Face, usize)>; 6], Turn) = match name {
        "observer" => {
            let front = face_named(str_property(state, "minecraft:facing_direction")?)?;
            let lit = usize::from(bool_property(state, "powered_bit"));
            let by_face = |face| match face {
                Face::Up => Some((Face::Up, 0)),
                Face::Down => Some((Face::Down, 0)),
                Face::North => Some((Face::North, 0)),
                Face::South => Some((Face::South, lit)),
                _ => Some((Face::East, 0)),
            };
            (Face::ALL.map(by_face), front_turn(front)?)
        }
        "dispenser" | "dropper" => {
            let front = facing_in(state, &DROPPER_FACES)?;
            let vertical = matches!(front, Face::Up | Face::Down);
            let by_face = |face| match face {
                Face::North if vertical => Some((Face::East, 0)),
                Face::North => Some((Face::South, 0)),
                Face::Up | Face::Down => Some((Face::Up, 0)),
                _ if vertical => Some((Face::Up, 0)),
                _ => Some((Face::North, 0)),
            };
            (Face::ALL.map(by_face), front_turn(front)?)
        }
        "crafter" => {
            let (front, top) = str_property(state, "orientation")?.split_once('_')?;
            let turn = frame_turn(
                (Face::North, Face::Up),
                (face_named(front)?, face_named(top)?),
            )?;
            let variant = if bool_property(state, "crafting") {
                2
            } else if bool_property(state, "triggered_bit") {
                1
            } else {
                0
            };
            (Face::ALL.map(|face| Some((face, variant))), turn)
        }
        _ => return None,
    };
    let mut images: [Option<String>; 6] = Default::default();
    for face in Face::ALL {
        let (slot, i) = slots[face.index()]?;
        images[face.index()] = Some(image(slot, i)?);
    }
    let mut part = placed(
        [0.0; 3],
        [16.0; 3],
        |face| images[face.index()].clone(),
        material,
    );
    // In the game the arrow of the observer image points to the image bottom, and it must point
    // at the front (north here), so the up and down images are turned half a circle.
    if name == "observer"
        && let Shape::Box { faces, .. } = &mut part.shape
    {
        for face in [Face::Up, Face::Down] {
            if let Some(f) = faces[face.index()].as_mut() {
                f.rotation = 180;
            }
        }
    }
    Some(turn_model(parts_model(vec![part]), &turn))
}

/// The model of a hopper: the bowl, the middle box and the spout on the facing side (a facing up,
/// which the game never stores, is drawn like down).
fn hopper_model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve("hopper").ok()?;
    let top = slot_image(&entry, Face::Up, 0)?;
    let inside = slot_image(&entry, Face::Down, 0)?;
    let outside = slot_image(&entry, Face::North, 0)?;
    let facing = facing_in(state, &DROPPER_FACES).unwrap_or(Face::Down);
    let material = Material::plain(Opacity::Cutout);
    let some = |s: &String| Some(s.clone());
    // `none` lists the faces left out (hidden against another part); `special` gives one face
    // another image.
    let boxed = |min: [f32; 3], max: [f32; 3], none: &[Face], special: &[(Face, &String)]| {
        placed(
            min,
            max,
            |face| {
                if none.contains(&face) {
                    return None;
                }
                match special.iter().find(|(f, _)| *f == face) {
                    Some((_, image)) => some(image),
                    None => some(&outside),
                }
            },
            material,
        )
    };
    let mut parts = vec![
        boxed(
            [0.0, 10.0, 0.0],
            [16.0, 11.0, 16.0],
            &[],
            &[(Face::Up, &inside)],
        ),
        boxed(
            [0.0, 11.0, 0.0],
            [16.0, 16.0, 2.0],
            &[Face::Down],
            &[(Face::Up, &top), (Face::South, &inside)],
        ),
        boxed(
            [0.0, 11.0, 14.0],
            [16.0, 16.0, 16.0],
            &[Face::Down],
            &[(Face::Up, &top), (Face::North, &inside)],
        ),
        boxed(
            [14.0, 11.0, 2.0],
            [16.0, 16.0, 14.0],
            &[Face::Down, Face::North, Face::South],
            &[(Face::Up, &top), (Face::West, &inside)],
        ),
        boxed(
            [0.0, 11.0, 2.0],
            [2.0, 16.0, 14.0],
            &[Face::Down, Face::North, Face::South],
            &[(Face::Up, &top), (Face::East, &inside)],
        ),
        boxed([4.0, 4.0, 4.0], [12.0, 10.0, 12.0], &[Face::Up], &[]),
    ];
    parts.push(match facing {
        Face::North => boxed([6.0, 4.0, 0.0], [10.0, 8.0, 4.0], &[Face::South], &[]),
        Face::South => boxed([6.0, 4.0, 12.0], [10.0, 8.0, 16.0], &[Face::North], &[]),
        Face::East => boxed([12.0, 4.0, 6.0], [16.0, 8.0, 10.0], &[Face::West], &[]),
        Face::West => boxed([0.0, 4.0, 6.0], [4.0, 8.0, 10.0], &[Face::East], &[]),
        _ => boxed([6.0, 0.0, 6.0], [10.0, 4.0, 10.0], &[Face::Up], &[]),
    });
    Some(parts_model(parts))
}

/// True when the output end of a repeater or comparator lies on the opposite side of the one
/// `minecraft:cardinal_direction` names (that property names the input side; checked in the game).
const GATE_OUTPUT_OPPOSITE: bool = true;

/// The side the output end of a repeater or comparator faces.
fn gate_output(state: &BlockState) -> Face {
    let named = str_property(state, "minecraft:cardinal_direction")
        .and_then(face_named)
        .filter(|f| !matches!(f, Face::Up | Face::Down))
        .unwrap_or(Face::North);
    if GATE_OUTPUT_OPPOSITE {
        opposite(named)
    } else {
        named
    }
}

fn is_repeater(name: &str) -> bool {
    matches!(short_name(name), "unpowered_repeater" | "powered_repeater")
}

/// True when a repeater or comparator state is lit.
fn gate_lit(state: &BlockState) -> bool {
    match short_name(&state.name) {
        "powered_repeater" | "powered_comparator" => true,
        "unpowered_comparator" => bool_property(state, "output_lit_bit"),
        _ => false,
    }
}

/// True when a lit repeater or comparator beside a repeater (across its input-output axis) points
/// into it. The game stores no "locked" state.
fn repeater_locked<'a>(state: &BlockState, lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>) -> bool {
    let out = gate_output(state);
    [left_of(out), right_of(out)].into_iter().any(|side| {
        let (dx, dy, dz) = face_offset(side);
        lookup(dx, dy, dz).into_iter().flatten().any(|s| {
            rule_family(&s.name) == Some(Family::RedstoneGate)
                && gate_lit(s)
                && gate_output(s) == opposite(side)
        })
    })
}

const TORCH_ON: &str = "textures/blocks/redstone_torch_on";
const TORCH_OFF: &str = "textures/blocks/redstone_torch_off";

/// The model of a repeater or comparator: a 2 px slab and its torches, built with the output end
/// to the north and turned to [`gate_output`]. The image on top has its top at the output end.
/// Context 1 is a locked repeater: a bar takes the place of its moving torch.
fn redstone_gate_model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
    ctx: u32,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    let comparator = name.ends_with("comparator");
    let lit = gate_lit(state);
    // The top image has an off and an on variant; else the fixed images.
    let up = entry.textures.face(Face::Up);
    let top = if up.variants.len() >= 2 {
        slot_image(&entry, Face::Up, usize::from(lit))?
    } else {
        let key = match (comparator, lit) {
            (false, false) => "repeater_off",
            (false, true) => "repeater_on",
            (true, false) => "comparator_off",
            (true, true) => "comparator_on",
        };
        format!("textures/blocks/{key}")
    };
    let side = slot_image(&entry, Face::North, 0)?;
    let bottom = slot_image(&entry, Face::Down, 0)?;
    let slab = placed(
        [0.0; 3],
        [16.0, 2.0, 16.0],
        |face| match face {
            Face::Up => Some(top.clone()),
            Face::Down => Some(bottom.clone()),
            _ => Some(side.clone()),
        },
        Material::plain(Opacity::Opaque),
    );
    // The rings of the lit torches, added after everything else.
    let mut rings = Vec::new();
    let mut torch = |lit: bool, x: [f32; 2], z: [f32; 2], top: f32| {
        let image = if lit { TORCH_ON } else { TORCH_OFF };
        let (min, max) = ([x[0], 2.0, z[0]], [x[1], top, z[1]]);
        rings.extend(red_ring(image, min, max));
        stick_part(image, min, max, false)
    };
    let mut parts = vec![slab];
    if comparator {
        // Two back torches at the input end, and the shorter front torch at the output end.
        let subtract = bool_property(state, "output_subtract_bit");
        parts.push(torch(lit, [4.0, 6.0], [11.0, 13.0], 7.0));
        parts.push(torch(lit, [10.0, 12.0], [11.0, 13.0], 7.0));
        parts.push(torch(subtract, [7.0, 9.0], [2.0, 4.0], 5.0));
    } else {
        // The fixed torch at the output end; the moving one 2 px further per delay step.
        let delay = int_property(state, "repeater_delay", 0).clamp(0, 3) as f32;
        let z = 6.0 + 2.0 * delay;
        parts.push(torch(lit, [7.0, 9.0], [2.0, 4.0], 7.0));
        if ctx == 0 {
            parts.push(torch(lit, [7.0, 9.0], [z, z + 2.0], 7.0));
        } else {
            parts.push(placed(
                [2.0, 2.0, z],
                [14.0, 4.0, z + 2.0],
                |_| Some("textures/blocks/bedrock".to_string()),
                Material::plain(Opacity::Opaque),
            ));
        }
    }
    let turn = front_turn(gate_output(state))?;
    let mut model = turn_model(parts_model(parts), &turn);
    let rings = turn_model(parts_model(rings), &turn).parts;
    model
        .parts
        .extend(as_quads(&rings, [8.0; 3], [0.0, 1.0, 0.0], 0.0));
    Some(model)
}

// ---- Beds, chests and signs: boxes cut from the game's entity images ----

/// A rectangle of an entity image in texture pixels: `x0 y0 x1 y1`.
type PixRect = [f32; 4];

/// The six rectangles of an entity box (see [`box_unwrap`]).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Unwrap {
    top: PixRect,
    bottom: PixRect,
    left: PixRect,
    front: PixRect,
    right: PixRect,
    back: PixRect,
}

/// The image rectangles of a box `w` wide, `h` tall and `d` deep (texture pixels) whose unwrap
/// starts at (`u`, `v`): the top and the bottom side by side above, then in one row `h` tall the
/// left side (`d` wide), the front (`w`), the right side (`d`) and the back (`w`). Left and right
/// are as a viewer outside the front sees them.
fn box_unwrap(u: f32, v: f32, w: f32, h: f32, d: f32) -> Unwrap {
    Unwrap {
        top: [u + d, v, u + d + w, v + d],
        bottom: [u + d + w, v, u + d + 2.0 * w, v + d],
        left: [u, v + d, u + d, v + d + h],
        front: [u + d, v + d, u + d + w, v + d + h],
        right: [u + d + w, v + d, u + 2.0 * d + w, v + d + h],
        back: [u + 2.0 * d + w, v + d, u + 2.0 * d + 2.0 * w, v + d + h],
    }
}

/// The rows `a` to `b` (counted from the top) of a rectangle.
fn rows(r: PixRect, a: f32, b: f32) -> PixRect {
    [r[0], r[1] + a, r[2], r[1] + b]
}

/// A face showing `rect` (texture pixels) of an entity image of `size` pixels, turned clockwise
/// by `rotation` degrees.
fn entity_face(image: &str, size: (f32, f32), rect: PixRect, rotation: u16) -> ModelFace {
    let mut face = ModelFace::new(image);
    face.uv = [
        rect[0] * 16.0 / size.0,
        rect[1] * 16.0 / size.1,
        rect[2] * 16.0 / size.0,
        rect[3] * 16.0 / size.1,
    ];
    face.rotation = rotation;
    face
}

/// A cut-out box from an entity unwrap. The box's front lies on the `front` face and its top on
/// `up`; `keep` tells which faces are drawn. The image top points to `up` on the front, back and
/// side faces; on the top and bottom faces it points away from the front.
fn entity_box(
    (min, max): ([f32; 3], [f32; 3]),
    unwrap: &Unwrap,
    (image, size): (&str, (f32, f32)),
    (front, up): (Face, Face),
    keep: &dyn Fn(Face) -> bool,
) -> Part {
    // The viewer outside the front has `up` above and this on the right.
    let right = face_along(cross_product(axis(up), axis(front)));
    let faces = Face::ALL.map(|face| {
        if !keep(face) {
            return None;
        }
        let (rect, top) = if face == front {
            (unwrap.front, up)
        } else if face == opposite(front) {
            (unwrap.back, up)
        } else if face == up {
            (unwrap.top, opposite(front))
        } else if face == opposite(up) {
            (unwrap.bottom, opposite(front))
        } else if face == right {
            (unwrap.right, up)
        } else {
            (unwrap.left, up)
        };
        let rotation = (0..4u16)
            .map(|k| k * 90)
            .find(|r| image_top(face, *r) == axis(top))
            .unwrap_or(0);
        Some(entity_face(image, size, rect, rotation))
    });
    Part::boxed(min, max, faces, Material::plain(Opacity::Cutout))
}

/// Turns the parts of a model built with its front on the south (+z) clockwise as seen from
/// above by `sixteenths` of a turn about the vertical line through the cell centre. Boxes turn
/// by right angles stay boxes; other turns make quads (see [`tilted_box`]).
pub(crate) fn spin(parts: Vec<Part>, sixteenths: i32) -> Model {
    let k = sixteenths.rem_euclid(16);
    let right_angle = k % 4 == 0;
    let turn = frame_turn(
        (Face::South, Face::Up),
        (TURN[(k / 4) as usize % 4], Face::Up),
    );
    // Clockwise seen from above is a negative turn about +y.
    let angle = -(k as f32) * std::f32::consts::TAU / 16.0;
    let pivot = [8.0, 0.0, 8.0];
    let mut out = Vec::new();
    for part in parts {
        match (&part.shape, &turn) {
            (Shape::Box { .. }, Some(turn)) if right_angle => {
                let turned = turn_model(parts_model(vec![part]), turn);
                out.extend(turned.parts);
            }
            (Shape::Box { .. }, _) => out.extend(tilted_box(&part, pivot, [0.0, 1.0, 0.0], angle)),
            // A liquid is never turned.
            (Shape::Liquid { .. }, _) => out.push(part),
            (Shape::Quad { corners, face }, _) => {
                let corners = corners.map(|c| {
                    let (s, co) = angle.sin_cos();
                    let (x, z) = (c[0] - pivot[0], c[2] - pivot[2]);
                    [x * co + z * s + pivot[0], c[1], -x * s + z * co + pivot[2]]
                });
                out.push(Part {
                    shape: Shape::Quad {
                        corners,
                        face: face.clone(),
                    },
                    material: part.material,
                });
            }
        }
    }
    parts_model(out)
}

const BED_IMAGE: &str = "textures/entity/bed/red";
const BED_SIZE: (f32, f32) = (64.0, 64.0);

/// The model of one half of a bed. The bed's body is one 16 x 32 x 6 box (the image has its head
/// end, with the pillow, at the top), cut in two; each half stands on two 3 px legs at its outer
/// corners. Built with the head towards the south, then turned to `direction` (0 south, 1 west,
/// 2 north, 3 east). The colour is always red (it lives in the block entity, which is not read yet).
fn bed_model(state: &BlockState) -> Option<Model> {
    let direction = match property(state, "direction") {
        Some(PropValue::Int(n)) => *n,
        _ => 0,
    };
    let head = bool_property(state, "head_piece_bit");
    let image = (BED_IMAGE, BED_SIZE);
    // The box: front up, image top (the head end) towards the south.
    let body = box_unwrap(0.0, 0.0, 16.0, 32.0, 6.0);
    let (a, b) = if head { (0.0, 16.0) } else { (16.0, 32.0) };
    let half = Unwrap {
        top: body.top,
        bottom: body.bottom,
        left: rows(body.left, a, b),
        front: rows(body.front, a, b),
        right: rows(body.right, a, b),
        back: rows(body.back, a, b),
    };
    // The end cap of this half: the top cap at the head end (south), the bottom cap at the foot
    // end (north). The side that meets the other half has none.
    let end = if head { Face::South } else { Face::North };
    let keep = |face: Face| !matches!(face, Face::North | Face::South) || face == end;
    let mut parts = vec![entity_box(
        ([0.0, 3.0, 0.0], [16.0, 9.0, 16.0]),
        &half,
        image,
        (Face::Up, Face::South),
        &keep,
    )];
    // Legs: 3 x 3 x 3 at the two corners away from the other half. The head end legs use the
    // image at (0, 38) and (12, 38), the foot end legs the ones at (0, 44) and (12, 44).
    let (z0, v) = if head { (13.0, 38.0) } else { (0.0, 44.0) };
    for (x0, u) in [(0.0, 0.0), (13.0, 12.0)] {
        parts.push(entity_box(
            ([x0, 0.0, z0], [x0 + 3.0, 3.0, z0 + 3.0]),
            &box_unwrap(u, v, 3.0, 3.0, 3.0),
            image,
            (Face::South, Face::Up),
            &|face| face != Face::Up,
        ));
    }
    Some(spin(parts, 4 * direction.rem_euclid(4)))
}

/// The entity image of a chest block name.
fn chest_image(name: &str) -> Option<&'static str> {
    let name = name.strip_prefix("waxed_").unwrap_or(name);
    Some(match name {
        "chest" => "textures/entity/chest/normal",
        "trapped_chest" => "textures/entity/chest/trapped",
        "ender_chest" => "textures/entity/chest/ender",
        "copper_chest" => "textures/entity/chest/copper_default",
        "exposed_copper_chest" => "textures/entity/chest/copper_exposed",
        "weathered_copper_chest" => "textures/entity/chest/copper_weathered",
        "oxidized_copper_chest" => "textures/entity/chest/copper_oxidized",
        _ => return None,
    })
}

const CHEST_SIZE: (f32, f32) = (64.0, 64.0);

/// The model of a chest drawn single: the body, the lid and the latch on the front. Built with
/// the front on the south, then turned so the front is on the side `minecraft:cardinal_direction`
/// names.
fn chest_model(name: &str, state: &BlockState) -> Option<Model> {
    let image = (chest_image(name)?, CHEST_SIZE);
    let front = str_property(state, "minecraft:cardinal_direction")
        .and_then(face_named)
        .unwrap_or(Face::South);
    // Set on the chests of a pair by the views that read block states only.
    if let Some(half) = str_property(state, crate::chest_halves::HALF) {
        return double_chest_half(name, front, half == crate::chest_halves::LEFT);
    }
    let at = TURN.iter().position(|f| *f == front)? as i32;
    let frame = (Face::South, Face::Up);
    // The body is 10 px tall and the lid starts 1 px below its top; the body stops where the lid
    // starts (its top image row is under the lid) so no two faces share a plane.
    let body = box_unwrap(0.0, 19.0, 14.0, 10.0, 14.0);
    let body = Unwrap {
        left: rows(body.left, 1.0, 10.0),
        front: rows(body.front, 1.0, 10.0),
        right: rows(body.right, 1.0, 10.0),
        back: rows(body.back, 1.0, 10.0),
        ..body
    };
    let lid = box_unwrap(0.0, 0.0, 14.0, 5.0, 14.0);
    let latch = box_unwrap(0.0, 0.0, 2.0, 4.0, 1.0);
    let parts = vec![
        entity_box(
            ([1.0, 0.0, 1.0], [15.0, 9.0, 15.0]),
            &body,
            image,
            frame,
            &|face| face != Face::Up,
        ),
        entity_box(
            ([1.0, 9.0, 1.0], [15.0, 14.0, 15.0]),
            &lid,
            image,
            frame,
            &|face| face != Face::Down,
        ),
        // The latch sticks out 1 px on the front; its back is against the lid and the body.
        entity_box(
            ([7.0, 7.0, 15.0], [9.0, 11.0, 16.0]),
            &latch,
            image,
            frame,
            &|face| face != Face::North,
        ),
    ];
    Some(spin(parts, 4 * at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blockdata::{FaceForm, Resolution};
    use crate::census::PairCount;
    use crate::census::StateCount;
    use blocks::{BlockTextures, FaceTexture, Rgb, Shape};

    fn variant(image: &str) -> TextureVariant {
        TextureVariant {
            image: format!("textures/blocks/{image}"),
            overlay: None,
            tint: None,
        }
    }

    fn face_texture(variants: Vec<TextureVariant>) -> FaceTexture {
        FaceTexture {
            terrain_key: "key".to_string(),
            variants,
            isotropic: false,
        }
    }

    /// An entry whose faces (in `Face::ALL` order) show the named images.
    fn entry(images: [&str; 6]) -> ResolvedBlock {
        ResolvedBlock {
            resolution: Resolution::Exact,
            form: FaceForm::Six,
            textures: BlockTextures {
                faces: images.map(|i| face_texture(vec![variant(i)])),
            },
        }
    }

    fn st(name: &str, props: Vec<(&str, PropValue)>) -> BlockState {
        BlockState::new(
            format!("minecraft:{name}"),
            props.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        )
    }

    fn s(v: &str) -> PropValue {
        PropValue::Str(v.to_string())
    }

    /// Faces: up, down, north, south, east, west.
    const IMAGES: [&str; 6] = ["up", "down", "north", "south", "east", "west"];

    fn build(state: &BlockState, e: ResolvedBlock) -> Built {
        build_with(&|_| Ok(e.clone()), state)
    }

    /// The corners and faces of a box part.
    fn box_of(p: &Part) -> ([f32; 3], [f32; 3], &[Option<ModelFace>; 6]) {
        match &p.shape {
            Shape::Box { min, max, faces } => (*min, *max, faces),
            Shape::Quad { .. } | Shape::Liquid { .. } => panic!("expected a box"),
        }
    }

    fn min_of(p: &Part) -> [f32; 3] {
        box_of(p).0
    }

    fn max_of(p: &Part) -> [f32; 3] {
        box_of(p).1
    }

    /// The image names (without the folder) and rotations of the six faces of a cube.
    fn shown(built: &Built) -> Vec<(String, u16)> {
        assert_eq!(built.model.parts.len(), 1);
        box_of(&built.model.parts[0])
            .2
            .iter()
            .map(|f| {
                let f = f.as_ref().unwrap();
                (
                    f.image.trim_start_matches("textures/blocks/").to_string(),
                    f.rotation,
                )
            })
            .collect()
    }

    fn names(list: &[(&str, u16)]) -> Vec<(String, u16)> {
        list.iter().map(|(n, r)| (n.to_string(), *r)).collect()
    }

    #[test]
    fn a_turned_cube_takes_its_front_from_the_slot_of_the_block() {
        for (name, property, value, front, side) in [
            ("loom", "direction", PropValue::Int(0), "north", Face::South),
            ("loom", "direction", PropValue::Int(1), "north", Face::West),
            (
                "lit_furnace",
                "minecraft:cardinal_direction",
                s("south"),
                "east",
                Face::South,
            ),
            (
                "lit_smoker",
                "minecraft:cardinal_direction",
                s("north"),
                "east",
                Face::North,
            ),
            (
                "furnace",
                "minecraft:cardinal_direction",
                s("east"),
                "south",
                Face::East,
            ),
        ] {
            let b = build(&st(name, vec![(property, value)]), entry(IMAGES));
            assert_eq!(shown(&b)[side.index()].0, front, "{name}");
        }
        // Top and bottom do not depend on the slot.
        let props = || vec![("direction", PropValue::Int(1))];
        let loom = shown(&build(&st("loom", props()), entry(IMAGES)));
        let other = shown(&build(&st("carved_pumpkin", props()), entry(IMAGES)));
        assert_eq!(loom[..2], other[..2]);
    }

    #[test]
    fn families_by_rule() {
        let cases = [
            ("air", Family::Air),
            ("water", Family::Liquid),
            ("flowing_lava", Family::Liquid),
            ("bubble_column", Family::Liquid),
            ("oak_slab", Family::Slab),
            ("double_stone_block_slab", Family::Slab),
            ("oak_stairs", Family::Stairs),
            ("cobblestone_wall", Family::Wall),
            ("oak_fence_gate", Family::FenceGate),
            ("nether_brick_fence", Family::Fence),
            ("glass_pane", Family::PaneBars),
            ("iron_bars", Family::PaneBars),
            ("trapdoor", Family::Trapdoor),
            ("iron_trapdoor", Family::Trapdoor),
            ("wooden_door", Family::Door),
            ("iron_door", Family::Door),
            ("redstone_torch", Family::Torch),
            ("unpowered_repeater", Family::RedstoneGate),
            ("powered_repeater", Family::RedstoneGate),
            ("unpowered_comparator", Family::RedstoneGate),
            ("powered_comparator", Family::RedstoneGate),
            ("white_carpet", Family::Carpet),
            ("snow_layer", Family::SnowLayer),
            ("golden_rail", Family::Rail),
            ("oak_leaves", Family::Leaves),
            ("azalea_leaves_flowered", Family::Leaves),
            ("wheat", Family::Crop),
            ("sweet_berry_bush", Family::Crop),
            ("double_plant", Family::DoublePlant),
            ("pitcher_plant", Family::DoublePlant),
            ("poppy", Family::CrossPlant),
            ("red_tulip", Family::CrossPlant),
            ("oak_sapling", Family::CrossPlant),
            ("open_eyeblossom", Family::CrossPlant),
            ("cave_vines_head_with_berries", Family::CrossPlant),
            ("large_amethyst_bud", Family::CrossPlant),
            ("tube_coral", Family::CrossPlant),
            ("dead_horn_coral_fan", Family::CrossPlant),
            ("iron_chain", Family::Chain),
            ("waxed_weathered_copper_chain", Family::Chain),
            ("chain", Family::Chain),
            ("fire", Family::Fire),
            ("campfire", Family::Campfire),
            ("soul_campfire", Family::Campfire),
            ("chain_command_block", Family::Cube),
            ("soul_fire", Family::Fire),
            ("small_dripleaf_block", Family::Special),
            ("vine", Family::FlatCover),
            ("ladder", Family::FlatCover),
            ("tube_coral_wall_fan", Family::WallFan),
            ("standing_sign", Family::SignBanner),
            ("wall_banner", Family::SignBanner),
            ("stone_button", Family::ButtonPlateLever),
            ("heavy_weighted_pressure_plate", Family::ButtonPlateLever),
            ("lever", Family::ButtonPlateLever),
            ("tripwire_hook", Family::ButtonPlateLever),
            ("chest", Family::Chest),
            ("trapped_chest", Family::Chest),
            ("ender_chest", Family::Chest),
            ("waxed_copper_chest", Family::Chest),
            ("bed", Family::Bed),
            ("white_candle", Family::Special),
            ("copper_lantern", Family::Special),
            ("red_shulker_box", Family::Special),
            ("zombie_head", Family::Special),
            ("oak_shelf", Family::Shelf),
            ("chiseled_bookshelf", Family::Cube),
            ("vault", Family::Vault),
            ("frame", Family::ItemFrame),
            ("glow_frame", Family::ItemFrame),
            ("straw_bed", Family::Bed),
            ("sea_lantern", Family::Cube),
            ("mangrove_roots", Family::Cube),
            ("dirt_with_roots", Family::Cube),
            ("stone", Family::Cube),
        ];
        for (name, family) in cases {
            // Cube is the answer when no rule matches.
            let expected = if family == Family::Cube {
                None
            } else {
                Some(family)
            };
            assert_eq!(rule_family(name), expected, "{name}");
            assert_eq!(
                rule_family(&format!("minecraft:{name}")),
                expected,
                "minecraft:{name}"
            );
        }
    }

    #[test]
    fn rule_order_resolves_overlaps() {
        assert_eq!(rule_family("wooden_trapdoor"), Some(Family::Trapdoor));
        assert_eq!(rule_family("bamboo_sapling"), Some(Family::CrossPlant));
        assert_eq!(rule_family("bamboo"), Some(Family::Special));
        assert_eq!(rule_family("cactus_flower"), Some(Family::CrossPlant));
        assert_eq!(rule_family("cactus"), Some(Family::Special));
    }

    #[test]
    fn unknown_and_cube_by_lookup() {
        let state = st("mystery", vec![]);
        let b = build_with(&|_| Err(TextureError::UnknownName), &state);
        assert_eq!(b.family, Family::Unknown);
        assert!(b.model.fallback);
        assert!(!b.error);

        let b = build_with(
            &|_| Err(TextureError::MissingImage("x".into())),
            &st("stone", vec![]),
        );
        assert_eq!(b.family, Family::Cube);
        assert!(b.model.fallback);
        assert!(b.error);
    }

    #[test]
    fn air_and_fallback_families() {
        let b = build_with(&|_| panic!("no lookup"), &st("air", vec![]));
        assert_eq!(b.family, Family::Air);
        assert!(b.model.parts.is_empty());
        assert!(!b.model.fallback);
        // An old slab of a type that has no new name.
        let old = st("stone_block_slab", vec![("stone_slab_type", s("unknown"))]);
        let b = build(&old, entry(IMAGES));
        assert_eq!(b.family, Family::Slab);
        assert!(b.model.fallback);
        assert!(!b.error);
    }

    #[test]
    fn plain_cube() {
        let b = build(&st("stone", vec![]), entry(IMAGES));
        assert_eq!(b.family, Family::Cube);
        assert!(!b.model.fallback);
        assert_eq!(
            shown(&b),
            names(&[
                ("up", 0),
                ("down", 0),
                ("north", 0),
                ("south", 0),
                ("east", 0),
                ("west", 0)
            ])
        );
        let part = &b.model.parts[0];
        assert_eq!(part.material.opacity, Opacity::Opaque);
        for face in Face::ALL {
            let f = face_of(part, face);
            assert_eq!(f.cull, Some(face));
            assert_eq!(f.uv, [0.0, 0.0, 16.0, 16.0]);
            assert_eq!(f.tint, Tint::None);
        }
    }

    #[test]
    fn pillar_axes() {
        let y = build(&st("log", vec![("pillar_axis", s("y"))]), entry(IMAGES));
        assert_eq!(shown(&y), shown(&build(&st("log", vec![]), entry(IMAGES))));

        let x = build(&st("log", vec![("pillar_axis", s("x"))]), entry(IMAGES));
        let shown_x = shown(&x);
        // The caps are on East and West; side textures on the other four, turned.
        assert_eq!(shown_x[Face::East.index()], ("up".to_string(), 0));
        assert_eq!(shown_x[Face::West.index()], ("down".to_string(), 0));
        for face in [Face::Up, Face::Down, Face::North, Face::South] {
            assert_eq!(shown_x[face.index()].1, 90, "{face:?}");
            assert!(!["up", "down"].contains(&shown_x[face.index()].0.as_str()));
        }

        let z = build(&st("log", vec![("pillar_axis", s("z"))]), entry(IMAGES));
        let shown_z = shown(&z);
        assert_eq!(shown_z[Face::South.index()].0, "up");
        assert_eq!(shown_z[Face::North.index()].0, "down");
        for face in [Face::East, Face::West] {
            assert_eq!(shown_z[face.index()].1, 90, "{face:?}");
            assert!(!["up", "down"].contains(&shown_z[face.index()].0.as_str()));
        }
        for face in [Face::Up, Face::Down] {
            assert_eq!(shown_z[face.index()].1, 0);
            assert!(!["up", "down"].contains(&shown_z[face.index()].0.as_str()));
        }
    }

    #[test]
    fn cardinal_direction_turns_the_front() {
        let south = build(
            &st(
                "furnace",
                vec![("minecraft:cardinal_direction", s("south"))],
            ),
            entry(IMAGES),
        );
        assert_eq!(
            shown(&south),
            shown(&build(&st("furnace", vec![]), entry(IMAGES)))
        );

        let east = shown(&build(
            &st("furnace", vec![("minecraft:cardinal_direction", s("east"))]),
            entry(IMAGES),
        ));
        // The entry's South texture is the front, so it ends up on East.
        assert_eq!(east[Face::East.index()], ("south".to_string(), 0));
        assert_eq!(east[Face::South.index()].0, "west");
        assert_eq!(east[Face::West.index()].0, "north");
        assert_eq!(east[Face::North.index()].0, "east");
        assert_eq!(east[Face::Up.index()], ("up".to_string(), 270));
        assert_eq!(east[Face::Down.index()], ("down".to_string(), 90));
    }

    #[test]
    fn direction_int_matches_cardinal() {
        let by_int = |n| {
            shown(&build(
                &st("furnace", vec![("direction", PropValue::Int(n))]),
                entry(IMAGES),
            ))
        };
        let by_str = |t: &str| {
            shown(&build(
                &st("furnace", vec![("minecraft:cardinal_direction", s(t))]),
                entry(IMAGES),
            ))
        };
        for (n, t) in [(0, "south"), (1, "west"), (2, "north"), (3, "east")] {
            assert_eq!(by_int(n), by_str(t), "{t}");
        }
        let west = by_int(1);
        assert_eq!(west[Face::West.index()].0, "south");
        assert_eq!(west[Face::Up.index()].1, 90);
        assert_eq!(west[Face::Down.index()].1, 270);
    }

    #[test]
    fn mushroom_bits_pick_the_variant() {
        let mut e = entry(IMAGES);
        for f in &mut e.textures.faces {
            f.variants = vec![variant("a"), variant("b"), variant("c")];
        }
        let pick = |name: &str, bits: i32| {
            let state = st(name, vec![("huge_mushroom_bits", PropValue::Int(bits))]);
            shown(&build(&state, e.clone()))[0].0.clone()
        };
        assert_eq!(pick("red_mushroom_block", 0), "a");
        assert_eq!(pick("red_mushroom_block", 2), "c");
        assert_eq!(pick("brown_mushroom_block", 1), "b");
        assert_eq!(pick("mushroom_stem", 2), "c");
        // The index does not exist: variant 0.
        assert_eq!(pick("red_mushroom_block", 14), "a");
        // Other blocks ignore the property.
        assert_eq!(pick("stone", 2), "a");
    }

    #[test]
    fn leaves_tint_and_opacity() {
        let cases = [
            ("oak_leaves", Tint::Foliage),
            ("jungle_leaves", Tint::Foliage),
            ("birch_leaves", Tint::Birch),
            ("spruce_leaves", Tint::Evergreen),
            ("cherry_leaves", Tint::None),
            ("azalea_leaves", Tint::None),
            ("azalea_leaves_flowered", Tint::None),
            ("pale_oak_leaves", Tint::None),
        ];
        for (name, tint) in cases {
            let b = build(&st(name, vec![]), entry(IMAGES));
            assert_eq!(b.family, Family::Leaves, "{name}");
            let part = &b.model.parts[0];
            assert_eq!(part.material.opacity, Opacity::Cutout, "{name}");
            for f in part.model_faces() {
                assert_eq!(f.tint, tint, "{name}");
            }
        }
    }

    #[test]
    fn blend_and_cutout_cubes() {
        let opacity = |name: &str| {
            build(&st(name, vec![]), entry(IMAGES)).model.parts[0]
                .material
                .opacity
        };
        for name in [
            "glass",
            "red_stained_glass",
            "hard_stained_glass",
            "tinted_glass",
            "ice",
            "slime",
            "honey_block",
        ] {
            assert_eq!(opacity(name), Opacity::Blend, "{name}");
        }
        assert_eq!(opacity("mangrove_roots"), Opacity::Cutout);
        for name in ["stone", "packed_ice", "blue_ice", "sea_lantern"] {
            assert_eq!(opacity(name), Opacity::Opaque, "{name}");
        }
    }

    #[test]
    fn grass_block_tints() {
        let mut e = entry(IMAGES);
        e.textures.faces[Face::Up.index()].variants[0].tint = Some(Rgb([1, 2, 3]));
        e.textures.faces[Face::North.index()].variants[0].overlay = Some(Rgb([4, 5, 6]));
        e.textures.faces[Face::East.index()].variants[0].tint = Some(Rgb([7, 8, 9]));
        let grass = build(&st("grass_block", vec![]), e.clone());
        let part = &grass.model.parts[0];
        let face = |f: Face| face_of(part, f);
        assert_eq!(face(Face::Up).tint, Tint::Grass);
        assert_eq!(face(Face::North).tint, Tint::Grass);
        assert_eq!(face(Face::North).overlay, Some(Rgb([4, 5, 6])));
        assert_eq!(face(Face::East).tint, Tint::Fixed(Rgb([7, 8, 9])));
        assert_eq!(face(Face::South).tint, Tint::None);
        assert_eq!(face(Face::Down).tint, Tint::None);

        // Another block: the up face is only tinted by its own fixed colour.
        let other = build(&st("stone", vec![]), e);
        let up = face_of(&other.model.parts[0], Face::Up);
        assert_eq!(up.tint, Tint::Fixed(Rgb([1, 2, 3])));
    }

    #[test]
    fn coverage_counts_and_table() {
        let count = |name: &str, layer0, layer1| StateCount {
            state: st(name, vec![]),
            layer0,
            layer1,
        };
        let census = Census {
            states: vec![
                count("stone", 100, 0),
                count("air", 500, 5),
                // An old slab of a type that has no new name.
                StateCount {
                    state: st("stone_block_slab", vec![("stone_slab_type", s("unknown"))]),
                    layer0: 10,
                    layer1: 1,
                },
                count("oak_leaves", 0, 3),
                count("broken", 4, 0),
            ],
            ..Census::default()
        };
        let resolve = |name: &str| {
            if name == "broken" {
                Err(TextureError::MissingImage("x".into()))
            } else {
                Ok(entry(IMAGES))
            }
        };
        let rows = coverage_with(&resolve, &census);
        assert_eq!(rows.len(), 5);
        let sum = summarize(&rows);
        assert_eq!(sum.non_air_blocks, 118);
        assert_eq!((sum.real_states, sum.real_blocks), (2, 103));
        assert_eq!((sum.fallback_states, sum.fallback_blocks), (2, 15));
        assert_eq!((sum.error_states, sum.error_blocks), (1, 4));
        let fam: Vec<(Family, usize, u64, &str)> = sum
            .families
            .iter()
            .map(|f| (f.family, f.states, f.blocks, f.kind()))
            .collect();
        assert_eq!(
            fam,
            vec![
                (Family::Cube, 2, 104, "mixed"),
                (Family::Slab, 1, 11, "fallback"),
                (Family::Leaves, 1, 3, "real"),
            ]
        );
        assert_eq!(distinct_models(&rows), 5);
        assert_eq!(
            table_text(&rows),
            "state\tblocks\tfamily\tkind\n\
             minecraft:stone\t100\tcube\tmodel\n\
             minecraft:stone_block_slab[stone_slab_type=\"unknown\"]\t11\tslab\tfallback\n\
             minecraft:broken\t4\tcube\tfallback\n\
             minecraft:oak_leaves\t3\tleaves\tmodel\n"
        );
    }

    fn depth(n: i32) -> BlockState {
        st("water", vec![("liquid_depth", PropValue::Int(n))])
    }

    /// The single part of a built model.
    fn part(built: &Built) -> &Part {
        assert!(!built.model.fallback);
        assert_eq!(built.model.parts.len(), 1);
        &built.model.parts[0]
    }

    fn face_of(p: &Part, face: Face) -> &ModelFace {
        box_of(p).2[face.index()].as_ref().unwrap()
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn liquid_heights() {
        let height = |n: i32| {
            let b = build(&depth(n), entry(IMAGES));
            assert_eq!(b.family, Family::Liquid);
            let p = part(&b);
            assert_eq!(min_of(p), [0.0; 3]);
            assert_eq!(max_of(p)[0], 16.0);
            assert_eq!(max_of(p)[2], 16.0);
            max_of(p)[1]
        };
        assert!(near(height(0), 128.0 / 9.0));
        assert!(near(height(3), 80.0 / 9.0));
        assert!(near(height(7), 16.0 / 9.0));
        assert_eq!(height(8), 16.0);
        assert_eq!(height(15), 16.0);
        // No property: a source.
        let b = build(&st("water", vec![]), entry(IMAGES));
        assert!(near(max_of(part(&b))[1], 128.0 / 9.0));
    }

    #[test]
    fn liquid_faces_cull_and_uv() {
        let low = build(&depth(3), entry(IMAGES));
        let p = part(&low);
        assert_eq!(face_of(p, Face::Up).cull, None);
        for face in [Face::Down, Face::North, Face::South, Face::East, Face::West] {
            assert_eq!(face_of(p, face).cull, Some(face), "{face:?}");
        }
        assert_eq!(face_of(p, Face::Up).uv, [0.0, 0.0, 16.0, 16.0]);
        assert_eq!(face_of(p, Face::Down).uv, [0.0, 0.0, 16.0, 16.0]);
        let h = max_of(p)[1];
        assert_eq!(face_of(p, Face::North).uv, [0.0, 16.0 - h, 16.0, 16.0]);

        let full = build(&depth(8), entry(IMAGES));
        assert_eq!(face_of(part(&full), Face::Up).cull, Some(Face::Up));
        assert_eq!(face_of(part(&full), Face::East).uv, [0.0, 0.0, 16.0, 16.0]);
    }

    #[test]
    fn water_and_lava_materials() {
        for name in ["water", "flowing_water"] {
            let b = build(&st(name, vec![]), entry(IMAGES));
            let p = part(&b);
            assert_eq!(p.material.opacity, Opacity::Blend, "{name}");
            assert_eq!(p.material.medium, Medium::Water, "{name}");
            assert_eq!(p.material.emission, 0.0);
            assert!(p.model_faces().all(|f| f.tint == Tint::Water));
        }
        for name in ["lava", "flowing_lava"] {
            let b = build(&st(name, vec![]), entry(IMAGES));
            let p = part(&b);
            assert_eq!(p.material.opacity, Opacity::Opaque, "{name}");
            assert_eq!(p.material.medium, Medium::Lava, "{name}");
            assert_eq!(p.material.emission, 15.0);
            assert!(p.model_faces().all(|f| f.tint == Tint::None));
        }
    }

    #[test]
    fn bubble_column_is_still_water() {
        // Only water has textures; bubble_column must not be looked up.
        let resolve = |name: &str| {
            assert_eq!(name, "water");
            Ok(entry(IMAGES))
        };
        for depth in [0, 5, 12] {
            let state = st(
                "bubble_column",
                vec![("liquid_depth", PropValue::Int(depth))],
            );
            let b = build_with(&resolve, &state);
            assert_eq!(b.family, Family::Liquid);
            let water = build(
                &st("water", vec![("liquid_depth", PropValue::Int(0))]),
                entry(IMAGES),
            );
            assert_eq!(b.model, water.model);
        }
    }

    #[test]
    fn liquid_without_textures_is_an_error() {
        let b = build_with(&|_| Err(TextureError::NoTextures), &st("water", vec![]));
        assert_eq!(b.family, Family::Liquid);
        assert!(b.model.fallback);
        assert!(b.error);
    }

    #[test]
    fn snow_layers() {
        let snow = |h: i32| {
            let b = build(
                &st("snow_layer", vec![("height", PropValue::Int(h))]),
                entry(IMAGES),
            );
            assert_eq!(b.family, Family::SnowLayer);
            b
        };
        let low = snow(0);
        let p = part(&low);
        assert_eq!(max_of(p), [16.0, 2.0, 16.0]);
        assert_eq!(p.material.opacity, Opacity::Opaque);
        assert_eq!(face_of(p, Face::Up).cull, None);
        assert_eq!(face_of(p, Face::Down).cull, Some(Face::Down));
        assert_eq!(face_of(p, Face::North).cull, Some(Face::North));
        assert_eq!(face_of(p, Face::North).uv, [0.0, 14.0, 16.0, 16.0]);
        let full = snow(7);
        let p = part(&full);
        assert_eq!(max_of(p), [16.0, 16.0, 16.0]);
        assert_eq!(face_of(p, Face::Up).cull, Some(Face::Up));
        assert_eq!(max_of(part(&snow(3)))[1], 8.0);
    }

    #[test]
    fn carpets() {
        for name in ["white_carpet", "moss_carpet", "pale_moss_carpet"] {
            let b = build(&st(name, vec![]), entry(IMAGES));
            assert_eq!(b.family, Family::Carpet, "{name}");
            let p = part(&b);
            assert_eq!(max_of(p), [16.0, 1.0, 16.0], "{name}");
            assert_eq!(p.material.opacity, Opacity::Opaque);
            assert_eq!(face_of(p, Face::Down).cull, Some(Face::Down));
            for face in [Face::Up, Face::North, Face::South, Face::East, Face::West] {
                assert_eq!(face_of(p, face).cull, None, "{name} {face:?}");
            }
            assert_eq!(face_of(p, Face::East).uv, [0.0, 15.0, 16.0, 16.0]);
        }
    }

    #[test]
    fn farmland_wet_and_dry_and_path() {
        let mut e = entry(IMAGES);
        e.textures.faces[Face::Up.index()].variants = vec![variant("wet"), variant("dry")];
        let up_image = |amount: i32| {
            let b = build(
                &st(
                    "farmland",
                    vec![("moisturized_amount", PropValue::Int(amount))],
                ),
                e.clone(),
            );
            assert_eq!(b.family, Family::Special);
            face_of(part(&b), Face::Up)
                .image
                .trim_start_matches("textures/blocks/")
                .to_string()
        };
        assert_eq!(up_image(7), "wet");
        assert_eq!(up_image(0), "dry");
        assert_eq!(up_image(6), "dry");

        let b = build(
            &st("farmland", vec![("moisturized_amount", PropValue::Int(7))]),
            e,
        );
        let p = part(&b);
        assert_eq!(max_of(p), [16.0, 15.0, 16.0]);
        assert_eq!(face_of(p, Face::Up).cull, None);
        assert_eq!(face_of(p, Face::West).cull, Some(Face::West));
        assert_eq!(face_of(p, Face::Down).cull, Some(Face::Down));
        assert_eq!(face_of(p, Face::South).uv, [0.0, 1.0, 16.0, 16.0]);

        let b = build(&st("grass_path", vec![]), entry(IMAGES));
        assert_eq!(b.family, Family::Special);
        assert_eq!(max_of(part(&b)), [16.0, 15.0, 16.0]);
        assert_eq!(part(&b).material.opacity, Opacity::Opaque);
    }

    #[test]
    fn pair_rows_and_table() {
        let pair = |a: &str, b: &str, cells| PairCount {
            layer0: st(a, vec![]),
            layer1: st(b, vec![]),
            cells,
        };
        let pairs = vec![
            pair("stone", "water", 10),
            // A name no pack has.
            pair("water", "mystery", 4),
            pair("water", "water", 2),
        ];
        let resolve = |name: &str| match name {
            "mystery" => Err(TextureError::UnknownName),
            _ => Ok(entry(IMAGES)),
        };
        let rows = pair_rows_with(&resolve, &pairs);
        let kinds: Vec<bool> = rows.iter().map(|r| r.fallback).collect();
        assert_eq!(kinds, vec![false, true, false]);
        let s = summarize_pairs(&rows);
        assert_eq!(
            s,
            PairSummary {
                pairs: 3,
                cells: 16,
                real_pairs: 2,
                real_cells: 12,
                fallback_pairs: 1,
                fallback_cells: 4,
            }
        );
        assert_eq!(
            pairs_table_text(&rows),
            "layer0\tlayer1\tcells\tkind\n\
             minecraft:stone\tminecraft:water\t10\tmodel\n\
             minecraft:water\tminecraft:mystery\t4\tfallback\n\
             minecraft:water\tminecraft:water\t2\tmodel\n"
        );
        assert_eq!(rows, pair_rows_with(&resolve, &pairs));
    }

    #[test]
    fn sheet_selects_orders_and_is_repeatable() {
        let count = |name: &str, props: Vec<(&str, PropValue)>, layer0| StateCount {
            state: st(name, props),
            layer0,
            layer1: 0,
        };
        let census = Census {
            states: vec![
                count("stone", vec![], 50),
                count("dirt", vec![], 70),
                count("oak_log", vec![("pillar_axis", s("y"))], 5),
                count("oak_log", vec![("pillar_axis", s("x"))], 5),
                count("oak_slab", vec![], 90),
            ],
            ..Census::default()
        };
        let (rows, registry) = coverage_models(&|_| Ok(entry(IMAGES)), &census);
        let load = |_: &str| {
            Some(Texture {
                width: 1,
                height: 1,
                pixels: vec![10, 200, 30, 255],
            })
        };
        let cube = SheetSelection::Family("cube".into());
        let a = sheet_with(&rows, &registry, &cube, 64, &load).unwrap();
        let b = sheet_with(&rows, &registry, &cube, 64, &load).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.tiles, 4);
        let lines: Vec<&str> = a.table.lines().collect();
        assert_eq!(lines[0], "tile	row	column	blocks	state");
        assert_eq!(lines[1], "0	0	0	70	minecraft:dirt");
        assert_eq!(lines[2], "1	0	1	50	minecraft:stone");
        assert_eq!(lines[3], "2	0	2	5	minecraft:oak_log[pillar_axis=\"x\"]");
        let limited = sheet_with(&rows, &registry, &cube, 2, &load).unwrap();
        assert_eq!(limited.tiles, 2);
        // A name, with or without the prefix; the slab is not a cube.
        for name in ["oak_log", "minecraft:oak_log"] {
            let sel = SheetSelection::Name(name.into());
            assert_eq!(
                sheet_with(&rows, &registry, &sel, 64, &load).unwrap().tiles,
                2
            );
        }
        assert_eq!(
            SheetSelection::Name("minecraft:oak_log".into()).label(),
            "oak_log"
        );
        // Nine tiles wrap to a second row.
        let many = Census {
            states: (0..9).map(|i| count(&format!("b{i}"), vec![], 1)).collect(),
            ..Census::default()
        };
        let (rows, registry) = coverage_models(&|_| Ok(entry(IMAGES)), &many);
        let sheet = sheet_with(&rows, &registry, &cube, 64, &load).unwrap();
        assert!(sheet.table.contains(
            "
8	1	0	"
        ));
        // Errors: unknown family, nothing matching.
        let bad = SheetSelection::Family("nope".into());
        assert!(sheet_with(&rows, &registry, &bad, 64, &load).is_err());
        let none = SheetSelection::Name("missing".into());
        assert!(sheet_with(&rows, &registry, &none, 64, &load).is_err());
    }

    /// An entry whose faces have the given variants (other faces: one variant named after them).
    fn plant_entry(lists: &[(Face, Vec<&str>)]) -> ResolvedBlock {
        let mut e = entry(IMAGES);
        for (face, names) in lists {
            e.textures.faces[face.index()].variants = names.iter().map(|n| variant(n)).collect();
        }
        e
    }

    /// The face of a quad part.
    fn quad_face(p: &Part) -> &ModelFace {
        match &p.shape {
            Shape::Quad { face, .. } => face,
            Shape::Box { .. } | Shape::Liquid { .. } => panic!("expected a quad"),
        }
    }

    fn quad_corners(p: &Part) -> [[f32; 3]; 4] {
        match &p.shape {
            Shape::Quad { corners, .. } => *corners,
            Shape::Box { .. } | Shape::Liquid { .. } => panic!("expected a quad"),
        }
    }

    /// The image (without the folder) every quad of a plant model shows; they must agree.
    fn plant_image(b: &Built) -> String {
        assert!(!b.model.fallback);
        let images: Vec<String> = b
            .model
            .parts
            .iter()
            .map(|p| {
                quad_face(p)
                    .image
                    .trim_start_matches("textures/blocks/")
                    .to_string()
            })
            .collect();
        assert!(images.windows(2).all(|w| w[0] == w[1]));
        images[0].clone()
    }

    fn plant(name: &str, props: Vec<(&str, PropValue)>, e: &ResolvedBlock) -> Built {
        build(&st(name, props), e.clone())
    }

    #[test]
    fn plants_are_cutout_crosses() {
        let b = plant("poppy", vec![], &entry(IMAGES));
        assert_eq!(b.family, Family::CrossPlant);
        assert!(!b.error);
        assert_eq!(b.model.parts.len(), 2);
        assert_eq!(plant_image(&b), "up");
        for p in &b.model.parts {
            assert_eq!(p.material.opacity, Opacity::Cutout);
            assert!(p.material.shade_up);
            assert_eq!(quad_face(p).cull, None);
            assert_eq!(quad_face(p).tint, Tint::None);
        }
        assert_eq!(quad_corners(&b.model.parts[0])[0], [0.8, 16.0, 0.8]);
        // A plant without textures is a build error, not a silent fallback.
        let b = build_with(&|_| Err(TextureError::NoTextures), &st("poppy", vec![]));
        assert!(b.model.fallback && b.error);
    }

    #[test]
    fn tallgrass_type_picks_the_variant() {
        let e = plant_entry(&[(Face::Up, vec!["a", "b", "c", "d"])]);
        let image = |t: &str| plant_image(&plant("tallgrass", vec![("tall_grass_type", s(t))], &e));
        assert_eq!(image("default"), "a");
        assert_eq!(image("tall"), "b");
        assert_eq!(image("fern"), "c");
        assert_eq!(image("snow"), "d");
        assert_eq!(plant_image(&plant("tallgrass", vec![], &e)), "a");
    }

    #[test]
    fn seagrass_slots() {
        let image = |t: &str| {
            plant_image(&plant(
                "seagrass",
                vec![("sea_grass_type", s(t))],
                &entry(IMAGES),
            ))
        };
        assert_eq!(image("default"), "up");
        assert_eq!(image("double_bot"), "down");
        assert_eq!(image("double_top"), "north");
        let kelp = plant(
            "kelp",
            vec![("kelp_age", PropValue::Int(3))],
            &entry(IMAGES),
        );
        assert_eq!(plant_image(&kelp), "north");
    }

    #[test]
    fn dripstone_slot_and_hanging_index() {
        let lists: Vec<(Face, Vec<&str>)> = Face::ALL
            .iter()
            .map(|f| {
                let (h, st) = match f {
                    Face::Up => ("up_h", "up_s"),
                    Face::Down => ("down_h", "down_s"),
                    Face::North => ("north_h", "north_s"),
                    Face::South => ("south_h", "south_s"),
                    Face::East => ("east_h", "east_s"),
                    Face::West => ("west_h", "west_s"),
                };
                (*f, vec![h, st])
            })
            .collect();
        let e = plant_entry(&lists);
        let image = |t: &str, hanging: bool| {
            plant_image(&plant(
                "pointed_dripstone",
                vec![
                    ("dripstone_thickness", s(t)),
                    ("hanging", PropValue::Bool(hanging)),
                ],
                &e,
            ))
        };
        assert_eq!(image("tip", true), "north_h");
        assert_eq!(image("tip", false), "north_s");
        assert_eq!(image("base", true), "up_h");
        assert_eq!(image("frustum", false), "down_s");
        assert_eq!(image("middle", true), "south_h");
        assert_eq!(image("merge", false), "west_s");
    }

    #[test]
    fn cave_vines_berries_and_other_picks() {
        let e = plant_entry(&[(Face::Up, vec!["plain", "berries"])]);
        let image =
            |name: &str, props: Vec<(&str, PropValue)>| plant_image(&plant(name, props, &e));
        let age = || vec![("growing_plant_age", PropValue::Int(4))];
        assert_eq!(image("cave_vines", age()), "plain");
        assert_eq!(image("cave_vines_body_with_berries", age()), "berries");
        assert_eq!(image("cave_vines_head_with_berries", age()), "berries");
        assert_eq!(image("weeping_vines", vec![]), "plain");
        let hanging = |h| vec![("hanging", PropValue::Bool(h))];
        assert_eq!(image("mangrove_propagule", hanging(true)), "berries");
        assert_eq!(image("mangrove_propagule", hanging(false)), "plain");
        assert_eq!(
            image("pale_hanging_moss", vec![("tip", PropValue::Bool(true))]),
            "berries"
        );
        assert_eq!(
            image("pale_hanging_moss", vec![("tip", PropValue::Bool(false))]),
            "plain"
        );
        assert_eq!(image("pale_hanging_moss", vec![]), "plain");
        let sapling = |t: &str| {
            let e = plant_entry(&[(Face::Up, vec!["o", "s", "b", "j", "a", "d"])]);
            plant_image(&plant("sapling", vec![("sapling_type", s(t))], &e))
        };
        assert_eq!(sapling("oak"), "o");
        assert_eq!(sapling("birch"), "b");
        assert_eq!(sapling("dark_oak"), "d");
        assert_eq!(sapling("nonsense"), "o");
    }

    #[test]
    fn a_pitcher_plant_stands_five_texels_low_in_both_halves() {
        let e = plant_entry(&[(Face::Up, vec!["top"]), (Face::Down, vec!["bottom"])]);
        let halves = |upper: bool| {
            let props = vec![("upper_block_bit", PropValue::Bool(upper))];
            let parts = plant("pitcher_plant", props, &e).model.parts;
            parts
                .iter()
                .map(|p| {
                    let ys = quad_corners(p).map(|c| c[1]);
                    let face = quad_face(p);
                    (face.image.clone(), [ys[3], ys[0]], [face.uv[1], face.uv[3]])
                })
                .collect::<Vec<_>>()
        };
        let part = |image: &str, y, v| (format!("textures/blocks/{image}"), y, v);
        let foot = part("bottom", [0.0, 11.0], [0.0, 11.0]);
        let neck = part("top", [11.0, 16.0], [11.0, 16.0]);
        assert_eq!(halves(false), [foot.clone(), foot, neck.clone(), neck]);
        let head = part("top", [0.0, 11.0], [0.0, 11.0]);
        assert_eq!(halves(true), [head.clone(), head]);
    }

    #[test]
    fn double_plants_top_bottom_and_type() {
        let e = plant_entry(&[
            (
                Face::Up,
                vec!["top0", "top1", "top2", "top3", "top4", "top5"],
            ),
            (
                Face::Down,
                vec!["bot0", "bot1", "bot2", "bot3", "bot4", "bot5"],
            ),
        ]);
        let image = |name: &str, upper: bool, kind: Option<&str>| {
            let mut props = vec![("upper_block_bit", PropValue::Bool(upper))];
            if let Some(k) = kind {
                props.push(("double_plant_type", s(k)));
            }
            let b = plant(name, props, &e);
            assert_eq!(b.family, Family::DoublePlant);
            plant_image(&b)
        };
        assert_eq!(image("tall_grass", true, None), "top0");
        assert_eq!(image("tall_grass", false, None), "bot0");
        assert_eq!(image("double_plant", true, Some("sunflower")), "top0");
        assert_eq!(image("double_plant", false, Some("syringa")), "bot1");
        assert_eq!(image("double_plant", true, Some("grass")), "top2");
        assert_eq!(image("double_plant", false, Some("fern")), "bot3");
        assert_eq!(image("double_plant", true, Some("rose")), "top4");
        assert_eq!(image("double_plant", false, Some("paeonia")), "bot5");
        // The type only matters for the old combined name.
        assert_eq!(image("lilac", true, Some("fern")), "top0");
    }

    #[test]
    fn crop_growth_indices_and_shape() {
        let eight: Vec<&str> = vec!["g0", "g1", "g2", "g3", "g4", "g5", "g6", "g7"];
        let e = plant_entry(&[(Face::Up, eight)]);
        for growth in 0..8 {
            let b = plant("wheat", vec![("growth", PropValue::Int(growth))], &e);
            assert_eq!(b.family, Family::Crop);
            assert_eq!(plant_image(&b), format!("g{growth}"));
        }
        let b = plant("wheat", vec![("growth", PropValue::Int(7))], &e);
        assert_eq!(b.model.parts.len(), 4);
        assert_eq!(quad_corners(&b.model.parts[0])[0], [4.0, 16.0, 0.0]);

        let e = plant_entry(&[(Face::Up, vec!["c0", "c1", "c2", "c3"])]);
        let carrots =
            |g: i32| plant_image(&plant("carrots", vec![("growth", PropValue::Int(g))], &e));
        assert_eq!(
            [0, 1, 2, 3, 4, 5, 6, 7].map(carrots),
            ["c0", "c0", "c1", "c1", "c2", "c2", "c3", "c3"]
        );
        // Beyond the range: the last variant; below it: the first.
        assert_eq!(carrots(12), "c3");
        assert_eq!(carrots(-1), "c0");
    }

    #[test]
    fn nether_wart_age() {
        let e = plant_entry(&[(Face::Up, vec!["w0", "w1", "w2"])]);
        let wart = |a: i32| {
            let b = plant("nether_wart", vec![("age", PropValue::Int(a))], &e);
            assert_eq!(b.family, Family::Crop);
            assert_eq!(b.model.parts.len(), 4);
            plant_image(&b)
        };
        assert_eq!([0, 1, 2, 3].map(wart), ["w0", "w0", "w1", "w2"]);
    }

    #[test]
    fn sweet_berry_bush_slot() {
        let image = |g: i32| {
            let b = plant(
                "sweet_berry_bush",
                vec![("growth", PropValue::Int(g))],
                &entry(IMAGES),
            );
            assert_eq!(b.model.parts.len(), 2);
            plant_image(&b)
        };
        assert_eq!(
            [0, 1, 2, 3, 7].map(image),
            ["down", "up", "north", "south", "south"]
        );
    }

    #[test]
    fn stems_grow_and_tint() {
        for name in ["melon_stem", "pumpkin_stem"] {
            let stem = |g: i32| plant(name, vec![("growth", PropValue::Int(g))], &entry(IMAGES));
            let b = stem(0);
            assert_eq!(b.family, Family::Crop);
            let corners = quad_corners(&b.model.parts[0]);
            assert_eq!((corners[0][1], corners[3][1]), (2.0, 0.0));
            assert_eq!(quad_face(&b.model.parts[0]).uv, [0.0, 14.0, 16.0, 16.0]);
            assert_eq!(
                quad_face(&b.model.parts[0]).tint,
                Tint::Fixed(Rgb([0, 255, 0]))
            );
            let b = stem(3);
            assert_eq!(quad_corners(&b.model.parts[1])[0][1], 8.0);
            assert_eq!(
                quad_face(&b.model.parts[1]).tint,
                Tint::Fixed(Rgb([96, 231, 12]))
            );
            let b = stem(7);
            assert_eq!(quad_corners(&b.model.parts[0])[0][1], 16.0);
            assert_eq!(
                quad_face(&b.model.parts[0]).tint,
                Tint::Fixed(Rgb([224, 199, 28]))
            );
        }
    }

    #[test]
    fn torchflower_crop_growth() {
        let e = plant_entry(&[(Face::Up, vec!["t0", "t1"])]);
        let image = |g: i32| {
            let b = plant("torchflower_crop", vec![("growth", PropValue::Int(g))], &e);
            assert_eq!(b.model.parts.len(), 2);
            plant_image(&b)
        };
        assert_eq!([0, 3, 4, 7].map(image), ["t0", "t0", "t1", "t1"]);
    }

    #[test]
    fn amethyst_points_along_its_face() {
        let bud = |face: &str| {
            let b = plant(
                "small_amethyst_bud",
                vec![("minecraft:block_face", s(face))],
                &entry(IMAGES),
            );
            assert_eq!(b.family, Family::CrossPlant);
            b
        };
        // Up: the tip of the first quad is at y 16; down: at y 0; north: at z 0.
        let first = |b: &Built| quad_corners(&b.model.parts[0])[0];
        assert_eq!(first(&bud("up")), [0.8, 16.0, 0.8]);
        let down = first(&bud("down"));
        assert!((down[1] - 0.0).abs() < 1e-4 && (down[2] - 15.2).abs() < 1e-4);
        let n = bud("north");
        assert!(first(&n)[2].abs() < 1e-4);
        for (face, axis, at) in [("south", 2, 16.0), ("east", 0, 16.0), ("west", 0, 0.0)] {
            let c = first(&bud(face));
            assert!((c[axis] - at).abs() < 1e-4, "{face}");
        }
        let cluster = plant(
            "amethyst_cluster",
            vec![("minecraft:block_face", s("down"))],
            &entry(IMAGES),
        );
        assert!((quad_corners(&cluster.model.parts[0])[0][1]).abs() < 1e-4);
    }

    #[test]
    fn grass_tints() {
        let tint = |name: &str, props: Vec<(&str, PropValue)>| {
            let b = plant(name, props, &entry(IMAGES));
            assert!(!b.model.fallback, "{name}");
            quad_face(&b.model.parts[0]).tint
        };
        for name in [
            "short_grass",
            "fern",
            "tall_grass",
            "large_fern",
            "reeds",
            "bush",
        ] {
            assert_eq!(tint(name, vec![]), Tint::Grass, "{name}");
        }
        for t in ["default", "tall", "fern"] {
            assert_eq!(
                tint("tallgrass", vec![("tall_grass_type", s(t))]),
                Tint::Grass,
                "{t}"
            );
        }
        assert_eq!(
            tint("tallgrass", vec![("tall_grass_type", s("snow"))]),
            Tint::None
        );
        for (t, expected) in [
            ("grass", Tint::Grass),
            ("fern", Tint::Grass),
            ("sunflower", Tint::None),
            ("rose", Tint::None),
        ] {
            assert_eq!(
                tint("double_plant", vec![("double_plant_type", s(t))]),
                expected,
                "{t}"
            );
        }
        assert_eq!(tint("poppy", vec![]), Tint::None);
        assert_eq!(tint("lilac", vec![]), Tint::None);
        // A variant with its own colour gives a fixed tint.
        let mut e = entry(IMAGES);
        e.textures.faces[Face::Up.index()].variants[0].tint = Some(Rgb([9, 8, 7]));
        let b = plant("poppy", vec![], &e);
        assert_eq!(
            quad_face(&b.model.parts[0]).tint,
            Tint::Fixed(Rgb([9, 8, 7]))
        );
    }

    /// The side of the cell a quad lies on (all four corners share one coordinate), and whether
    /// its front side faces into the cell.
    fn side_of(p: &Part) -> Face {
        let c = quad_corners(p);
        let same = |k: usize| c.iter().all(|p| near(p[k], c[0][k]));
        let low = |k: usize| c[0][k] < 8.0;
        let side = if same(1) {
            if low(1) { Face::Down } else { Face::Up }
        } else if same(2) {
            if low(2) { Face::North } else { Face::South }
        } else if same(0) {
            if low(0) { Face::West } else { Face::East }
        } else {
            panic!("not on a side: {c:?}");
        };
        // The front normal is (bottom-left - top-left) x (top-right - top-left).
        let a = [0, 1, 2].map(|k| c[3][k] - c[0][k]);
        let b = [0, 1, 2].map(|k| c[1][k] - c[0][k]);
        let n = [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ];
        let towards_centre = [0, 1, 2].map(|k| 8.0 - c[0][k]);
        let facing: f32 = (0..3).map(|k| n[k] * towards_centre[k]).sum();
        assert!(facing > 0.0, "front of {side:?} faces out of the cell");
        side
    }

    fn sides_of(b: &Built) -> Vec<Face> {
        assert!(!b.model.fallback);
        b.model.parts.iter().map(side_of).collect()
    }

    /// An entry whose Up slot is `up` and whose other slots are `down` (as for rails).
    fn two_slots(up: &str, down: &str) -> ResolvedBlock {
        let mut e = entry(IMAGES);
        e.textures.faces[Face::Up.index()].variants = vec![variant(up)];
        for face in [Face::Down, Face::North, Face::South, Face::East, Face::West] {
            e.textures.faces[face.index()].variants = vec![variant(down)];
        }
        e
    }

    fn flat_state(name: &str, key: &str, n: i32) -> Built {
        build(&st(name, vec![(key, PropValue::Int(n))]), entry(IMAGES))
    }

    #[test]
    fn vine_sides_by_bit() {
        for (bits, side) in [
            (1, Face::South),
            (2, Face::West),
            (4, Face::North),
            (8, Face::East),
            (0, Face::Up),
        ] {
            let b = flat_state("vine", "vine_direction_bits", bits);
            assert_eq!(b.family, Family::FlatCover);
            assert!(!b.error);
            assert_eq!(sides_of(&b), vec![side], "bits {bits}");
            let p = &b.model.parts[0];
            assert_eq!(p.material, Material::plain(Opacity::Cutout));
            assert_eq!(quad_face(p).tint, Tint::Foliage);
            assert_eq!(quad_face(p).image, "textures/blocks/up");
            assert_eq!(quad_face(p).cull, None);
        }
        // Several bits: one quad per bit, in the order South, West, North, East.
        let b = flat_state("vine", "vine_direction_bits", 1 | 4 | 8);
        assert_eq!(sides_of(&b), vec![Face::South, Face::North, Face::East]);
        let b = flat_state("vine", "vine_direction_bits", 15);
        assert_eq!(b.model.parts.len(), 4);
        // No property: hangs from above.
        assert_eq!(
            sides_of(&build(&st("vine", vec![]), entry(IMAGES))),
            vec![Face::Up]
        );
    }

    #[test]
    fn cover_quads_sit_at_the_inset_and_fill_the_side() {
        let south = flat_state("vine", "vine_direction_bits", 1);
        assert_eq!(
            quad_corners(&south.model.parts[0]),
            [
                [16.0, 16.0, 15.6],
                [0.0, 16.0, 15.6],
                [0.0, 0.0, 15.6],
                [16.0, 0.0, 15.6]
            ]
        );
        let up = flat_state("vine", "vine_direction_bits", 0);
        assert!(
            quad_corners(&up.model.parts[0])
                .iter()
                .all(|c| near(c[1], 15.6))
        );
        // North at the image top on the horizontal quads: the first two corners are at z 0.
        assert!(
            quad_corners(&up.model.parts[0])[..2]
                .iter()
                .all(|c| c[2] == 0.0)
        );
        let down = flat_state("glow_lichen", "multi_face_direction_bits", 1);
        let c = quad_corners(&down.model.parts[0]);
        assert!(c.iter().all(|c| near(c[1], 0.4)));
        assert!(c[..2].iter().all(|c| c[2] == 0.0));
    }

    #[test]
    fn multi_face_sides_by_bit() {
        for name in ["glow_lichen", "sculk_vein", "resin_clump"] {
            for (bits, side) in [
                (1, Face::Down),
                (2, Face::Up),
                (4, Face::South),
                (8, Face::West),
                (16, Face::North),
                (32, Face::East),
            ] {
                let b = flat_state(name, "multi_face_direction_bits", bits);
                assert_eq!(b.family, Family::FlatCover, "{name}");
                assert_eq!(sides_of(&b), vec![side], "{name} bits {bits}");
                let f = quad_face(&b.model.parts[0]);
                assert_eq!(f.tint, Tint::None, "{name}");
                // Only glow lichen gives light (level 7).
                let emission = if name == "glow_lichen" { 7.0 } else { 0.0 };
                assert_eq!(
                    b.model.parts[0].material,
                    Material {
                        emission,
                        ..Material::plain(Opacity::Cutout)
                    }
                );
            }
        }
        let b = flat_state("glow_lichen", "multi_face_direction_bits", 2 | 4 | 32);
        assert_eq!(sides_of(&b), vec![Face::Up, Face::South, Face::East]);
        let b = flat_state("sculk_vein", "multi_face_direction_bits", 63);
        assert_eq!(b.model.parts.len(), 6);
        // No bit: nothing to draw, but a real (empty) model.
        let b = flat_state("sculk_vein", "multi_face_direction_bits", 0);
        assert!(b.model.parts.is_empty() && !b.model.fallback);
    }

    #[test]
    fn ladder_sits_opposite_to_where_it_faces() {
        for (facing, side) in [
            (2, Face::South),
            (3, Face::North),
            (4, Face::East),
            (5, Face::West),
        ] {
            let b = flat_state("ladder", "facing_direction", facing);
            assert_eq!(b.family, Family::FlatCover);
            assert_eq!(sides_of(&b), vec![side], "facing {facing}");
            assert_eq!(quad_face(&b.model.parts[0]).tint, Tint::None);
        }
    }

    #[test]
    fn ground_covers_turn_and_tint() {
        let litter = |dir: &str| {
            build(
                &st(
                    "leaf_litter",
                    vec![
                        ("growth", PropValue::Int(3)),
                        ("minecraft:cardinal_direction", s(dir)),
                    ],
                ),
                entry(IMAGES),
            )
        };
        for (dir, turn) in [("south", 0), ("west", 90), ("north", 180), ("east", 270)] {
            let b = litter(dir);
            assert_eq!(sides_of(&b), vec![Face::Down]);
            let f = quad_face(&b.model.parts[0]);
            assert_eq!(f.rotation, turn, "{dir}");
            assert_eq!(f.tint, Tint::DryFoliage);
            assert!(
                quad_corners(&b.model.parts[0])
                    .iter()
                    .all(|c| near(c[1], 0.4))
            );
        }
        for name in ["pink_petals", "wildflowers"] {
            let b = build(
                &st(name, vec![("minecraft:cardinal_direction", s("north"))]),
                entry(IMAGES),
            );
            assert_eq!(sides_of(&b), vec![Face::Down], "{name}");
            let f = quad_face(&b.model.parts[0]);
            assert_eq!((f.rotation, f.tint), (180, Tint::None), "{name}");
        }
        // No direction: not turned.
        let b = build(&st("pink_petals", vec![]), entry(IMAGES));
        assert_eq!(quad_face(&b.model.parts[0]).rotation, 0);
    }

    #[test]
    fn lily_pad_takes_the_tint_of_its_variant() {
        let mut e = entry(IMAGES);
        e.textures.faces[Face::Up.index()].variants[0].tint = Some(Rgb([1, 2, 3]));
        let b = build(&st("waterlily", vec![]), e);
        assert_eq!(b.family, Family::FlatCover);
        assert_eq!(sides_of(&b), vec![Face::Down]);
        assert_eq!(
            quad_face(&b.model.parts[0]).tint,
            Tint::Fixed(Rgb([1, 2, 3]))
        );
        let b = build(&st("waterlily", vec![]), entry(IMAGES));
        assert_eq!(quad_face(&b.model.parts[0]).tint, Tint::None);
    }

    fn rail(name: &str, direction: i32, powered: Option<bool>) -> Built {
        let mut props = vec![("rail_direction", PropValue::Int(direction))];
        if let Some(p) = powered {
            props.push(("rail_data_bit", PropValue::Bool(p)));
        }
        build(&st(name, props), two_slots("curved_or_powered", "straight"))
    }

    fn image_of(b: &Built) -> (String, u16) {
        let f = quad_face(&b.model.parts[0]);
        (
            f.image.trim_start_matches("textures/blocks/").to_string(),
            f.rotation,
        )
    }

    #[test]
    fn straight_rails() {
        let b = rail("rail", 0, None);
        assert_eq!(b.family, Family::Rail);
        assert_eq!(b.model.parts.len(), 1);
        assert_eq!(b.model.parts[0].material, Material::plain(Opacity::Cutout));
        assert_eq!(image_of(&b), ("straight".to_string(), 0));
        assert_eq!(
            quad_corners(&b.model.parts[0]),
            [
                [0.0, 0.25, 0.0],
                [16.0, 0.25, 0.0],
                [16.0, 0.25, 16.0],
                [0.0, 0.25, 16.0]
            ]
        );
        // East-west: the same quad, the image turned 90 degrees.
        let b = rail("rail", 1, None);
        assert_eq!(image_of(&b), ("straight".to_string(), 90));
        assert_eq!(quad_corners(&b.model.parts[0])[0], [0.0, 0.25, 0.0]);
    }

    #[test]
    fn ascending_rails_rise_towards_the_high_side() {
        // (direction, the x or z coordinate that is high, its value at the high edge)
        for (direction, axis, high_at) in [(2, 0, 16.0), (3, 0, 0.0), (4, 2, 0.0), (5, 2, 16.0)] {
            let b = rail("rail", direction, None);
            assert_eq!(image_of(&b), ("straight".to_string(), 0), "{direction}");
            let c = quad_corners(&b.model.parts[0]);
            // The top corners (image top) are at the high edge, at y 16.25; the bottom ones at y 0.25.
            for i in [0, 1] {
                assert_eq!(
                    (c[i][1], c[i][axis]),
                    (16.25, high_at),
                    "{direction} corner {i}"
                );
            }
            for i in [2, 3] {
                assert_eq!(
                    (c[i][1], c[i][axis]),
                    (0.25, 16.0 - high_at),
                    "{direction} corner {i}"
                );
            }
            // The front side faces up.
            let a = [0, 1, 2].map(|k| c[3][k] - c[0][k]);
            let t = [0, 1, 2].map(|k| c[1][k] - c[0][k]);
            assert!(a[2] * t[0] - a[0] * t[2] > 0.0, "{direction}");
        }
    }

    #[test]
    fn curved_rails_use_the_curved_texture() {
        for (direction, turn) in [(6, 0), (7, 90), (8, 180), (9, 270)] {
            let b = rail("rail", direction, None);
            assert_eq!(
                image_of(&b),
                ("curved_or_powered".to_string(), turn),
                "{direction}"
            );
            assert!(quad_corners(&b.model.parts[0]).iter().all(|c| c[1] == 0.25));
        }
    }

    #[test]
    fn flat_and_sloped_rails_meet() {
        let flat = quad_corners(&rail("rail", 1, None).model.parts[0]);
        let slope = quad_corners(&rail("rail", 2, None).model.parts[0]);
        let low = slope.iter().map(|c| c[1]).fold(f32::INFINITY, f32::min);
        let high = slope.iter().map(|c| c[1]).fold(0.0, f32::max);
        assert_eq!(low, flat[0][1]);
        assert_eq!(high, 16.0 + flat[0][1]);
    }

    #[test]
    fn powered_and_unpowered_golden_rails() {
        for name in ["golden_rail", "detector_rail", "activator_rail"] {
            let on = rail(name, 1, Some(true));
            assert_eq!(on.family, Family::Rail);
            assert_eq!(
                image_of(&on),
                ("curved_or_powered".to_string(), 90),
                "{name}"
            );
            let off = rail(name, 0, Some(false));
            assert_eq!(image_of(&off), ("straight".to_string(), 0), "{name}");
            // A slope keeps the choice of texture.
            assert_eq!(image_of(&rail(name, 3, Some(true))).0, "curved_or_powered");
            assert_eq!(image_of(&rail(name, 3, Some(false))).0, "straight");
        }
        // Missing property: unpowered, north-south.
        let b = build(&st("golden_rail", vec![]), two_slots("on", "off"));
        assert_eq!(image_of(&b), ("off".to_string(), 0));
    }

    fn wire(sides: [&str; 4], signal: i32) -> Built {
        let [north, south, east, west] = sides;
        build(
            &st(
                "redstone_wire",
                vec![
                    ("redstone_north", s(north)),
                    ("redstone_south", s(south)),
                    ("redstone_east", s(east)),
                    ("redstone_west", s(west)),
                    ("redstone_signal", PropValue::Int(signal)),
                ],
            ),
            two_slots("cross", "line"),
        )
    }

    /// The image, rotation, uv and corners of a wire quad.
    type WireQuad = (String, u16, [f32; 4], [[f32; 3]; 4]);

    /// The quads of a wire.
    fn wire_quads(b: &Built) -> Vec<WireQuad> {
        b.model
            .parts
            .iter()
            .map(|p| {
                let f = quad_face(p);
                (
                    f.image.trim_start_matches("textures/blocks/").to_string(),
                    f.rotation,
                    f.uv,
                    quad_corners(p),
                )
            })
            .collect()
    }

    #[test]
    fn redstone_straight_lines() {
        let ns = wire(["side", "side", "none", "none"], 0);
        assert_eq!(ns.family, Family::FlatCover);
        assert_eq!(ns.model.parts.len(), 1);
        assert_eq!(image_of(&ns), ("line".to_string(), 90));
        assert!(
            quad_corners(&ns.model.parts[0])
                .iter()
                .all(|c| c[1] == 0.25)
        );
        let ew = wire(["none", "none", "side", "side"], 0);
        assert_eq!(image_of(&ew), ("line".to_string(), 0));
        // One side: the line along that axis through the whole cell.
        let one = wire(["none", "none", "none", "side"], 0);
        assert_eq!(one.model.parts.len(), 1);
        assert_eq!(image_of(&one), ("line".to_string(), 0));
        assert_eq!(image_of(&wire(["side", "none", "none", "none"], 0)).1, 90);
    }

    #[test]
    fn redstone_cross_when_alone_or_all_four() {
        for sides in [["none"; 4], ["side"; 4]] {
            let b = wire(sides, 0);
            let q = wire_quads(&b);
            if sides[0] == "none" {
                assert_eq!(q.len(), 1);
                assert_eq!((q[0].0.as_str(), q[0].1), ("cross", 0));
                assert_eq!(q[0].2, [0.0, 0.0, 16.0, 16.0]);
            } else {
                // Centre plus four arms.
                assert_eq!(q.len(), 5);
                assert!(q.iter().all(|x| x.0 == "cross" && x.1 == 0));
            }
        }
    }

    #[test]
    fn redstone_corner_has_two_arms() {
        let b = wire(["side", "none", "side", "none"], 0);
        let q = wire_quads(&b);
        assert_eq!(q.len(), 3);
        // The centre, then the north arm and the east arm.
        assert_eq!(q[0].2, [5.0, 5.0, 11.0, 11.0]);
        assert_eq!(q[1].2, [5.0, 0.0, 11.0, 5.0]);
        assert_eq!(q[1].3[0], [5.0, 0.25, 0.0]);
        assert_eq!(q[1].3[2], [11.0, 0.25, 5.0]);
        assert_eq!(q[2].2, [11.0, 5.0, 16.0, 11.0]);
        assert_eq!(q[2].3[0], [11.0, 0.25, 5.0]);
        assert_eq!(q[2].3[2], [16.0, 0.25, 11.0]);
    }

    #[test]
    fn redstone_up_adds_a_vertical_quad() {
        let b = wire(["none", "none", "up", "side"], 0);
        let q = wire_quads(&b);
        // The flat line, then the vertical one against the east face.
        assert_eq!(q.len(), 2);
        assert_eq!((q[0].0.as_str(), q[0].1), ("line", 0));
        assert_eq!((q[1].0.as_str(), q[1].1), ("line", 90));
        assert!(q[1].3.iter().all(|c| c[0] == 15.75));
        let ys: Vec<f32> = q[1].3.iter().map(|c| c[1]).collect();
        assert!(ys.contains(&0.0) && ys.contains(&16.0));
        assert_eq!(
            quad_face(&b.model.parts[1]).tint,
            quad_face(&b.model.parts[0]).tint
        );
        // Without the side properties (the old states): the cross.
        let b = build(
            &st(
                "redstone_wire",
                vec![("redstone_signal", PropValue::Int(3))],
            ),
            two_slots("cross", "line"),
        );
        assert_eq!(image_of(&b), ("cross".to_string(), 0));
    }

    #[test]
    fn redstone_tint_follows_the_signal() {
        let tint = |signal| quad_face(&wire(["none"; 4], signal).model.parts[0]).tint;
        assert_eq!(tint(0), Tint::Fixed(Rgb([75, 0, 0])));
        assert_eq!(tint(15), Tint::Fixed(Rgb([251, 49, 0])));
        assert_eq!(tint(8), Tint::Fixed(Rgb([169, 0, 0])));
        // Out of range: clamped.
        assert_eq!(tint(40), Tint::Fixed(Rgb([251, 49, 0])));
    }

    #[test]
    fn redstone_wire_colour_matches_the_fit() {
        let expect = [
            (0, [75, 0, 0]),
            (12, [216, 0, 0]),
            (13, [228, 6, 0]),
            (14, [240, 28, 0]),
            (15, [251, 49, 0]),
        ];
        for (signal, rgb) in expect {
            assert_eq!(redstone_wire_colour(signal), Rgb(rgb), "signal {signal}");
        }
        for s in 0..15 {
            assert!(redstone_wire_colour(s + 1).0[0] >= redstone_wire_colour(s).0[0]);
        }
        let top = redstone_wire_colour(15).0;
        for (got, want) in top.iter().zip([251i32, 49, 0]) {
            assert!((*got as i32 - want).abs() <= 3);
        }
    }

    /// The built string joined on `sides` (North, South, East, West), stored.
    fn string(sides: [bool; 4]) -> Built {
        let mut props = vec![("suspended_bit", PropValue::Bool(true))];
        for (key, on) in CONNECTION_KEYS.into_iter().zip(sides) {
            props.push((key, PropValue::Bool(on)));
        }
        let b = build(&st("trip_wire", props), entry(IMAGES));
        assert_eq!(b.family, Family::FlatCover);
        assert!(!b.error);
        b
    }

    /// The quarters a string draws, along x and along z.
    fn quarters(b: &Built) -> (Vec<u8>, Vec<u8>) {
        let (mut x, mut z) = (Vec::new(), Vec::new());
        for part in &b.model.parts {
            let c = quad_corners(part);
            if c[0][2] == c[1][2] {
                x.push((c[0][0] / 4.0) as u8);
            } else {
                z.push((c[1][2] / 4.0) as u8);
            }
        }
        x.sort_unstable();
        z.sort_unstable();
        (x, z)
    }

    #[test]
    fn a_string_joined_nowhere_crosses_its_cell() {
        let b = string([false; 4]);
        assert_eq!(quarters(&b), (vec![], vec![0, 1, 2, 3]));
    }

    #[test]
    fn a_string_joined_on_one_side_goes_a_quarter_past_the_middle() {
        let [n, s, e, w] = [0, 1, 2, 3].map(|i| string(std::array::from_fn(|j| i == j)));
        assert_eq!(quarters(&n), (vec![], vec![0, 1, 2]));
        assert_eq!(quarters(&s), (vec![], vec![1, 2, 3]));
        assert_eq!(quarters(&e), (vec![1, 2, 3], vec![]));
        assert_eq!(quarters(&w), (vec![0, 1, 2], vec![]));
    }

    #[test]
    fn a_string_joined_on_more_sides_ends_at_the_middle() {
        let line = string([false, false, true, true]);
        assert_eq!(quarters(&line), (vec![0, 1, 2, 3], vec![]));
        let corner = string([false, true, true, false]);
        assert_eq!(quarters(&corner), (vec![2, 3], vec![2, 3]));
        let tee = string([true, true, false, true]);
        assert_eq!(quarters(&tee), (vec![0, 1], vec![0, 1, 2, 3]));
        let all = string([true; 4]);
        assert_eq!(quarters(&all), (vec![0, 1, 2, 3], vec![0, 1, 2, 3]));
    }

    #[test]
    fn a_strand_shows_two_rows_of_its_image_towards_east_and_north() {
        let east = string([false, false, true, true]);
        assert_eq!(
            quad_corners(&east.model.parts[0]),
            [
                [0.0, 3.5, 7.75],
                [4.0, 3.5, 7.75],
                [4.0, 3.5, 8.25],
                [0.0, 3.5, 8.25]
            ]
        );
        let north = string([true, true, false, false]);
        assert_eq!(
            quad_corners(&north.model.parts[0]),
            [
                [7.75, 3.5, 4.0],
                [7.75, 3.5, 0.0],
                [8.25, 3.5, 0.0],
                [8.25, 3.5, 4.0]
            ]
        );
        for part in east.model.parts.iter().chain(&north.model.parts) {
            assert_eq!(quad_face(part).uv, [0.0, 0.0, 16.0, 2.0]);
            assert_eq!(quad_face(part).tint, Tint::None);
        }
    }

    #[test]
    fn a_tied_string_shows_the_next_two_rows() {
        let state = st("trip_wire", vec![("attached_bit", PropValue::Bool(true))]);
        let b = build(&state, entry(IMAGES));
        for part in &b.model.parts {
            assert_eq!(quad_face(part).uv, [0.0, 2.0, 16.0, 4.0]);
            assert!(quad_corners(part).iter().all(|c| c[1] == 3.5));
        }
    }

    #[test]
    fn a_string_on_the_ground_has_the_same_height() {
        for suspended in [false, true] {
            let state = st(
                "trip_wire",
                vec![("suspended_bit", PropValue::Bool(suspended))],
            );
            let b = build(&state, entry(IMAGES));
            for part in &b.model.parts {
                assert!(quad_corners(part).iter().all(|c| c[1] == 3.5));
            }
        }
    }

    #[test]
    fn a_string_without_stored_sides_joins_strings_and_hooks_that_face_it() {
        let bare = st("trip_wire", vec![]);
        assert!(needs_neighbours(&bare));
        let other = st("trip_wire", vec![]);
        // Held on the east side of its cell, so it faces a string west of it.
        let facing = st("tripwire_hook", vec![("direction", PropValue::Int(1))]);
        let turned = st("tripwire_hook", vec![("direction", PropValue::Int(3))]);
        let stone = st("stone", vec![]);
        let around = |east: &BlockState| {
            context_of(&bare, &|x, y, z| match (x, y, z) {
                (1, 0, 0) => [Some(east), None],
                (0, 0, -1) => [Some(&other), None],
                (0, 0, 1) => [Some(&stone), None],
                _ => [None, None],
            })
        };
        assert_eq!(around(&facing), 1 | 4);
        assert_eq!(around(&turned), 1);
        assert_eq!(around(&other), 1 | 4);
        assert_eq!(context_of(&bare, &|_, _, _| [None, None]), 0);
        let joined = build_in(&|_| Ok(entry(IMAGES)), &bare, 1 | 4);
        assert_eq!(quarters(&joined), (vec![2, 3], vec![0, 1]));
    }

    #[test]
    fn a_string_with_stored_sides_does_not_look_around() {
        let keys = CONNECTION_KEYS.into_iter();
        let stored = st(
            "trip_wire",
            keys.map(|k| (k, PropValue::Bool(false))).collect(),
        );
        assert!(!needs_neighbours(&stored));
        let other = st("trip_wire", vec![]);
        assert_eq!(context_of(&stored, &|_, _, _| [Some(&other), None]), 0);
    }

    #[test]
    fn flat_covers_without_textures_are_build_errors() {
        for name in ["vine", "ladder", "rail", "redstone_wire"] {
            let b = build_with(&|_| Err(TextureError::NoTextures), &st(name, vec![]));
            assert!(b.model.fallback && b.error, "{name}");
        }
    }

    // Slabs and stairs.

    fn vh(half: &str) -> Vec<(&'static str, PropValue)> {
        vec![("minecraft:vertical_half", s(half))]
    }

    /// The boxes of a built model as (min, max) pairs.
    fn boxes(b: &Built) -> Vec<([f32; 3], [f32; 3])> {
        assert!(!b.model.fallback);
        b.model
            .parts
            .iter()
            .map(|p| (min_of(p), max_of(p)))
            .collect()
    }

    #[test]
    fn slab_bottom_top_and_double() {
        let bottom = build(&st("oak_slab", vh("bottom")), entry(IMAGES));
        assert_eq!(bottom.family, Family::Slab);
        assert!(!bottom.error);
        assert_eq!(boxes(&bottom), vec![([0.0; 3], [16.0, 8.0, 16.0])]);
        let p = &bottom.model.parts[0];
        assert_eq!(p.material, Material::plain(Opacity::Opaque));
        // On the cell boundary: culled by its own direction; the top is inside the cell.
        assert_eq!(face_of(p, Face::Up).cull, None);
        for face in [Face::Down, Face::North, Face::South, Face::East, Face::West] {
            assert_eq!(face_of(p, face).cull, Some(face), "{face:?}");
        }
        // The side shows the lower half of the image; Up shows all of it.
        assert_eq!(face_of(p, Face::South).uv, [0.0, 8.0, 16.0, 16.0]);
        assert_eq!(face_of(p, Face::Up).uv, [0.0, 0.0, 16.0, 16.0]);
        assert_eq!(face_of(p, Face::Up).image, "textures/blocks/up");

        let top = build(&st("oak_slab", vh("top")), entry(IMAGES));
        assert_eq!(boxes(&top), vec![([0.0, 8.0, 0.0], [16.0; 3])]);
        let p = &top.model.parts[0];
        assert_eq!(face_of(p, Face::Up).cull, Some(Face::Up));
        assert_eq!(face_of(p, Face::Down).cull, None);
        assert_eq!(face_of(p, Face::East).uv, [0.0, 0.0, 16.0, 8.0]);

        // No property: a bottom slab.
        let none = build(&st("oak_slab", vec![]), entry(IMAGES));
        assert_eq!(boxes(&none), boxes(&bottom));

        for half in ["bottom", "top"] {
            let double = build(&st("oak_double_slab", vh(half)), entry(IMAGES));
            assert_eq!(double.family, Family::Slab);
            assert_eq!(boxes(&double), vec![([0.0; 3], [16.0; 3])]);
            for face in Face::ALL {
                assert_eq!(face_of(&double.model.parts[0], face).cull, Some(face));
            }
        }
    }

    #[test]
    fn slab_textures_follow_the_entry_and_tints_follow_the_variant() {
        let mut e = entry(IMAGES);
        e.textures.faces[Face::Up.index()].variants[0].tint = Some(Rgb([1, 2, 3]));
        e.textures.faces[Face::North.index()].variants[0].overlay = Some(Rgb([4, 5, 6]));
        let b = build(&st("oak_slab", vh("bottom")), e);
        let p = &b.model.parts[0];
        assert_eq!(face_of(p, Face::Up).tint, Tint::Fixed(Rgb([1, 2, 3])));
        assert_eq!(face_of(p, Face::North).tint, Tint::Grass);
        assert_eq!(face_of(p, Face::North).overlay, Some(Rgb([4, 5, 6])));
        assert_eq!(face_of(p, Face::South).tint, Tint::None);
        assert_eq!(face_of(p, Face::Down).image, "textures/blocks/down");
        // Without textures: a build error, as for the cubes.
        let b = build_with(
            &|_| Err(TextureError::NoTextures),
            &st("oak_slab", vh("top")),
        );
        assert!(b.model.fallback && b.error);
    }

    #[test]
    fn old_stone_slab_names_are_upgraded() {
        let old = |name: &str, key: &str, kind: &str, half: &str| {
            let mut props = vh(half);
            props.push((key, s(kind)));
            st(name, props)
        };
        let single = [
            ("stone_brick", "stone_brick_slab"),
            ("smooth_stone", "smooth_stone_slab"),
            ("cobblestone", "cobblestone_slab"),
            ("brick", "brick_slab"),
            ("sandstone", "sandstone_slab"),
            ("quartz", "quartz_slab"),
            ("nether_brick", "nether_brick_slab"),
        ];
        for (kind, new) in single {
            let up = upgrade_slab(&old("stone_block_slab", "stone_slab_type", kind, "top"));
            assert_eq!(up, Some(st(new, vh("top"))), "{kind}");
            let double = upgrade_slab(&old(
                "double_stone_block_slab",
                "stone_slab_type",
                kind,
                "bottom",
            ));
            let name = format!("{}_double_slab", new.trim_end_matches("_slab"));
            assert_eq!(double, Some(st(&name, vh("bottom"))), "{kind}");
        }
        let four = [
            ("mossy_stone_brick", "mossy_stone_brick_slab"),
            ("stone", "normal_stone_slab"),
            ("smooth_quartz", "smooth_quartz_slab"),
            ("cut_sandstone", "cut_sandstone_slab"),
            ("cut_red_sandstone", "cut_red_sandstone_slab"),
        ];
        for (kind, new) in four {
            let up = upgrade_slab(&old(
                "stone_block_slab4",
                "stone_slab_type_4",
                kind,
                "bottom",
            ));
            assert_eq!(up, Some(st(new, vh("bottom"))), "{kind}");
        }
        // The specific example from the rules.
        assert_eq!(
            upgrade_slab(&old(
                "double_stone_block_slab",
                "stone_slab_type",
                "smooth_stone",
                "bottom"
            ))
            .unwrap()
            .name,
            "minecraft:smooth_stone_double_slab"
        );
        // Unknown types and other old names have no new name; current names stay as they are.
        assert_eq!(
            upgrade_slab(&old("stone_block_slab", "stone_slab_type", "wood", "top")),
            None
        );
        assert_eq!(
            upgrade_slab(&old(
                "stone_block_slab4",
                "stone_slab_type_4",
                "nope",
                "top"
            )),
            None
        );
        assert_eq!(upgrade_slab(&st("stone_block_slab", vh("top"))), None);
        let current = st("oak_slab", vh("top"));
        assert_eq!(upgrade_slab(&current), Some(current));

        // A built old slab uses the textures of the new name and is a real model.
        let names = std::cell::RefCell::new(Vec::new());
        let resolve = |name: &str| {
            names.borrow_mut().push(name.to_string());
            Ok(entry(IMAGES))
        };
        let b = build_with(
            &resolve,
            &old("stone_block_slab", "stone_slab_type", "brick", "top"),
        );
        assert_eq!(b.family, Family::Slab);
        assert!(!b.model.fallback && !b.error);
        assert_eq!(boxes(&b), vec![([0.0, 8.0, 0.0], [16.0; 3])]);
        assert_eq!(*names.borrow(), vec!["brick_slab".to_string()]);
        // An unknown type stays fallback, and is not a texture error.
        let b = build(
            &old("stone_block_slab", "stone_slab_type", "wood", "top"),
            entry(IMAGES),
        );
        assert_eq!(b.family, Family::Slab);
        assert!(b.model.fallback && !b.error);
    }

    fn stairs_state(direction: i32, upside_down: bool, corner: Option<&str>) -> BlockState {
        let mut props = vec![
            ("weirdo_direction", PropValue::Int(direction)),
            ("upside_down_bit", PropValue::Bool(upside_down)),
        ];
        if let Some(c) = corner {
            props.push(("minecraft:corner", s(c)));
        }
        st("oak_stairs", props)
    }

    fn stairs(direction: i32, upside_down: bool, corner: &str) -> Built {
        let b = build(
            &stairs_state(direction, upside_down, Some(corner)),
            entry(IMAGES),
        );
        assert_eq!(b.family, Family::Stairs);
        assert!(!b.error);
        b
    }

    const SLAB_BOTTOM: ([f32; 3], [f32; 3]) = ([0.0; 3], [16.0, 8.0, 16.0]);

    #[test]
    fn straight_stairs_rise_towards_their_side_in_all_four_directions() {
        // weirdo_direction 0 east, 1 west, 2 south, 3 north.
        let high = [
            (0, ([8.0, 8.0, 0.0], [16.0, 16.0, 16.0])),
            (1, ([0.0, 8.0, 0.0], [8.0, 16.0, 16.0])),
            (2, ([0.0, 8.0, 8.0], [16.0, 16.0, 16.0])),
            (3, ([0.0, 8.0, 0.0], [16.0, 16.0, 8.0])),
        ];
        for (direction, half) in high {
            let b = stairs(direction, false, "none");
            assert_eq!(boxes(&b), vec![SLAB_BOTTOM, half], "{direction}");
            // No stored corner is the same as the stored "none".
            let plain = build(&stairs_state(direction, false, None), entry(IMAGES));
            assert_eq!(plain.model, b.model);
        }
    }

    #[test]
    fn stair_corners() {
        // Facing east: left is north (z 0..8), right is south (z 8..16).
        let cases = [
            ("outer_left", vec![([8.0, 8.0, 0.0], [16.0, 16.0, 8.0])]),
            ("outer_right", vec![([8.0, 8.0, 8.0], [16.0, 16.0, 16.0])]),
            (
                "inner_left",
                vec![
                    ([8.0, 8.0, 0.0], [16.0, 16.0, 16.0]),
                    ([0.0, 8.0, 0.0], [8.0, 16.0, 8.0]),
                ],
            ),
            (
                "inner_right",
                vec![
                    ([8.0, 8.0, 0.0], [16.0, 16.0, 16.0]),
                    ([0.0, 8.0, 8.0], [8.0, 16.0, 16.0]),
                ],
            ),
        ];
        for (corner, high) in cases {
            let mut expected = vec![SLAB_BOTTOM];
            expected.extend(high);
            assert_eq!(boxes(&stairs(0, false, corner)), expected, "{corner}");
        }
        // Facing north: left is west (x 0..8).
        let b = stairs(3, false, "outer_left");
        assert_eq!(boxes(&b)[1], ([0.0, 8.0, 0.0], [8.0, 16.0, 8.0]));
        let b = stairs(3, false, "inner_right");
        assert_eq!(boxes(&b)[1], ([0.0, 8.0, 0.0], [16.0, 16.0, 8.0]));
        assert_eq!(boxes(&b)[2], ([8.0, 8.0, 8.0], [16.0, 16.0, 16.0]));
        // Facing south: left is east (x 8..16).
        let b = stairs(2, false, "outer_left");
        assert_eq!(boxes(&b)[1], ([8.0, 8.0, 8.0], [16.0, 16.0, 16.0]));
        // Facing west: left is south (z 8..16).
        let b = stairs(1, false, "inner_left");
        assert_eq!(boxes(&b)[2], ([8.0, 8.0, 8.0], [16.0, 16.0, 16.0]));
    }

    #[test]
    fn upside_down_stairs_are_turned_over() {
        let b = stairs(0, true, "none");
        assert_eq!(
            boxes(&b),
            vec![
                ([0.0, 8.0, 0.0], [16.0, 16.0, 16.0]),
                ([8.0, 0.0, 0.0], [16.0, 8.0, 16.0]),
            ]
        );
        let b = stairs(0, true, "inner_left");
        assert_eq!(
            boxes(&b),
            vec![
                ([0.0, 8.0, 0.0], [16.0, 16.0, 16.0]),
                ([8.0, 0.0, 0.0], [16.0, 8.0, 16.0]),
                ([0.0, 0.0, 0.0], [8.0, 8.0, 8.0]),
            ]
        );
    }

    #[test]
    fn stair_faces_cull_on_the_boundary_and_hide_inner_faces() {
        let b = stairs(0, false, "inner_left");
        let [slab, high, quarter] = &b.model.parts[..] else {
            panic!("three boxes");
        };
        for p in &b.model.parts {
            assert_eq!(p.material, Material::plain(Opacity::Opaque));
        }
        // The slab: only Down and the four sides are on the boundary.
        assert_eq!(face_of(slab, Face::Up).cull, None);
        assert_eq!(face_of(slab, Face::Down).cull, Some(Face::Down));
        // The high half (x 8..16): East, North and South are on the boundary, West is inside.
        assert_eq!(face_of(high, Face::East).cull, Some(Face::East));
        assert_eq!(face_of(high, Face::North).cull, Some(Face::North));
        assert_eq!(face_of(high, Face::South).cull, Some(Face::South));
        assert_eq!(face_of(high, Face::West).cull, None);
        assert_eq!(face_of(high, Face::Up).cull, Some(Face::Up));
        // The face resting on the slab is left out.
        assert!(box_of(high).2[Face::Down.index()].is_none());
        // The quarter (x 0..8, z 0..8): West and North on the boundary; its East face is hidden
        // by the high half, its South face is inside the cell.
        assert_eq!(face_of(quarter, Face::West).cull, Some(Face::West));
        assert_eq!(face_of(quarter, Face::North).cull, Some(Face::North));
        assert_eq!(face_of(quarter, Face::South).cull, None);
        assert!(box_of(quarter).2[Face::East.index()].is_none());
        assert!(box_of(quarter).2[Face::Down.index()].is_none());

        // Upside down, the face resting on the slab is the Up face.
        let b = stairs(0, true, "none");
        let high = &b.model.parts[1];
        assert!(box_of(high).2[Face::Up.index()].is_none());
        assert!(box_of(high).2[Face::Down.index()].is_some());
        assert_eq!(face_of(high, Face::Down).cull, Some(Face::Down));
    }

    #[test]
    fn stair_textures_are_placed_by_position() {
        let b = stairs(0, false, "none");
        let [slab, high] = &b.model.parts[..] else {
            panic!("two boxes");
        };
        // The bottom slab side shows the lower half of the image.
        assert_eq!(face_of(slab, Face::South).uv, [0.0, 8.0, 16.0, 16.0]);
        // The high box (x 8..16, y 8..16, z 0..16) shows the matching parts.
        assert_eq!(face_of(high, Face::South).uv, [8.0, 0.0, 16.0, 8.0]);
        assert_eq!(face_of(high, Face::North).uv, [0.0, 0.0, 8.0, 8.0]);
        assert_eq!(face_of(high, Face::East).uv, [0.0, 0.0, 16.0, 8.0]);
        assert_eq!(face_of(high, Face::Up).uv, [8.0, 0.0, 16.0, 16.0]);
        assert_eq!(face_of(high, Face::Up).image, "textures/blocks/up");
    }

    #[test]
    fn a_stored_corner_wins_over_the_context() {
        let stored = stairs_state(0, false, Some("outer_left"));
        let plain = build_in(&|_| Ok(entry(IMAGES)), &stored, 0);
        let other = build_in(
            &|_| Ok(entry(IMAGES)),
            &stored,
            Corner::InnerRight.index() as u32,
        );
        assert_eq!(plain.model, other.model);
        assert_eq!(boxes(&plain).len(), 2);
        // Without a stored corner the context chooses it.
        let free = stairs_state(0, false, None);
        for corner in Corner::ALL {
            let b = build_in(&|_| Ok(entry(IMAGES)), &free, corner.index() as u32);
            let expected = stairs(0, false, corner.name());
            assert_eq!(b.model, expected.model, "{}", corner.name());
        }
        // A context beyond the corners is straight.
        let b = build_in(&|_| Ok(entry(IMAGES)), &free, 99);
        assert_eq!(b.model, stairs(0, false, "none").model);
    }

    /// Cells around a stair: (dx, dy, dz, layer) to state.
    struct Around(Vec<((i32, i32, i32, usize), BlockState)>);

    impl Around {
        fn with(mut self, at: (i32, i32, i32), layer: usize, state: BlockState) -> Around {
            self.0.push(((at.0, at.1, at.2, layer), state));
            self
        }

        fn cell(&self, dx: i32, dy: i32, dz: i32) -> Cell<'_> {
            let get = |layer: usize| {
                self.0
                    .iter()
                    .find(|(k, _)| *k == (dx, dy, dz, layer))
                    .map(|(_, s)| s)
            };
            [get(0), get(1)]
        }
    }

    fn corner_with(state: &BlockState, around: &Around) -> Corner {
        computed_corner(state, &|x, y, z| around.cell(x, y, z))
    }

    // Offsets: East (1,0,0), West (-1,0,0), South (0,0,1), North (0,0,-1).
    const E: (i32, i32, i32) = (1, 0, 0);
    const W: (i32, i32, i32) = (-1, 0, 0);
    const S: (i32, i32, i32) = (0, 0, 1);
    const N: (i32, i32, i32) = (0, 0, -1);
    // The directions of `weirdo_direction`.
    const D_E: i32 = 0;
    const D_W: i32 = 1;
    const D_S: i32 = 2;
    const D_N: i32 = 3;

    fn stair(direction: i32) -> BlockState {
        stairs_state(direction, false, None)
    }

    #[test]
    fn corner_rule_outer() {
        // Ours rises east: left is north, right is south. B is the cell to the east.
        let us = stair(D_E);
        let none = Around(vec![]);
        assert_eq!(corner_with(&us, &none), Corner::None);
        // B rises north (our left): outer left. B rises south: outer right.
        assert_eq!(
            corner_with(&us, &Around(vec![]).with(E, 0, stair(D_N))),
            Corner::OuterLeft
        );
        assert_eq!(
            corner_with(&us, &Around(vec![]).with(E, 0, stair(D_S))),
            Corner::OuterRight
        );
        // Another kind of stairs counts, other blocks and other upside-down bits do not.
        let other = st(
            "stone_brick_stairs",
            vec![
                ("weirdo_direction", PropValue::Int(D_N)),
                ("upside_down_bit", PropValue::Bool(false)),
            ],
        );
        assert_eq!(
            corner_with(&us, &Around(vec![]).with(E, 0, other)),
            Corner::OuterLeft
        );
        let flipped = stairs_state(D_N, true, None);
        assert_eq!(
            corner_with(&us, &Around(vec![]).with(E, 0, flipped)),
            Corner::None
        );
        let stone = st("stone", vec![("weirdo_direction", PropValue::Int(D_N))]);
        assert_eq!(
            corner_with(&us, &Around(vec![]).with(E, 0, stone)),
            Corner::None
        );
        // Only layer 0 counts.
        assert_eq!(
            corner_with(&us, &Around(vec![]).with(E, 1, stair(D_N))),
            Corner::None
        );
        // B rising the same way or the opposite way (not across ours) changes nothing.
        for d in [D_E, D_W] {
            assert_eq!(
                corner_with(&us, &Around(vec![]).with(E, 0, stair(d))),
                Corner::None
            );
        }
        // The "not if": B rises north, so the cell to the south of ours (opposite to B's side)
        // must not be a stair rising east like ours.
        let blocked = Around(vec![]).with(E, 0, stair(D_N)).with(S, 0, stair(D_E));
        assert_eq!(corner_with(&us, &blocked), Corner::None);
        // A stair there that rises another way does not block it.
        let open = Around(vec![]).with(E, 0, stair(D_N)).with(S, 0, stair(D_W));
        assert_eq!(corner_with(&us, &open), Corner::OuterLeft);
        // The same for B rising south: the cell to the north is the one that blocks.
        let blocked = Around(vec![]).with(E, 0, stair(D_S)).with(N, 0, stair(D_E));
        assert_eq!(corner_with(&us, &blocked), Corner::None);
        // Only a stair counts, even one named alike elsewhere: the cell north of us is not looked
        // at when B rises north.
        let elsewhere = Around(vec![]).with(E, 0, stair(D_N)).with(N, 0, stair(D_E));
        assert_eq!(corner_with(&us, &elsewhere), Corner::OuterLeft);
    }

    #[test]
    fn corner_rule_inner() {
        // Ours rises east. R is the cell to the west.
        let us = stair(D_E);
        assert_eq!(
            corner_with(&us, &Around(vec![]).with(W, 0, stair(D_N))),
            Corner::InnerLeft
        );
        assert_eq!(
            corner_with(&us, &Around(vec![]).with(W, 0, stair(D_S))),
            Corner::InnerRight
        );
        for d in [D_E, D_W] {
            assert_eq!(
                corner_with(&us, &Around(vec![]).with(W, 0, stair(d))),
                Corner::None
            );
        }
        // The "not if": R rises north, so the cell to the north of ours must not be a stair
        // rising east like ours.
        let blocked = Around(vec![]).with(W, 0, stair(D_N)).with(N, 0, stair(D_E));
        assert_eq!(corner_with(&us, &blocked), Corner::None);
        let open = Around(vec![]).with(W, 0, stair(D_N)).with(N, 0, stair(D_W));
        assert_eq!(corner_with(&us, &open), Corner::InnerLeft);
        let blocked = Around(vec![]).with(W, 0, stair(D_S)).with(S, 0, stair(D_E));
        assert_eq!(corner_with(&us, &blocked), Corner::None);
        // A different upside-down bit does not match.
        let flipped = stairs_state(D_S, true, None);
        assert_eq!(
            corner_with(&us, &Around(vec![]).with(W, 0, flipped)),
            Corner::None
        );
    }

    #[test]
    fn corner_rule_order_and_directions() {
        let us = stair(D_E);
        // Rule 1 wins over rule 2.
        let both = Around(vec![]).with(E, 0, stair(D_S)).with(W, 0, stair(D_N));
        assert_eq!(corner_with(&us, &both), Corner::OuterRight);
        // When rule 1 is blocked, rule 2 still applies.
        let blocked_one = both.with(N, 0, stair(D_E));
        // The cell north of ours blocks rule 1 (B rises south) and also rule 2 (R rises north).
        assert_eq!(corner_with(&us, &blocked_one), Corner::None);
        let only_one_blocked = Around(vec![])
            .with(E, 0, stair(D_N))
            .with(S, 0, stair(D_E))
            .with(W, 0, stair(D_N));
        assert_eq!(corner_with(&us, &only_one_blocked), Corner::InnerLeft);

        // The rule turns with the stair: ours rises north (left is west, right is east).
        let us = stair(D_N);
        assert_eq!(
            corner_with(&us, &Around(vec![]).with(N, 0, stair(D_W))),
            Corner::OuterLeft
        );
        assert_eq!(
            corner_with(&us, &Around(vec![]).with(N, 0, stair(D_E))),
            Corner::OuterRight
        );
        assert_eq!(
            corner_with(&us, &Around(vec![]).with(S, 0, stair(D_W))),
            Corner::InnerLeft
        );
        // Ours rises south (left is east).
        let us = stair(D_S);
        assert_eq!(
            corner_with(&us, &Around(vec![]).with(S, 0, stair(D_E))),
            Corner::OuterLeft
        );
        assert_eq!(
            corner_with(&us, &Around(vec![]).with(N, 0, stair(D_W))),
            Corner::InnerRight
        );
        // Ours rises west (left is south).
        let us = stair(D_W);
        assert_eq!(
            corner_with(&us, &Around(vec![]).with(W, 0, stair(D_S))),
            Corner::OuterLeft
        );
        assert_eq!(
            corner_with(&us, &Around(vec![]).with(E, 0, stair(D_N))),
            Corner::InnerRight
        );
        // Not a stair: nothing.
        assert_eq!(
            corner_with(&st("stone", vec![]), &Around(vec![]).with(E, 0, stair(D_N))),
            Corner::None
        );
    }

    #[test]
    fn corner_names_and_context() {
        for (i, c) in Corner::ALL.into_iter().enumerate() {
            assert_eq!(c.index(), i);
            assert_eq!(Corner::from_name(c.name()), Some(c));
        }
        assert_eq!(Corner::from_name("middle"), None);
        // Which states need neighbours.
        assert!(needs_neighbours(&stair(D_E)));
        assert!(!needs_neighbours(&stairs_state(0, false, Some("none"))));
        assert!(!needs_neighbours(&st("oak_slab", vh("top"))));
        assert!(!needs_neighbours(&st("stone", vec![])));
        for name in [
            "water",
            "flowing_water",
            "lava",
            "flowing_lava",
            "bubble_column",
        ] {
            assert!(needs_neighbours(&st(name, vec![])), "{name}");
        }
        // The context of a stair is its computed corner; a stored corner has none.
        let around = Around(vec![]).with(E, 0, stair(D_N));
        let lookup = |x, y, z| around.cell(x, y, z);
        assert_eq!(
            context_of(&stair(D_E), &lookup),
            Corner::OuterLeft.index() as u32
        );
        assert_eq!(
            context_of(&stairs_state(0, false, Some("none")), &lookup),
            0
        );
        assert_eq!(context_of(&st("stone", vec![]), &lookup), 0);
        let cell = cell_context(&stair(D_E), None, &lookup);
        assert_eq!(cell.layer0, Corner::OuterLeft.index() as u32);
        assert_eq!(cell.layer1, 0);
    }

    /// Stone in the eight cells around a cell, which the water corners ignore.
    fn stone_ring() -> Around {
        let mut around = Around(vec![]);
        for dz in -1..=1 {
            for dx in -1..=1 {
                if (dx, dz) != (0, 0) {
                    around = around.with((dx, 0, dz), 0, st("stone", vec![]));
                }
            }
        }
        around
    }

    fn water_depth(name: &str, depth: i32) -> BlockState {
        st(name, vec![("liquid_depth", PropValue::Int(depth))])
    }

    fn top_of(b: &Built) -> f32 {
        max_of(part(b))[1]
    }

    #[test]
    fn a_liquid_under_the_same_liquid_is_full_height() {
        let up = (0, 1, 0);
        let source = water_depth("water", 0);
        let ctx =
            |state: &BlockState, around: Around| context_of(state, &|x, y, z| around.cell(x, y, z));
        // Nothing above, a block above, the other liquid above: unchanged.
        assert_eq!(ctx(&source, stone_ring()), 0);
        assert_eq!(
            ctx(&source, stone_ring().with(up, 0, st("stone", vec![]))),
            0
        );
        assert_eq!(
            ctx(&source, stone_ring().with(up, 0, st("lava", vec![]))),
            0
        );
        // Water in layer 0 of the cell above, or in layer 1 (under a block that holds water).
        for name in ["water", "flowing_water", "bubble_column"] {
            assert_eq!(
                ctx(&source, stone_ring().with(up, 0, st(name, vec![]))),
                1,
                "{name}"
            );
        }
        assert_eq!(
            ctx(
                &source,
                stone_ring().with(up, 0, st("oak_slab", vh("bottom"))).with(
                    up,
                    1,
                    st("water", vec![])
                )
            ),
            1
        );
        // A side neighbour does not count.
        assert_eq!(
            ctx(&source, stone_ring().with(N, 0, st("water", vec![]))),
            0
        );
        // The same for lava, and water never raises lava.
        let lava = water_depth("flowing_lava", 3);
        assert_eq!(ctx(&lava, stone_ring().with(up, 0, st("lava", vec![]))), 1);
        assert_eq!(ctx(&lava, stone_ring().with(up, 0, st("water", vec![]))), 0);
        // A liquid that is already full has no context.
        assert_eq!(
            ctx(
                &water_depth("water", 9),
                Around(vec![]).with(up, 0, st("water", vec![]))
            ),
            0
        );
        // A bubble column is a source: raised by water above.
        assert_eq!(
            ctx(
                &st("bubble_column", vec![]),
                Around(vec![]).with(up, 0, st("water", vec![]))
            ),
            1
        );

        // The model: 16 high with the context, lower without.
        let resolve = |_: &str| Ok(entry(IMAGES));
        for state in [source, lava, st("bubble_column", vec![])] {
            let low = build_in(&resolve, &state, 0);
            let full = build_in(&resolve, &state, 1);
            assert!(top_of(&low) < 16.0, "{state:?}");
            assert_eq!(top_of(&full), 16.0);
            let p = part(&full);
            assert_eq!(face_of(p, Face::Up).cull, Some(Face::Up));
            assert_eq!(face_of(p, Face::East).uv, [0.0, 0.0, 16.0, 16.0]);
            assert_eq!(p.material, part(&low).material);
        }
    }

    /// The context of a water state with the cells (dx, dy, dz) given, all in layer 0; the other
    /// cells around it are `fill`.
    fn water_ctx_filled(
        state: &BlockState,
        cells: &[((i32, i32, i32), BlockState)],
        fill: &str,
    ) -> u32 {
        let mut around = Around(vec![]);
        for dz in -1..=1 {
            for dx in -1..=1 {
                if (dx, dz) != (0, 0) && !cells.iter().any(|(at, _)| *at == (dx, 0, dz)) {
                    around = around.with((dx, 0, dz), 0, st(fill, vec![]));
                }
            }
        }
        for (at, s) in cells {
            around = around.with(*at, 0, s.clone());
        }
        context_of(state, &|x, y, z| around.cell(x, y, z))
    }

    /// Like [`water_ctx_filled`] with stone, which the corners ignore, around.
    fn water_ctx(state: &BlockState, cells: &[((i32, i32, i32), BlockState)]) -> u32 {
        water_ctx_filled(state, cells, "stone")
    }

    fn corner_byte(context: u32, corner: usize) -> u32 {
        (context >> (8 * corner)) & 0xff
    }

    #[test]
    fn water_corners_take_the_mean_of_the_water_around_them() {
        let source = water_depth("water", 0);
        let stone = st("stone", vec![]);
        // A source with depth 4 water to the east and stone to the north.
        let ctx = water_ctx(
            &source,
            &[
                ((1, 0, 0), water_depth("flowing_water", 4)),
                ((0, 0, -1), stone),
            ],
        );
        // The west corners see only the source (level 8); the east corners the source and a
        // level 4: sum 12 of 2 cells.
        assert_eq!(corner_byte(ctx, 0), 8);
        assert_eq!(corner_byte(ctx, 1), (1 << 6) | 12);
        assert_eq!(corner_byte(ctx, 2), (1 << 6) | 12);
        assert_eq!(corner_byte(ctx, 3), 8);
        let heights = liquid_corner_heights(ctx);
        assert!(near(heights[0], 128.0 / 9.0) && near(heights[3], 128.0 / 9.0));
        assert!(near(heights[1], 96.0 / 9.0) && near(heights[2], 96.0 / 9.0));
        // The model is the sloped column with the faces and the material of the flat water.
        let resolve = |_: &str| Ok(entry(IMAGES));
        let flat = build_in(&resolve, &source, 0);
        let sloped = build_in(&resolve, &source, ctx);
        assert_eq!(sloped.model.parts.len(), 1);
        let Shape::Liquid {
            heights: h, faces, ..
        } = &sloped.model.parts[0].shape
        else {
            panic!("expected a liquid");
        };
        assert_eq!(*h, heights);
        assert_eq!(sloped.model.parts[0].material, part(&flat).material);
        let flat_faces = box_of(part(&flat)).2;
        for face in Face::ALL {
            let f = faces[face.index()].as_ref().unwrap();
            let g = flat_faces[face.index()].as_ref().unwrap();
            // The top of a sloped column shows the flowing image of the sides.
            let image = if face == Face::Up {
                &flat_faces[Face::North.index()].as_ref().unwrap().image
            } else {
                &g.image
            };
            assert_eq!((&f.image, f.tint), (image, g.tint));
            assert_eq!(f.uv, [0.0, 0.0, 16.0, 16.0]);
        }
    }

    #[test]
    fn a_corner_under_falling_water_is_at_the_top() {
        let source = water_depth("water", 0);
        let falling = water_depth("flowing_water", 8);
        let water = st("water", vec![]);
        // Falling water to the east with water above it: both east corners are 16.
        let ctx = water_ctx(&source, &[((1, 0, 0), falling), ((1, 1, 0), water)]);
        assert_eq!(corner_byte(ctx, 0), 8);
        assert_eq!(corner_byte(ctx, 1), 9);
        assert_eq!(corner_byte(ctx, 2), 9);
        assert_eq!(corner_byte(ctx, 3), 8);
        let heights = liquid_corner_heights(ctx);
        assert_eq!(heights[1], 16.0);
        assert_eq!(heights[2], 16.0);
        assert!(near(heights[0], 128.0 / 9.0));
    }

    #[test]
    fn solid_cells_are_ignored_and_flat_water_has_no_context() {
        let source = water_depth("water", 0);
        // Stone all around: flat.
        assert_eq!(water_ctx(&source, &[]), 0);
        // Equal neighbours keep it flat too, and the model is the old box.
        let level = [((1, 0, 0), water_depth("flowing_water", 0))];
        assert_eq!(water_ctx(&source, &level), 0);
        let resolve = |_: &str| Ok(entry(IMAGES));
        let b = build_in(&resolve, &source, 0);
        assert!(near(max_of(part(&b))[1], 128.0 / 9.0));
        // A depth 4 neighbour makes the east corners lower; the slope is not flat.
        let lower = [((1, 0, 0), water_depth("flowing_water", 4))];
        assert_ne!(water_ctx(&source, &lower), 0);
        // Air around the source lowers the corners: not flat.
        assert_ne!(water_ctx_filled(&source, &[], "air"), 0);
        // Water above the cell itself stays the full-height context.
        assert_eq!(
            water_ctx(&source, &[((0, 1, 0), st("water", vec![]))]),
            LIQUID_FULL
        );
    }

    #[test]
    fn empty_cells_count_as_level_zero() {
        // A source in the middle, depth 2 (level 6) to the east, falling water with water above
        // it to the north, air to the west; the empty diagonals are air too.
        let source = water_depth("water", 0);
        let cells = [
            ((1, 0, 0), water_depth("flowing_water", 2)),
            ((0, 0, -1), water_depth("flowing_water", 8)),
            ((0, 1, -1), st("water", vec![])),
            ((-1, 0, 0), st("air", vec![])),
        ];
        let ctx = water_ctx_filled(&source, &cells, "air");
        let got = liquid_corner_heights(ctx);
        // Corners are NW, NE, SE, SW; heights are 16 * sum / (9 * count). Water above the north
        // cell raises both north corners. SE: 8 + 6 + 0 + 0 over 4; SW: 8 + 0 + 0 + 0 over 4.
        let want = [16.0, 16.0, 16.0 * 14.0 / 36.0, 16.0 * 8.0 / 36.0];
        assert!(
            got.iter().zip(want).all(|(&g, w)| near(g, w)),
            "{got:?} want {want:?}"
        );
        // Stone to the west is ignored instead: SW sees only the source.
        let mut stone = cells.to_vec();
        stone[3].1 = st("stone", vec![]);
        let got = liquid_corner_heights(water_ctx(&source, &stone));
        let want = [16.0, 16.0, 16.0 * 14.0 / 18.0, 16.0 * 8.0 / 9.0];
        assert!(
            got.iter().zip(want).all(|(&g, w)| near(g, w)),
            "{got:?} want {want:?}"
        );
    }

    #[test]
    fn a_lava_stream_slopes_and_its_corners_meet() {
        let stream = [0, 2, 4, 6].map(|d| water_depth("flowing_lava", d));
        // The stream runs east between stone walls, with stone at both ends.
        let heights: Vec<[f32; 4]> = (0..4)
            .map(|i| {
                let mut cells = Vec::new();
                if i > 0 {
                    cells.push(((-1, 0, 0), stream[i - 1].clone()));
                }
                if i < 3 {
                    cells.push(((1, 0, 0), stream[i + 1].clone()));
                }
                liquid_corner_heights(water_ctx(&stream[i], &cells))
            })
            .collect();
        for pair in heights.windows(2) {
            // North-east meets north-west, south-east meets south-west.
            assert!(near(pair[0][1], pair[1][0]) && near(pair[0][2], pair[1][3]));
        }
        for h in &heights {
            assert!(h[0] > h[1] || h[0] == h[3] && h[0] >= h[1], "{h:?}");
        }
        assert!(heights[0][0] > heights[3][1], "{heights:?}");
        // The model is a sloped column of lava, and it gives light.
        let resolve = |_: &str| Ok(entry(IMAGES));
        let ctx = water_ctx(&stream[1], &[((1, 0, 0), stream[2].clone())]);
        let b = build_in(&resolve, &stream[1], ctx);
        assert!(matches!(b.model.parts[0].shape, Shape::Liquid { .. }));
        assert_eq!(b.model.parts[0].material.medium, Medium::Lava);
        assert_eq!(b.model.parts[0].material.emission, 15.0);
    }

    #[test]
    fn lava_and_water_do_not_mix_and_lava_under_lava_is_full() {
        let lava = water_depth("lava", 0);
        let water = water_depth("water", 0);
        let lower = water_depth("flowing_water", 6);
        assert_eq!(water_ctx(&lava, &[((1, 0, 0), lower.clone())]), 0);
        assert_eq!(
            water_ctx(&water, &[((1, 0, 0), water_depth("flowing_lava", 6))]),
            0
        );
        assert_eq!(
            water_ctx(&lava, &[((0, 1, 0), water_depth("lava", 2))]),
            LIQUID_FULL
        );
        assert_eq!(water_ctx(&lava, &[((0, 1, 0), water.clone())]), 0);
    }

    #[test]
    fn corner_bytes_round_trip_to_heights() {
        // (count - 1) << 6 | sum is exact in ninths.
        for count in 1..=4u32 {
            for sum in count..=9 * count {
                if sum > 36 || (count == 1 && sum == 9) {
                    continue;
                }
                let byte = ((count - 1) << 6) | sum;
                let heights =
                    liquid_corner_heights(byte | (byte << 8) | (byte << 16) | (byte << 24));
                let want = 16.0 * sum as f32 / (9 * count) as f32;
                assert!(heights.iter().all(|&h| near(h, want)), "{count} {sum}");
            }
        }
        assert_eq!(liquid_corner_heights(0x0909_0909), [16.0; 4]);
    }

    #[test]
    fn water_cells_with_water_in_both_layers_have_one_water_box() {
        let resolve = |_: &str| Ok(entry(IMAGES));
        let build = |s: &BlockState, ctx: u32| {
            let b = build_in(&resolve, s, ctx);
            (b.family, b.model)
        };
        let mut reg = Registry::new();
        let bubbles = st("bubble_column", vec![]);
        let water = st("water", vec![]);
        let above = stone_ring().with((0, 1, 0), 0, st("water", vec![]));
        let lookup = |x, y, z| above.cell(x, y, z);
        let ctx = cell_context(&bubbles, Some(&water), &lookup);
        assert_eq!(
            ctx,
            Context {
                layer0: 1,
                layer1: 1
            }
        );
        let id = reg.cell_in(&bubbles, Some(&water), ctx, build);
        let model = reg.get(id);
        assert_eq!(model.parts.len(), 1);
        assert_eq!(model.parts[0].material.medium, Medium::Water);
        assert_eq!(max_of(&model.parts[0])[1], 16.0);
        // Without water above: still one box, at the source height.
        let ring = stone_ring();
        let none = cell_context(&bubbles, Some(&water), &|x, y, z| ring.cell(x, y, z));
        assert_eq!(none, Context::NONE);
        let id = reg.cell_in(&bubbles, Some(&water), none, build);
        assert_eq!(reg.get(id).parts.len(), 1);
        assert!(max_of(&reg.get(id).parts[0])[1] < 16.0);

        // Water in layer 1 of a block (a waterlogged slab) is raised by water above.
        let slab = st("oak_slab", vh("bottom"));
        let ctx = cell_context(&slab, Some(&water), &lookup);
        assert_eq!(
            ctx,
            Context {
                layer0: 0,
                layer1: 1
            }
        );
        let id = reg.cell_in(&slab, Some(&water), ctx, build);
        let model = reg.get(id);
        assert_eq!(model.parts.len(), 2);
        assert_eq!(max_of(&model.parts[1])[1], 16.0);
    }

    // Fences, panes and bars, walls and fence gates.

    fn connection_props(sides: [bool; 4]) -> Vec<(&'static str, PropValue)> {
        ["north", "south", "east", "west"]
            .into_iter()
            .zip(sides)
            .map(|(side, on)| {
                let key: &'static str = match side {
                    "north" => "minecraft:connection_north",
                    "south" => "minecraft:connection_south",
                    "east" => "minecraft:connection_east",
                    _ => "minecraft:connection_west",
                };
                (key, PropValue::Bool(on))
            })
            .collect()
    }

    fn connected(name: &str, sides: [bool; 4]) -> Built {
        build(&st(name, connection_props(sides)), entry(IMAGES))
    }

    const POST: ([f32; 3], [f32; 3]) = ([6.0, 0.0, 6.0], [10.0, 16.0, 10.0]);

    /// The two bars of a fence towards each side.
    fn bars(side: &str) -> Vec<([f32; 3], [f32; 3])> {
        let at = |y0: f32, y1: f32| match side {
            "north" => ([7.0, y0, 0.0], [9.0, y1, 6.0]),
            "south" => ([7.0, y0, 10.0], [9.0, y1, 16.0]),
            "east" => ([10.0, y0, 7.0], [16.0, y1, 9.0]),
            _ => ([0.0, y0, 7.0], [6.0, y1, 9.0]),
        };
        vec![at(6.0, 9.0), at(12.0, 15.0)]
    }

    #[test]
    fn fences_by_number_of_connections() {
        let none = connected("oak_fence", [false; 4]);
        assert_eq!(none.family, Family::Fence);
        assert!(!none.error);
        assert_eq!(boxes(&none), vec![POST]);
        let material = Material::plain(Opacity::Cutout);
        assert_eq!(none.model.parts[0].material, material);

        // One connection, to the north.
        let one = connected("oak_fence", [true, false, false, false]);
        let mut expected = vec![POST];
        expected.extend(bars("north"));
        assert_eq!(boxes(&one), expected);

        // Two, straight (north and south) and round a corner (south and east).
        let straight = connected("oak_fence", [true, true, false, false]);
        let mut expected = vec![POST];
        expected.extend(bars("north"));
        expected.extend(bars("south"));
        assert_eq!(boxes(&straight), expected);
        let corner = connected("oak_fence", [false, true, true, false]);
        let mut expected = vec![POST];
        expected.extend(bars("south"));
        expected.extend(bars("east"));
        assert_eq!(boxes(&corner), expected);

        // All four.
        let four = connected("oak_fence", [true; 4]);
        let mut expected = vec![POST];
        for side in ["north", "south", "east", "west"] {
            expected.extend(bars(side));
        }
        assert_eq!(boxes(&four), expected);
        for p in &four.model.parts {
            assert_eq!(p.material, material);
        }
    }

    #[test]
    fn fence_faces_cull_hide_the_joint_and_show_the_planks() {
        let b = connected("oak_fence", [false, false, true, false]);
        let [post, upper, lower] = &b.model.parts[..] else {
            panic!("a post and two bars");
        };
        // The post's top and bottom are on the cell boundary; its sides are not.
        assert_eq!(face_of(post, Face::Up).cull, Some(Face::Up));
        assert_eq!(face_of(post, Face::Down).cull, Some(Face::Down));
        assert_eq!(face_of(post, Face::East).cull, None);
        assert_eq!(face_of(post, Face::North).cull, None);
        // A bar's end on the cell edge is culled; the face against the post is left out.
        for bar in [upper, lower] {
            assert_eq!(face_of(bar, Face::East).cull, Some(Face::East));
            assert!(box_of(bar).2[Face::West.index()].is_none());
            assert_eq!(face_of(bar, Face::Up).cull, None);
        }
        // The textures are placed by position.
        assert_eq!(face_of(upper, Face::South).uv, [10.0, 7.0, 16.0, 10.0]);
        assert_eq!(face_of(post, Face::South).uv, [6.0, 0.0, 10.0, 16.0]);
        assert_eq!(face_of(post, Face::South).image, "textures/blocks/south");
        // Without textures: a build error.
        let b = build_with(
            &|_| Err(TextureError::NoTextures),
            &st("oak_fence", connection_props([false; 4])),
        );
        assert!(b.model.fallback && b.error);
    }

    #[test]
    fn a_fence_without_stored_connections_takes_them_from_the_context() {
        let free = st("oak_fence", vec![]);
        let with = |ctx: u32| build_in(&|_| Ok(entry(IMAGES)), &free, ctx).model;
        assert_eq!(with(0), connected("oak_fence", [false; 4]).model);
        // Bits: 1 north, 2 south, 4 east, 8 west.
        assert_eq!(
            with(1),
            connected("oak_fence", [true, false, false, false]).model
        );
        assert_eq!(
            with(2),
            connected("oak_fence", [false, true, false, false]).model
        );
        assert_eq!(
            with(4),
            connected("oak_fence", [false, false, true, false]).model
        );
        assert_eq!(
            with(8),
            connected("oak_fence", [false, false, false, true]).model
        );
        assert_eq!(
            with(5),
            connected("oak_fence", [true, false, true, false]).model
        );
        assert_eq!(with(15), connected("oak_fence", [true; 4]).model);
        // Stored connections win over the context.
        let stored = st("oak_fence", connection_props([false, true, false, false]));
        let a = build_in(&|_| Ok(entry(IMAGES)), &stored, 0).model;
        let b = build_in(&|_| Ok(entry(IMAGES)), &stored, 15).model;
        assert_eq!(a, b);
        assert_eq!(a, connected("oak_fence", [false, true, false, false]).model);
        // The same holds for panes.
        let pane = st("glass_pane", vec![]);
        let a = build_in(&|_| Ok(entry(IMAGES)), &pane, 3).model;
        assert_eq!(a, connected("glass_pane", [true, true, false, false]).model);
    }

    #[test]
    fn panes_and_bars() {
        let post_only = connected("glass_pane", [false; 4]);
        assert_eq!(post_only.family, Family::PaneBars);
        assert_eq!(boxes(&post_only), vec![([7.0, 0.0, 7.0], [9.0, 16.0, 9.0])]);
        // The post shows the large-face slot (North) on its four sides and the edge slot (East)
        // on its top and bottom.
        let post = &post_only.model.parts[0];
        for face in Face::ALL {
            let expected = if matches!(face, Face::Up | Face::Down) {
                "textures/blocks/east"
            } else {
                "textures/blocks/north"
            };
            assert_eq!(face_of(post, face).image, expected, "{face:?}");
        }
        assert_eq!(
            post.material,
            Material {
                ior: 1.5,
                ..Material::plain(Opacity::Cutout)
            }
        );

        // One arm to the north: the broad faces (east and west) use the North slot.
        let one = connected("glass_pane", [true, false, false, false]);
        assert_eq!(
            boxes(&one),
            vec![
                ([7.0, 0.0, 7.0], [9.0, 16.0, 9.0]),
                ([7.0, 0.0, 0.0], [9.0, 16.0, 7.0]),
            ]
        );
        let [post, arm] = &one.model.parts[..] else {
            panic!("post and arm");
        };
        for face in [Face::East, Face::West] {
            assert_eq!(face_of(arm, face).image, "textures/blocks/north");
        }
        for face in [Face::Up, Face::Down, Face::North] {
            assert_eq!(face_of(arm, face).image, "textures/blocks/east");
        }
        // The face against the post is left out on both sides; the end on the edge is culled.
        assert!(box_of(arm).2[Face::South.index()].is_none());
        assert!(box_of(post).2[Face::North.index()].is_none());
        assert!(box_of(post).2[Face::South.index()].is_some());
        assert_eq!(face_of(arm, Face::North).cull, Some(Face::North));
        // The broad face shows the part of the image at its place.
        assert_eq!(face_of(arm, Face::East).uv, [9.0, 0.0, 16.0, 16.0]);

        // An arm to the east: the broad faces are north and south.
        let east = connected("iron_bars", [false, false, true, false]);
        assert_eq!(boxes(&east)[1], ([9.0, 0.0, 7.0], [16.0, 16.0, 9.0]));
        let arm = &east.model.parts[1];
        for face in [Face::North, Face::South] {
            assert_eq!(face_of(arm, face).image, "textures/blocks/north");
        }
        assert_eq!(face_of(arm, Face::East).image, "textures/blocks/east");
        assert_eq!(arm.material.opacity, Opacity::Cutout);
        // West and south arms.
        let both = connected("iron_bars", [false, true, false, true]);
        assert_eq!(boxes(&both)[1], ([7.0, 0.0, 9.0], [9.0, 16.0, 16.0]));
        assert_eq!(boxes(&both)[2], ([0.0, 0.0, 7.0], [7.0, 16.0, 9.0]));

        // Stained glass blends; plain glass panes and bars are cut out.
        for (name, opacity) in [
            ("white_stained_glass_pane", Opacity::Blend),
            ("glass_pane", Opacity::Cutout),
            ("iron_bars", Opacity::Cutout),
        ] {
            let b = connected(name, [true, false, true, false]);
            assert_eq!(b.family, Family::PaneBars, "{name}");
            for p in &b.model.parts {
                let ior = if name == "iron_bars" { 0.0 } else { 1.5 };
                let expected = Material {
                    ior,
                    ..Material::plain(opacity)
                };
                assert_eq!(p.material, expected, "{name}");
            }
        }
        let b = build_with(
            &|_| Err(TextureError::NoTextures),
            &st("glass_pane", connection_props([true; 4])),
        );
        assert!(b.model.fallback && b.error);
    }

    fn wall_state(post: Option<bool>, sides: [&str; 4]) -> BlockState {
        let mut props = Vec::new();
        if let Some(post) = post {
            props.push(("wall_post_bit", PropValue::Bool(post)));
        }
        for (key, kind) in [
            "wall_connection_type_north",
            "wall_connection_type_south",
            "wall_connection_type_east",
            "wall_connection_type_west",
        ]
        .into_iter()
        .zip(sides)
        {
            props.push((key, s(kind)));
        }
        st("cobblestone_wall", props)
    }

    #[test]
    fn walls_with_a_post_and_short_and_tall_arms() {
        let b = build(
            &wall_state(Some(true), ["none", "none", "short", "tall"]),
            entry(IMAGES),
        );
        assert_eq!(b.family, Family::Wall);
        assert!(!b.error);
        assert_eq!(
            boxes(&b),
            vec![
                ([4.0, 0.0, 4.0], [12.0, 16.0, 12.0]),
                // East, short: 14 high, 6 wide, from the post to the edge.
                ([12.0, 0.0, 5.0], [16.0, 14.0, 11.0]),
                // West, tall.
                ([0.0, 0.0, 5.0], [4.0, 16.0, 11.0]),
            ]
        );
        for p in &b.model.parts {
            assert_eq!(p.material, Material::plain(Opacity::Opaque));
        }
        let [post, short, tall] = &b.model.parts[..] else {
            panic!("three boxes");
        };
        // The short arm's top is below the cell top; the tall arm's is on it.
        assert_eq!(face_of(short, Face::Up).cull, None);
        assert_eq!(face_of(tall, Face::Up).cull, Some(Face::Up));
        assert_eq!(face_of(short, Face::East).cull, Some(Face::East));
        assert_eq!(face_of(post, Face::Up).cull, Some(Face::Up));
        // The end against the post is left out.
        assert!(box_of(short).2[Face::West.index()].is_none());
        assert!(box_of(tall).2[Face::East.index()].is_none());
        // North and south arms.
        let b = build(
            &wall_state(Some(true), ["tall", "short", "none", "none"]),
            entry(IMAGES),
        );
        assert_eq!(boxes(&b)[1], ([5.0, 0.0, 0.0], [11.0, 16.0, 4.0]));
        assert_eq!(boxes(&b)[2], ([5.0, 0.0, 12.0], [11.0, 14.0, 16.0]));
        // A post alone, and a state without the post bit (a post is assumed).
        let b = build(&wall_state(Some(true), ["none"; 4]), entry(IMAGES));
        assert_eq!(boxes(&b), vec![([4.0, 0.0, 4.0], [12.0, 16.0, 12.0])]);
        let b = build(&wall_state(None, ["none"; 4]), entry(IMAGES));
        assert_eq!(boxes(&b), vec![([4.0, 0.0, 4.0], [12.0, 16.0, 12.0])]);
        let b = build_with(
            &|_| Err(TextureError::NoTextures),
            &wall_state(Some(true), ["none"; 4]),
        );
        assert!(b.model.fallback && b.error);
    }

    #[test]
    fn walls_without_a_post_run_from_the_centre() {
        let b = build(
            &wall_state(Some(false), ["short", "short", "none", "none"]),
            entry(IMAGES),
        );
        assert_eq!(
            boxes(&b),
            vec![
                ([5.0, 0.0, 0.0], [11.0, 14.0, 8.0]),
                ([5.0, 0.0, 8.0], [11.0, 14.0, 16.0]),
            ]
        );
        // Two arms of the same height meet in the centre: those ends are left out.
        assert!(box_of(&b.model.parts[0]).2[Face::South.index()].is_none());
        assert!(box_of(&b.model.parts[1]).2[Face::North.index()].is_none());
        // A lone arm keeps its end in the centre; so does one next to a lower arm.
        let b = build(
            &wall_state(Some(false), ["none", "none", "tall", "none"]),
            entry(IMAGES),
        );
        assert_eq!(boxes(&b), vec![([8.0, 0.0, 5.0], [16.0, 16.0, 11.0])]);
        assert!(box_of(&b.model.parts[0]).2[Face::West.index()].is_some());
        let b = build(
            &wall_state(Some(false), ["tall", "short", "none", "none"]),
            entry(IMAGES),
        );
        assert!(box_of(&b.model.parts[0]).2[Face::South.index()].is_some());
        assert!(box_of(&b.model.parts[1]).2[Face::North.index()].is_some());
    }

    fn gate_state(direction: i32, open: bool, in_wall: bool) -> BlockState {
        st(
            "oak_fence_gate",
            vec![
                ("direction", PropValue::Int(direction)),
                ("open_bit", PropValue::Bool(open)),
                ("in_wall_bit", PropValue::Bool(in_wall)),
            ],
        )
    }

    fn gate(direction: i32, open: bool, in_wall: bool) -> Built {
        let b = build(&gate_state(direction, open, in_wall), entry(IMAGES));
        assert_eq!(b.family, Family::FenceGate);
        assert!(!b.error);
        b
    }

    /// The boxes with x and z swapped.
    fn turned(list: &[([f32; 3], [f32; 3])]) -> Vec<([f32; 3], [f32; 3])> {
        list.iter()
            .map(|(a, b)| ([a[2], a[1], a[0]], [b[2], b[1], b[0]]))
            .collect()
    }

    #[test]
    fn closed_gates_in_all_four_directions() {
        let along_x = vec![
            ([0.0, 5.0, 7.0], [2.0, 16.0, 9.0]),
            ([14.0, 5.0, 7.0], [16.0, 16.0, 9.0]),
            ([2.0, 6.0, 7.0], [14.0, 9.0, 9.0]),
            ([2.0, 12.0, 7.0], [14.0, 15.0, 9.0]),
            ([6.0, 9.0, 7.0], [8.0, 12.0, 9.0]),
            ([8.0, 9.0, 7.0], [10.0, 12.0, 9.0]),
        ];
        // Facing south or north the gate runs along x; facing west or east, along z.
        assert_eq!(boxes(&gate(0, false, false)), along_x);
        assert_eq!(boxes(&gate(2, false, false)), along_x);
        assert_eq!(boxes(&gate(1, false, false)), turned(&along_x));
        assert_eq!(boxes(&gate(3, false, false)), turned(&along_x));
        for p in &gate(0, false, false).model.parts {
            assert_eq!(p.material, Material::plain(Opacity::Cutout));
        }
    }

    #[test]
    fn closed_gate_faces_cull_and_hide_joints() {
        let b = gate(0, false, false);
        let [left, right, lower, upper, up_a, up_b] = &b.model.parts[..] else {
            panic!("six boxes");
        };
        assert_eq!(face_of(left, Face::West).cull, Some(Face::West));
        assert_eq!(face_of(left, Face::Up).cull, Some(Face::Up));
        assert_eq!(face_of(left, Face::Down).cull, None);
        assert_eq!(face_of(right, Face::East).cull, Some(Face::East));
        // The rail ends rest against the posts and the uprights against the rails.
        for rail in [lower, upper] {
            assert!(box_of(rail).2[Face::West.index()].is_none());
            assert!(box_of(rail).2[Face::East.index()].is_none());
            assert_eq!(face_of(rail, Face::Up).cull, None);
        }
        for up in [up_a, up_b] {
            assert!(box_of(up).2[Face::Up.index()].is_none());
            assert!(box_of(up).2[Face::Down.index()].is_none());
        }
        assert!(box_of(up_a).2[Face::East.index()].is_none());
        assert!(box_of(up_b).2[Face::West.index()].is_none());
        assert!(box_of(up_a).2[Face::West.index()].is_some());
        // Turned gates cull on the turned boundary.
        let b = gate(1, false, false);
        assert_eq!(
            face_of(&b.model.parts[0], Face::North).cull,
            Some(Face::North)
        );
        assert!(box_of(&b.model.parts[2]).2[Face::North.index()].is_none());
        assert!(box_of(&b.model.parts[2]).2[Face::South.index()].is_none());
        let b = build_with(
            &|_| Err(TextureError::NoTextures),
            &gate_state(0, false, false),
        );
        assert!(b.model.fallback && b.error);
    }

    #[test]
    fn gates_may_store_the_direction_as_a_cardinal_name() {
        let cardinal = |name: &str, open: bool| {
            st(
                "oak_fence_gate",
                vec![
                    ("minecraft:cardinal_direction", s(name)),
                    ("open_bit", PropValue::Bool(open)),
                    ("in_wall_bit", PropValue::Bool(false)),
                ],
            )
        };
        for (direction, name) in [(0, "south"), (1, "west"), (2, "north"), (3, "east")] {
            for open in [false, true] {
                let b = build(&cardinal(name, open), entry(IMAGES));
                assert!(!b.error);
                assert_eq!(b.model, gate(direction, open, false).model, "{name} {open}");
            }
            assert_eq!(gate_direction(&cardinal(name, false)), direction);
            assert_eq!(
                gate_direction(&gate_state(direction, false, false)),
                direction
            );
        }
        // Neither property: south.
        assert_eq!(gate_direction(&st("oak_fence_gate", vec![])), 0);
        // The neighbour rule reads it too: a gate facing west runs along z.
        let oak = st("oak_fence", vec![]);
        let around = Around(vec![]).with(N, 0, cardinal("west", false));
        assert_eq!(fence_joins(&oak, &around), only(0));
        let around = Around(vec![]).with(E, 0, cardinal("west", false));
        assert_eq!(fence_joins(&oak, &around), [false; 4]);
    }

    #[test]
    fn open_gates_swing_towards_the_facing_side() {
        // Facing south (+z): each leaf runs from its post to z 15.
        let leaf = |x: [f32; 2], z: [f32; 2]| {
            vec![
                ([x[0], 6.0, z[0]], [x[1], 9.0, z[1]]),
                ([x[0], 12.0, z[0]], [x[1], 15.0, z[1]]),
            ]
        };
        let post = |x: f32| ([x, 5.0, 7.0], [x + 2.0, 16.0, 9.0]);
        let mut south = vec![post(0.0), post(14.0)];
        for x in [[0.0, 2.0], [14.0, 16.0]] {
            south.extend(leaf(x, [9.0, 15.0]));
            south.push(([x[0], 9.0, 13.0], [x[1], 12.0, 15.0]));
        }
        assert_eq!(boxes(&gate(0, true, false)), south);
        // Facing north: the leaves swing to z 1..7.
        let mut north = vec![post(0.0), post(14.0)];
        for x in [[0.0, 2.0], [14.0, 16.0]] {
            north.extend(leaf(x, [1.0, 7.0]));
            north.push(([x[0], 9.0, 1.0], [x[1], 12.0, 3.0]));
        }
        assert_eq!(boxes(&gate(2, true, false)), north);
        // Facing east and west: the same turned, so the leaves swing to x 9..15 and x 1..7.
        let east = boxes(&gate(3, true, false));
        assert_eq!(east, turned(&south));
        assert_eq!(east[2], ([9.0, 6.0, 0.0], [15.0, 9.0, 2.0]));
        assert_eq!(boxes(&gate(1, true, false)), turned(&north));
        // The leaf's face against the post is left out.
        let b = gate(0, true, false);
        assert!(box_of(&b.model.parts[2]).2[Face::North.index()].is_none());
        assert!(box_of(&b.model.parts[2]).2[Face::South.index()].is_some());
        let b = gate(2, true, false);
        assert!(box_of(&b.model.parts[2]).2[Face::South.index()].is_none());
        // The uprights have no top or bottom.
        assert!(box_of(&b.model.parts[4]).2[Face::Up.index()].is_none());
    }

    #[test]
    fn gates_in_a_wall_are_three_lower() {
        let lowered = |list: Vec<([f32; 3], [f32; 3])>| -> Vec<([f32; 3], [f32; 3])> {
            list.into_iter()
                .map(|(a, b)| ([a[0], a[1] - 3.0, a[2]], [b[0], b[1] - 3.0, b[2]]))
                .collect()
        };
        for (direction, open) in [(0, false), (1, false), (2, true), (3, true)] {
            let normal = boxes(&gate(direction, open, false));
            let low = gate(direction, open, true);
            assert_eq!(boxes(&low), lowered(normal), "{direction} {open}");
        }
        // The posts' tops are then inside the cell, so they are not culled.
        let b = gate(0, false, true);
        assert_eq!(max_of(&b.model.parts[0])[1], 13.0);
        assert_eq!(face_of(&b.model.parts[0], Face::Up).cull, None);
    }

    // The neighbour rule.

    fn fence_joins(state: &BlockState, around: &Around) -> [bool; 4] {
        computed_connections(state, &|x, y, z| around.cell(x, y, z))
    }

    fn only(side: usize) -> [bool; 4] {
        std::array::from_fn(|i| i == side)
    }

    // The sides in the order of the connections: North, South, East, West.
    const SIDES: [(i32, i32, i32); 4] = [N, S, E, W];

    #[test]
    fn fences_join_fences_of_their_own_group() {
        let oak = st("oak_fence", vec![]);
        let nether = st("nether_brick_fence", vec![]);
        for (i, side) in SIDES.into_iter().enumerate() {
            for other in ["oak_fence", "birch_fence", "crimson_fence", "bamboo_fence"] {
                let around = Around(vec![]).with(side, 0, st(other, vec![]));
                assert_eq!(fence_joins(&oak, &around), only(i), "{other}");
            }
            // The nether brick fence is a group of its own.
            let around = Around(vec![]).with(side, 0, nether.clone());
            assert_eq!(fence_joins(&oak, &around), [false; 4]);
            assert_eq!(fence_joins(&nether, &around), only(i));
            let around = Around(vec![]).with(side, 0, oak.clone());
            assert_eq!(fence_joins(&nether, &around), [false; 4]);
        }
        // Nothing around, or air.
        assert_eq!(fence_joins(&oak, &Around(vec![])), [false; 4]);
        let around = Around(vec![]).with(N, 0, st("air", vec![]));
        assert_eq!(fence_joins(&oak, &around), [false; 4]);
        // Only layer 0 counts.
        let around = Around(vec![]).with(N, 1, st("stone", vec![]));
        assert_eq!(fence_joins(&oak, &around), [false; 4]);
        // Two sides at once.
        let around = Around(vec![])
            .with(N, 0, oak.clone())
            .with(W, 0, st("stone", vec![]));
        assert_eq!(fence_joins(&oak, &around), [true, false, false, true]);
    }

    #[test]
    fn fences_join_gates_that_run_along_the_side() {
        let oak = st("oak_fence", vec![]);
        // Facing south or north (0, 2) a gate runs along x, so it joins on the east and west.
        for direction in [0, 2] {
            for (side, expected) in [(E, true), (W, true), (N, false), (S, false)] {
                let around = Around(vec![]).with(side, 0, gate_state(direction, false, false));
                assert_eq!(fence_joins(&oak, &around).contains(&true), expected);
            }
        }
        // Facing west or east (1, 3) it runs along z: north and south.
        for direction in [1, 3] {
            for (side, expected) in [(E, false), (W, false), (N, true), (S, true)] {
                let around = Around(vec![]).with(side, 0, gate_state(direction, false, false));
                assert_eq!(fence_joins(&oak, &around).contains(&true), expected);
            }
        }
        // A gate joins a nether fence too (any gate), and an open one the same way.
        let nether = st("nether_brick_fence", vec![]);
        let around = Around(vec![]).with(E, 0, gate_state(0, true, false));
        assert_eq!(fence_joins(&nether, &around), only(2));
        // A pane does not join through a gate.
        let pane = st("glass_pane", vec![]);
        assert_eq!(fence_joins(&pane, &around), [false; 4]);
    }

    #[test]
    fn fences_join_solid_cubes_but_not_the_excluded_ones() {
        let oak = st("oak_fence", vec![]);
        for name in ["stone", "dirt", "oak_planks", "glass", "grass_block"] {
            let around = Around(vec![]).with(S, 0, st(name, vec![]));
            assert_eq!(fence_joins(&oak, &around), only(1), "{name}");
        }
        for name in [
            "pumpkin",
            "carved_pumpkin",
            "lit_pumpkin",
            "melon_block",
            "barrier",
            "white_shulker_box",
            "undyed_shulker_box",
            // Not cubes.
            "oak_slab",
            "oak_stairs",
            "water",
            "oak_leaves",
            "torch",
            "cobblestone_wall",
            "glass_pane",
            "oak_door",
        ] {
            let around = Around(vec![]).with(S, 0, st(name, vec![]));
            assert_eq!(fence_joins(&oak, &around), [false; 4], "{name}");
        }
    }

    #[test]
    fn panes_and_bars_join_panes_walls_and_solid_blocks() {
        for pane in ["glass_pane", "iron_bars", "white_stained_glass_pane"] {
            let state = st(pane, vec![]);
            for (i, side) in SIDES.into_iter().enumerate() {
                for other in [
                    "glass_pane",
                    "iron_bars",
                    "black_stained_glass_pane",
                    "cobblestone_wall",
                    "deepslate_tile_wall",
                    "stone",
                    "oak_planks",
                ] {
                    let around = Around(vec![]).with(side, 0, st(other, vec![]));
                    assert_eq!(fence_joins(&state, &around), only(i), "{pane} {other}");
                }
                for other in [
                    "oak_fence",
                    "oak_fence_gate",
                    "pumpkin",
                    "barrier",
                    "oak_slab",
                    "oak_stairs",
                    "water",
                    "air",
                ] {
                    let around = Around(vec![]).with(side, 0, st(other, vec![]));
                    assert_eq!(fence_joins(&state, &around), [false; 4], "{pane} {other}");
                }
            }
        }
        // Anything else has no connections.
        let around = Around(vec![]).with(N, 0, st("stone", vec![]));
        assert_eq!(fence_joins(&st("stone", vec![]), &around), [false; 4]);
        assert_eq!(
            fence_joins(&st("cobblestone_wall", vec![]), &around),
            [false; 4]
        );
    }

    #[test]
    fn connection_contexts_and_which_states_need_them() {
        let oak = st("oak_fence", vec![]);
        let around = Around(vec![])
            .with(N, 0, st("stone", vec![]))
            .with(E, 0, oak.clone())
            .with(W, 0, st("pumpkin", vec![]));
        let lookup = |x, y, z| around.cell(x, y, z);
        // Bits: 1 north, 2 south, 4 east, 8 west.
        assert_eq!(context_of(&oak, &lookup), 1 | 4);
        assert_eq!(context_of(&st("glass_pane", vec![]), &lookup), 1);
        let cell = cell_context(&oak, None, &lookup);
        assert_eq!(cell.layer0, 5);
        assert_eq!(cell.layer1, 0);
        // Stored connections: no neighbours needed, and no context.
        let stored = st("oak_fence", connection_props([false; 4]));
        assert!(!needs_neighbours(&stored));
        assert_eq!(context_of(&stored, &lookup), 0);
        assert!(needs_neighbours(&oak));
        assert!(needs_neighbours(&st("iron_bars", vec![])));
        assert!(!needs_neighbours(&st(
            "glass_pane",
            connection_props([true; 4])
        )));
        // Walls and gates do not depend on neighbours.
        assert!(!needs_neighbours(&st("cobblestone_wall", vec![])));
        assert!(!needs_neighbours(&gate_state(0, false, false)));
        assert_eq!(context_of(&gate_state(0, false, false), &lookup), 0);
        // The stored connections of a state.
        assert_eq!(stored_connections(&oak), None);
        assert_eq!(
            stored_connections(&st(
                "oak_fence",
                connection_props([true, false, false, true])
            )),
            Some([true, false, false, true])
        );
    }

    // Attached shapes: torches, buttons, plates, levers, hooks, doors, trapdoors and wall fans.

    type Bx = ([f32; 3], [f32; 3]);

    /// An entry whose every face has seven variants named `<face>0` to `<face>6`.
    fn entry_variants() -> ResolvedBlock {
        ResolvedBlock {
            resolution: Resolution::Exact,
            form: FaceForm::Six,
            textures: BlockTextures {
                faces: Face::ALL.map(|f| {
                    face_texture(
                        (0..7)
                            .map(|i| variant(&format!("{}{i}", f.name())))
                            .collect(),
                    )
                }),
            },
        }
    }

    fn shows(p: &Part, face: Face) -> String {
        face_of(p, face)
            .image
            .trim_start_matches("textures/blocks/")
            .to_string()
    }

    fn torch(side: &str) -> Built {
        let b = build(
            &st("torch", vec![("torch_facing_direction", s(side))]),
            entry(IMAGES),
        );
        assert_eq!(b.family, Family::Torch);
        assert!(!b.error);
        b
    }

    /// The distance of a point from the wall on `side`.
    fn from_wall(side: Face, p: [f32; 3]) -> f32 {
        match side {
            Face::North => p[2],
            Face::South => 16.0 - p[2],
            Face::East => 16.0 - p[0],
            _ => p[0],
        }
    }

    fn middle(corners: [[f32; 3]; 4]) -> [f32; 3] {
        std::array::from_fn(|k| corners.iter().map(|c| c[k]).sum::<f32>() / 4.0)
    }

    #[test]
    fn torch_stands_on_the_floor_or_leans_from_a_wall() {
        let floor: Bx = ([7.0, 0.0, 7.0], [9.0, 10.0, 9.0]);
        assert_eq!(boxes(&torch("top")), vec![floor]);
        assert_eq!(boxes(&torch("unknown")), vec![floor]);
        // The wall side is the side the value names; the stick is six quads.
        for (value, side) in [
            ("north", Face::North),
            ("south", Face::South),
            ("east", Face::East),
            ("west", Face::West),
        ] {
            let b = torch(value);
            assert_eq!(b.model.parts.len(), 6, "{value}");
            // The top (Up face, first part) is 10 sin 22.5 = 3.83 further from the wall than the
            // bottom (Down face) and 10 cos 22.5 = 9.24 higher.
            let top = middle(quad_corners(&b.model.parts[0]));
            let bottom = middle(quad_corners(&b.model.parts[1]));
            assert!(
                near(from_wall(side, top) - from_wall(side, bottom), 3.8268),
                "{value}"
            );
            assert!(near(top[1] - bottom[1], 9.2388), "{value}");
            // The middle of the bottom end is on the wall, and the stick comes out of it 2 to 3
            // above that: the highest point where an edge goes through the wall plane.
            assert!(near(from_wall(side, bottom), 0.0), "{value}");
            let mut out_at = 0.0f32;
            for part in &b.model.parts {
                let q = quad_corners(part);
                for i in 0..4 {
                    let (p, r) = (q[i], q[(i + 1) % 4]);
                    let (dp, dr) = (from_wall(side, p), from_wall(side, r));
                    if dp * dr < 0.0 {
                        out_at = out_at.max(p[1] + (r[1] - p[1]) * dp / (dp - dr));
                    }
                }
            }
            let above = out_at - bottom[1];
            assert!((2.0..3.0).contains(&above), "{value} {above}");
        }
        assert_eq!(torch_side(&st("torch", vec![])), Face::Down);
    }

    #[test]
    fn torch_faces_show_the_torch_part_of_the_image() {
        for side in ["top", "west"] {
            let b = torch(side);
            for p in &b.model.parts {
                // A torch gives light on every part (level 14).
                assert_eq!(
                    p.material,
                    Material {
                        emission: 14.0,
                        ..Material::plain(Opacity::Cutout)
                    }
                );
            }
            let uvs: Vec<[f32; 4]> = b
                .model
                .parts
                .iter()
                .map(|p| match &p.shape {
                    Shape::Box { faces, .. } | Shape::Liquid { faces, .. } => {
                        faces[Face::North.index()].as_ref().unwrap().uv
                    }
                    Shape::Quad { face, .. } => face.uv,
                })
                .collect();
            // Up, Down, then the four sides (a box has only the one part: its North face).
            if side == "west" {
                assert_eq!(uvs[0], [7.0, 6.0, 9.0, 8.0]);
                assert_eq!(uvs[1], [7.0, 14.0, 9.0, 16.0]);
                for uv in &uvs[2..] {
                    assert_eq!(*uv, [7.0, 6.0, 9.0, 16.0]);
                }
            } else {
                assert_eq!(uvs[0], [7.0, 6.0, 9.0, 16.0]);
            }
        }
        // The floor torch's faces on the cell boundary cull in their direction.
        let floor = torch("top");
        assert_eq!(
            face_of(&floor.model.parts[0], Face::Down).cull,
            Some(Face::Down)
        );
        assert_eq!(face_of(&floor.model.parts[0], Face::Up).cull, None);
        assert_eq!(
            face_of(&floor.model.parts[0], Face::Up).uv,
            [7.0, 6.0, 9.0, 8.0]
        );
        let b = build_with(&|_| Err(TextureError::NoTextures), &st("torch", vec![]));
        assert!(b.model.fallback && b.error);
    }

    fn button(facing: i32, pressed: bool) -> Built {
        let b = build(
            &st(
                "wooden_button",
                vec![
                    ("facing_direction", PropValue::Int(facing)),
                    ("button_pressed_bit", PropValue::Bool(pressed)),
                ],
            ),
            entry(IMAGES),
        );
        assert_eq!(b.family, Family::ButtonPlateLever);
        assert!(!b.error);
        b
    }

    #[test]
    fn buttons_on_the_floor_ceiling_and_walls() {
        let cases: [(i32, Bx); 6] = [
            // Floor, ceiling.
            (1, ([5.0, 0.0, 6.0], [11.0, 2.0, 10.0])),
            (0, ([5.0, 14.0, 6.0], [11.0, 16.0, 10.0])),
            // South, north, east, west walls.
            (2, ([5.0, 6.0, 14.0], [11.0, 10.0, 16.0])),
            (3, ([5.0, 6.0, 0.0], [11.0, 10.0, 2.0])),
            (4, ([14.0, 6.0, 5.0], [16.0, 10.0, 11.0])),
            (5, ([0.0, 6.0, 5.0], [2.0, 10.0, 11.0])),
        ];
        for (facing, expected) in cases {
            assert_eq!(boxes(&button(facing, false)), vec![expected], "{facing}");
        }
        // Pressed: 1 deep.
        let pressed: [(i32, Bx); 3] = [
            (1, ([5.0, 0.0, 6.0], [11.0, 1.0, 10.0])),
            (0, ([5.0, 15.0, 6.0], [11.0, 16.0, 10.0])),
            (5, ([0.0, 6.0, 5.0], [1.0, 10.0, 11.0])),
        ];
        for (facing, expected) in pressed {
            assert_eq!(boxes(&button(facing, true)), vec![expected], "{facing}");
        }
        let p = &button(5, false).model.parts[0];
        assert_eq!(p.material, Material::plain(Opacity::Opaque));
        assert_eq!(face_of(p, Face::West).cull, Some(Face::West));
        assert_eq!(face_of(p, Face::East).cull, None);
        assert_eq!(face_of(p, Face::Up).cull, None);
    }

    fn plate(signal: i32) -> Built {
        let b = build(
            &st(
                "stone_pressure_plate",
                vec![("redstone_signal", PropValue::Int(signal))],
            ),
            entry(IMAGES),
        );
        assert_eq!(b.family, Family::ButtonPlateLever);
        b
    }

    #[test]
    fn pressure_plates_sink_when_pressed() {
        assert_eq!(boxes(&plate(0)), vec![([1.0, 0.0, 1.0], [15.0, 1.0, 15.0])]);
        assert_eq!(boxes(&plate(1)), vec![([1.0, 0.0, 1.0], [15.0, 0.5, 15.0])]);
        assert_eq!(boxes(&plate(15)), boxes(&plate(1)));
        let p = &plate(0).model.parts[0];
        assert_eq!(p.material, Material::plain(Opacity::Opaque));
        assert_eq!(face_of(p, Face::Down).cull, Some(Face::Down));
        assert_eq!(face_of(p, Face::Up).cull, None);
        assert_eq!(face_of(p, Face::North).cull, None);
    }

    fn lever(direction: &str) -> Built {
        let b = build(
            &st(
                "lever",
                vec![
                    ("lever_direction", s(direction)),
                    ("open_bit", PropValue::Bool(false)),
                ],
            ),
            entry(IMAGES),
        );
        assert_eq!(b.family, Family::ButtonPlateLever);
        assert!(!b.error);
        b
    }

    fn lever_with(direction: &str, on: bool) -> Built {
        build(
            &st(
                "lever",
                vec![
                    ("lever_direction", s(direction)),
                    ("open_bit", PropValue::Bool(on)),
                ],
            ),
            entry(IMAGES),
        )
    }

    fn corners_of_handle(b: &Built) -> Vec<[f32; 3]> {
        b.model.parts[1..].iter().flat_map(quad_corners).collect()
    }

    /// The centre of the free end of the handle (the face opposite the holding side).
    fn handle_tip(b: &Built, side: Face) -> [f32; 3] {
        let quads = &b.model.parts[1..];
        assert_eq!(quads.len(), 6);
        middle(quad_corners(&quads[opposite(side).index()]))
    }

    #[test]
    fn levers_on_the_floor_ceiling_and_walls() {
        // (value, holding side, base)
        let cases: [(&str, Face, Bx); 8] = [
            (
                "up_north_south",
                Face::Down,
                ([4.0, 0.0, 5.0], [12.0, 3.0, 11.0]),
            ),
            (
                "up_east_west",
                Face::Down,
                ([5.0, 0.0, 4.0], [11.0, 3.0, 12.0]),
            ),
            (
                "down_north_south",
                Face::Up,
                ([4.0, 13.0, 5.0], [12.0, 16.0, 11.0]),
            ),
            (
                "down_east_west",
                Face::Up,
                ([5.0, 13.0, 4.0], [11.0, 16.0, 12.0]),
            ),
            ("east", Face::West, ([0.0, 4.0, 5.0], [3.0, 12.0, 11.0])),
            ("west", Face::East, ([13.0, 4.0, 5.0], [16.0, 12.0, 11.0])),
            ("south", Face::North, ([5.0, 4.0, 0.0], [11.0, 12.0, 3.0])),
            ("north", Face::South, ([5.0, 4.0, 13.0], [11.0, 12.0, 16.0])),
        ];
        let r = 10.0 * std::f32::consts::FRAC_1_SQRT_2;
        for (value, side, base) in cases {
            let state = st("lever", vec![("lever_direction", s(value))]);
            let (placed, along_z) = lever_placement(&state);
            assert_eq!(placed, side, "{value}");
            let off = lever_with(value, false);
            let on = lever_with(value, true);
            assert_eq!(
                (min_of(&off.model.parts[0]), max_of(&off.model.parts[0])),
                base,
                "{value}"
            );
            assert_eq!(off.model.parts.len(), 7, "{value}");
            // The pivot is the centre of the base, 1 px in from the holding surface.
            let (x, y, z) = face_offset(side);
            let into = [-x as f32, -y as f32, -z as f32];
            let (pivot, _) = against(side, [1.0, 1.0], [8.0, 8.0], [8.0, 8.0]);
            let (tip_off, tip_on) = (handle_tip(&off, side), handle_tip(&on, side));
            let delta = |tip: [f32; 3]| -> [f32; 3] { std::array::from_fn(|k| tip[k] - pivot[k]) };
            for tip in [tip_off, tip_on] {
                // 45 degrees: as far in from the surface as along the lean, 10 px from the pivot.
                let d = delta(tip);
                let depth: f32 = (0..3).map(|k| d[k] * into[k]).sum();
                assert!(near(depth, r), "{value}");
                assert!(
                    near(d.iter().map(|v| v * v).sum::<f32>().sqrt(), 10.0),
                    "{value}"
                );
            }
            // Every corner stays inside the cell.
            for c in corners_of_handle(&off)
                .iter()
                .chain(&corners_of_handle(&on))
            {
                assert!(
                    c.iter().all(|v| (-1e-3..=16.001).contains(v)),
                    "{value} {c:?}"
                );
            }
            // On and off lean opposite ways along the base's long axis.
            let (d_off, d_on) = (delta(tip_off), delta(tip_on));
            let long = if matches!(side, Face::Up | Face::Down) {
                if along_z { 2 } else { 0 }
            } else {
                1
            };
            assert!(near(d_off[long], -d_on[long]), "{value}");
            assert!(d_off[long].abs() > 7.0, "{value}");
            if long == 1 {
                // Wall levers: off points up, on points down.
                assert!(d_off[1] > 0.0 && d_on[1] < 0.0, "{value}");
            }
            // The other lateral axis stays at the pivot.
            for k in 0..3 {
                if k != long && into[k] == 0.0 {
                    assert!(near(d_off[k], 0.0) && near(d_on[k], 0.0), "{value}");
                }
            }
        }
    }

    #[test]
    fn floor_lever_north_south_swings_along_x_and_leans_west_when_off() {
        let b = lever_with("up_north_south", false);
        let base = &b.model.parts[0];
        let (lo, hi) = (min_of(base), max_of(base));
        assert!(hi[0] - lo[0] > hi[2] - lo[2]);
        let (pivot, _) = against(Face::Down, [1.0, 1.0], [8.0, 8.0], [8.0, 8.0]);
        assert!(handle_tip(&b, Face::Down)[0] < pivot[0]);
        let on = lever_with("up_north_south", true);
        assert!(handle_tip(&on, Face::Down)[0] > pivot[0]);
    }

    #[test]
    fn lever_base_and_handle_use_their_own_slots_and_materials() {
        let b = lever("up_north_south");
        let (base, handle) = (&b.model.parts[0], &b.model.parts[1..]);
        // The base shows the East slot, the handle another one.
        for face in Face::ALL {
            assert_eq!(shows(base, face), "east");
        }
        for quad in handle {
            assert_eq!(quad_face(quad).image, "textures/blocks/up");
            assert_eq!(quad.material, Material::plain(Opacity::Cutout));
            assert_eq!(quad_face(quad).cull, None);
        }
        assert_eq!(base.material, Material::plain(Opacity::Opaque));
        assert_eq!(face_of(base, Face::Down).cull, Some(Face::Down));
        assert_eq!(face_of(base, Face::Up).cull, None);
        // Open and closed differ in the handle only.
        let open = lever_with("up_north_south", true);
        assert_eq!(open.model.parts[0], b.model.parts[0]);
        assert_ne!(open.model.parts[1..], b.model.parts[1..]);
    }

    fn hook(direction: i32) -> Built {
        let b = build(
            &st(
                "tripwire_hook",
                vec![
                    ("direction", PropValue::Int(direction)),
                    ("attached_bit", PropValue::Bool(false)),
                    ("powered_bit", PropValue::Bool(false)),
                ],
            ),
            entry(IMAGES),
        );
        assert_eq!(b.family, Family::ButtonPlateLever);
        assert!(!b.error);
        b
    }

    #[test]
    fn tripwire_hooks_sit_against_their_side() {
        let cases: [(i32, Bx); 4] = [
            (0, ([6.0, 0.8, 0.0], [10.0, 8.8, 2.0])),
            (1, ([14.0, 0.8, 6.0], [16.0, 8.8, 10.0])),
            (2, ([6.0, 0.8, 14.0], [10.0, 8.8, 16.0])),
            (3, ([0.0, 0.8, 6.0], [2.0, 8.8, 10.0])),
        ];
        for (direction, expected) in cases {
            let b = hook(direction);
            let (min, max, _) = box_of(&b.model.parts[0]);
            assert_eq!((min, max), expected, "{direction}");
            // The end of the arm is 5.2 from the wall, outwards.
            let end = middle(quad_corners(&b.model.parts[5]));
            let want = match direction {
                0 => [8.0, 9.0, 5.2],
                1 => [10.8, 9.0, 8.0],
                2 => [8.0, 9.0, 10.8],
                _ => [5.2, 9.0, 8.0],
            };
            assert!(same_point(end, want), "{direction}: {end:?}");
        }
        let b = hook(3);
        let p = &b.model.parts[0];
        assert_eq!(p.material, Material::plain(Opacity::Cutout));
        assert_eq!(face_of(p, Face::West).cull, Some(Face::West));
    }

    /// True when two points are all but the same.
    fn same_point(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
    }

    /// A hook on the west side of its cell, so that `d` is x.
    fn posed(tied: bool, powered: bool) -> Built {
        let state = st(
            "tripwire_hook",
            vec![
                ("direction", PropValue::Int(3)),
                ("attached_bit", PropValue::Bool(tied)),
                ("powered_bit", PropValue::Bool(powered)),
            ],
        );
        build(&state, entry(IMAGES))
    }

    #[test]
    fn a_tripwire_hook_has_three_poses() {
        let cases = [
            (false, false, [5.2, 9.0], 38.0f32, [5.95, 7.85], -50.6f32),
            (false, true, [5.2, 9.0], 38.0, [5.95, 7.85], -50.6),
            (true, false, [5.95, 5.4], -15.8, [7.4, 5.55], -9.1),
            (true, true, [5.8, 3.35], -30.6, [7.15, 3.75], 2.2),
        ];
        for (tied, powered, arm, arm_angle, ring, ring_angle) in cases {
            let b = posed(tied, powered);
            let parts = &b.model.parts;
            // The far end of the arm, and the middle between the two broad sides of the ring.
            assert!(same_point(
                middle(quad_corners(&parts[5])),
                [arm[0], arm[1], 8.0]
            ));
            let (upper, lower) = (
                middle(quad_corners(&parts[6])),
                middle(quad_corners(&parts[7])),
            );
            let both = std::array::from_fn(|i| (upper[i] + lower[i]) / 2.0);
            assert!(same_point(both, [ring[0], ring[1], 8.0]), "{both:?}");
            // A long side of the arm, and the ring, from the near end to the far end.
            for (part, angle) in [(&parts[1], arm_angle), (&parts[6], ring_angle)] {
                let c = quad_corners(part);
                let rise = (c[0][1] - c[3][1]).atan2(c[0][0] - c[3][0]).to_degrees();
                assert!((rise - angle).abs() < 0.01, "{rise} {angle}");
            }
        }
    }

    #[test]
    fn a_tripwire_hook_takes_its_textures_from_their_slots() {
        let b = posed(false, false);
        for face in Face::ALL {
            assert_eq!(shows(&b.model.parts[0], face), "down");
        }
        let uvs: Vec<[f32; 4]> = b.model.parts[1..]
            .iter()
            .map(|p| {
                assert_eq!(quad_face(p).image, "textures/blocks/up");
                quad_face(p).uv
            })
            .collect();
        assert_eq!(uvs[0], [7.0, 9.0, 9.0, 16.0]);
        assert_eq!(uvs[4], [7.0, 10.0, 9.0, 12.0]);
        assert_eq!(uvs[5], [5.0, 3.0, 11.0, 9.0]);
        assert_eq!(uvs.len(), 11);
        // The holes of the two sides of the ring meet.
        let (upper, lower) = (
            quad_corners(&b.model.parts[6]),
            quad_corners(&b.model.parts[7]),
        );
        for (u, l) in upper.iter().zip(lower) {
            assert!((u[0] - l[0]).hypot(u[1] - l[1]) < 0.5001 && u[2] == l[2]);
        }
        // Column 5 is on the left, seen from the wall outwards (north when that is east).
        assert!(upper[0][2] < upper[1][2]);
    }

    #[test]
    fn only_a_tied_tripwire_hook_has_the_string() {
        assert_eq!(posed(false, false).model.parts.len(), 12);
        assert_eq!(posed(false, true).model.parts.len(), 12);
        for (powered, end) in [(false, 5.0), (true, 3.5)] {
            let b = posed(true, powered);
            let strands = &b.model.parts[12..];
            assert_eq!(strands.len(), 2);
            assert_eq!(
                quad_corners(&strands[0]),
                [
                    [12.0, 3.5, 7.75],
                    [16.0, 3.5, 7.75],
                    [16.0, 3.5, 8.25],
                    [12.0, 3.5, 8.25]
                ]
            );
            assert_eq!(
                quad_corners(&strands[1]),
                [
                    [8.0, end, 7.75],
                    [12.0, 3.5, 7.75],
                    [12.0, 3.5, 8.25],
                    [8.0, end, 8.25]
                ]
            );
            assert_eq!(quad_face(&strands[1]).uv, [0.0, 2.0, 16.0, 4.0]);
        }
    }

    fn door(name: &str, props: Vec<(&str, PropValue)>) -> Built {
        let b = build(&st(name, props), entry_variants());
        assert_eq!(b.family, Family::Door);
        assert!(!b.error);
        b
    }

    fn door_props(
        cardinal: &str,
        hinge: bool,
        open: bool,
        upper: bool,
    ) -> Vec<(&'static str, PropValue)> {
        vec![
            ("minecraft:cardinal_direction", s(cardinal)),
            ("door_hinge_bit", PropValue::Bool(hinge)),
            ("open_bit", PropValue::Bool(open)),
            ("upper_block_bit", PropValue::Bool(upper)),
        ]
    }

    const WEST_SIDE: Bx = ([0.0, 0.0, 0.0], [3.0, 16.0, 16.0]);
    const NORTH_SIDE: Bx = ([0.0, 0.0, 0.0], [16.0, 16.0, 3.0]);
    const EAST_SIDE: Bx = ([13.0, 0.0, 0.0], [16.0, 16.0, 16.0]);
    const SOUTH_SIDE: Bx = ([0.0, 0.0, 13.0], [16.0, 16.0, 16.0]);

    #[test]
    fn closed_doors_stand_on_the_side_of_their_direction() {
        // The plane runs along z for south and north, along x for west and east (from the data).
        let cases = [
            ("south", WEST_SIDE),
            ("west", NORTH_SIDE),
            ("north", EAST_SIDE),
            ("east", SOUTH_SIDE),
        ];
        for (cardinal, expected) in cases {
            let b = door("wooden_door", door_props(cardinal, false, false, false));
            assert_eq!(boxes(&b), vec![expected], "{cardinal}");
        }
        // The old Int `direction` gives the same: 0 south, 1 west, 2 north, 3 east.
        for (direction, expected) in [
            (0, WEST_SIDE),
            (1, NORTH_SIDE),
            (2, EAST_SIDE),
            (3, SOUTH_SIDE),
        ] {
            let b = door(
                "wooden_door",
                vec![
                    ("direction", PropValue::Int(direction)),
                    ("door_hinge_bit", PropValue::Bool(false)),
                    ("open_bit", PropValue::Bool(false)),
                    ("upper_block_bit", PropValue::Bool(true)),
                ],
            );
            assert_eq!(boxes(&b), vec![expected], "{direction}");
        }
        let p = &door("wooden_door", door_props("south", false, false, false))
            .model
            .parts[0];
        assert_eq!(p.material, Material::plain(Opacity::Cutout));
        // The face on the cell boundary culls; the one inside the cell does not.
        assert_eq!(face_of(p, Face::West).cull, Some(Face::West));
        assert_eq!(face_of(p, Face::East).cull, None);
        assert_eq!(face_of(p, Face::Up).cull, Some(Face::Up));
        assert_eq!(face_of(p, Face::Down).cull, Some(Face::Down));
    }

    #[test]
    fn open_doors_turn_clockwise_or_counter_clockwise_by_the_hinge() {
        // Closed on the west side: hinge on one side swings to the north, on the other to the south.
        let cases = [
            ("south", false, NORTH_SIDE),
            ("south", true, SOUTH_SIDE),
            ("west", false, EAST_SIDE),
            ("west", true, WEST_SIDE),
            ("north", false, SOUTH_SIDE),
            ("north", true, NORTH_SIDE),
            ("east", false, WEST_SIDE),
            ("east", true, EAST_SIDE),
        ];
        for (cardinal, hinge, expected) in cases {
            let b = door("wooden_door", door_props(cardinal, hinge, true, false));
            assert_eq!(boxes(&b), vec![expected], "{cardinal} {hinge}");
        }
    }

    #[test]
    fn door_halves_use_their_slots_and_the_hinge_mirrors_the_image() {
        let lower = door("wooden_door", door_props("south", false, false, false));
        let upper = door("wooden_door", door_props("south", false, false, true));
        for face in Face::ALL {
            assert_eq!(shows(&lower.model.parts[0], face), "down0", "{face:?}");
            assert_eq!(shows(&upper.model.parts[0], face), "north0", "{face:?}");
        }
        // The broad faces show the whole image, mirrored on one of them: the closed door on the
        // west side has its hinges at the north end, or at the south end with the hinge bit.
        const PLAIN: [f32; 4] = [0.0, 0.0, 16.0, 16.0];
        const MIRRORED: [f32; 4] = [16.0, 0.0, 0.0, 16.0];
        let uv = |b: &Built, face| face_of(&b.model.parts[0], face).uv;
        assert_eq!(uv(&lower, Face::West), PLAIN);
        assert_eq!(uv(&lower, Face::East), MIRRORED);
        let other = door("wooden_door", door_props("south", true, false, false));
        assert_eq!(uv(&other, Face::West), MIRRORED);
        assert_eq!(uv(&other, Face::East), PLAIN);
    }

    fn door_state(name: &str, cardinal: &str, hinge: bool, open: bool, upper: bool) -> BlockState {
        st(name, door_props(cardinal, hinge, open, upper))
    }

    /// The models of the two halves of a door as the game stores them.
    fn joined_halves(cardinal: &str, hinge: bool, open: bool) -> [Built; 2] {
        // The lower half never has the hinge, the upper half never the open bit.
        let low = door_state("wooden_door", cardinal, false, open, false);
        let high = door_state("wooden_door", cardinal, hinge, false, true);
        let above = Around(vec![]).with((0, 1, 0), 0, high.clone());
        let below = Around(vec![]).with((0, -1, 0), 1, low.clone());
        [(low, above), (high, below)].map(|(state, around)| {
            let ctx = context_of(&state, &|x, y, z| around.cell(x, y, z));
            assert_ne!(ctx, 0);
            build_in(&|_| Ok(entry_variants()), &state, ctx)
        })
    }

    #[test]
    fn joined_door_halves_share_side_and_mirroring() {
        for cardinal in ["south", "west", "north", "east"] {
            for open in [false, true] {
                for hinge in [false, true] {
                    let case = format!("{cardinal} open {open} hinge {hinge}");
                    let [low, high] = joined_halves(cardinal, hinge, open);
                    // The whole truth in one state gives the side and image of both halves.
                    let whole = door("wooden_door", door_props(cardinal, hinge, open, false));
                    assert_eq!(boxes(&low), boxes(&whole), "{case}");
                    assert_eq!(boxes(&high), boxes(&whole), "{case}");
                    for face in Face::ALL {
                        let uv = face_of(&whole.model.parts[0], face).uv;
                        assert_eq!(face_of(&low.model.parts[0], face).uv, uv, "{case}");
                        assert_eq!(face_of(&high.model.parts[0], face).uv, uv, "{case}");
                        assert_eq!(shows(&low.model.parts[0], face), "down0");
                        assert_eq!(shows(&high.model.parts[0], face), "north0");
                    }
                }
            }
        }
    }

    #[test]
    fn a_door_half_without_its_own_other_half_stays_alone() {
        let low = door_state("wooden_door", "south", false, true, false);
        let others = [
            door_state("spruce_door", "south", true, false, true),
            door_state("wooden_door", "south", true, false, false),
        ];
        for other in others {
            let around = Around(vec![]).with((0, 1, 0), 0, other);
            assert_eq!(context_of(&low, &|x, y, z| around.cell(x, y, z)), 0);
        }
        assert_eq!(context_of(&low, &|_, _, _| [None, None]), 0);
    }

    fn gate_block(name: &str, cardinal: &str, lit: bool) -> BlockState {
        st(
            name,
            vec![
                ("minecraft:cardinal_direction", s(cardinal)),
                ("output_lit_bit", PropValue::Bool(lit)),
            ],
        )
    }

    #[test]
    fn a_repeater_is_locked_by_a_lit_gate_pointing_into_its_side() {
        // The property names the input side: "south" puts the output north.
        let target = gate_block("unpowered_repeater", "south", false);
        let ctx = |at: (i32, i32, i32), other: BlockState| {
            let around = Around(vec![]).with(at, 0, other);
            context_of(&target, &|x, y, z| around.cell(x, y, z))
        };
        // The east neighbour points west (input "east"), the west one east.
        for (at, towards, away) in [(E, "east", "west"), (W, "west", "east")] {
            for (name, lit) in [
                ("powered_repeater", false),
                ("powered_comparator", false),
                ("unpowered_comparator", true),
            ] {
                assert_eq!(
                    ctx(at, gate_block(name, towards, lit)),
                    1,
                    "{name} {towards}"
                );
                assert_eq!(ctx(at, gate_block(name, away, lit)), 0, "{name} {away}");
                assert_eq!(ctx(at, gate_block(name, "north", lit)), 0, "{name}");
            }
            for name in ["unpowered_repeater", "unpowered_comparator"] {
                assert_eq!(ctx(at, gate_block(name, towards, false)), 0, "{name}");
            }
            assert_eq!(ctx(at, st("redstone_wire", vec![])), 0);
        }
        // Behind and in front, pointing at the repeater.
        assert_eq!(ctx(S, gate_block("powered_repeater", "south", false)), 0);
        assert_eq!(ctx(N, gate_block("powered_repeater", "north", false)), 0);
        assert!(!needs_neighbours(&gate_block(
            "powered_comparator",
            "south",
            true
        )));
    }

    #[test]
    fn a_locked_repeater_has_one_torch_and_a_bar_that_follows_the_delay() {
        for delay in 0..4 {
            let state = st(
                "unpowered_repeater",
                vec![
                    ("minecraft:cardinal_direction", s("south")),
                    ("repeater_delay", PropValue::Int(delay)),
                ],
            );
            let open = build_in(&|_| Ok(entry_variants()), &state, 0);
            let locked = build_in(&|_| Ok(entry_variants()), &state, 1);
            // Slab, fixed torch, then the moving torch or the bar.
            assert_eq!(locked.model.parts.len(), 3);
            assert_eq!(open.model.parts.len(), 3);
            assert_eq!(boxes(&locked)[..2], boxes(&open)[..2]);
            let z = 6.0 + 2.0 * delay as f32;
            assert_eq!(boxes(&locked)[2], ([2.0, 2.0, z], [14.0, 4.0, z + 2.0]));
            assert_eq!(shows(&locked.model.parts[2], Face::Up), "bedrock");
        }
    }

    #[test]
    fn open_doors_keep_their_hinges_at_the_corner_they_turn_on() {
        // Seen from the south, as in the game: the hinges of the door open to the north are on
        // the left (west), those of the door open to the south are on the right (east).
        for (cardinal, from) in [("south", 0.0), ("north", 16.0)] {
            let b = door("wooden_door", door_props(cardinal, false, true, false));
            assert_eq!(face_of(&b.model.parts[0], Face::South).uv[0], from);
        }
    }

    #[test]
    fn the_wooden_door_variant_follows_the_name() {
        let names = [
            "wooden_door",
            "spruce_door",
            "birch_door",
            "jungle_door",
            "acacia_door",
            "dark_oak_door",
            "iron_door",
        ];
        for (i, name) in names.into_iter().enumerate() {
            for (upper, slot) in [(false, "down"), (true, "north")] {
                let b = door(name, door_props("south", false, false, upper));
                assert_eq!(
                    shows(&b.model.parts[0], Face::East),
                    format!("{slot}{i}"),
                    "{name}"
                );
            }
        }
        // A door with a key of its own uses its only (first) variant.
        let b = door("mangrove_door", door_props("south", false, false, false));
        assert_eq!(shows(&b.model.parts[0], Face::East), "down0");
        let b = build_with(
            &|_| Err(TextureError::NoTextures),
            &st("wooden_door", vec![]),
        );
        assert!(b.model.fallback && b.error);
    }

    fn trapdoor(direction: i32, open: bool, upside_down: bool) -> Built {
        let b = build(
            &st(
                "trapdoor",
                vec![
                    ("direction", PropValue::Int(direction)),
                    ("open_bit", PropValue::Bool(open)),
                    ("upside_down_bit", PropValue::Bool(upside_down)),
                ],
            ),
            entry(IMAGES),
        );
        assert_eq!(b.family, Family::Trapdoor);
        assert!(!b.error);
        b
    }

    #[test]
    fn closed_trapdoors_lie_on_the_floor_or_the_ceiling() {
        for direction in 0..4 {
            assert_eq!(
                boxes(&trapdoor(direction, false, false)),
                vec![([0.0, 0.0, 0.0], [16.0, 3.0, 16.0])]
            );
            assert_eq!(
                boxes(&trapdoor(direction, false, true)),
                vec![([0.0, 13.0, 0.0], [16.0, 16.0, 16.0])]
            );
        }
        let b = trapdoor(0, false, false);
        let p = &b.model.parts[0];
        assert_eq!(p.material, Material::plain(Opacity::Cutout));
        assert_eq!(face_of(p, Face::Down).cull, Some(Face::Down));
        assert_eq!(face_of(p, Face::Up).cull, None);
        assert_eq!(face_of(p, Face::North).cull, Some(Face::North));
    }

    #[test]
    fn open_trapdoors_stand_against_the_side_of_their_direction() {
        // 0 west, 1 east, 2 north, 3 south (from the data); the upside-down bit changes nothing.
        let cases = [
            (0, WEST_SIDE),
            (1, EAST_SIDE),
            (2, NORTH_SIDE),
            (3, SOUTH_SIDE),
        ];
        for (direction, expected) in cases {
            for upside_down in [false, true] {
                assert_eq!(
                    boxes(&trapdoor(direction, true, upside_down)),
                    vec![expected],
                    "{direction}"
                );
            }
        }
        let b = trapdoor(0, true, false);
        let p = &b.model.parts[0];
        assert_eq!(face_of(p, Face::West).cull, Some(Face::West));
        assert_eq!(face_of(p, Face::East).cull, None);
    }

    #[test]
    fn coral_wall_fans_lean_out_from_their_side() {
        let fan = |direction: i32| {
            let b = build(
                &st(
                    "tube_coral_wall_fan",
                    vec![("coral_direction", PropValue::Int(direction))],
                ),
                entry(IMAGES),
            );
            assert_eq!(b.family, Family::WallFan);
            assert!(!b.error);
            assert_eq!(b.model.parts.len(), 1);
            b
        };
        // 0 east, 1 west, 2 south, 3 north; the bottom edge is on the side at y 4, the top edge
        // 8 out at y 12.
        let cases: [(i32, [[f32; 3]; 4]); 4] = [
            (
                0,
                [
                    [8.0, 12.0, 0.0],
                    [8.0, 12.0, 16.0],
                    [16.0, 4.0, 16.0],
                    [16.0, 4.0, 0.0],
                ],
            ),
            (
                1,
                [
                    [8.0, 12.0, 16.0],
                    [8.0, 12.0, 0.0],
                    [0.0, 4.0, 0.0],
                    [0.0, 4.0, 16.0],
                ],
            ),
            (
                2,
                [
                    [16.0, 12.0, 8.0],
                    [0.0, 12.0, 8.0],
                    [0.0, 4.0, 16.0],
                    [16.0, 4.0, 16.0],
                ],
            ),
            (
                3,
                [
                    [0.0, 12.0, 8.0],
                    [16.0, 12.0, 8.0],
                    [16.0, 4.0, 0.0],
                    [0.0, 4.0, 0.0],
                ],
            ),
        ];
        for (direction, expected) in cases {
            let b = fan(direction);
            let p = &b.model.parts[0];
            assert_eq!(quad_corners(p), expected, "{direction}");
            assert_eq!(p.material, Material::plain(Opacity::Cutout));
            assert_eq!(quad_face(p).image, "textures/blocks/up");
            assert_eq!(quad_face(p).cull, None);
        }
        let b = build_with(
            &|_| Err(TextureError::NoTextures),
            &st("tube_coral_wall_fan", vec![]),
        );
        assert!(b.model.fallback && b.error);
    }

    #[test]
    fn attached_shapes_without_textures_are_build_errors() {
        for name in [
            "lever",
            "tripwire_hook",
            "stone_button",
            "stone_pressure_plate",
            "trapdoor",
        ] {
            let b = build_with(&|_| Err(TextureError::NoTextures), &st(name, vec![]));
            assert!(b.model.fallback && b.error, "{name}");
        }
    }
}

#[cfg(test)]
mod redstone_tests {
    use super::*;
    use crate::blockdata::{FaceForm, Resolution};
    use blocks::{BlockTextures, FaceTexture};

    fn variant(image: &str) -> TextureVariant {
        TextureVariant {
            image: format!("textures/blocks/{image}"),
            overlay: None,
            tint: None,
        }
    }

    /// An entry whose faces (in `Face::ALL` order) list the named images as variants.
    fn entry(faces: [&[&str]; 6]) -> ResolvedBlock {
        ResolvedBlock {
            resolution: Resolution::Exact,
            form: FaceForm::Six,
            textures: BlockTextures {
                faces: faces.map(|list| FaceTexture {
                    terrain_key: "key".to_string(),
                    variants: list.iter().map(|i| variant(i)).collect(),
                    isotropic: false,
                }),
            },
        }
    }

    fn resolver(name: &str) -> Result<ResolvedBlock, TextureError> {
        Ok(match name {
            "observer" => entry([
                &["top"],
                &["top"],
                &["front"],
                &["back", "back_lit"],
                &["side"],
                &["side"],
            ]),
            "dispenser" => entry([
                &["top"],
                &["top"],
                &["side"],
                &["front_h"],
                &["front_v"],
                &["side"],
            ]),
            "crafter" => entry([
                &["c_top", "c_top_t", "c_top_c"],
                &["c_bottom"],
                &["c_north"],
                &["c_south"],
                &["c_east"],
                &["c_west"],
            ]),
            "unpowered_repeater" | "powered_repeater" => entry([
                &["rp_off", "rp_on"],
                &["rp_floor"],
                &["rp_floor"],
                &["rp_floor"],
                &["rp_floor"],
                &["rp_floor"],
            ]),
            "unpowered_comparator" | "powered_comparator" => entry([
                &["cmp_off", "cmp_on"],
                &["cmp_slab"],
                &["cmp_slab"],
                &["cmp_slab"],
                &["cmp_slab"],
                &["cmp_slab"],
            ]),
            "hopper" => entry([
                &["h_top"],
                &["h_inside"],
                &["h_out"],
                &["h_out"],
                &["h_out"],
                &["h_out"],
            ]),
            _ => return Err(TextureError::UnknownName),
        })
    }

    fn state(name: &str, props: Vec<(&str, PropValue)>) -> BlockState {
        BlockState::new(
            format!("minecraft:{name}"),
            props.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        )
    }

    fn st(v: &str) -> PropValue {
        PropValue::Str(v.to_string())
    }

    fn built(state: &BlockState, ctx: u32) -> Built {
        build_in(&resolver, state, ctx)
    }

    /// The box parts as (min, max, faces); the quads of a lit torch's ring are left out.
    #[allow(clippy::type_complexity)]
    fn boxes(b: &Built) -> Vec<([f32; 3], [f32; 3], &[Option<ModelFace>; 6])> {
        b.model
            .parts
            .iter()
            .filter_map(|p| match &p.shape {
                Shape::Box { min, max, faces } => Some((*min, *max, faces)),
                Shape::Quad { .. } => None,
                Shape::Liquid { .. } => panic!("liquid"),
            })
            .collect()
    }

    /// The lowest and highest corner of every quad.
    fn quad_bounds(b: &Built) -> Vec<([f32; 3], [f32; 3])> {
        b.model
            .parts
            .iter()
            .filter_map(|p| match &p.shape {
                Shape::Quad { corners, .. } => Some((
                    std::array::from_fn(|k| corners.iter().map(|c| c[k]).fold(16.0, f32::min)),
                    std::array::from_fn(|k| corners.iter().map(|c| c[k]).fold(0.0, f32::max)),
                )),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn only_lit_redstone_torches_have_a_ring() {
        // A lit repeater: two torches, each with three pieces on four sides.
        let lit = repeater("powered_repeater", "south", 0);
        let ring = quad_bounds(&lit);
        assert_eq!(ring.len(), 24);
        // The north side of the fixed torch (stick x 7 to 9, y 2 to 7, z 2 to 4).
        assert_eq!(ring[0], ([9.0, 4.0, 2.0], [10.0, 8.0, 2.0]));
        assert_eq!(ring[1], ([6.0, 4.0, 2.0], [7.0, 8.0, 2.0]));
        assert_eq!(ring[2], ([7.0, 7.0, 2.0], [9.0, 8.0, 2.0]));
        assert!(quad_bounds(&repeater("unpowered_repeater", "south", 0)).is_empty());
        // Turned with the gate: the output end is on the east side.
        let turned = quad_bounds(&repeater("powered_repeater", "west", 0));
        assert_eq!(turned[2], ([14.0, 7.0, 7.0], [14.0, 8.0, 9.0]));
    }

    fn image(faces: &[Option<ModelFace>; 6], face: Face) -> String {
        faces[face.index()]
            .as_ref()
            .map_or("none".to_string(), |f| f.image.clone())
    }

    fn piston(name: &str, facing: i32) -> BlockState {
        state(name, vec![("facing_direction", PropValue::Int(facing))])
    }

    #[test]
    fn families_and_roles() {
        for n in [
            "piston",
            "sticky_piston",
            "piston_arm_collision",
            "sticky_piston_arm_collision",
        ] {
            assert_eq!(rule_family(n), Some(Family::Piston), "{n}");
        }
        for n in ["observer", "dispenser", "dropper", "crafter"] {
            assert_eq!(rule_family(n), Some(Family::FacingCube), "{n}");
        }
        assert_eq!(rule_family("hopper"), Some(Family::Hopper));
        assert_eq!(piston_role("minecraft:sticky_piston"), Some((false, true)));
        assert_eq!(piston_role("piston_arm_collision"), Some((true, false)));
        assert_eq!(piston_role("stone"), None);
    }

    #[test]
    fn piston_facing_table() {
        let faces: Vec<Face> = (0..6)
            .map(|n| piston_facing(&piston("piston", n)).unwrap())
            .collect();
        assert_eq!(
            faces,
            [
                Face::Down,
                Face::Up,
                Face::South,
                Face::North,
                Face::East,
                Face::West
            ]
        );
        assert_eq!(piston_facing(&piston("piston", 6)), None);
    }

    #[test]
    fn retracted_piston_keeps_its_head_end_to_the_front() {
        let b = built(&piston("piston", 1), 0);
        assert_eq!(b.family, Family::Piston);
        let parts = boxes(&b);
        assert_eq!(parts.len(), 1);
        assert_eq!(
            image(parts[0].2, Face::Up),
            "textures/blocks/piston_top_normal"
        );
        assert_eq!(
            image(parts[0].2, Face::Down),
            "textures/blocks/piston_bottom"
        );
        assert_eq!(
            image(parts[0].2, Face::North),
            "textures/blocks/piston_side"
        );
        assert_eq!(
            parts[0].2[Face::North.index()].as_ref().unwrap().rotation,
            0
        );
        // Sticky.
        let b = built(&piston("sticky_piston", 1), 0);
        assert_eq!(
            image(boxes(&b)[0].2, Face::Up),
            "textures/blocks/piston_top_sticky"
        );
        // Facing east: the front is on the east, and the strip (image top) points east, which is
        // a quarter turn of the side faces.
        let b = built(&piston("piston", 4), 0);
        let parts = boxes(&b);
        assert_eq!(
            image(parts[0].2, Face::East),
            "textures/blocks/piston_top_normal"
        );
        assert_eq!(
            image(parts[0].2, Face::West),
            "textures/blocks/piston_bottom"
        );
        let up = parts[0].2[Face::Up.index()].as_ref().unwrap();
        // The image top of the Up face must point East: that is the image right of an upright
        // face, so a rotation of 90.
        assert_eq!(up.rotation, 90);
        let north = parts[0].2[Face::North.index()].as_ref().unwrap();
        // Seen from the north, east is to the left of the image right (west), so a turn of 270.
        assert_eq!(north.rotation, 270);
        // Facing down: the strip is at the bottom, so the sides are upside down.
        let b = built(&piston("piston", 0), 0);
        let parts = boxes(&b);
        assert_eq!(
            image(parts[0].2, Face::Down),
            "textures/blocks/piston_top_normal"
        );
        assert_eq!(
            parts[0].2[Face::East.index()].as_ref().unwrap().rotation,
            180
        );
    }

    #[test]
    fn extended_piston_and_arm_geometry() {
        let b = built(&piston("sticky_piston", 3), 1);
        let parts = boxes(&b);
        assert_eq!(parts.len(), 2);
        // Facing north: the 12 px base is at the back (z 4..16), the stub fills z 0..4.
        assert_eq!(
            (parts[0].0, parts[0].1),
            ([0.0, 0.0, 4.0], [16.0, 16.0, 16.0])
        );
        assert_eq!(
            image(parts[0].2, Face::North),
            "textures/blocks/piston_inner"
        );
        assert_eq!(
            (parts[1].0, parts[1].1),
            ([6.0, 6.0, 0.0], [10.0, 10.0, 4.0])
        );

        let b = built(&piston("sticky_piston_arm_collision", 3), 0);
        let parts = boxes(&b);
        assert_eq!(
            (parts[0].0, parts[0].1),
            ([0.0, 0.0, 0.0], [16.0, 16.0, 4.0])
        );
        assert_eq!(
            image(parts[0].2, Face::North),
            "textures/blocks/piston_top_sticky"
        );
        assert_eq!(
            image(parts[0].2, Face::South),
            "textures/blocks/piston_top_normal"
        );
        assert_eq!(
            (parts[1].0, parts[1].1),
            ([6.0, 6.0, 4.0], [10.0, 10.0, 16.0])
        );
        assert_eq!(image(parts[1].2, Face::South), "none");
        assert!(!b.model.fallback);
    }

    #[test]
    fn piston_context_needs_the_arm_of_its_kind_in_front() {
        let base = piston("piston", 4);
        assert!(needs_neighbours(&base));
        assert!(!needs_neighbours(&piston("piston_arm_collision", 4)));
        let arm = piston("piston_arm_collision", 4);
        let sticky_arm = piston("sticky_piston_arm_collision", 4);
        let turned = piston("piston_arm_collision", 5);
        let lookup_with = |at: (i32, i32, i32), other: &BlockState, layer: usize| {
            let other = other.clone();
            move |dx: i32, dy: i32, dz: i32| -> Cell<'static> {
                let mut cell: Cell<'static> = [None, None];
                if (dx, dy, dz) == at {
                    cell[layer] = Some(Box::leak(Box::new(other.clone())));
                }
                cell
            }
        };
        assert_eq!(context_of(&base, &lookup_with((1, 0, 0), &arm, 0)), 1);
        assert_eq!(context_of(&base, &lookup_with((1, 0, 0), &arm, 1)), 1);
        assert_eq!(context_of(&base, &lookup_with((-1, 0, 0), &arm, 0)), 0);
        assert_eq!(
            context_of(&base, &lookup_with((1, 0, 0), &sticky_arm, 0)),
            0
        );
        assert_eq!(context_of(&base, &lookup_with((1, 0, 0), &turned, 0)), 0);
        let sticky = piston("sticky_piston", 4);
        assert_eq!(
            context_of(&sticky, &lookup_with((1, 0, 0), &sticky_arm, 0)),
            1
        );
    }

    #[test]
    fn observer_faces() {
        let obs = |facing: &str, lit: bool| {
            state(
                "observer",
                vec![
                    ("minecraft:facing_direction", st(facing)),
                    ("powered_bit", PropValue::Bool(lit)),
                ],
            )
        };
        let b = built(&obs("east", false), 0);
        assert_eq!(b.family, Family::FacingCube);
        let parts = boxes(&b);
        let f = parts[0].2;
        assert_eq!(image(f, Face::East), "textures/blocks/front");
        assert_eq!(image(f, Face::West), "textures/blocks/back");
        assert_eq!(image(f, Face::Up), "textures/blocks/top");
        assert_eq!(image(f, Face::Down), "textures/blocks/top");
        assert_eq!(image(f, Face::North), "textures/blocks/side");
        assert_eq!(image(f, Face::South), "textures/blocks/side");
        let b = built(&obs("down", true), 0);
        let f = boxes(&b)[0].2;
        assert_eq!(image(f, Face::Down), "textures/blocks/front");
        assert_eq!(image(f, Face::Up), "textures/blocks/back_lit");
        assert_eq!(image(f, Face::North), "textures/blocks/top");
        assert_eq!(image(f, Face::East), "textures/blocks/side");
        // The side image keeps its top towards +y on a side that stays a side.
        let b = built(&obs("south", false), 0);
        let f = boxes(&b)[0].2;
        assert_eq!(f[Face::East.index()].as_ref().unwrap().rotation, 0);
    }

    #[test]
    fn observer_arrow_points_to_the_front() {
        let obs = |facing: &str| {
            state(
                "observer",
                vec![
                    ("minecraft:facing_direction", st(facing)),
                    ("powered_bit", PropValue::Bool(false)),
                ],
            )
        };
        // The game shows the arrow of `observer_top` pointing to the image bottom (its broad
        // end leads), so the arrow points against the image top.
        let tip = |f: &[Option<ModelFace>; 6], face: Face| {
            image_top(face, f[face.index()].as_ref().unwrap().rotation).map(|v| -v)
        };
        let b = built(&obs("west"), 0);
        let f = boxes(&b)[0].2;
        assert_eq!(tip(f, Face::Up), [-1, 0, 0]);
        assert_eq!(tip(f, Face::Down), [-1, 0, 0]);
        let b = built(&obs("down"), 0);
        let f = boxes(&b)[0].2;
        assert_eq!(tip(f, Face::South), [0, -1, 0]);
        assert_eq!(tip(f, Face::North), [0, -1, 0]);
        let b = built(&obs("north"), 0);
        let f = boxes(&b)[0].2;
        assert_eq!(tip(f, Face::Up), [0, 0, -1]);
    }

    #[test]
    fn dispensers_and_droppers() {
        let d = |facing: i32| {
            state(
                "dispenser",
                vec![("facing_direction", PropValue::Int(facing))],
            )
        };
        // 2 north, 3 south, 4 west, 5 east.
        for (n, front) in [
            (2, Face::North),
            (3, Face::South),
            (4, Face::West),
            (5, Face::East),
        ] {
            let b = built(&d(n), 0);
            let f = boxes(&b)[0].2;
            assert_eq!(image(f, front), "textures/blocks/front_h", "{n}");
            assert_eq!(image(f, Face::Up), "textures/blocks/top");
            assert_eq!(image(f, Face::Down), "textures/blocks/top");
            let sides = Face::ALL
                .into_iter()
                .filter(|x| image(f, *x) == "textures/blocks/side")
                .count();
            assert_eq!(sides, 3);
        }
        let b = built(&d(1), 0);
        let f = boxes(&b)[0].2;
        assert_eq!(image(f, Face::Up), "textures/blocks/front_v");
        let tops = Face::ALL
            .into_iter()
            .filter(|x| image(f, *x) == "textures/blocks/top")
            .count();
        assert_eq!(tops, 5);
        let b = built(&d(0), 0);
        assert_eq!(image(boxes(&b)[0].2, Face::Down), "textures/blocks/front_v");
    }

    #[test]
    fn crafter_orientation_and_variants() {
        let c = |o: &str, crafting: bool, triggered: bool| {
            state(
                "crafter",
                vec![
                    ("orientation", st(o)),
                    ("crafting", PropValue::Bool(crafting)),
                    ("triggered_bit", PropValue::Bool(triggered)),
                ],
            )
        };
        let b = built(&c("north_up", false, false), 0);
        let f = boxes(&b)[0].2;
        assert_eq!(image(f, Face::North), "textures/blocks/c_north");
        assert_eq!(image(f, Face::Up), "textures/blocks/c_top");
        assert_eq!(image(f, Face::South), "textures/blocks/c_south");
        // Front east, top towards the north: the old north goes east, the old up goes north.
        let b = built(&c("east_north", false, false), 0);
        let f = boxes(&b)[0].2;
        assert_eq!(image(f, Face::East), "textures/blocks/c_north");
        assert_eq!(image(f, Face::North), "textures/blocks/c_top");
        assert_eq!(image(f, Face::South), "textures/blocks/c_bottom");
        assert_eq!(image(f, Face::West), "textures/blocks/c_south");
        let b = built(&c("up_east", false, false), 0);
        let f = boxes(&b)[0].2;
        assert_eq!(image(f, Face::Up), "textures/blocks/c_north");
        assert_eq!(image(f, Face::East), "textures/blocks/c_top");
        // Variants: crafting is index 2, triggered 1.
        let f = boxes(&built(&c("north_up", true, false), 0))[0].2.clone();
        assert_eq!(image(&f, Face::Up), "textures/blocks/c_top_c");
        let f = boxes(&built(&c("north_up", false, true), 0))[0].2.clone();
        assert_eq!(image(&f, Face::Up), "textures/blocks/c_top_t");
        // Front and top on one axis are not an orientation.
        assert!(built(&c("up_down", false, false), 0).error);
        assert!(built(&c("sideways", false, false), 0).error);
    }

    fn repeater(name: &str, direction: &str, delay: i32) -> Built {
        built(
            &state(
                name,
                vec![
                    ("minecraft:cardinal_direction", st(direction)),
                    ("repeater_delay", PropValue::Int(delay)),
                ],
            ),
            0,
        )
    }

    fn comparator(name: &str, direction: &str, lit: bool, subtract: bool) -> Built {
        built(
            &state(
                name,
                vec![
                    ("minecraft:cardinal_direction", st(direction)),
                    ("output_lit_bit", PropValue::Bool(lit)),
                    ("output_subtract_bit", PropValue::Bool(subtract)),
                ],
            ),
            0,
        )
    }

    #[test]
    fn repeater_delay_moves_the_back_torch() {
        for delay in 0..4 {
            let b = repeater("unpowered_repeater", "south", delay);
            assert_eq!(b.family, Family::RedstoneGate);
            assert!(!b.error && !b.model.fallback);
            let parts = boxes(&b);
            assert_eq!(parts.len(), 3);
            assert_eq!((parts[0].0, parts[0].1), ([0.0; 3], [16.0, 2.0, 16.0]));
            // The fixed torch at the output end, the moving one 2 px further per step.
            assert_eq!((parts[1].0, parts[1].1), ([7.0, 2.0, 2.0], [9.0, 7.0, 4.0]));
            let z = 6.0 + 2.0 * delay as f32;
            assert_eq!(
                (parts[2].0, parts[2].1),
                ([7.0, 2.0, z], [9.0, 7.0, z + 2.0])
            );
        }
        assert_eq!(
            boxes(&repeater("unpowered_repeater", "south", 3))[2].0[2],
            12.0
        );
    }

    #[test]
    fn repeater_images_follow_power() {
        for (name, top, torch) in [
            ("unpowered_repeater", "rp_off", TORCH_OFF),
            ("powered_repeater", "rp_on", TORCH_ON),
        ] {
            let b = repeater(name, "south", 1);
            let parts = boxes(&b);
            assert_eq!(
                image(parts[0].2, Face::Up),
                format!("textures/blocks/{top}")
            );
            assert_eq!(image(parts[0].2, Face::North), "textures/blocks/rp_floor");
            assert_eq!(image(parts[0].2, Face::Down), "textures/blocks/rp_floor");
            for p in &parts[1..] {
                assert_eq!(image(p.2, Face::North), torch);
                assert_eq!(image(p.2, Face::Up), torch);
                assert_eq!(
                    p.2[Face::North.index()].as_ref().unwrap().uv,
                    [7.0, 6.0, 9.0, 11.0]
                );
                assert_eq!(
                    p.2[Face::Up.index()].as_ref().unwrap().uv,
                    [7.0, 6.0, 9.0, 8.0]
                );
            }
            assert_eq!(b.model.parts[1].material, Material::plain(Opacity::Cutout));
            assert_eq!(b.model.parts[0].material, Material::plain(Opacity::Opaque));
        }
        // The top image's top is at the output end: named south needs no turn, named west turns it.
        let north = boxes(&repeater("powered_repeater", "south", 0))[0].2[Face::Up.index()]
            .clone()
            .unwrap();
        assert_eq!(north.rotation, 0);
        let east = repeater("powered_repeater", "west", 0);
        let up = boxes(&east)[0].2[Face::Up.index()].clone().unwrap();
        assert_eq!(up.rotation, 90);
        // The output end is opposite the named side: the fixed torch is on the east side.
        assert_eq!(boxes(&east)[1].0, [12.0, 2.0, 7.0]);
        assert_eq!(
            boxes(&repeater("powered_repeater", "north", 0))[1].0,
            [7.0, 2.0, 12.0]
        );
        assert_eq!(
            boxes(&repeater("powered_repeater", "east", 0))[1].0,
            [2.0, 2.0, 7.0]
        );
    }

    #[test]
    fn comparator_torches_light_by_state() {
        let b = comparator("unpowered_comparator", "south", false, false);
        assert_eq!(b.family, Family::RedstoneGate);
        let parts = boxes(&b);
        assert_eq!(parts.len(), 4);
        assert_eq!(
            (parts[1].0, parts[1].1),
            ([4.0, 2.0, 11.0], [6.0, 7.0, 13.0])
        );
        assert_eq!(
            (parts[2].0, parts[2].1),
            ([10.0, 2.0, 11.0], [12.0, 7.0, 13.0])
        );
        // The front torch is shorter.
        assert_eq!((parts[3].0, parts[3].1), ([7.0, 2.0, 2.0], [9.0, 5.0, 4.0]));
        let torch = |b: &Built| -> Vec<String> {
            boxes(b)[1..]
                .iter()
                .map(|p| image(p.2, Face::North))
                .collect()
        };
        let top = |b: &Built| image(boxes(b)[0].2, Face::Up);
        let off = |s: &str| format!("textures/blocks/{s}");
        assert_eq!(torch(&b), vec![TORCH_OFF; 3]);
        assert_eq!(top(&b), off("cmp_off"));
        // Lit by the bit or by the block name: the back torches and the image; the front torch
        // follows the subtract bit.
        for b in [
            comparator("unpowered_comparator", "south", true, false),
            comparator("powered_comparator", "south", false, false),
        ] {
            assert_eq!(torch(&b), vec![TORCH_ON, TORCH_ON, TORCH_OFF]);
            assert_eq!(top(&b), off("cmp_on"));
        }
        let b = comparator("unpowered_comparator", "south", false, true);
        assert_eq!(torch(&b), vec![TORCH_OFF, TORCH_OFF, TORCH_ON]);
        assert_eq!(top(&b), off("cmp_off"));
        // Named west (input side), the output end (front torch) is on the east side.
        let e = comparator("unpowered_comparator", "west", false, false);
        assert_eq!(boxes(&e)[3].0, [12.0, 2.0, 7.0]);
    }

    #[test]
    fn comparator_north_has_its_front_torch_at_the_south_end() {
        // The name gives the input side; the output end is opposite.
        let b = comparator("unpowered_comparator", "north", false, false);
        let parts = boxes(&b);
        assert_eq!(parts[3].0, [7.0, 2.0, 12.0]);
        assert_eq!(parts[1].0[2], 3.0);
        assert_eq!(parts[2].0[2], 3.0);
    }

    #[test]
    fn gates_use_fixed_top_images_without_variants() {
        let one = |name: &str| {
            let e = entry([&["a"], &["b"], &["b"], &["b"], &["b"], &["b"]]);
            let state = state(name, vec![]);
            build_with(&|_| Ok(e.clone()), &state)
        };
        let img = |name: &str| image(boxes(&one(name))[0].2, Face::Up);
        assert_eq!(img("powered_repeater"), "textures/blocks/repeater_on");
        assert_eq!(img("unpowered_repeater"), "textures/blocks/repeater_off");
        assert_eq!(img("powered_comparator"), "textures/blocks/comparator_on");
        assert_eq!(
            img("unpowered_comparator"),
            "textures/blocks/comparator_off"
        );
        let b = build_with(
            &|_| Err(TextureError::NoTextures),
            &state("powered_repeater", vec![]),
        );
        assert!(b.model.fallback && b.error);
    }

    #[test]
    fn hopper_spout_follows_the_facing() {
        let h = |facing: i32| {
            state(
                "hopper",
                vec![
                    ("facing_direction", PropValue::Int(facing)),
                    ("toggle_bit", PropValue::Bool(false)),
                ],
            )
        };
        let spout = |facing: i32| {
            let b = built(&h(facing), 0);
            assert_eq!(b.family, Family::Hopper);
            let parts = boxes(&b);
            assert_eq!(parts.len(), 7);
            (parts[6].0, parts[6].1)
        };
        assert_eq!(spout(0), ([6.0, 0.0, 6.0], [10.0, 4.0, 10.0]));
        assert_eq!(spout(2), ([6.0, 4.0, 0.0], [10.0, 8.0, 4.0]));
        assert_eq!(spout(3), ([6.0, 4.0, 12.0], [10.0, 8.0, 16.0]));
        assert_eq!(spout(4), ([0.0, 4.0, 6.0], [4.0, 8.0, 10.0]));
        assert_eq!(spout(5), ([12.0, 4.0, 6.0], [16.0, 8.0, 10.0]));
        let b = built(&h(0), 0);
        let parts = boxes(&b);
        // Floor, then the wall tops show the top image and the inner faces the inside image.
        assert_eq!(image(parts[0].2, Face::Up), "textures/blocks/h_inside");
        assert_eq!(image(parts[1].2, Face::Up), "textures/blocks/h_top");
        assert_eq!(image(parts[1].2, Face::South), "textures/blocks/h_inside");
        assert_eq!(image(parts[1].2, Face::North), "textures/blocks/h_out");
    }

    #[test]
    fn turning_keeps_image_orientation() {
        // A box with one face at the top of the image: turn up to east and the face on East
        // must have its image top where up went (towards west, +y goes to +x... checked by
        // the rotation of the faces around).
        let turn = frame_turn((Face::Up, Face::North), (Face::East, Face::Up)).unwrap();
        assert_eq!(turn_vector(&turn, axis(Face::Up)), axis(Face::East));
        assert_eq!(turn_vector(&turn, axis(Face::North)), axis(Face::Up));
        // The turn is a proper rotation: three turns of the same kind are not needed, but the
        // determinant is 1 and the matrix is orthonormal.
        for row in turn {
            assert_eq!(dot(row, row), 1);
        }
        assert_eq!(cross_product(turn[0], turn[1]), turn[2], "right-handed");
        assert!(frame_turn((Face::Up, Face::Up), (Face::East, Face::Up)).is_none());
    }
}

#[cfg(test)]
mod entity_tests {
    use super::signs::sign_image;
    use super::*;

    fn state(name: &str, props: Vec<(&str, PropValue)>) -> BlockState {
        BlockState::new(
            format!("minecraft:{name}"),
            props.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        )
    }

    /// Builds a state of a family that needs no block texture lookup.
    fn built(state: &BlockState) -> Built {
        let b = build_with(&|_| Err(TextureError::UnknownName), state);
        assert!(!b.model.fallback && !b.error, "{}", state.name);
        b
    }

    type BoxPart<'a> = ([f32; 3], [f32; 3], &'a [Option<ModelFace>; 6]);

    fn boxes(b: &Built) -> Vec<BoxPart<'_>> {
        b.model
            .parts
            .iter()
            .map(|p| match &p.shape {
                Shape::Box { min, max, faces } => (*min, *max, faces),
                Shape::Quad { .. } | Shape::Liquid { .. } => panic!("quad"),
            })
            .collect()
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
    }

    #[test]
    fn families_of_beds_chests_and_signs() {
        assert_eq!(rule_family("bed"), Some(Family::Bed));
        for n in [
            "chest",
            "trapped_chest",
            "ender_chest",
            "copper_chest",
            "waxed_oxidized_copper_chest",
        ] {
            assert_eq!(rule_family(n), Some(Family::Chest), "{n}");
        }
        assert_eq!(rule_family("standing_banner"), Some(Family::SignBanner));
        assert_eq!(Family::from_name("bed"), Some(Family::Bed));
    }

    #[test]
    fn box_unwrap_regions() {
        // The chest body: 14 x 10 x 14 at (0, 19).
        let u = box_unwrap(0.0, 19.0, 14.0, 10.0, 14.0);
        assert_eq!(u.top, [14.0, 19.0, 28.0, 33.0]);
        assert_eq!(u.bottom, [28.0, 19.0, 42.0, 33.0]);
        assert_eq!(u.left, [0.0, 33.0, 14.0, 43.0]);
        assert_eq!(u.front, [14.0, 33.0, 28.0, 43.0]);
        assert_eq!(u.right, [28.0, 33.0, 42.0, 43.0]);
        assert_eq!(u.back, [42.0, 33.0, 56.0, 43.0]);
        // The region of a face in a 64 x 32 image is scaled to 16 texels by size.
        let f = entity_face("x", (64.0, 32.0), [2.0, 2.0, 26.0, 14.0], 0);
        assert_eq!(f.uv, [0.5, 1.0, 6.5, 7.0]);
    }

    #[test]
    fn bed_halves_stand_on_their_outer_corners() {
        // direction 0 south, 1 west, 2 north, 3 east: the side the head lies on.
        let heads = [Face::South, Face::West, Face::North, Face::East];
        for (direction, head_side) in heads.into_iter().enumerate() {
            for head in [false, true] {
                let s = state(
                    "bed",
                    vec![
                        ("direction", PropValue::Int(direction as i32)),
                        ("head_piece_bit", PropValue::Bool(head)),
                        ("occupied_bit", PropValue::Bool(false)),
                    ],
                );
                let b = built(&s);
                assert_eq!(b.family, Family::Bed);
                let parts = boxes(&b);
                assert_eq!(parts.len(), 3);
                // The mattress fills the cell from y 3 to 9.
                assert_eq!(parts[0].0, [0.0, 3.0, 0.0]);
                assert_eq!(parts[0].1, [16.0, 9.0, 16.0]);
                // The outer side: the head's own side for a head, the opposite for a foot.
                let outer = if head { head_side } else { opposite(head_side) };
                let faces = parts[0].2;
                // The end cap is on the outer side only.
                assert!(faces[outer.index()].is_some());
                assert!(faces[opposite(outer).index()].is_none());
                let cap = faces[outer.index()].as_ref().unwrap();
                let want = if head {
                    [1.5, 0.0, 5.5, 1.5]
                } else {
                    [5.5, 0.0, 9.5, 1.5]
                };
                assert_eq!(cap.uv, want);
                // The legs lie against the outer side at both corners.
                let (dx, _, dz) = face_offset(outer);
                for leg in &parts[1..] {
                    assert_eq!((leg.1[1] - leg.0[1], leg.0[1]), (3.0, 0.0));
                    assert_eq!(
                        (leg.1[0] - leg.0[0], leg.1[2] - leg.0[2]),
                        (3.0, 3.0),
                        "{direction} {head}"
                    );
                    let on = |axis: usize, d: i32| match d {
                        1 => leg.1[axis] == 16.0,
                        -1 => leg.0[axis] == 0.0,
                        _ => true,
                    };
                    assert!(on(0, dx) && on(2, dz), "{direction} {head} {leg:?}");
                }
                // Along the bed the two legs differ in the other coordinate.
                let across = if dx == 0 { 0 } else { 2 };
                let mut at: Vec<f32> = parts[1..].iter().map(|l| l.0[across]).collect();
                at.sort_by(f32::total_cmp);
                assert_eq!(at, [0.0, 13.0]);
            }
        }
        // The two halves of one bed show consecutive halves of the top image.
        let up = |head: bool| {
            let s = state(
                "bed",
                vec![
                    ("direction", PropValue::Int(0)),
                    ("head_piece_bit", PropValue::Bool(head)),
                ],
            );
            let b = built(&s);
            let parts = boxes(&b);
            parts[0].2[Face::Up.index()].clone().unwrap()
        };
        let (h, f) = (up(true), up(false));
        assert_eq!(h.uv[3], f.uv[1]);
        assert_eq!((h.uv[1], f.uv[3]), (1.5, 9.5));
        // Head toward the south: the image top (the pillow) points south, so the image is
        // turned half a turn on the Up face.
        assert_eq!(h.rotation, 180);
    }

    #[test]
    fn chest_latch_is_on_the_named_side() {
        let latch = |dir: &str| {
            let s = state(
                "chest",
                vec![("minecraft:cardinal_direction", PropValue::Str(dir.into()))],
            );
            let b = built(&s);
            assert_eq!(b.family, Family::Chest);
            let parts = boxes(&b);
            assert_eq!(parts.len(), 3);
            (parts[2].0, parts[2].1)
        };
        assert_eq!(latch("south"), ([7.0, 7.0, 15.0], [9.0, 11.0, 16.0]));
        assert_eq!(latch("north"), ([7.0, 7.0, 0.0], [9.0, 11.0, 1.0]));
        assert_eq!(latch("east"), ([15.0, 7.0, 7.0], [16.0, 11.0, 9.0]));
        assert_eq!(latch("west"), ([0.0, 7.0, 7.0], [1.0, 11.0, 9.0]));
        // The body and the lid.
        let s = state(
            "ender_chest",
            vec![(
                "minecraft:cardinal_direction",
                PropValue::Str("south".into()),
            )],
        );
        let b = built(&s);
        let parts = boxes(&b);
        assert_eq!(parts[0].0, [1.0, 0.0, 1.0]);
        assert_eq!(parts[1].1, [15.0, 14.0, 15.0]);
        assert_eq!(
            parts[1].2[Face::South.index()].as_ref().unwrap().image,
            "textures/entity/chest/ender"
        );
        // The lid front is the (14, 14) region: 14 x 5 texels of the 64 x 64 image.
        assert_eq!(
            parts[1].2[Face::South.index()].as_ref().unwrap().uv,
            [3.5, 3.5, 7.0, 4.75]
        );
        // A chest turned north shows the same image on the north face.
        let s = state(
            "chest",
            vec![(
                "minecraft:cardinal_direction",
                PropValue::Str("north".into()),
            )],
        );
        let b = built(&s);
        let n = boxes(&b)[1].2[Face::North.index()].clone().unwrap();
        assert_eq!(n.uv, [3.5, 3.5, 7.0, 4.75]);
    }

    fn standing(direction: i32) -> Built {
        let s = state(
            "standing_sign",
            vec![("ground_sign_direction", PropValue::Int(direction))],
        );
        let b = build_with(&|_| Err(TextureError::UnknownName), &s);
        assert!(!b.model.fallback && !b.error);
        assert_eq!(b.family, Family::SignBanner);
        b
    }

    #[test]
    fn standing_sign_rotations() {
        let h = SIGN_THICK / 2.0;
        // 0: board along x, front south.
        let b = standing(0);
        let parts = boxes(&b);
        assert!(close(parts[0].0, [0.0, 8.0, 8.0 - h]));
        assert!(close(parts[0].1, [16.0, 16.0, 8.0 + h]));
        assert!(close(parts[1].0, [8.0 - h, 0.0, 8.0 - h]));
        assert!(close(parts[1].1, [8.0 + h, 8.0, 8.0 + h]));
        // 4: a quarter turn, the board lies along z.
        let b = standing(4);
        let parts = boxes(&b);
        assert!(close(parts[0].0, [8.0 - h, 8.0, 0.0]));
        assert!(close(parts[0].1, [8.0 + h, 16.0, 16.0]));
        // The front image is now on the west face.
        let front = parts[0].2[Face::West.index()].as_ref().unwrap();
        assert!(front.uv[0] > 0.0);
        // 2: an eighth of a turn, the board is diagonal and every corner stays in the cell.
        let b = standing(2);
        let mut far = 0.0f32;
        for part in &b.model.parts {
            let Shape::Quad { corners, .. } = &part.shape else {
                panic!("box");
            };
            for c in corners {
                assert!(c.iter().all(|v| (0.0..=16.0).contains(v)), "{c:?}");
                far = far.max((c[0] - 8.0).abs());
            }
        }
        // The board's ends are 8 * cos 45 + (2/3) * sin 45 from the centre.
        assert!((far - 6.128).abs() < 0.01, "{far}");
        assert_eq!(b.model.parts.len(), 11);
        // Rotations 0 to 15 never leave the cell.
        for d in 0..16 {
            for part in &standing(d).model.parts {
                let corners = match &part.shape {
                    Shape::Quad { corners, .. } => corners.to_vec(),
                    Shape::Box { min, max, .. } => vec![*min, *max],
                    Shape::Liquid { .. } => Vec::new(),
                };
                for c in corners {
                    assert!(c.iter().all(|v| (-1e-3..=16.001).contains(v)), "{d} {c:?}");
                }
            }
        }
    }

    #[test]
    fn wall_sign_stands_against_the_wall() {
        // facing_direction names the side the sign looks at (2 north, 3 south, 4 west, 5 east);
        // `attach` shows the wall solid on the opposite side.
        let board = |facing: i32, name: &str| {
            let s = state(name, vec![("facing_direction", PropValue::Int(facing))]);
            let b = built(&s);
            let parts = boxes(&b);
            assert_eq!(parts.len(), 1);
            let front = Face::ALL
                .into_iter()
                .find(|f| {
                    parts[0].2[f.index()]
                        .as_ref()
                        .is_some_and(|x| x.uv == [0.5, 1.0, 6.5, 7.0])
                })
                .unwrap();
            (parts[0].0, parts[0].1, front)
        };
        let t = SIGN_THICK;
        let (min, max, front) = board(3, "wall_sign");
        assert!(close(min, [0.0, 4.0, 0.0]) && close(max, [16.0, 12.0, t]));
        assert_eq!(front, Face::South);
        let (min, max, front) = board(2, "cherry_wall_sign");
        assert!(close(min, [0.0, 4.0, 16.0 - t]) && close(max, [16.0, 12.0, 16.0]));
        assert_eq!(front, Face::North);
        let (min, max, front) = board(4, "darkoak_wall_sign");
        assert!(close(min, [16.0 - t, 4.0, 0.0]) && close(max, [16.0, 12.0, 16.0]));
        assert_eq!(front, Face::West);
        let (min, max, front) = board(5, "bamboo_wall_sign");
        assert!(close(min, [0.0, 4.0, 0.0]) && close(max, [t, 12.0, 16.0]));
        assert_eq!(front, Face::East);
    }

    #[test]
    fn sign_images_by_wood() {
        let key = |name: &str| {
            let (kind, wood) = sign_kind(name)?;
            sign_image(kind, wood)
        };
        assert_eq!(
            key("standing_sign").as_deref(),
            Some("textures/entity/sign")
        );
        assert_eq!(
            key("darkoak_standing_sign").as_deref(),
            Some("textures/entity/sign_darkoak")
        );
        assert_eq!(
            key("pale_oak_wall_sign").as_deref(),
            Some("textures/entity/pale_oak_sign")
        );
        assert_eq!(
            key("dark_oak_hanging_sign").as_deref(),
            Some("textures/entity/dark_oak_hanging_sign")
        );
        assert_eq!(
            key("oak_hanging_sign").as_deref(),
            Some("textures/entity/oak_hanging_sign")
        );
        assert_eq!(key("banner"), None);
    }

    #[test]
    fn hanging_sign_has_a_board_a_bar_and_two_chains() {
        let s = state(
            "cherry_hanging_sign",
            vec![
                ("attached_bit", PropValue::Bool(false)),
                ("facing_direction", PropValue::Int(4)),
                ("ground_sign_direction", PropValue::Int(0)),
                ("hanging", PropValue::Bool(false)),
            ],
        );
        let b = built(&s);
        let quads = b
            .model
            .parts
            .iter()
            .filter(|p| matches!(p.shape, Shape::Quad { .. }))
            .count();
        // Facing west is a quarter turn: the board lies along z, and all parts are boxes or
        // quads inside the cell.
        assert_eq!(quads, 4);
        let board = b
            .model
            .parts
            .iter()
            .find_map(|p| match &p.shape {
                Shape::Box { min, max, .. } => Some((*min, *max)),
                _ => None,
            })
            .unwrap();
        assert_eq!(board, ([7.0, 0.0, 1.0], [9.0, 10.0, 15.0]));
        for part in &b.model.parts {
            assert_eq!(part.material.opacity, Opacity::Cutout);
            if let Shape::Quad { corners, .. } = &part.shape {
                assert!(corners.iter().all(|c| c[1] == 10.0 || c[1] == 16.0));
            }
        }
    }
}

/// What the unit tests of the model groups share.
#[cfg(test)]
mod test_support {
    use blocks::{BlockTextures, Face, FaceTexture, Part, Shape, TextureVariant};
    use world::{BlockState, PropValue};

    use crate::blockdata::{FaceForm, Resolution, ResolvedBlock, TextureError};

    /// Textures for any block name: the image of each face is named after the block and the face.
    pub(super) fn resolve(name: &str) -> Result<ResolvedBlock, TextureError> {
        let faces = Face::ALL.map(|face| FaceTexture {
            terrain_key: name.to_string(),
            variants: vec![TextureVariant {
                image: format!("{name}_{}", face.name()),
                overlay: None,
                tint: None,
            }],
            isotropic: false,
        });
        Ok(ResolvedBlock {
            resolution: Resolution::Exact,
            form: FaceForm::Six,
            textures: BlockTextures { faces },
        })
    }

    pub(super) fn state(name: &str, properties: &[(&str, PropValue)]) -> BlockState {
        BlockState {
            name: name.to_string(),
            properties: properties
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        }
    }

    /// Like [`resolve`], with `n` images per face, numbered from 0.
    pub(super) fn resolve_variants(name: &str, n: usize) -> Result<ResolvedBlock, TextureError> {
        let mut entry = resolve(name)?;
        for face in &mut entry.textures.faces {
            let first = face.variants[0].clone();
            face.variants = (0..n)
                .map(|i| TextureVariant {
                    image: format!("{}_{i}", first.image),
                    ..first.clone()
                })
                .collect();
        }
        Ok(entry)
    }

    /// The image of the face `side` of a box part, or of a quad part.
    pub(super) fn image_of(part: &Part, side: Face) -> &str {
        match &part.shape {
            Shape::Box { faces, .. } | Shape::Liquid { faces, .. } => {
                &faces[side.index()].as_ref().unwrap().image
            }
            Shape::Quad { face, .. } => &face.image,
        }
    }

    /// The lowest and highest corner of a part.
    pub(super) fn bounds(part: &Part) -> ([f32; 3], [f32; 3]) {
        match &part.shape {
            Shape::Box { min, max, .. } => (*min, *max),
            Shape::Quad { corners, .. } => (
                std::array::from_fn(|i| corners.iter().map(|c| c[i]).fold(f32::MAX, f32::min)),
                std::array::from_fn(|i| corners.iter().map(|c| c[i]).fold(f32::MIN, f32::max)),
            ),
            Shape::Liquid { .. } => ([0.0; 3], [16.0; 3]),
        }
    }
}
