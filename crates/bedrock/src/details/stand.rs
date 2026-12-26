//! Armor stands, what they wear and what they hold, built from the game's geometry, animation
//! and attachable files.

use std::collections::HashMap;

use blocks::{Material, ModelFace, Opacity, Part, Shape};
use serde_json::Value;
use world::{BlockState, PropValue};

use super::geometry::{Affine, Bone, Geometry, Library, cube_faces};
use super::{Detail, Details, Sources, held, items, shine};
use crate::entities::{ArmorStand, Item};
use crate::models::heads;
use crate::packs::{RgbaImage, parse_game_json};

const STAND_GEOMETRY: &str = "geometry.armor_stand";
const STAND_TEXTURE: &str = "textures/entity/armor_stand";
const ANIMATIONS: &str = "animations/armor_stand.animation.json";

/// The geometry files of the stand and of what it wears.
const GEOMETRY_FILES: [&str; 3] = [
    "models/mobs.json",
    "models/entity/zombie.v1.0.geo.json",
    "models/entity/armor_stand.geo.json",
];

/// The poses by their number.
const POSES: [&str; 13] = [
    "default",
    "no",
    "solemn",
    "athena",
    "brandish",
    "honor",
    "entertain",
    "salute",
    "riposte",
    "zombie",
    "cancan_a",
    "cancan_b",
    "hero",
];

/// The colour of leather armor without a dye.
const LEATHER: u32 = 0xFFA0_6540;

/// The side of a block worn on the head, in 1/16 block, and the height of its middle.
const HEAD_BLOCK: f32 = 10.0;
const HEAD_MIDDLE: f32 = 28.0;

/// A head block is 8 wide; the middle of its box as built looking south, and of the dragon's
/// skull, whose snout sticks out before it.
const HEAD_WIDTH: f32 = 8.0;
const HEAD_CENTRE: [f32; 3] = [8.0, 4.0, 8.0];
const DRAGON_CENTRE: [f32; 3] = [8.0, 4.0, 4.5];

/// The folder of the armor trims and of their colours.
const TRIMS: &str = "textures/trims";

/// The side of a block in a hand, in 1/16 block.
const HELD_BLOCK: f32 = 6.0;

/// The turn of every bone the pose names.
type Pose = HashMap<String, [Turn; 3]>;

/// How an animation turns a bone about one axis.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Turn {
    /// In place of the geometry's own turn.
    Set(f32),
    /// On top of it.
    Add(f32),
    /// Not a plain number.
    Unknown,
}

/// A piece of armor: its shape and the key of its picture.
struct Armor {
    geometry: Geometry,
    texture: String,
}

/// The game files every stand is built from.
pub(crate) struct StandFiles {
    library: Library,
    animations: Value,
}

impl StandFiles {
    /// Reads them; `read` gives the bytes of a game file by its path in a pack.
    pub(crate) fn load(read: &dyn Fn(&str) -> Option<Vec<u8>>) -> StandFiles {
        let mut library = Library::default();
        for path in GEOMETRY_FILES {
            if let Some(file) = json(read, path) {
                library.add(&file);
            }
        }
        StandFiles {
            library,
            animations: json(read, ANIMATIONS).unwrap_or_default(),
        }
    }
}

/// Builds stands, and keeps what it has read for them.
pub(crate) struct Stands<'a, 's> {
    read: &'a dyn Fn(&str) -> Option<Vec<u8>>,
    sources: &'a Sources<'s>,
    files: &'a StandFiles,
    shape: Geometry,
    skin: RgbaImage,
    armor: HashMap<String, Option<Armor>>,
    images: HashMap<String, Option<RgbaImage>>,
    held: items::Images,
}

fn json(read: &dyn Fn(&str) -> Option<Vec<u8>>, path: &str) -> Option<Value> {
    let bytes = read(path)?;
    parse_game_json(&String::from_utf8_lossy(&bytes)).ok()
}

fn turn(value: &Value) -> Turn {
    if let Some(n) = value.as_f64() {
        return Turn::Add(n as f32);
    }
    let Some(text) = value.as_str() else {
        return Turn::Unknown;
    };
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let (rest, set) = match text.strip_prefix("-this") {
        Some("") => return Turn::Set(0.0),
        Some(rest) => (rest, true),
        None => (text.as_str(), false),
    };
    match rest.parse::<f32>() {
        Ok(n) if set => Turn::Set(n),
        Ok(n) => Turn::Add(n),
        Err(_) => Turn::Unknown,
    }
}

/// The turns of the pose `name` in the animation file; `None` when it is not there.
fn pose(animations: &Value, name: &str) -> Option<Pose> {
    let key = format!("animation.armor_stand.{name}_pose");
    let bones = animations["animations"][key]["bones"].as_object()?;
    let turns = bones.iter().filter_map(|(bone, channels)| {
        let list = channels["rotation"].as_array().filter(|l| l.len() == 3)?;
        let turns = std::array::from_fn(|a| turn(&list[a]));
        Some((bone.to_lowercase(), turns))
    });
    Some(turns.collect())
}

/// Whether every turn of a bone that shows something is a plain number.
fn plain(pose: &Pose, stand: &Geometry) -> bool {
    pose.iter()
        .filter(|(name, _)| stand.bone(name).is_some_and(|b| b.cubes.is_some()))
        .all(|(_, turns)| !turns.contains(&Turn::Unknown))
}

/// Where a bone of the stand takes its points, with its parents' turns.
fn placed(stand: &Geometry, pose: &Pose, name: &str) -> Affine {
    let mut all = Affine::IDENTITY;
    let mut next = stand.bone(name);
    // A damaged file could name parents in a circle.
    for _ in 0..stand.bones.len() {
        let Some(bone) = next else { break };
        let own = bone.rotation.unwrap_or_default();
        let rotation = match pose.get(&bone.name) {
            Some(turns) => std::array::from_fn(|a| match turns[a] {
                Turn::Set(n) => n,
                Turn::Add(n) => own[a] + n,
                Turn::Unknown => own[a],
            }),
            None => own,
        };
        all = Affine::about(bone.pivot.unwrap_or_default(), rotation).after(&all);
        next = bone.parent.as_deref().and_then(|p| stand.bone(p));
    }
    all
}

/// Where a bone of a worn geometry takes its points: as the stand's bone of its name, or of the
/// nearest parent that has one.
fn worn(stand: &Geometry, pose: &Pose, armor: &Geometry, bone: &Bone) -> Affine {
    let mut next = Some(bone);
    for _ in 0..armor.bones.len() {
        let Some(at) = next else { break };
        if stand.bone(&at.name).is_some() {
            return placed(stand, pose, &at.name);
        }
        next = at.parent.as_deref().and_then(|p| armor.bone(p));
    }
    Affine::IDENTITY
}

/// From a model to the cell of a stand: its foot at `at` (1/16 block), turned by `yaw` degrees.
struct Ground {
    at: [f32; 3],
    sin: f32,
    cos: f32,
}

impl Ground {
    fn point(&self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        // The model's front is -z; yaw 0 looks to +z and turns towards -x.
        let z = -z;
        [
            self.at[0] + x * self.cos - z * self.sin,
            self.at[1] + y,
            self.at[2] + x * self.sin + z * self.cos,
        ]
    }
}

/// Whether the part of `image` behind `pixels` (of a texture of size `texture`) shows anything.
pub(super) fn shows(image: &RgbaImage, texture: [f32; 2], pixels: [f32; 4]) -> bool {
    let span = |a: f32, b: f32, size: f32, n: u32| {
        let scale = n as f32 / size;
        let lo = (a.min(b) * scale).floor().max(0.0) as u32;
        let hi = ((a.max(b) * scale).ceil().max(0.0) as u32).min(n);
        lo..hi
    };
    let [u0, v0, u1, v1] = pixels;
    let columns = span(u0, u1, texture[0], image.width);
    span(v0, v1, texture[1], image.height).any(|y| {
        columns.clone().any(|x| {
            let at = (y as usize * image.width as usize + x as usize) * 4 + 3;
            image.pixels.get(at).is_some_and(|&a| a >= 128)
        })
    })
}

/// The quads of one bone's cubes with the picture `key`, without the faces that show nothing.
fn bone_parts(
    bone: &Bone,
    at: &Affine,
    ground: &Ground,
    texture: [f32; 2],
    (key, image): (&str, &RgbaImage),
    parts: &mut Vec<Part>,
) {
    if bone.never_render == Some(true) {
        return;
    }
    let inflate = bone.inflate.unwrap_or(0.0);
    for cube in bone.cubes.iter().flatten() {
        for face in cube_faces(cube, inflate, bone.mirror == Some(true)) {
            if !shows(image, texture, face.pixels) {
                continue;
            }
            let mut shown = ModelFace::new(key);
            shown.uv = std::array::from_fn(|i| face.pixels[i] * 16.0 / texture[i % 2]);
            parts.push(Part::quad(
                face.corners.map(|c| ground.point(at.point(c))),
                shown,
                Material::plain(Opacity::Cutout),
            ));
        }
    }
}

/// Dyed leather: the fully solid texels take `colour`, the other visible ones keep their own,
/// and all of them are solid.
fn dyed(image: &RgbaImage, colour: u32) -> RgbaImage {
    let [_, r, g, b] = colour.to_be_bytes();
    let mut out = image.clone();
    for texel in out.pixels.as_chunks_mut::<4>().0 {
        if texel[3] == 255 {
            for (c, dye) in texel.iter_mut().zip([r, g, b]) {
                *c = ((u16::from(*c) * u16::from(dye) + 127) / 255) as u8;
            }
        } else if texel[3] > 0 {
            texel[3] = 255;
        }
    }
    out
}

/// `armor` with a trim over it: each grey of `pattern` takes the colour that `colours` has at
/// the place of that grey in `greys`, with the alpha of the pattern.
fn trimmed(
    armor: &RgbaImage,
    pattern: &RgbaImage,
    greys: &RgbaImage,
    colours: &RgbaImage,
) -> RgbaImage {
    let width = armor.width.max(pattern.width);
    let height = armor.height.max(pattern.height);
    let texel = |image: &RgbaImage, x: u32, y: u32| {
        let (x, y) = (x * image.width / width, y * image.height / height);
        let at = (y * image.width + x) as usize * 4;
        <[u8; 4]>::try_from(&image.pixels[at..at + 4]).unwrap_or_default()
    };
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let under = texel(armor, x, y);
            let [grey, _, _, alpha] = texel(pattern, x, y);
            let nearest = greys.pixels.as_chunks::<4>().0.iter().enumerate();
            let place = nearest.min_by_key(|(_, g)| g[0].abs_diff(grey));
            let colour = place.and_then(|(i, _)| colours.pixels.as_chunks::<4>().0.get(i));
            let Some(colour) = colour.filter(|_| alpha > 0) else {
                pixels.extend(under);
                continue;
            };
            // Where the armor shows nothing, the trim is all there is.
            let over = if under[3] == 0 { 255 } else { u32::from(alpha) };
            let mix = |a: u8, b: u8| {
                ((u32::from(a) * over + u32::from(b) * (255 - over) + 127) / 255) as u8
            };
            pixels.extend([0, 1, 2].map(|c| mix(colour[c], under[c])));
            pixels.push(under[3].max(alpha));
        }
    }
    RgbaImage {
        width,
        height,
        pixels,
    }
}

/// Where a flat item is gripped, on a picture of 16 by 16 from its top left, how far the picture
/// is turned clockwise, and its side in 1/16 block. At turn 0 its right points forward.
fn grip(name: &str) -> ([f32; 2], f32, f32) {
    let ends = [
        "_sword",
        "_pickaxe",
        "_axe",
        "_shovel",
        "_hoe",
        "_spear",
        "_rod",
        "_on_a_stick",
    ];
    let long = ["stick", "bamboo", "bone", "trident", "mace"];
    if name == "bow" {
        // Upright, its arc forward and its string towards the stand.
        ([5.5, 5.5], 135.0, 13.0)
    } else if long.contains(&name) || ends.iter().any(|end| name.ends_with(end)) {
        // The pictures lie corner to corner: the handle in the hand, the blade up and forward.
        ([3.0, 13.0], 15.0, 13.0)
    } else {
        ([5.0, 12.0], 0.0, 8.0)
    }
}

fn count(details: &mut Details, what: impl Into<String>) {
    *details.missing.entry(what.into()).or_default() += 1;
}

/// The cell of a stand and the place of its foot within it, in 1/16 block.
pub(crate) fn place(stand: &ArmorStand) -> ([i32; 3], [f32; 3]) {
    let cell = stand.pos.map(|v| v.floor() as i32);
    let at = std::array::from_fn(|a| ((stand.pos[a] - f64::from(cell[a])) * 16.0) as f32);
    (cell, at)
}

impl<'a, 's> Stands<'a, 's> {
    /// `None` without the shape or the picture of the stand.
    pub(crate) fn new(
        files: &'a StandFiles,
        read: &'a dyn Fn(&str) -> Option<Vec<u8>>,
        sources: &'a Sources<'s>,
    ) -> Option<Self> {
        Some(Stands {
            read,
            sources,
            files,
            shape: files.library.resolve(STAND_GEOMETRY)?,
            skin: (sources.image)(STAND_TEXTURE)?,
            armor: HashMap::new(),
            images: HashMap::new(),
            held: items::Images::default(),
        })
    }

    /// The parts of `stand` with its foot at `at` in its cell (its own position is not asked).
    pub(crate) fn parts(
        &mut self,
        stand: &ArmorStand,
        at: [f32; 3],
        details: &mut Details,
    ) -> Vec<Part> {
        let shape = self.shape.clone();
        let skin = self.skin.clone();
        let animations = &self.files.animations;
        let named = usize::try_from(stand.pose)
            .ok()
            .and_then(|i| POSES.get(i))
            .and_then(|name| pose(animations, name))
            .filter(|p| plain(p, &shape));
        let turns = named.unwrap_or_else(|| {
            count(details, "armor stand in an unknown pose");
            pose(animations, POSES[0]).unwrap_or_default()
        });
        let (sin, cos) = stand.yaw.to_radians().sin_cos();
        let ground = Ground { at, sin, cos };
        let mut parts = Vec::new();
        for bone in &shape.bones {
            let at = placed(&shape, &turns, &bone.name);
            let picture = (STAND_TEXTURE, &skin);
            bone_parts(bone, &at, &ground, shape.texture, picture, &mut parts);
        }
        for (slot, item) in stand.armor.iter().enumerate() {
            if let Some(item) = item {
                self.wear((slot, item), (&shape, &turns), &ground, &mut parts, details);
            }
        }
        let hands = [
            ("rightitem", -6.0, &stand.main_hand),
            ("leftitem", 6.0, &stand.off_hand),
        ];
        for (bone, side, item) in hands {
            let Some(item) = item else { continue };
            // The hand is a little below and before the pivot of its item bone.
            let pivot = shape.bone(bone).and_then(|b| b.pivot);
            let [x, y, z] = pivot.unwrap_or([side, 15.0, 1.0]);
            let hand = [x, y - 2.0, z - 1.0];
            let at = placed(&shape, &turns, bone);
            let Some(held) = self.held(item, (hand, side < 0.0), details) else {
                count(details, format!("in a stand's hand: {}", item.name));
                continue;
            };
            parts.extend(held.into_iter().map(|mut part| {
                if let Shape::Quad { corners, .. } = &mut part.shape {
                    *corners = corners.map(|c| ground.point(at.point(c)));
                }
                part
            }));
        }
        parts
    }

    /// The parts of an item in the hand at `hand` of the standing model; `None` when there is
    /// nothing to show it with.
    fn held(
        &mut self,
        item: &Item,
        (hand, right): ([f32; 3], bool),
        details: &mut Details,
    ) -> Option<Vec<Part>> {
        let sources = self.sources;
        let has = |key: &str| (sources.has_image)(key);
        let name = item.name.strip_prefix("minecraft:").unwrap_or(&item.name);
        if name == "trident"
            && let Some(parts) =
                held::trident_in_hand(item, right, &mut self.held, sources, details)
        {
            return Some(parts);
        }
        let ([u, v], turn, size) = grip(name);
        let mut parts = match items::item_picture(item, &has, sources.block_model)? {
            items::ItemPicture::Solid(mut parts) => {
                let scale = HELD_BLOCK / 16.0;
                for part in &mut parts {
                    if let Shape::Quad { corners, .. } = &mut part.shape {
                        // Its south to the front, a little before the hand.
                        *corners = corners.map(|[x, y, z]| {
                            [
                                hand[0] + (x - 8.0) * scale,
                                hand[1] + (y - 8.0) * scale,
                                hand[2] - 2.0 - (z - 8.0) * scale,
                            ]
                        });
                    }
                }
                return Some(parts);
            }
            items::ItemPicture::Flat(face) => {
                let (face, image) =
                    items::flat_picture(item, *face, &mut self.held, sources, details)?;
                items::slab(&face, &image, size, Material::plain(Opacity::Cutout))
            }
            items::ItemPicture::Shield => {
                return held::shield_in_hand(item, right, &mut self.held, sources, details);
            }
            // The picture is on the side away from the stand.
            items::ItemPicture::Map(id) => {
                held::map_sheet(id, size, right, &mut self.held, sources)?
            }
        };
        let (sin, cos) = turn.to_radians().sin_cos();
        let held = [(u / 16.0 - 0.5) * size, (0.5 - v / 16.0) * size];
        for part in &mut parts {
            if let Shape::Quad { corners, .. } = &mut part.shape {
                // The plate stands along the arm, its thickness to the sides.
                *corners = corners.map(|[x, y, z]| {
                    let (x, y) = (x - held[0], y - held[1]);
                    let (forward, up) = (x * cos + y * sin, y * cos - x * sin);
                    [hand[0] + z, hand[1] + up, hand[2] - forward]
                });
            }
        }
        Some(parts)
    }

    fn image(&mut self, key: &str) -> Option<RgbaImage> {
        let sources = self.sources;
        self.images
            .entry(key.to_string())
            .or_insert_with(|| (sources.image)(key))
            .clone()
    }

    /// The armor piece of an item name, from its attachable.
    fn armor(&mut self, name: &str) -> Option<&Armor> {
        let (read, library) = (self.read, &self.files.library);
        self.armor
            .entry(name.to_string())
            .or_insert_with(|| {
                // The turtle's helmet is filed under another name than the item's.
                let file = match name {
                    "turtle_helmet" => "turtle_shell_helmet",
                    _ => name,
                };
                let value = json(read, &format!("attachables/{file}.json"))?;
                let about = &value["minecraft:attachable"]["description"];
                Some(Armor {
                    geometry: library.resolve(about["geometry"]["default"].as_str()?)?,
                    texture: about["textures"]["default"].as_str()?.to_string(),
                })
            })
            .as_ref()
    }

    /// Adds what `item` in armor slot `slot` shows to `parts`.
    fn wear(
        &mut self,
        (slot, item): (usize, &Item),
        (stand, pose): (&Geometry, &Pose),
        ground: &Ground,
        parts: &mut Vec<Part>,
        details: &mut Details,
    ) {
        let name = item.name.strip_prefix("minecraft:").unwrap_or(&item.name);
        if slot == 0 && (name.ends_with("pumpkin") || heads::handles(name)) {
            if !self.head_block(item, (stand, pose), ground, parts) {
                count(details, format!("on a stand's head: {name}"));
            }
            return;
        }
        let found = self
            .armor(name)
            .map(|a| (a.geometry.clone(), a.texture.clone()));
        let drawn = found.and_then(|(geometry, mut key)| {
            let mut image = self.image(&key)?;
            if name.starts_with("leather_") {
                image = dyed(&image, item.custom_colour.unwrap_or(LEATHER));
                key = details.image_key(image.clone());
            }
            if let Some((pattern, material)) = &item.trim {
                match self.trim(&image, (slot, name), (pattern, material)) {
                    Some(with) => {
                        image = with;
                        key = details.image_key(image.clone());
                    }
                    None => count(details, format!("trim on a stand: {pattern} {material}")),
                }
            }
            let shining = shine::shone(
                item,
                shine::Of::Armor,
                &image,
                &mut self.held,
                self.sources,
                details,
            );
            if let Some((shone, made)) = shining {
                (key, image) = (shone, made);
            }
            for bone in &geometry.bones {
                let at = worn(stand, pose, &geometry, bone);
                let picture = (key.as_str(), &image);
                bone_parts(bone, &at, ground, geometry.texture, picture, parts);
            }
            Some(())
        });
        if drawn.is_none() {
            let what = match slot {
                0 => "on a stand's head",
                _ => "armor",
            };
            count(details, format!("{what}: {name}"));
        }
    }

    /// The picture of an armor piece in slot `slot` with its trim; `None` when the packs lack
    /// the pattern or the colours.
    fn trim(
        &mut self,
        armor: &RgbaImage,
        (slot, name): (usize, &str),
        (pattern, material): (&str, &str),
    ) -> Option<RgbaImage> {
        let layer = if slot == 2 { "_leggings" } else { "" };
        let pattern = self.image(&format!("{TRIMS}/{pattern}{layer}"))?;
        let palette = format!("{TRIMS}/color_palettes");
        let greys = self.image(&format!("{palette}/trim_palette"))?;
        // A trim of the armor's own material is darker, so that it can be seen.
        let own = name.split('_').next().unwrap_or(name);
        let own = if own == "golden" { "gold" } else { own };
        let darker = (own == material)
            .then(|| self.image(&format!("{palette}/{material}_darker")))
            .flatten();
        let colours = darker.or_else(|| self.image(&format!("{palette}/{material}")))?;
        Some(trimmed(armor, &pattern, &greys, &colours))
    }

    /// A pumpkin or a mob's head on the head, its face to the front; false when it has no
    /// model.
    fn head_block(
        &self,
        item: &Item,
        (stand, pose): (&Geometry, &Pose),
        ground: &Ground,
        parts: &mut Vec<Part>,
    ) -> bool {
        let name = item.name.strip_prefix("minecraft:").unwrap_or(&item.name);
        let state = |block: &str, property: &str, value| {
            BlockState::new(block, vec![(property.to_string(), value)])
        };
        let (model, centre, side) = if heads::handles(name) {
            // The old name `skull` says the kind by its number.
            let kind = heads::named(name).unwrap_or_else(|| heads::stored(item.damage as i8));
            let up = |block: &str| state(block, "facing_direction", PropValue::Int(1));
            if kind == heads::Kind::Dragon {
                // The dragon's shape comes with the block model.
                let dragon = up("minecraft:dragon_head");
                let built = (self.sources.block_model)(&dragon).1;
                if built.fallback {
                    return false;
                }
                let model = heads::turned_to(built, &dragon, 0);
                (model, DRAGON_CENTRE, HEAD_WIDTH)
            } else {
                let model = heads::model(kind, &up(&item.name), 0);
                (model, HEAD_CENTRE, HEAD_WIDTH)
            }
        } else {
            let front = PropValue::Str("south".to_string());
            let state = state(&item.name, "minecraft:cardinal_direction", front);
            ((self.sources.block_model)(&state).1, [8.0; 3], 16.0)
        };
        if model.fallback || model.parts.is_empty() {
            return false;
        }
        let at = placed(stand, pose, "head");
        let scale = HEAD_BLOCK / side;
        for mut part in items::quads(&model) {
            if let Shape::Quad { corners, .. } = &mut part.shape {
                // The block's south is the model's front.
                *corners = corners.map(|[x, y, z]| {
                    ground.point(at.point([
                        (x - centre[0]) * scale,
                        HEAD_MIDDLE + (y - centre[1]) * scale,
                        -(z - centre[2]) * scale,
                    ]))
                });
                parts.push(part);
            }
        }
        true
    }
}

/// Adds a detail per armor stand to `details`: the stand in its pose with its armor. `read`
/// gives the bytes of a game file by its path in a pack. What cannot be drawn is counted in
/// `missing`. Stops early when `stop` says so.
pub fn armor_stands(
    stands: &[ArmorStand],
    read: &dyn Fn(&str) -> Option<Vec<u8>>,
    sources: &Sources<'_>,
    details: &mut Details,
    stop: impl Fn() -> bool,
) {
    if stands.is_empty() {
        return;
    }
    let files = StandFiles::load(read);
    let Some(mut all) = Stands::new(&files, read, sources) else {
        for _ in stands {
            count(details, "armor stand without its shape or picture");
        }
        return;
    };
    for stand in stands {
        if stop() {
            return;
        }
        let (cell, at) = place(stand);
        let parts = all.parts(stand, at, details);
        details.list.push(Detail {
            cell,
            replace: false,
            parts,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{no_blocks, sources_with};
    use super::*;
    use crate::font::tests::made_up;
    use serde_json::json;

    /// An image of one solid colour and alpha.
    fn solid(alpha: u8) -> RgbaImage {
        RgbaImage {
            width: 64,
            height: 64,
            pixels: [200, 100, 50, alpha].repeat(64 * 64),
        }
    }

    fn files(path: &str) -> Option<Vec<u8>> {
        let value = match path {
            "models/entity/armor_stand.geo.json" => json!({"minecraft:geometry": [{
                "description": {"identifier": STAND_GEOMETRY, "texture_width": 64,
                                "texture_height": 64},
                "bones": [
                    {"name": "body", "pivot": [0, 24, 0],
                     "cubes": [{"origin": [-1, 0, -2], "size": [2, 4, 1], "uv": [0, 0]}]},
                    {"name": "arm", "parent": "body", "pivot": [0, 4, 0]},
                ],
            }]}),
            "models/mobs.json" => json!({"geometry.cap": {"bones": [
                {"name": "Body", "inflate": 1,
                 "cubes": [{"origin": [-1, 0, -2], "size": [2, 4, 1], "uv": [0, 0]}]},
            ]}}),
            ANIMATIONS => json!({"animations": {
                "animation.armor_stand.default_pose": {"bones": {}},
                "animation.armor_stand.no_pose": {"bones": {
                    "body": {"rotation": ["-this - 90", "-this", "q.something"]},
                }},
            }}),
            "attachables/leather_helmet.json" => json!({"minecraft:attachable": {"description": {
                "geometry": {"default": "geometry.cap"},
                "textures": {"default": "textures/cap"},
            }}}),
            _ => return None,
        };
        Some(value.to_string().into_bytes())
    }

    fn stand(yaw: f32) -> ArmorStand {
        ArmorStand {
            pos: [2.5, -60.0, -3.5],
            yaw,
            armor: [None, None, None, None],
            main_hand: None,
            off_hand: None,
            pose: 0,
        }
    }

    fn built(stands: &[ArmorStand], read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Details {
        let mut details = Details::default();
        let image = |_: &str| Some(solid(255));
        let mut font = made_up();
        let sources = sources_with(&mut font, &image, &no_blocks);
        armor_stands(stands, read, &sources, &mut details, || false);
        details
    }

    fn corners(part: &Part) -> [[f32; 3]; 4] {
        match &part.shape {
            Shape::Quad { corners, .. } => *corners,
            _ => panic!("a quad"),
        }
    }

    #[test]
    fn a_stand_stands_at_its_place_turned_by_its_yaw() {
        let details = built(&[stand(0.0), stand(90.0)], &files);
        let south = &details.list[0];
        assert_eq!(south.cell, [2, -60, -4]);
        assert_eq!((south.parts.len(), south.replace), (6, false));
        // The front of the model is 2 before the foot, towards +z at yaw 0.
        let front = corners(&south.parts[0]);
        assert_eq!(front[0], [7.0, 4.0, 10.0]);
        assert_eq!(front[2], [9.0, 0.0, 10.0]);
        // At yaw 90 it looks to -x.
        let front = corners(&details.list[1].parts[0]);
        let expected = [[6.0, 4.0, 7.0], [6.0, 0.0, 9.0]];
        for (got, want) in [front[0], front[2]].iter().zip(expected) {
            assert!((0..3).all(|a| (got[a] - want[a]).abs() < 1e-4), "{got:?}");
        }
        assert!(details.missing.is_empty());
    }

    #[test]
    fn leather_is_worn_dyed_and_the_rest_is_counted() {
        let mut with = stand(0.0);
        let item = |name: &str| Item {
            name: format!("minecraft:{name}"),
            custom_colour: Some(0xFFFF_0000),
            damage: 0,
            count: 1,
            block: None,
            map_id: None,
            trim: None,
            enchanted: false,
            cloth: None,
        };
        with.armor[0] = Some(item("leather_helmet"));
        with.armor[1] = Some(item("elytra"));
        with.pose = 1;
        let details = built(&[with], &files);
        assert_eq!(details.list[0].parts.len(), 12);
        // The cap is grown by 1 around the stand's box.
        assert_eq!(corners(&details.list[0].parts[6])[0], [6.0, 5.0, 11.0]);
        let image = details.images.values().next().unwrap();
        assert_eq!(image.pixels[..4], [200, 0, 0, 255]);
        assert_eq!(
            details.missing.keys().collect::<Vec<_>>(),
            ["armor stand in an unknown pose", "armor: elytra"]
        );
    }

    #[test]
    fn a_trim_takes_the_colour_at_the_place_of_its_grey() {
        let image = |pixels: &[[u8; 4]]| RgbaImage {
            width: pixels.len() as u32,
            height: 1,
            pixels: pixels.concat(),
        };
        let armor = image(&[[1, 2, 3, 255], [1, 2, 3, 255], [0; 4]]);
        let pattern = image(&[[0; 4], [64, 64, 64, 255], [224, 224, 224, 255]]);
        let greys = image(&[[224, 224, 224, 255], [64, 64, 64, 255]]);
        let colours = image(&[[10, 0, 0, 255], [0, 20, 0, 255]]);
        assert_eq!(
            trimmed(&armor, &pattern, &greys, &colours),
            image(&[[1, 2, 3, 255], [0, 20, 0, 255], [10, 0, 0, 255]])
        );
    }

    #[test]
    fn hands_hold_the_picture_of_their_item_at_their_side() {
        let mut with = stand(0.0);
        with.main_hand = Some(Item {
            name: "minecraft:iron_sword".to_string(),
            custom_colour: None,
            damage: 0,
            count: 1,
            block: None,
            map_id: None,
            trim: None,
            enchanted: false,
            cloth: None,
        });
        with.off_hand = with.main_hand.clone();
        let details = built(&[with], &files);
        let parts = &details.list[0].parts[6..];
        // The front and back of each plate come first, at the hands, 6 from the middle.
        let (right, left) = parts.split_at(parts.len() / 2);
        let middle = |p: &[Part]| (corners(&p[0])[0][0] + corners(&p[1])[0][0]) / 2.0;
        assert!((middle(right) - (8.0 - 6.0)).abs() < 1e-4);
        assert!((middle(left) - (8.0 + 6.0)).abs() < 1e-4);
        assert!(details.missing.is_empty());
    }

    #[test]
    fn dye_leaves_clear_texels_and_undyed_ones() {
        let image = RgbaImage {
            width: 3,
            height: 1,
            pixels: vec![255, 255, 255, 255, 9, 8, 7, 1, 9, 8, 7, 0],
        };
        assert_eq!(
            dyed(&image, 0xFF0A_141E).pixels,
            [10, 20, 30, 255, 9, 8, 7, 255, 9, 8, 7, 0]
        );
    }

    #[test]
    fn see_through_faces_are_left_out_and_damaged_files_leave_the_stand_out() {
        let mut details = Details::default();
        let clear = |_: &str| Some(solid(0));
        let mut font = made_up();
        let sources = sources_with(&mut font, &clear, &no_blocks);
        armor_stands(&[stand(0.0)], &files, &sources, &mut details, || false);
        assert!(details.list[0].parts.is_empty());

        let details = built(&[stand(0.0)], &|_| Some(b"{\"geometry".to_vec()));
        assert!(details.list.is_empty());
        assert_eq!(details.missing.len(), 1);
    }

    #[test]
    fn turns_are_read_from_their_forms() {
        for (value, want) in [
            (json!("-this"), Turn::Set(0.0)),
            (json!("-this - 10"), Turn::Set(-10.0)),
            (json!("-this+0.01"), Turn::Set(0.01)),
            (json!(3.5), Turn::Add(3.5)),
            (json!("q.a ? 1 : 2"), Turn::Unknown),
        ] {
            assert_eq!(turn(&value), want, "{value}");
        }
    }
}
