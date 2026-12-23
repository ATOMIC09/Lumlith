//! For the views that read block states only: what a block shows beyond its state travels in two
//! properties of our own. What is written into them and what is read back is decided here alone,
//! and [`model`] turns it into parts with the code the 3D scene uses.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, PoisonError, RwLock};

use blocks::{Family, Model, Part};
use world::{BlockState, PropValue};

use crate::atlas::load_texture;
use crate::details::{self, Sources, block_details};
use crate::entities::{BannerPattern, BlockEntity, BlockEntityKind, Item, OtherEntity, SignSide};
use crate::font::Font;
use crate::models::{build_model, build_model_in, heads, sign_kind};
use crate::packs::{PackStack, RgbaImage};

/// The property with the data of the block itself. It is never in a world's own states.
pub const DATA: &str = "chunkray:data";
/// The property with the blocks above and below whose parts reach into this cell.
pub const REACH: &str = "chunkray:reach";
/// The name of an air cell that shows such parts. It holds no block: views give it no name and
/// its neighbours take it for air.
pub const AIR: &str = "chunkray:air";

/// What the models of marked states share: the sign font and the pictures made for them.
#[derive(Default)]
pub(crate) struct ViewCache {
    font: Mutex<Option<Font>>,
    images: RwLock<HashMap<String, RgbaImage>>,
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
        || matches!(name, "frame" | "glow_frame")
        || name.ends_with("_banner")
        || name.ends_with("_shelf")
        || name.ends_with("shulker_box")
        || heads::handles(name)
        || sign_kind(name).is_some()
}

/// Where the parts of a block reach beyond its own cell, as a step in y: banners and the necks of
/// decorated pots do.
pub(crate) fn reach_of(state: &BlockState) -> Option<i32> {
    match short(&state.name) {
        "standing_banner" | "decorated_pot" => Some(1),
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
        _ => return None,
    };
    data.0.is_empty().then_some((kind, map))
}

/// A block whose parts reach into another cell.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Source {
    /// The step in y from the block to the cell it reaches into.
    pub(crate) step: i32,
    /// Its state, without marks.
    pub(crate) state: BlockState,
    /// Its value of [`DATA`].
    pub(crate) data: String,
}

/// The value of [`REACH`] for these blocks.
pub(crate) fn reach_value(sources: &[Source]) -> String {
    let mut out = Out::default();
    for source in sources {
        out.num(source.step);
        out.state(&source.state);
        out.text(&source.data);
    }
    out.0
}

fn read_reach(value: &str) -> Option<Vec<Source>> {
    let mut data = In(value);
    let mut out = Vec::new();
    while !data.0.is_empty() {
        out.push(Source {
            step: data.num()?,
            state: data.state()?,
            data: data.text()?.to_string(),
        });
    }
    Some(out)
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
    let found = {
        let mut font = stack
            .view
            .font
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let font = font.get_or_insert_with(|| Font::from_packs(stack.dir(), stack));
        let mut sources = Sources {
            font,
            has_image: &|key| stack.files.contains_key(key),
            image: &|key| load_texture(stack, key).ok(),
            map: &|_| map.clone(),
            block_model: &|state| build_model(stack, state),
        };
        block_details(
            std::slice::from_ref(&entity),
            |pos| (pos == [0; 3]).then_some((&states[..], model)),
            &mut sources,
            || false,
        )
    };
    if !found.images.is_empty() {
        let mut images = stack
            .view
            .images
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        images.extend(found.images);
    }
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
    // The order of the 3D scene: the block below, the cell's own, the block above.
    let sources = value(REACH).and_then(read_reach).unwrap_or_default();
    let (mut below, mut above) = (Vec::new(), Vec::new());
    for source in sources {
        let block = build_model(stack, &source.state).1;
        let found = detail_parts(stack, &source.state, &block, &source.data, source.step);
        let list = if source.step > 0 {
            &mut below
        } else {
            &mut above
        };
        list.extend(found.into_iter().flat_map(|(_, parts)| parts));
    }
    let (replace, own) = own.unwrap_or_default();
    if replace {
        model.parts.clear();
    }
    model.parts.extend(below);
    model.parts.extend(own);
    model.parts.extend(above);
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
        let source = Source {
            step: -1,
            state: state("wall_banner"),
            data: "d".into(),
        };
        assert_eq!(
            read_reach(&reach_value(std::slice::from_ref(&source))),
            Some(vec![source])
        );
    }
}
