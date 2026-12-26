//! The items that item frames and shelves show: a flat item as a thin slab of its picture, a
//! block as its own model made small, a map as a plain map.

use std::collections::HashMap;

use blocks::{Face, Family, Material, Model, ModelFace, Opacity, Part, Shape, tilted_box};
use world::BlockState;

use super::geometry::Geometry;
use super::{Detail, Details, GLOW_LEVEL, Sources, held, shine, short_name};
use crate::entities::Item;
use crate::models::{cardinal_front, face_offset, frame_front};
use crate::packs::RgbaImage;

/// The sizes, in 1/16 block, of a flat item, a block and a shield in a frame and on a shelf.
const FRAME_SIZES: (f32, f32, f32) = (8.0, 6.0, 6.0);
const SHELF_SIZES: (f32, f32, f32) = (4.0, 3.0, 7.7);
/// How far a frame's plate is from the wall, and a map's picture (before the border).
const PLATE: f32 = 0.5;
const MAP_AT: f32 = 1.02;
/// The distance of the items on a shelf from the middle of the cell towards the front, and
/// between two of the three places.
const SHELF_FRONT: f32 = -3.5;
const SHELF_STEP: f32 = 16.0 / 3.0;

/// How an item is shown.
#[derive(Debug, Clone, PartialEq)]
pub enum ItemPicture {
    /// A thin slab of one image.
    Flat(Box<ModelFace>),
    /// The model of the block the item is.
    Solid(Vec<Part>),
    /// A shield's shape.
    Shield,
    /// A map, by the id of its record.
    Map(Option<i64>),
}

/// The image file (under `textures/items/`) of the item names that do not match their own.
fn image_name(name: &str) -> String {
    let fixed = match name {
        "cooked_beef" => "beef_cooked",
        "beef" => "beef_raw",
        "cooked_chicken" => "chicken_cooked",
        "chicken" => "chicken_raw",
        "cooked_porkchop" => "porkchop_cooked",
        "porkchop" => "porkchop_raw",
        "cooked_mutton" => "mutton_cooked",
        "mutton" => "mutton_raw",
        "cooked_rabbit" => "rabbit_cooked",
        "rabbit" => "rabbit_raw",
        "cooked_cod" => "fish_cooked",
        "cod" => "fish_raw",
        "cooked_salmon" => "fish_salmon_cooked",
        "salmon" => "fish_salmon_raw",
        "tropical_fish" => "fish_clownfish_raw",
        "pufferfish" => "fish_pufferfish_raw",
        "ink_sac" => "dye_powder_black",
        "bone_meal" => "dye_powder_white",
        "cocoa_beans" => "dye_powder_brown",
        "lapis_lazuli" => "dye_powder_blue",
        "light_gray_dye" => "dye_powder_silver",
        "glow_ink_sac" => "dye_powder_glow",
        "redstone" => "redstone_dust",
        "sugar_cane" => "reeds",
        "melon_slice" => "melon",
        "glistering_melon_slice" => "melon_speckled",
        "slime_ball" => "slimeball",
        "golden_apple" | "enchanted_golden_apple" => "apple_golden",
        "golden_carrot" => "carrot_golden",
        "clock" => "clock_item",
        "compass" => "compass_item",
        "recovery_compass" => "recovery_compass_item",
        "lodestone_compass" => "lodestonecompass_item",
        "bow" => "bow_standby",
        "crossbow" => "crossbow_standby",
        "fishing_rod" => "fishing_rod_uncast",
        "potion" => "potion_bottle_drinkable",
        "splash_potion" => "potion_bottle_splash",
        "lingering_potion" => "potion_bottle_lingering",
        "glass_bottle" => "potion_bottle_empty",
        "bucket" => "bucket_empty",
        "milk_bucket" => "bucket_milk",
        "writable_book" => "book_writable",
        "written_book" => "book_written",
        "book" => "book_normal",
        "enchanted_book" => "book_enchanted",
        "empty_map" => "map_empty",
        "totem_of_undying" => "totem",
        "popped_chorus_fruit" => "chorus_fruit_popped",
        "fermented_spider_eye" => "spider_eye_fermented",
        "baked_potato" => "potato_baked",
        "poisonous_potato" => "potato_poisonous",
        "turtle_scute" => "turtle_shell_piece",
        "nether_brick" => "netherbrick",
        "firework_rocket" => "fireworks",
        "firework_star" => "fireworks_charge",
        "fire_charge" => "fireball",
        "minecart" => "minecart_normal",
        "heart_of_the_sea" => "heartofthesea_closed",
        "nautilus_shell" => "nautilus",
        "dragon_breath" => "dragons_breath",
        "wooden_door" => "door_wood",
        "oak_sign" => "sign",
        "dark_oak_sign" => "sign_darkoak",
        _ => "",
    };
    if !fixed.is_empty() {
        fixed.to_string()
    } else if let Some(rest) = name.strip_prefix("golden_") {
        format!("gold_{rest}")
    } else if let Some(rest) = name.strip_prefix("wooden_") {
        format!("wood_{rest}")
    } else {
        name.to_string()
    }
}

/// The keys an item's image may have, the likeliest first.
fn image_keys(name: &str) -> Vec<String> {
    let mut names = vec![image_name(name)];
    // Words the image files put the other way round.
    for (suffix, prefix) in [
        ("_seeds", "seeds_"),
        ("_dye", "dye_powder_"),
        ("_bucket", "bucket_"),
        ("_minecart", "minecart_"),
        ("_boat", "boat_"),
        ("_bed", "bed_"),
        ("_door", "door_"),
        ("_sign", "sign_"),
    ] {
        if let Some(rest) = name.strip_suffix(suffix) {
            names.push(format!("{prefix}{rest}"));
        }
    }
    if let Some(rest) = name.strip_suffix("_spear") {
        names.push(format!("spear/{rest}_spear"));
    }
    if name.ends_with("_spawn_egg") {
        names.push(format!(
            "spawn_eggs/spawn_egg_{}",
            name.trim_end_matches("_spawn_egg")
        ));
    }
    if name.ends_with("_candle") || name == "candle" {
        names.push(format!("candles/{name}"));
    }
    if let Some(rest) = name.strip_prefix("music_disc_") {
        names.push(format!("record_{rest}"));
    }
    names
        .iter()
        .map(|n| format!("textures/items/{n}"))
        .collect()
}

/// Families the game shows as a flat picture rather than as their shape.
fn flat_family(family: Family) -> bool {
    matches!(
        family,
        Family::PaneBars
            | Family::CrossPlant
            | Family::DoublePlant
            | Family::Crop
            | Family::FlatCover
            | Family::Rail
            | Family::Torch
    )
}

/// The face with the largest area: the picture of a thin or crossed block.
fn main_face(model: &Model) -> Option<ModelFace> {
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let mut best: Option<(f32, ModelFace)> = None;
    for quad in quads(model) {
        let Shape::Quad { corners, face } = quad.shape else {
            continue;
        };
        let edge = |i: usize| std::array::from_fn(|a| corners[i][a] - corners[0][a]);
        let area = cross(edge(1), edge(3)).iter().map(|v| v * v).sum::<f32>();
        if best.as_ref().is_none_or(|(a, _)| area > *a + 1e-3) {
            best = Some((area, face));
        }
    }
    best.map(|(_, face)| face)
}

/// Every face of a model as a quad; liquids have none.
pub(super) fn quads(model: &Model) -> Vec<Part> {
    let mut out = Vec::new();
    for part in &model.parts {
        match &part.shape {
            Shape::Box { .. } => out.extend(tilted_box(part, [8.0; 3], [0.0, 1.0, 0.0], 0.0)),
            Shape::Quad { .. } => out.push(part.clone()),
            Shape::Liquid { .. } => {}
        }
    }
    out
}

/// How `item` is shown; `None` when there is nothing to show it with.
pub fn item_picture(
    item: &Item,
    has_image: &dyn Fn(&str) -> bool,
    block_model: &dyn Fn(&BlockState) -> (Family, Model),
) -> Option<ItemPicture> {
    let name = item.name.strip_prefix("minecraft:").unwrap_or(&item.name);
    if name == "filled_map" {
        return Some(ItemPicture::Map(item.map_id));
    }
    if name == "shield" {
        return Some(ItemPicture::Shield);
    }
    if let Some(key) = image_keys(name).into_iter().find(|k| has_image(k)) {
        return Some(ItemPicture::Flat(Box::new(ModelFace::new(key))));
    }
    let (family, model) = block_model(item.block.as_ref()?);
    if model.fallback || model.parts.is_empty() {
        return None;
    }
    if flat_family(family) {
        let mut face = main_face(&model)?;
        face.uv = [0.0, 0.0, 16.0, 16.0];
        face.rotation = 0;
        return Some(ItemPicture::Flat(Box::new(face)));
    }
    Some(ItemPicture::Solid(quads(&model)))
}

/// A run of pixels along one side of the picture's outline: `x0 y0 x1 y1` in pixels.
type Run = [u32; 4];

/// The sides of the opaque pixels that have nothing beyond them, joined into runs: top, bottom,
/// left and right.
fn outline(image: &RgbaImage) -> [Vec<Run>; 4] {
    let (w, h) = (i64::from(image.width), i64::from(image.height));
    let solid = |x: i64, y: i64| {
        (0..w).contains(&x)
            && (0..h).contains(&y)
            && image.pixels[((y * w + x) * 4 + 3) as usize] >= 128
    };
    std::array::from_fn(|side| {
        let (dx, dy) = [(0, -1), (0, 1), (-1, 0), (1, 0)][side];
        // Top and bottom runs go along x, left and right ones along y.
        let along_x = side < 2;
        let (lines, length) = if along_x { (h, w) } else { (w, h) };
        let mut runs = Vec::new();
        for line in 0..lines {
            let mut start = None;
            for i in 0..=length {
                let (x, y) = if along_x { (i, line) } else { (line, i) };
                if solid(x, y) && !solid(x + dx, y + dy) {
                    start.get_or_insert(i);
                } else if let Some(from) = start.take() {
                    let [from, to, line] = [from, i, line].map(|v| v as u32);
                    runs.push(if along_x {
                        [from, line, to, line + 1]
                    } else {
                        [line, from, line + 1, to]
                    });
                }
            }
        }
        runs
    })
}

/// The slab of a picture `size` wide or tall, centred on the origin with its front towards +z:
/// a front, a back and the edges along the outline, a sixteenth of `size` thick.
pub(super) fn slab(
    face: &ModelFace,
    image: &RgbaImage,
    size: f32,
    material: Material,
) -> Vec<Part> {
    let (w, h) = (image.width as f32, image.height as f32);
    let pixel = size / w.max(h);
    let (left, top) = (-w * pixel / 2.0, h * pixel / 2.0);
    let t = size / 32.0;
    let mut parts: Vec<Part> = [t, -t]
        .into_iter()
        .map(|z| {
            Part::quad(
                [
                    [left, top, z],
                    [-left, top, z],
                    [-left, -top, z],
                    [left, -top, z],
                ],
                face.clone(),
                material,
            )
        })
        .collect();
    for (side, runs) in outline(image).into_iter().enumerate() {
        for [x0, y0, x1, y1] in runs {
            let [u0, u1] = [x0, x1].map(|v| left + v as f32 * pixel);
            let [v0, v1] = [y0, y1].map(|v| top - v as f32 * pixel);
            let corners = match side {
                0 => [[u0, v0, -t], [u1, v0, -t], [u1, v0, t], [u0, v0, t]],
                1 => [[u0, v1, t], [u1, v1, t], [u1, v1, -t], [u0, v1, -t]],
                2 => [[u0, v0, -t], [u0, v0, t], [u0, v1, t], [u0, v1, -t]],
                _ => [[u1, v0, t], [u1, v0, -t], [u1, v1, -t], [u1, v1, t]],
            };
            let mut edge = face.clone();
            edge.uv = [
                x0 as f32 * 16.0 / w,
                y0 as f32 * 16.0 / h,
                x1 as f32 * 16.0 / w,
                y1 as f32 * 16.0 / h,
            ];
            parts.push(Part::quad(corners, edge, material));
        }
    }
    parts
}

/// The images and shapes read and the maps named so far.
#[derive(Default)]
pub(super) struct Images {
    images: HashMap<String, Option<RgbaImage>>,
    maps: HashMap<i64, Option<String>>,
    pub(super) shapes: HashMap<&'static str, Option<Geometry>>,
}

impl Images {
    pub(super) fn get(&mut self, key: &str, sources: &Sources<'_>) -> Option<&RgbaImage> {
        self.images
            .entry(key.to_string())
            .or_insert_with(|| (sources.image)(key))
            .as_ref()
    }

    pub(super) fn map(&mut self, id: i64, sources: &Sources<'_>) -> Option<String> {
        self.maps
            .entry(id)
            .or_insert_with(|| (sources.map)(id))
            .clone()
    }
}

/// The face and the picture of a flat item, with its shine when it is an item's own picture and
/// not a block's.
pub(super) fn flat_picture(
    item: &Item,
    mut face: ModelFace,
    images: &mut Images,
    sources: &Sources<'_>,
    details: &mut Details,
) -> Option<(ModelFace, RgbaImage)> {
    let image = images.get(&face.image, sources)?.clone();
    if face.image.starts_with("textures/items/")
        && let Some((key, made)) =
            shine::shone(item, shine::Of::Item(16), &image, images, sources, details)
    {
        face.image = key;
        return Some((face, made));
    }
    Some((face, image))
}

/// The parts of an item, half their depth and, for a map, its id.
type Local = (Vec<Part>, f32, Option<Option<i64>>);

/// The parts of `item` about the origin with their front towards +z, and half their depth.
fn local(
    item: &Item,
    (flat, block, shield): (f32, f32, f32),
    glow: bool,
    sources: &Sources<'_>,
    images: &mut Images,
    details: &mut Details,
) -> Option<Local> {
    let has = |key: &str| (sources.has_image)(key);
    let mut material = Material::plain(Opacity::Cutout);
    if glow {
        material.emission = GLOW_LEVEL;
    }
    match item_picture(item, &has, sources.block_model)? {
        ItemPicture::Flat(face) => {
            let (face, image) = flat_picture(item, *face, images, sources, details)?;
            Some((slab(&face, &image, flat, material), flat / 32.0, None))
        }
        ItemPicture::Solid(mut parts) => {
            for part in &mut parts {
                part.material.emission = material.emission;
                if let Shape::Quad { corners, .. } = &mut part.shape {
                    *corners = corners.map(|c| c.map(|v| (v - 8.0) * block / 16.0));
                }
            }
            Some((parts, block / 2.0, None))
        }
        ItemPicture::Shield => {
            let (parts, depth) =
                held::shield_upright(item, shield, material, images, sources, details)?;
            Some((parts, depth, None))
        }
        ItemPicture::Map(id) => Some((Vec::new(), 0.0, Some(id))),
    }
}

/// Where the local axes of an item point: right and up as the viewer sees them, and towards the
/// viewer.
type Basis = [[f32; 3]; 3];

/// The basis of a viewer in front of the side `front`. On a floor the picture's top is to the
/// north, under a ceiling to the south.
fn basis(front: Face) -> Basis {
    let out = |f: Face| {
        let (x, y, z) = face_offset(f);
        [x, y, z].map(|v| v as f32)
    };
    let up = out(match front {
        Face::Up => Face::North,
        Face::Down => Face::South,
        _ => Face::Up,
    });
    let n = out(front);
    let right = [
        up[1] * n[2] - up[2] * n[1],
        up[2] * n[0] - up[0] * n[2],
        up[0] * n[1] - up[1] * n[0],
    ];
    [right, up, n]
}

/// Turns the local parts clockwise by `degrees` as the viewer sees them and puts their origin
/// at `centre` of the cell.
fn place(mut parts: Vec<Part>, degrees: f32, [right, up, n]: Basis, centre: [f32; 3]) -> Vec<Part> {
    let (s, c) = degrees.to_radians().sin_cos();
    for part in &mut parts {
        if let Shape::Quad { corners, .. } = &mut part.shape {
            *corners = corners.map(|[x, y, z]| {
                let (x, y) = (x * c + y * s, -x * s + y * c);
                // Rounded so that equal turns give equal models.
                std::array::from_fn(|a| {
                    let v = centre[a] + right[a] * x + up[a] * y + n[a] * z;
                    (v * 4096.0).round() / 4096.0
                })
            });
        }
    }
    parts
}

/// The point `from_middle` of the cell towards the side of `basis`'s front.
fn towards(basis: &Basis, from_middle: f32) -> [f32; 3] {
    basis[2].map(|v| 8.0 + v * from_middle)
}

fn count_missing(item: &Item, details: &mut Details) {
    *details.missing.entry(item.name.clone()).or_default() += 1;
}

/// The clockwise degrees of a map's picture: a quarter turn for each step of 45 degrees.
fn map_turn(rotation: f32) -> f32 {
    let steps = (rotation / 45.0).round() as i32;
    steps.rem_euclid(4) as f32 * 90.0
}

/// The item in a frame, `rotation` degrees turned.
pub(super) fn frame(
    pos: [i32; 3],
    (glow, item, rotation): (bool, &Item, f32),
    states: &[BlockState],
    sources: &Sources<'_>,
    images: &mut Images,
    details: &mut Details,
) -> Option<Detail> {
    let state = states
        .iter()
        .find(|s| matches!(short_name(s), "frame" | "glow_frame"))?;
    let at = basis(frame_front(state)?);
    let shown = local(item, FRAME_SIZES, glow, sources, images, details);
    let Some((mut parts, depth, map)) = shown else {
        count_missing(item, details);
        return None;
    };
    let mut turned = rotation;
    let from_wall = if let Some(id) = map {
        // A map covers the whole side of the block.
        let mut material = Material::plain(Opacity::Cutout);
        if glow {
            material.emission = GLOW_LEVEL;
        }
        let picture = id.and_then(|id| images.map(id, sources));
        // The paper alone stays upright.
        turned = picture.as_ref().map_or(0.0, |_| map_turn(rotation));
        parts = vec![Part::quad(
            [
                [-8.0, 8.0, 0.0],
                [8.0, 8.0, 0.0],
                [8.0, -8.0, 0.0],
                [-8.0, -8.0, 0.0],
            ],
            ModelFace::new(picture.as_deref().unwrap_or(held::PAPER)),
            material,
        )];
        MAP_AT
    } else {
        PLATE + depth
    };
    Some(Detail {
        cell: pos,
        replace: false,
        parts: place(parts, turned, at, towards(&at, from_wall - 8.0)),
    })
}

/// The items of a shelf; the first slot is on the left of a viewer in front.
pub(super) fn shelf(
    pos: [i32; 3],
    items: &[Option<Item>; 3],
    states: &[BlockState],
    sources: &Sources<'_>,
    images: &mut Images,
    details: &mut Details,
) -> Option<Detail> {
    let state = states.iter().find(|s| short_name(s).ends_with("_shelf"))?;
    let at = basis(cardinal_front(state)?);
    let mut parts = Vec::new();
    for (slot, item) in items.iter().enumerate() {
        let Some(item) = item else { continue };
        let shown = local(item, SHELF_SIZES, false, sources, images, details);
        let shown = shown.and_then(|(own, _, map)| match map {
            Some(id) => held::map_sheet(id, SHELF_SIZES.0, false, images, sources),
            None => Some(own),
        });
        let Some(own) = shown else {
            count_missing(item, details);
            continue;
        };
        let mut centre = towards(&at, SHELF_FRONT);
        let along = (slot as f32 - 1.0) * SHELF_STEP;
        for (c, r) in centre.iter_mut().zip(at[0]) {
            *c += r * along;
        }
        parts.extend(place(own, 0.0, at, centre));
    }
    (!parts.is_empty()).then_some(Detail {
        cell: pos,
        replace: false,
        parts,
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{no_blocks, sources_with};
    use super::*;
    use crate::font::tests::made_up;
    use world::PropValue;

    fn item(name: &str) -> Item {
        Item {
            name: format!("minecraft:{name}"),
            damage: 0,
            count: 1,
            block: None,
            map_id: None,
            custom_colour: None,
            trim: None,
            enchanted: false,
            cloth: None,
        }
    }

    /// A 4 x 4 picture with only its top left pixel opaque.
    fn dot(_: &str) -> Option<RgbaImage> {
        let mut pixels = vec![0; 64];
        pixels[..4].copy_from_slice(&[255; 4]);
        Some(RgbaImage {
            width: 4,
            height: 4,
            pixels,
        })
    }

    /// The middle of the box around all corners.
    fn middle(parts: &[Part]) -> [f32; 3] {
        let corners: Vec<[f32; 3]> = parts
            .iter()
            .flat_map(|p| match &p.shape {
                Shape::Quad { corners, .. } => corners.to_vec(),
                _ => panic!("quads"),
            })
            .collect();
        std::array::from_fn(|a| {
            let lo = corners.iter().fold(f32::MAX, |m, c| m.min(c[a]));
            let hi = corners.iter().fold(f32::MIN, |m, c| m.max(c[a]));
            (lo + hi) / 2.0
        })
    }

    #[test]
    fn a_slab_has_a_front_a_back_and_edges_around_the_picture() {
        let face = ModelFace::new("x");
        let parts = slab(
            &face,
            &dot("x").unwrap(),
            8.0,
            Material::plain(Opacity::Cutout),
        );
        assert_eq!(parts.len(), 6);
        let lines = RgbaImage {
            width: 4,
            height: 4,
            pixels: vec![255; 64],
        };
        // Full: one run per side.
        assert_eq!(outline(&lines).map(|r| r.len()), [1; 4]);
    }

    #[test]
    fn a_frame_item_turns_clockwise_on_every_side() {
        let mut font = made_up();
        let sources = sources_with(&mut font, &dot, &no_blocks);
        // Which way the axes point is checked in the test of the bases below.
        for facing in 0..6 {
            let states = [BlockState::new(
                "minecraft:frame".to_string(),
                vec![("facing_direction".to_string(), PropValue::Int(facing))],
            )];
            let at = basis(frame_front(&states[0]).unwrap());
            // The dot is at the top left; clockwise it goes on in steps of 45 degrees.
            let r = 3.0 * std::f32::consts::SQRT_2;
            for step in 0..8 {
                let mut images = Images::default();
                let mut details = Details::default();
                let shown = frame(
                    [0; 3],
                    (false, &item("thing"), 45.0 * step as f32),
                    &states,
                    &sources,
                    &mut images,
                    &mut details,
                )
                .unwrap();
                // The edges surround the opaque pixel, 2 wide in a slab of 8.
                let got = middle(&shown.parts[2..]);
                let angle = std::f32::consts::FRAC_PI_4 * (3.0 - step as f32);
                let want: [f32; 3] = std::array::from_fn(|a| {
                    towards(&at, 0.75 - 8.0)[a]
                        + at[0][a] * r * angle.cos()
                        + at[1][a] * r * angle.sin()
                });
                // The box around turned edges is centred on the turned pixel.
                assert!(
                    (0..3).all(|a| (got[a] - want[a]).abs() < 1e-2),
                    "{facing} {step}: {got:?} {want:?}"
                );
            }
        }
    }

    #[test]
    fn a_map_turns_a_quarter_for_each_step() {
        let turns: Vec<f32> = (0..8).map(|s| map_turn(45.0 * s as f32)).collect();
        assert_eq!(turns[4..], turns[..4]);
        for step in 1..4 {
            assert_eq!(turns[step], (turns[0] + 90.0 * step as f32) % 360.0);
        }
        assert_eq!(map_turn(135.0), map_turn(315.0));

        let mut font = made_up();
        let mut sources = sources_with(&mut font, &dot, &no_blocks);
        sources.map = &|id| (id == 5).then(|| "world/map/5".to_string());
        let states = [BlockState::new(
            "minecraft:frame".to_string(),
            vec![("facing_direction".to_string(), PropValue::Int(3))],
        )];
        for (id, image) in [(5, "world/map/5"), (6, held::PAPER)] {
            let mut map = item("filled_map");
            map.map_id = Some(id);
            let shown = frame(
                [0; 3],
                (false, &map, 135.0),
                &states,
                &sources,
                &mut Images::default(),
                &mut Details::default(),
            )
            .unwrap();
            assert_eq!(shown.parts.len(), 1);
            assert!(shown.parts[0].model_faces().all(|f| f.image == image));
        }
    }

    #[test]
    fn pictures_on_a_wall_floor_and_ceiling_face_their_viewer() {
        for (front, right, up) in [
            (Face::South, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            (Face::North, [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            (Face::East, [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
            (Face::Up, [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
            (Face::Down, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ] {
            let [r, u, _] = basis(front);
            assert_eq!((r, u), (right, up), "{front:?}");
        }
    }

    #[test]
    fn shelf_slots_go_from_the_viewers_left() {
        let mut font = made_up();
        let sources = sources_with(&mut font, &dot, &no_blocks);
        for (direction, axis, sign) in [("south", 0, 1.0), ("north", 0, -1.0), ("east", 2, -1.0)] {
            let states = [BlockState::new(
                "minecraft:oak_shelf".to_string(),
                vec![(
                    "minecraft:cardinal_direction".to_string(),
                    PropValue::Str(direction.to_string()),
                )],
            )];
            let at = |slot: usize| {
                let mut items = [None, None, None];
                items[slot] = Some(item("thing"));
                let mut details = Details::default();
                let shown = shelf(
                    [0; 3],
                    &items,
                    &states,
                    &sources,
                    &mut Images::default(),
                    &mut details,
                )
                .unwrap();
                middle(&shown.parts[..2])[axis]
            };
            for slot in 0..3 {
                let want = 8.0 + sign * (slot as f32 - 1.0) * SHELF_STEP;
                assert!((at(slot) - want).abs() < 1e-2, "{direction} {slot}");
            }
        }
    }

    #[test]
    fn names_find_their_images_and_the_rest_are_counted() {
        for (name, image) in [
            ("iron_sword", "iron_sword"),
            ("golden_sword", "gold_sword"),
            ("wheat_seeds", "seeds_wheat"),
            ("cooked_cod", "fish_cooked"),
            ("red_dye", "dye_powder_red"),
        ] {
            let wanted = format!("textures/items/{image}");
            let got = item_picture(&item(name), &|k| k == wanted, &no_blocks);
            assert_eq!(
                got,
                Some(ItemPicture::Flat(Box::new(ModelFace::new(wanted))))
            );
        }
        assert_eq!(
            item_picture(&item("filled_map"), &|_| false, &no_blocks),
            Some(ItemPicture::Map(None))
        );
        assert_eq!(item_picture(&item("skull"), &|_| false, &no_blocks), None);
    }
}
