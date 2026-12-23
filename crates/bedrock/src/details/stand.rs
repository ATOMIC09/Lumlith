//! Armor stands and what they wear, built from the game's geometry, animation and attachable
//! files.

use std::collections::HashMap;

use blocks::{Material, ModelFace, Opacity, Part, Shape};
use serde_json::Value;
use world::{BlockState, PropValue};

use super::geometry::{Affine, Bone, Geometry, Library, cube_faces};
use super::{Detail, Details, Sources, items};
use crate::entities::{ArmorStand, Item};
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
fn shows(image: &RgbaImage, texture: [f32; 2], pixels: [f32; 4]) -> bool {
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
        for _ in stand.main_hand.iter().chain(&stand.off_hand) {
            count(details, "item in a stand's hand");
        }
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
        parts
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
        if slot == 0 && name.ends_with("pumpkin") {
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

    /// A pumpkin on the head, its face to the front; false when it has no model.
    fn head_block(
        &self,
        item: &Item,
        (stand, pose): (&Geometry, &Pose),
        ground: &Ground,
        parts: &mut Vec<Part>,
    ) -> bool {
        let front = (
            "minecraft:cardinal_direction".to_string(),
            PropValue::Str("south".to_string()),
        );
        let state = BlockState::new(item.name.clone(), vec![front]);
        let (_, model) = (self.sources.block_model)(&state);
        if model.fallback || model.parts.is_empty() {
            return false;
        }
        let at = placed(stand, pose, "head");
        let scale = HEAD_BLOCK / 16.0;
        for mut part in items::quads(&model) {
            if let Shape::Quad { corners, .. } = &mut part.shape {
                // The block's south is the model's front.
                *corners = corners.map(|[x, y, z]| {
                    ground.point(at.point([
                        (x - 8.0) * scale,
                        HEAD_MIDDLE + (y - 8.0) * scale,
                        -(z - 8.0) * scale,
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
        };
        with.armor[0] = Some(item("leather_helmet"));
        with.armor[1] = Some(item("elytra"));
        with.main_hand = Some(item("stick"));
        with.pose = 1;
        let details = built(&[with], &files);
        assert_eq!(details.list[0].parts.len(), 12);
        // The cap is grown by 1 around the stand's box.
        assert_eq!(corners(&details.list[0].parts[6])[0], [6.0, 5.0, 11.0]);
        let image = details.images.values().next().unwrap();
        assert_eq!(image.pixels[..4], [200, 0, 0, 255]);
        assert_eq!(
            details.missing.keys().collect::<Vec<_>>(),
            [
                "armor stand in an unknown pose",
                "armor: elytra",
                "item in a stand's hand"
            ]
        );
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
