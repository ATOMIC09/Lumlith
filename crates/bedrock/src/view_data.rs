//! For the views that read block states only: what a block shows beyond its state travels in two
//! properties of our own. What is written into them and what is read back is decided here alone,
//! and [`model`] turns it into parts with the code the 3D scene uses.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};

use blocks::{Family, Model, Part};
use world::{BlockState, PropValue};

use crate::atlas::load_texture;
use crate::details::{self, Details, Sources, StandFiles, Stands, block_details, stand_place};
use crate::entities::{
    ArmorStand, BannerPattern, BlockEntity, BlockEntityKind, Item, OtherEntity, SignSide,
};
use crate::font::Font;
use crate::models::{build_model, build_model_in, heads, sign_kind};
use crate::packs::{PackStack, RgbaImage, read_latest};

/// The property with the data of the block itself. It is never in a world's own states.
pub const DATA: &str = "chunkray:data";
/// The property with the blocks and armor stands whose parts reach into this cell.
pub const REACH: &str = "chunkray:reach";
/// The name of an air cell that shows such parts. It holds no block: views give it no name and
/// its neighbours take it for air.
pub const AIR: &str = "chunkray:air";

/// The parts of a stand, each with the cell it lies in, counted from the stand's cell.
type StandParts = Arc<Vec<([i32; 3], Part)>>;

/// What the models of marked states share: the sign font, the pictures made for them and the
/// armor stands built so far.
#[derive(Default)]
pub(crate) struct ViewCache {
    font: Mutex<Option<Font>>,
    images: RwLock<HashMap<String, RgbaImage>>,
    stand_files: OnceLock<StandFiles>,
    /// By the data of the stand.
    stands: RwLock<HashMap<String, StandParts>>,
}

impl ViewCache {
    /// The made picture of this key.
    pub(crate) fn image(&self, key: &str) -> Option<RgbaImage> {
        let images = self.images.read().unwrap_or_else(PoisonError::into_inner);
        images.get(key).cloned()
    }
}

impl fmt::Debug for ViewCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ViewCache")
    }
}

fn short(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// Whether a block of this state may have data that [`data_of`] keeps.
pub(crate) fn can_hold(state: &BlockState) -> bool {
    let name = short(&state.name);
    name == "bed"
        || matches!(name, "flower_pot" | "decorated_pot")
        || matches!(name, "lectern" | "enchanting_table")
        || matches!(name, "frame" | "glow_frame")
        || name.ends_with("_banner")
        || name.ends_with("_shelf")
        || name.ends_with("shulker_box")
        || heads::handles(name)
        || sign_kind(name).is_some()
}

/// Where the parts of a block reach beyond its own cell, as a step in y: banners, books and the
/// necks of decorated pots do.
pub(crate) fn reach_of(state: &BlockState) -> Option<i32> {
    match short(&state.name) {
        "standing_banner" | "decorated_pot" | "lectern" | "enchanting_table" => Some(1),
        "wall_banner" => Some(-1),
        _ => None,
    }
}

/// Text made of numbers (`7;`) and strings with their length (`3:abc`).
#[derive(Default)]
struct Out(String);

impl Out {
    fn num(&mut self, v: impl Into<i64>) {
        self.0.push_str(&format!("{};", v.into()));
    }

    fn text(&mut self, s: &str) {
        self.0.push_str(&format!("{}:{s}", s.len()));
    }

    fn state(&mut self, state: &BlockState) {
        self.text(&state.name);
        self.num(state.properties.len() as i64);
        for (name, value) in &state.properties {
            self.text(name);
            match value {
                PropValue::Bool(v) => {
                    self.num(0);
                    self.num(*v);
                }
                PropValue::Int(v) => {
                    self.num(1);
                    self.num(*v);
                }
                PropValue::Str(v) => {
                    self.num(2);
                    self.text(v);
                }
            }
        }
    }

    /// An item slot with the image name of its map's picture, if it shows one.
    fn item(&mut self, item: Option<&Item>, map: Option<&str>) {
        self.num(item.is_some());
        let Some(item) = item else { return };
        self.text(&item.name);
        self.num(map.is_some());
        if let Some(name) = map {
            self.text(name);
        }
        self.num(item.block.is_some());
        if let Some(block) = &item.block {
            self.state(block);
        }
    }
}

/// Reads what [`Out`] wrote; `None` for anything else.
struct In<'a>(&'a str);

impl<'a> In<'a> {
    fn num<T: TryFrom<i64>>(&mut self) -> Option<T> {
        let (number, rest) = self.0.split_once(';')?;
        self.0 = rest;
        number.parse::<i64>().ok()?.try_into().ok()
    }

    fn flag(&mut self) -> Option<bool> {
        match self.num::<u8>()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    fn text(&mut self) -> Option<&'a str> {
        let (length, rest) = self.0.split_once(':')?;
        let length = length.parse().ok()?;
        let text = rest.get(..length)?;
        self.0 = &rest[length..];
        Some(text)
    }

    fn state(&mut self) -> Option<BlockState> {
        let name = self.text()?;
        let count: u8 = self.num()?;
        let properties = (0..count)
            .map(|_| {
                let property = self.text()?.to_string();
                let value = match self.num::<u8>()? {
                    0 => PropValue::Bool(self.flag()?),
                    1 => PropValue::Int(self.num()?),
                    2 => PropValue::Str(self.text()?.to_string()),
                    _ => return None,
                };
                Some((property, value))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(BlockState::new(name, properties))
    }

    /// An item slot with the image name of its map; the outer `None` is unreadable, the inner one
    /// empty. A map with a picture gets an id that stands for that name.
    fn item(&mut self) -> Option<Option<(Item, Option<String>)>> {
        if !self.flag()? {
            return Some(None);
        }
        let name = self.text()?.to_string();
        let map = if self.flag()? {
            Some(self.text()?.to_string())
        } else {
            None
        };
        let block = if self.flag()? {
            Some(self.state()?)
        } else {
            None
        };
        let item = Item {
            name,
            damage: 0,
            count: 1,
            block,
            map_id: map.is_some().then_some(0),
            custom_colour: None,
            trim: None,
            enchanted: false,
        };
        Some(Some((item, map)))
    }
}

/// What the block of `state` shows of its block entity `kind`, as the value of [`DATA`]; `None`
/// when the state alone already shows it all. `map` gives the image name of a map by its id.
pub(crate) fn data_of(
    kind: &BlockEntityKind,
    state: &BlockState,
    map: &dyn Fn(i64) -> Option<String>,
) -> Option<String> {
    let name = short(&state.name);
    let mut out = Out::default();
    match kind {
        // A red bed is what the state shows.
        BlockEntityKind::Bed { colour } if name == "bed" && *colour != 14 && *colour < 16 => {
            out.text("bed");
            out.num(*colour);
        }
        BlockEntityKind::Sign { front, back, .. } if sign_kind(name).is_some() => {
            let blank = |side: &SignSide| side.lines.iter().all(String::is_empty);
            if blank(front) && blank(back) {
                return None;
            }
            out.text("sign");
            for side in [front, back] {
                if blank(side) {
                    out.num(0);
                    continue;
                }
                out.num(side.lines.len() as i64);
                for line in &side.lines {
                    out.text(line);
                }
                out.num(side.colour);
                out.num(side.glow);
            }
        }
        BlockEntityKind::Banner {
            base,
            ominous,
            patterns,
        } if name.ends_with("_banner") => {
            out.text("banner");
            out.num(*ominous);
            if !*ominous {
                out.num(*base);
                out.num(patterns.len() as i64);
                for pattern in patterns {
                    out.text(&pattern.code);
                    out.num(pattern.colour);
                }
            }
        }
        BlockEntityKind::Frame {
            glow,
            item: Some(item),
            rotation,
        } if matches!(name, "frame" | "glow_frame") => {
            out.text("frame");
            out.num(*glow);
            out.num(rotation.to_bits());
            // The name, not the id: it differs when the picture does.
            out.item(Some(item), item.map_id.and_then(map).as_deref());
        }
        BlockEntityKind::Shelf { items }
            if name.ends_with("_shelf") && items.iter().any(Option::is_some) =>
        {
            out.text("shelf");
            for item in items.iter() {
                // Maps on shelves stay plain paper.
                out.item(item.as_ref(), None);
            }
        }
        BlockEntityKind::Skull {
            skull_type,
            rotation,
        } if heads::handles(name) => {
            out.text("skull");
            out.num(*skull_type);
            out.num(rotation.to_bits());
        }
        BlockEntityKind::Other(OtherEntity {
            facing: Some(facing),
            ..
        }) if name.ends_with("shulker_box") && *facing != 1 && *facing < 6 => {
            out.text("shulker");
            out.num(*facing);
        }
        BlockEntityKind::FlowerPot { plant: Some(plant) } if name == "flower_pot" => {
            out.text("pot");
            out.state(plant);
        }
        BlockEntityKind::Lectern { book: true } if name == "lectern" => out.text("lectern"),
        BlockEntityKind::EnchantTable { turn } if name == "enchanting_table" => {
            out.text("table");
            out.num(turn.to_bits());
        }
        // Also without sherds: the block state shows no neck.
        BlockEntityKind::DecoratedPot { sherds, .. } if name == "decorated_pot" => {
            out.text("sherds");
            out.num(sherds.len() as i64);
            for sherd in sherds {
                out.text(sherd);
            }
        }
        _ => return None,
    }
    Some(out.0)
}

/// The block entity kind a value of [`DATA`] stands for, and the image name of the map in it.
fn read(value: &str) -> Option<(BlockEntityKind, Option<String>)> {
    let mut data = In(value);
    let mut map = None;
    let kind = match data.text()? {
        "bed" => BlockEntityKind::Bed {
            colour: data.num()?,
        },
        "sign" => {
            let mut side = || {
                let count: u16 = data.num()?;
                let lines = (0..count)
                    .map(|_| data.text().map(str::to_string))
                    .collect::<Option<Vec<_>>>()?;
                let (colour, glow) = if count == 0 {
                    (0, false)
                } else {
                    (data.num()?, data.flag()?)
                };
                Some(SignSide {
                    lines,
                    colour,
                    glow,
                })
            };
            BlockEntityKind::Sign {
                hanging: false,
                front: side()?,
                back: side()?,
                waxed: false,
            }
        }
        "banner" => {
            let ominous = data.flag()?;
            let (mut base, mut patterns) = (0, Vec::new());
            if !ominous {
                base = data.num()?;
                let count: u16 = data.num()?;
                for _ in 0..count {
                    patterns.push(BannerPattern {
                        code: data.text()?.to_string(),
                        colour: data.num()?,
                    });
                }
            }
            BlockEntityKind::Banner {
                base,
                ominous,
                patterns,
            }
        }
        "frame" => {
            let glow = data.flag()?;
            let rotation = f32::from_bits(data.num()?);
            let item = data.item()?.map(|(item, name)| {
                map = name;
                item
            });
            BlockEntityKind::Frame {
                glow,
                rotation,
                item,
            }
        }
        "shelf" => {
            let mut slot = || Some(data.item()?.map(|(item, _)| item));
            BlockEntityKind::Shelf {
                items: Box::new([slot()?, slot()?, slot()?]),
            }
        }
        "skull" => BlockEntityKind::Skull {
            skull_type: data.num()?,
            rotation: f32::from_bits(data.num()?),
        },
        "shulker" => BlockEntityKind::Other(OtherEntity {
            id: "ShulkerBox".to_string(),
            facing: Some(data.num()?),
        }),
        "sherds" => {
            let count: u8 = data.num()?;
            let sherds = (0..count)
                .map(|_| data.text().map(str::to_string))
                .collect::<Option<Vec<_>>>()?;
            BlockEntityKind::DecoratedPot { sherds, item: None }
        }
        "pot" => BlockEntityKind::FlowerPot {
            plant: Some(data.state()?),
        },
        "lectern" => BlockEntityKind::Lectern { book: true },
        "table" => BlockEntityKind::EnchantTable {
            turn: f32::from_bits(data.num()?),
        },
        _ => return None,
    };
    data.0.is_empty().then_some((kind, map))
}

/// Something whose parts reach into a cell.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Source {
    /// A block `step` in y from the cell, seen from the block: its state without marks and its
    /// value of [`DATA`].
    Block {
        step: i32,
        state: BlockState,
        data: String,
    },
    /// An armor stand whose cell is `offset` before this one, and its [`stand_data`].
    Stand { offset: [i32; 3], data: String },
}

/// The value of [`REACH`] for these sources.
pub(crate) fn reach_value(sources: &[Source]) -> String {
    let mut out = Out::default();
    for source in sources {
        match source {
            Source::Block { step, state, data } => {
                out.num(0);
                out.num(*step);
                out.state(state);
                out.text(data);
            }
            Source::Stand { offset, data } => {
                out.num(1);
                for v in offset {
                    out.num(*v);
                }
                out.text(data);
            }
        }
    }
    out.0
}

fn read_reach(value: &str) -> Option<Vec<Source>> {
    let mut data = In(value);
    let mut out = Vec::new();
    while !data.0.is_empty() {
        out.push(if data.flag()? {
            Source::Stand {
                offset: [data.num()?, data.num()?, data.num()?],
                data: data.text()?.to_string(),
            }
        } else {
            Source::Block {
                step: data.num()?,
                state: data.state()?,
                data: data.text()?.to_string(),
            }
        });
    }
    Some(out)
}

/// All that the parts of a stand depend on: its place within its cell, its yaw, its pose and
/// what it wears and holds.
pub(crate) fn stand_data(stand: &ArmorStand) -> String {
    let mut out = Out::default();
    for v in stand_place(stand).1 {
        out.num(v.to_bits());
    }
    out.num(stand.yaw.to_bits());
    out.num(stand.pose);
    for slot in &stand.armor {
        out.num(slot.is_some());
        let Some(item) = slot else { continue };
        out.text(&item.name);
        out.num(item.custom_colour.is_some());
        if let Some(colour) = item.custom_colour {
            out.num(colour);
        }
        // The number of an old `skull`.
        out.num(item.damage);
        out.num(item.trim.is_some());
        if let Some((pattern, material)) = &item.trim {
            out.text(pattern);
            out.text(material);
        }
    }
    for hand in [&stand.main_hand, &stand.off_hand] {
        out.item(hand.as_ref(), None);
    }
    out.0
}

/// The stand [`stand_data`] stands for, without its position, and its place within its cell.
fn read_stand(value: &str) -> Option<(ArmorStand, [f32; 3])> {
    let mut data = In(value);
    let mut float = || Some(f32::from_bits(data.num()?));
    let at = [float()?, float()?, float()?];
    let yaw = float()?;
    let pose = data.num()?;
    let mut armor = [None, None, None, None];
    for slot in &mut armor {
        if !data.flag()? {
            continue;
        }
        let name = data.text()?.to_string();
        let custom_colour = if data.flag()? {
            Some(data.num()?)
        } else {
            None
        };
        let damage = data.num()?;
        let trim = if data.flag()? {
            Some((data.text()?.to_string(), data.text()?.to_string()))
        } else {
            None
        };
        *slot = Some(Item {
            name,
            damage,
            count: 1,
            block: None,
            map_id: None,
            custom_colour,
            trim,
            enchanted: false,
        });
    }
    let mut hand = || Some(data.item()?.map(|(item, _)| item));
    let (main_hand, off_hand) = (hand()?, hand()?);
    let stand = ArmorStand {
        pos: [0.0; 3],
        yaw,
        armor,
        main_hand,
        off_hand,
        pose,
    };
    data.0.is_empty().then_some((stand, at))
}

/// What the parts of details are made with in a view; `map` is the image name of a framed map.
fn with_sources<R>(
    stack: &PackStack,
    map: Option<String>,
    build: impl FnOnce(&mut Sources<'_>) -> R,
) -> R {
    let mut font = stack
        .view
        .font
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let font = font.get_or_insert_with(|| Font::from_packs(stack.dir(), stack));
    build(&mut Sources {
        font,
        has_image: &|key| stack.files.contains_key(key),
        image: &|key| load_texture(stack, key).ok(),
        map: &|_| map.clone(),
        block_model: &|state| build_model(stack, state),
    })
}

/// Keeps the pictures made for `details`, so that they can be read by their keys.
fn keep_images(stack: &PackStack, details: &mut Details) {
    if !details.images.is_empty() {
        let mut images = stack
            .view
            .images
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        images.extend(std::mem::take(&mut details.images));
    }
}

/// The parts of the stand of a [`stand_data`] value, cell by cell, built once. None for a value
/// that cannot be read.
pub(crate) fn stand_parts(stack: &PackStack, data: &str) -> StandParts {
    let built = &stack.view.stands;
    let known = built.read().unwrap_or_else(PoisonError::into_inner);
    if let Some(parts) = known.get(data) {
        return Arc::clone(parts);
    }
    drop(known);
    let mut details = Details::default();
    let parts = read_stand(data).and_then(|(stand, at)| {
        let read = |path: &str| read_latest(stack.dir(), stack, path);
        let files = stack
            .view
            .stand_files
            .get_or_init(|| StandFiles::load(&read));
        with_sources(stack, None, |sources| {
            let mut stands = Stands::new(files, &read, sources)?;
            Some(stands.parts(&stand, at, &mut details))
        })
    });
    keep_images(stack, &mut details);
    let parts = Arc::new(
        parts
            .iter()
            .flatten()
            .flat_map(details::spread)
            .collect::<Vec<_>>(),
    );
    let mut known = built.write().unwrap_or_else(PoisonError::into_inner);
    known.insert(data.to_string(), Arc::clone(&parts));
    parts
}

/// Whether the state carries a mark that [`model`] reads.
pub(crate) fn marked(state: &BlockState) -> bool {
    state.name == AIR
        || state
            .properties
            .iter()
            .any(|(n, _)| n == DATA || n == REACH)
}

/// The parts a detail of the block of `state` and `model` puts into the cell `step` in y from it,
/// and whether the block's own parts give way to them.
fn detail_parts(
    stack: &PackStack,
    state: &BlockState,
    model: &Model,
    data: &str,
    step: i32,
) -> Option<(bool, Vec<Part>)> {
    let (kind, map) = read(data)?;
    let entity = BlockEntity { pos: [0; 3], kind };
    let states = [state.clone()];
    let mut found = with_sources(stack, map, |sources| {
        block_details(
            std::slice::from_ref(&entity),
            |pos| (pos == [0; 3]).then_some((&states[..], model)),
            sources,
            || false,
        )
    });
    keep_images(stack, &mut found);
    let detail = found.list.into_iter().next()?;
    let parts = detail
        .parts
        .iter()
        .flat_map(details::spread)
        .filter(|(offset, _)| *offset == [0, step, 0])
        .map(|(_, part)| part)
        .collect();
    Some((detail.replace && step == 0, parts))
}

/// The family and model of a marked state: the block without its marks, with what they add. A
/// mark that cannot be read adds nothing.
pub(crate) fn model(stack: &PackStack, state: &BlockState, ctx: u32) -> (Family, Model) {
    let mut plain = state.clone();
    plain.properties.retain(|(n, _)| n != DATA && n != REACH);
    let value = |name: &str| {
        state.properties.iter().find_map(|(n, v)| match v {
            PropValue::Str(v) if n == name => Some(v.as_str()),
            _ => None,
        })
    };
    let (family, mut model) = if state.name == AIR {
        (Family::Special, Model::air())
    } else {
        build_model_in(stack, &plain, ctx)
    };
    let own = value(DATA).and_then(|data| detail_parts(stack, &plain, &model, data, 0));
    // The order of the 3D scene: the block below, the cell's own, the block above, the stands.
    let sources = value(REACH).and_then(read_reach).unwrap_or_default();
    let (mut below, mut above, mut stands) = (Vec::new(), Vec::new(), Vec::new());
    for source in sources {
        match source {
            Source::Block { step, state, data } => {
                let block = build_model(stack, &state).1;
                let found = detail_parts(stack, &state, &block, &data, step);
                let list = if step > 0 { &mut below } else { &mut above };
                list.extend(found.into_iter().flat_map(|(_, parts)| parts));
            }
            Source::Stand { offset, data } => {
                let parts = stand_parts(stack, &data);
                let here = parts.iter().filter(|(cell, _)| *cell == offset);
                stands.extend(here.map(|(_, part)| part.clone()));
            }
        }
    }
    let (replace, own) = own.unwrap_or_default();
    if replace {
        model.parts.clear();
    }
    model.parts.extend(below);
    model.parts.extend(own);
    model.parts.extend(above);
    model.parts.extend(stands);
    (family, model)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(name: &str) -> BlockState {
        BlockState::new(format!("minecraft:{name}"), vec![])
    }

    fn item(name: &str, map_id: Option<i64>, block: Option<BlockState>) -> Item {
        Item {
            name: format!("minecraft:{name}"),
            damage: 0,
            count: 1,
            block,
            map_id,
            custom_colour: None,
            trim: None,
            enchanted: false,
        }
    }

    fn samples() -> Vec<(&'static str, BlockEntityKind)> {
        let side = |lines: &[&str], colour, glow| SignSide {
            lines: lines.iter().map(|l| l.to_string()).collect(),
            colour,
            glow,
        };
        let log = BlockState::new(
            "minecraft:oak_log",
            vec![
                ("axis".into(), PropValue::Str("y".into())),
                ("bit".into(), PropValue::Bool(true)),
                ("n".into(), PropValue::Int(-4)),
            ],
        );
        vec![
            ("bed", BlockEntityKind::Bed { colour: 3 }),
            (
                "standing_sign",
                BlockEntityKind::Sign {
                    hanging: false,
                    front: side(&["1:2;", "ประตู \u{a7}c"], 0xFF12_3456, true),
                    back: side(&[], 0, false),
                    waxed: false,
                },
            ),
            (
                "wall_banner",
                BlockEntityKind::Banner {
                    base: 4,
                    ominous: false,
                    patterns: vec![BannerPattern {
                        code: "bs".into(),
                        colour: 9,
                    }],
                },
            ),
            (
                "frame",
                BlockEntityKind::Frame {
                    glow: true,
                    item: Some(item("filled_map", Some(0), None)),
                    rotation: 45.5,
                },
            ),
            (
                "oak_shelf",
                BlockEntityKind::Shelf {
                    items: Box::new([None, Some(item("oak_log", None, Some(log))), None]),
                },
            ),
            (
                "skull",
                BlockEntityKind::Skull {
                    skull_type: -1,
                    rotation: -22.5,
                },
            ),
            (
                "red_shulker_box",
                BlockEntityKind::Other(OtherEntity {
                    id: "ShulkerBox".into(),
                    facing: Some(5),
                }),
            ),
            ("lectern", BlockEntityKind::Lectern { book: true }),
            (
                "enchanting_table",
                BlockEntityKind::EnchantTable { turn: -1.25 },
            ),
            (
                "decorated_pot",
                BlockEntityKind::DecoratedPot {
                    sherds: vec!["minecraft:brick".into(); 4],
                    item: None,
                },
            ),
            (
                "flower_pot",
                BlockEntityKind::FlowerPot {
                    plant: Some(state("poppy")),
                },
            ),
        ]
    }

    /// [`data_of`] where every map has a picture, named after its id.
    fn written(kind: &BlockEntityKind, state: &BlockState) -> Option<String> {
        data_of(kind, state, &|id| Some(format!("picture {id}")))
    }

    #[test]
    fn what_is_written_is_read_back() {
        for (name, kind) in samples() {
            let value = written(&kind, &state(name)).unwrap();
            assert!(can_hold(&state(name)));
            let picture = (name == "frame").then(|| "picture 0".to_string());
            assert_eq!(read(&value), Some((kind.clone(), picture)), "{value}");
            // A block of another kind takes nothing.
            assert_eq!(written(&kind, &state("stone")), None);
        }
    }

    #[test]
    fn what_the_state_shows_is_not_written() {
        let red = BlockEntityKind::Bed { colour: 14 };
        assert_eq!(written(&red, &state("bed")), None);
        let empty = BlockEntityKind::Shelf {
            items: Box::new([None, None, None]),
        };
        assert_eq!(written(&empty, &state("oak_shelf")), None);
    }

    #[test]
    fn broken_values_are_not_read() {
        for (name, kind) in samples() {
            let value = written(&kind, &state(name)).unwrap();
            for end in 0..value.len() {
                if let Some(cut) = value.get(..end) {
                    assert_eq!(read(cut), None, "{cut}");
                }
            }
            assert_eq!(read(&format!("{value}x")), None);
        }
        for bad in ["9999999999:x", "3:bed400;", "4:sign65535;", "-1:", "ü;:"] {
            assert_eq!(read(bad), None, "{bad}");
            assert_eq!(read_reach(bad), None, "{bad}");
        }
        let sources = vec![
            Source::Block {
                step: -1,
                state: state("wall_banner"),
                data: "d".into(),
            },
            Source::Stand {
                offset: [-1, 2, 0],
                data: "s".into(),
            },
        ];
        assert_eq!(read_reach(&reach_value(&sources)), Some(sources));
    }

    #[test]
    fn a_stand_is_read_back_without_its_position() {
        let mut leather = item("leather_boots", None, None);
        leather.custom_colour = Some(0xFF12_3456);
        leather.trim = Some(("bolt".into(), "copper".into()));
        let block = item("bamboo", None, Some(state("bamboo")));
        let stand = ArmorStand {
            pos: [-3.5, 70.25, 16.0],
            yaw: -135.0,
            armor: [
                Some(item("dragon_head", None, None)),
                None,
                None,
                Some(leather),
            ],
            main_hand: Some(item("stick", None, None)),
            off_hand: Some(block),
            pose: 7,
        };
        let value = stand_data(&stand);
        let (read, at) = read_stand(&value).unwrap();
        assert_eq!(at, [8.0, 4.0, 0.0]);
        let pos = [0.0; 3];
        assert_eq!(read, ArmorStand { pos, ..stand });
        for end in 0..value.len() {
            assert!(read_stand(&value[..end]).is_none(), "{end}");
        }
    }
}
