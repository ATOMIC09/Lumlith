//! Families and models of Bedrock block states: which shape family a block name belongs to, and
//! the model of a state in the families that are built so far (cubes, leaves, liquids, snow
//! layers, carpets, paths and farmland).
//!
//! Every other family gets the fallback model until its shapes are written.
//!
//! Texture orientation follows the convention written on `blocks::ModelFace`: the image top is
//! towards +y on the four side faces; on Up and Down its vertical direction runs along z (top
//! towards North). Rotations are clockwise as seen from outside the block. These are our own
//! rules, checked on the model sheet (`chunkray models`).

use std::collections::{BTreeMap, HashMap};

use blocks::sheet::{Texture, View, draw_model};
use blocks::{
    Face, Family, Material, Medium, Model, ModelFace, ModelId, Opacity, Part, Registry,
    TextureVariant, Tint,
};
use world::{BlockState, PropValue};

use crate::blockdata::{ResolvedBlock, TextureError, block_entry};
use crate::census::{Census, PairCount, state_text};
use crate::packs::PackStack;
use crate::packs::RgbaImage;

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
    "small_dripleaf_block",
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
    "amethyst_cluster",
    "mangrove_propagule",
    "spore_blossom",
    "cactus_flower",
    "bamboo_sapling",
    "web",
    "fire",
    "soul_fire",
    "chain",
    "iron_chain",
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
    "chest",
    "ender_chest",
    "bed",
    "skull",
    "skeleton_skull",
    "wither_skeleton_skull",
    "dragon_head",
    "decorated_pot",
    "frame",
    "glow_frame",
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
    "hopper",
    "cauldron",
    "brewing_stand",
    "lectern",
    "bell",
    "campfire",
    "soul_campfire",
    "anvil",
    "chipped_anvil",
    "damaged_anvil",
    "grindstone",
    "composter",
    "end_portal_frame",
    "end_portal",
    "end_gateway",
    "portal",
    "stonecutter_block",
    "enchanting_table",
    "cake",
    "daylight_detector",
    "daylight_detector_inverted",
    "unpowered_repeater",
    "powered_repeater",
    "unpowered_comparator",
    "powered_comparator",
    "piston_arm_collision",
    "sticky_piston_arm_collision",
    "lightning_rod",
    "heavy_core",
    "dragon_egg",
    "beacon",
    "vault",
    "trial_spawner",
    "mob_spawner",
    "big_dripleaf",
    "sculk_sensor",
    "calibrated_sculk_sensor",
    "sculk_shrieker",
    "farmland",
    "grass_path",
    "chorus_plant",
    "chorus_flower",
    "conduit",
    "undyed_shulker_box",
    "observer",
    "dispenser",
    "dropper",
    "piston",
    "sticky_piston",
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
        || ends("_chain")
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
    } else if one_of(SPECIALS)
        || ends("candle")
        || ends("_shelf")
        || (ends("_lantern") && n != "sea_lantern")
        || ends("lightning_rod")
        || ends("_chest")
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
    /// The model (the fallback when the family is not built yet or the textures failed).
    pub model: Model,
    /// True when a state of a built family fell back because its textures failed to resolve.
    pub error: bool,
}

/// The family and model of a state.
pub fn build_model(stack: &PackStack, state: &BlockState) -> (Family, Model) {
    let built = build_with(&|name| block_entry(stack, name), state);
    (built.family, built.model)
}

/// Like [`build_model`] over any texture lookup, with the error flag.
pub fn build_with(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    state: &BlockState,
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
            shaped(family, shaped_model(resolve, name, family, state))
        }
        Family::Special if matches!(name, "farmland" | "grass_path") => {
            shaped(family, shaped_model(resolve, name, family, state))
        }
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

/// For each face of the model: the face of the entry whose texture goes there, and the
/// clockwise rotation in degrees.
fn orientation(state: &BlockState) -> [(Face, u16); 6] {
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
    if turns > 0 {
        for (i, face) in TURN.into_iter().enumerate() {
            map[TURN[(i + turns) % 4].index()] = (face, 0);
        }
        // Up and Down turn by the same angle. Down is seen from below, so its image turns the
        // other way round.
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

fn cube_opacity(name: &str) -> Opacity {
    if name == "glass"
        || name.ends_with("stained_glass")
        || matches!(name, "tinted_glass" | "ice" | "slime" | "honey_block")
    {
        Opacity::Blend
    } else if name == "mangrove_roots" {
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
        orientation(state)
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
    Some(Model::cube(faces, Material::plain(opacity)))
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
) -> Option<Model> {
    let opaque = Material::plain(Opacity::Opaque);
    let own_culls = Face::ALL.map(Some);
    match family {
        Family::Liquid => {
            // A bubble column is drawn as still water: its own textures are bubble animations.
            let bubbles = name == "bubble_column";
            let name = if bubbles { "water" } else { name };
            let depth = if bubbles {
                0
            } else {
                int_property(state, "liquid_depth", 0).clamp(0, 15)
            };
            let height = liquid_height(depth);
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
                    },
                    Tint::None,
                )
            } else {
                (
                    Material {
                        opacity: Opacity::Blend,
                        emission: 0.0,
                        medium: Medium::Water,
                    },
                    Tint::Water,
                )
            };
            let entry = resolve(name).ok()?;
            low_box(name, &entry, height, culls, material, 0, Some(tint))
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
        parts: vec![Part {
            min: [0.0; 3],
            max: [16.0, height, 16.0],
            faces: faces.try_into().ok()?,
            material,
        }],
        fallback: false,
    })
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
    let mut registry = Registry::new();
    let rows = census
        .states
        .iter()
        .map(|s| {
            let mut error = false;
            let model = registry.model(&s.state, |state| {
                let built = build_with(resolve, state);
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
    let mut registry = Registry::new();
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
    let (rows, registry) = coverage_models(&|name| block_entry(stack, name), census);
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
            for face in part.faces.iter().flatten() {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blockdata::{FaceForm, Resolution};
    use crate::census::PairCount;
    use crate::census::StateCount;
    use blocks::{BlockTextures, FaceTexture, Rgb};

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

    /// The image names (without the folder) and rotations of the six faces of a cube.
    fn shown(built: &Built) -> Vec<(String, u16)> {
        assert_eq!(built.model.parts.len(), 1);
        built.model.parts[0]
            .faces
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
            ("iron_chain", Family::CrossPlant),
            ("copper_chain", Family::CrossPlant),
            ("vine", Family::FlatCover),
            ("ladder", Family::FlatCover),
            ("tube_coral_wall_fan", Family::WallFan),
            ("standing_sign", Family::SignBanner),
            ("wall_banner", Family::SignBanner),
            ("stone_button", Family::ButtonPlateLever),
            ("heavy_weighted_pressure_plate", Family::ButtonPlateLever),
            ("lever", Family::ButtonPlateLever),
            ("tripwire_hook", Family::ButtonPlateLever),
            ("chest", Family::Special),
            ("trapped_chest", Family::Special),
            ("white_candle", Family::Special),
            ("copper_lantern", Family::Special),
            ("red_shulker_box", Family::Special),
            ("zombie_head", Family::Special),
            ("oak_shelf", Family::Special),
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
    fn air_and_unbuilt_families() {
        let b = build_with(&|_| panic!("no lookup"), &st("air", vec![]));
        assert_eq!(b.family, Family::Air);
        assert!(b.model.parts.is_empty());
        assert!(!b.model.fallback);
        let b = build(&st("oak_slab", vec![]), entry(IMAGES));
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
            let f = part.faces[face.index()].as_ref().unwrap();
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
            for f in part.faces.iter().flatten() {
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
        let faces = &grass.model.parts[0].faces;
        let face = |f: Face| faces[f.index()].as_ref().unwrap();
        assert_eq!(face(Face::Up).tint, Tint::Grass);
        assert_eq!(face(Face::North).tint, Tint::Grass);
        assert_eq!(face(Face::North).overlay, Some(Rgb([4, 5, 6])));
        assert_eq!(face(Face::East).tint, Tint::Fixed(Rgb([7, 8, 9])));
        assert_eq!(face(Face::South).tint, Tint::None);
        assert_eq!(face(Face::Down).tint, Tint::None);

        // Another block: the up face is only tinted by its own fixed colour.
        let other = build(&st("stone", vec![]), e);
        let up = other.model.parts[0].faces[Face::Up.index()]
            .as_ref()
            .unwrap();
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
                count("oak_slab", 10, 1),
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
             minecraft:oak_slab\t11\tslab\tfallback\n\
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
        p.faces[face.index()].as_ref().unwrap()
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
            assert_eq!(p.min, [0.0; 3]);
            assert_eq!(p.max[0], 16.0);
            assert_eq!(p.max[2], 16.0);
            p.max[1]
        };
        assert!(near(height(0), 128.0 / 9.0));
        assert!(near(height(3), 80.0 / 9.0));
        assert!(near(height(7), 16.0 / 9.0));
        assert_eq!(height(8), 16.0);
        assert_eq!(height(15), 16.0);
        // No property: a source.
        let b = build(&st("water", vec![]), entry(IMAGES));
        assert!(near(part(&b).max[1], 128.0 / 9.0));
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
        let h = p.max[1];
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
            assert!(p.faces.iter().flatten().all(|f| f.tint == Tint::Water));
        }
        for name in ["lava", "flowing_lava"] {
            let b = build(&st(name, vec![]), entry(IMAGES));
            let p = part(&b);
            assert_eq!(p.material.opacity, Opacity::Opaque, "{name}");
            assert_eq!(p.material.medium, Medium::Lava, "{name}");
            assert_eq!(p.material.emission, 0.0);
            assert!(p.faces.iter().flatten().all(|f| f.tint == Tint::None));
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
        assert_eq!(p.max, [16.0, 2.0, 16.0]);
        assert_eq!(p.material.opacity, Opacity::Opaque);
        assert_eq!(face_of(p, Face::Up).cull, None);
        assert_eq!(face_of(p, Face::Down).cull, Some(Face::Down));
        assert_eq!(face_of(p, Face::North).cull, Some(Face::North));
        assert_eq!(face_of(p, Face::North).uv, [0.0, 14.0, 16.0, 16.0]);
        let full = snow(7);
        let p = part(&full);
        assert_eq!(p.max, [16.0, 16.0, 16.0]);
        assert_eq!(face_of(p, Face::Up).cull, Some(Face::Up));
        assert_eq!(part(&snow(3)).max[1], 8.0);
    }

    #[test]
    fn carpets() {
        for name in ["white_carpet", "moss_carpet", "pale_moss_carpet"] {
            let b = build(&st(name, vec![]), entry(IMAGES));
            assert_eq!(b.family, Family::Carpet, "{name}");
            let p = part(&b);
            assert_eq!(p.max, [16.0, 1.0, 16.0], "{name}");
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
        assert_eq!(p.max, [16.0, 15.0, 16.0]);
        assert_eq!(face_of(p, Face::Up).cull, None);
        assert_eq!(face_of(p, Face::West).cull, Some(Face::West));
        assert_eq!(face_of(p, Face::Down).cull, Some(Face::Down));
        assert_eq!(face_of(p, Face::South).uv, [0.0, 1.0, 16.0, 16.0]);

        let b = build(&st("grass_path", vec![]), entry(IMAGES));
        assert_eq!(b.family, Family::Special);
        assert_eq!(part(&b).max, [16.0, 15.0, 16.0]);
        assert_eq!(part(&b).material.opacity, Opacity::Opaque);
        // Other special blocks are still fallback.
        assert!(build(&st("chest", vec![]), entry(IMAGES)).model.fallback);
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
            pair("water", "poppy", 4),
            pair("water", "water", 2),
        ];
        let rows = pair_rows_with(&|_| Ok(entry(IMAGES)), &pairs);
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
             minecraft:water\tminecraft:poppy\t4\tfallback\n\
             minecraft:water\tminecraft:water\t2\tmodel\n"
        );
        assert_eq!(rows, pair_rows_with(&|_| Ok(entry(IMAGES)), &pairs));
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
}
