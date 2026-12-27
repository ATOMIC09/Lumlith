//! What the block entities of a chunk say about its blocks.

use crate::message;
use crate::nbt::Tag;
use crate::stored::item_name;
use crate::things::{Data, Item, Side};

/// The dyes in the order of their numbers.
const DYES: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

/// The short names of banner patterns that were written before 1.20.5.
const OLD_PATTERNS: &str = "b:base bl:square_bottom_left br:square_bottom_right \
    tl:square_top_left tr:square_top_right bs:stripe_bottom ts:stripe_top ls:stripe_left \
    rs:stripe_right cs:stripe_center ms:stripe_middle drs:stripe_downright \
    dls:stripe_downleft ss:small_stripes cr:cross sc:straight_cross bt:triangle_bottom \
    tt:triangle_top bts:triangles_bottom tts:triangles_top ld:diagonal_left \
    rd:diagonal_up_right lud:diagonal_up_left rud:diagonal_right mc:circle mr:rhombus \
    vh:half_vertical vhr:half_vertical_right hh:half_horizontal hhb:half_horizontal_bottom \
    bo:border cbo:curly_border gra:gradient gru:gradient_up bri:bricks glb:globe cre:creeper \
    sku:skull flo:flower moj:mojang pig:piglin";

/// The most patterns of one banner that are kept.
const MAX_PATTERNS: usize = 64;

/// The items that shine without an enchantment.
const SHINING: [&str; 6] = [
    "enchanted_book",
    "enchanted_golden_apple",
    "nether_star",
    "experience_bottle",
    "written_book",
    "end_crystal",
];

/// The name without the namespace of the game.
pub(crate) fn short(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// An item of this data version; `None` for an empty slot.
pub(crate) fn item(tag: &Tag, version: i32) -> Option<Item> {
    let id = item_name(tag.get("id")?.as_str()?, version);
    let count = tag.get("count").or_else(|| tag.get("Count"));
    if id.is_empty() || id == "air" || count.and_then(Tag::as_int).is_some_and(|c| c <= 0) {
        return None;
    }
    let component = |name| tag.get("components").and_then(|c| c.get(name));
    let old = tag.get("tag");
    let map = component("minecraft:map_id")
        .or_else(|| old?.get("map"))
        .and_then(Tag::as_int);
    let colour = component("minecraft:dyed_color")
        .and_then(|c| c.as_int().or_else(|| c.get("rgb")?.as_int()))
        .or_else(|| old?.get("display")?.get("color")?.as_int())
        .map(|c| c as u32 & 0xFF_FFFF);
    let (base, patterns) = if id == "shield" {
        shield(tag)
    } else {
        Default::default()
    };
    Some(Item {
        id: id.to_owned(),
        map,
        colour,
        base,
        patterns,
        enchanted: shines(tag, id),
    })
}

/// Whether an item compound shines: by what says so outright, else by what it is, else by its
/// enchantments.
fn shines(tag: &Tag, id: &str) -> bool {
    let component = |name| tag.get("components").and_then(|c| c.get(name));
    let outright = component("minecraft:enchantment_glint_override").and_then(Tag::as_int);
    if let Some(shines) = outright {
        return shines != 0;
    }
    // A map of names to levels, under `levels` in some versions; a list before 1.20.5.
    let some = |list: &Tag| {
        let list = list.get("levels").unwrap_or(list);
        list.as_list().is_some_and(|l| !l.is_empty())
            || list
                .as_compound()
                .is_some_and(|c| c.iter().any(|(name, _)| name != "show_in_tooltip"))
    };
    let old = |name| tag.get("tag").and_then(|t| t.get(name));
    SHINING.contains(&id)
        || [
            component("minecraft:enchantments"),
            component("minecraft:stored_enchantments"),
            old("Enchantments"),
            old("StoredEnchantments"),
        ]
        .into_iter()
        .flatten()
        .any(some)
}

/// The base colour and patterns of a shield item.
fn shield(tag: &Tag) -> (Option<String>, Vec<(String, String)>) {
    let component = |name| tag.get("components").and_then(|c| c.get(name));
    let old = tag.get("tag").and_then(|t| t.get("BlockEntityTag"));
    let base = component("minecraft:base_color")
        .and_then(Tag::as_str)
        .and_then(dye)
        .or_else(|| {
            let number = usize::try_from(old?.get("Base")?.as_int()?).ok()?;
            DYES.get(number).copied()
        });
    let patterns = patterns(
        component("minecraft:banner_patterns"),
        old.and_then(|o| o.get("Patterns")),
    );
    (base.map(str::to_owned), patterns.unwrap_or_default())
}

fn dye(name: &str) -> Option<&'static str> {
    DYES.into_iter().find(|d| *d == name)
}

/// A side with its colour and glow, and no text yet.
fn side(colour: Option<&Tag>, glowing: Option<&Tag>) -> Side {
    let mut side = Side {
        glowing: glowing.and_then(Tag::as_int).is_some_and(|g| g != 0),
        ..Side::default()
    };
    if let Some(name) = colour.and_then(Tag::as_str).and_then(dye) {
        side.colour = name.to_owned();
    }
    side
}

fn sign(tag: &Tag, version: i32) -> Option<Data> {
    let new = |name: &str| {
        let Some(text) = tag.get(name) else {
            return Side::default();
        };
        let mut side = side(text.get("color"), text.get("has_glowing_text"));
        if let Some(lines) = text.get("messages").and_then(Tag::as_list) {
            for (line, stored) in side.lines.iter_mut().zip(lines) {
                *line = message::runs(stored, version);
            }
        }
        side
    };
    let (front, back) = if tag.get("front_text").is_some() || tag.get("back_text").is_some() {
        (new("front_text"), new("back_text"))
    } else {
        let mut front = side(tag.get("Color"), tag.get("GlowingText"));
        for (line, key) in front
            .lines
            .iter_mut()
            .zip(["Text1", "Text2", "Text3", "Text4"])
        {
            if let Some(stored) = tag.get(key) {
                *line = message::runs(stored, version);
            }
        }
        (front, Side::default())
    };
    let blank = |s: &Side| s.lines.iter().all(Vec::is_empty);
    (!blank(&front) || !blank(&back)).then_some(Data::Sign { front, back })
}

/// The text of every sign of a chunk that has some, front and back in one line, with its
/// position. `level` is the part of the chunk that holds its data.
pub(crate) fn sign_texts(level: &Tag, version: i32) -> Vec<([i32; 3], String)> {
    let list = level
        .get("block_entities")
        .or_else(|| level.get("TileEntities"))
        .and_then(Tag::as_list)
        .unwrap_or_default();
    let read = |tag: &Tag| {
        let id = tag.get("id").and_then(Tag::as_str)?;
        if Kind::of_id(id) != Some(Kind::Sign) {
            return None;
        }
        let number = |key| tag.get(key).and_then(Tag::as_int);
        let pos = [number("x")?, number("y")?, number("z")?];
        let Data::Sign { front, back } = sign(tag, version)? else {
            return None;
        };
        let lines = front.lines.iter().chain(&back.lines);
        let words: Vec<String> = lines
            .flat_map(|runs| {
                let line: String = runs.iter().map(|r| r.text.as_str()).collect();
                line.split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .collect();
        (!words.is_empty()).then(|| (pos, words.join(" ")))
    };
    list.iter().filter_map(read).collect()
}

fn old_pattern(code: &str) -> Option<&'static str> {
    OLD_PATTERNS
        .split_whitespace()
        .filter_map(|pair| pair.split_once(':'))
        .find(|(short, _)| *short == code)
        .map(|(_, name)| name)
}

fn pattern_of(value: &Tag) -> Option<&str> {
    value
        .as_str()
        .or_else(|| value.get("asset_id")?.as_str())
        .map(short)
}

/// The patterns of today's list or else of the older one; `None` without either.
fn patterns(new: Option<&Tag>, old: Option<&Tag>) -> Option<Vec<(String, String)>> {
    let new = new.and_then(Tag::as_list);
    let old = old.and_then(Tag::as_list);
    Some(match (new, old) {
        (Some(list), _) => list
            .iter()
            .filter_map(|p| {
                let pattern = pattern_of(p.get("pattern")?)?;
                let colour = dye(p.get("color")?.as_str()?)?;
                Some((pattern.to_owned(), colour.to_owned()))
            })
            .take(MAX_PATTERNS)
            .collect(),
        (None, Some(list)) => list
            .iter()
            .filter_map(|p| {
                let pattern = old_pattern(p.get("Pattern")?.as_str()?)?;
                let number = usize::try_from(p.get("Color")?.as_int()?).ok()?;
                Some((pattern.to_owned(), (*DYES.get(number)?).to_owned()))
            })
            .take(MAX_PATTERNS)
            .collect(),
        (None, None) => return None,
    })
}

fn banner(tag: &Tag) -> Option<Data> {
    let patterns = patterns(tag.get("patterns"), tag.get("Patterns"))?;
    (!patterns.is_empty()).then_some(Data::Banner { patterns })
}

fn pot(tag: &Tag, version: i32) -> Option<Data> {
    // Back, left, right and front: a list of names up to 26.2, then a compound of items.
    let stored = tag.get("sherds")?;
    let names: [Option<&Tag>; 4] = match stored.as_list() {
        Some(list) => std::array::from_fn(|i| list.get(i)),
        None => ["back", "left", "right", "front"].map(|side| stored.get(side)?.get("id")),
    };
    let sherds = names.map(|name| {
        name.and_then(Tag::as_str)
            .map(|n| item_name(n, version))
            .filter(|n| !matches!(*n, "brick" | "" | "air"))
            .map(str::to_owned)
    });
    sherds
        .iter()
        .any(Option::is_some)
        .then_some(Data::Pot { sherds })
}

fn shelf(tag: &Tag, version: i32) -> Option<Data> {
    let mut items: [Option<Item>; 3] = Default::default();
    for stored in tag.get("Items")?.as_list()? {
        let slot = stored.get("Slot").and_then(Tag::as_int);
        if let Some(slot) = slot.and_then(|s| items.get_mut(usize::try_from(s).ok()?)) {
            *slot = item(stored, version);
        }
    }
    let bottom = tag.get("align_items_to_bottom").and_then(Tag::as_int);
    items.iter().any(Option::is_some).then_some(Data::Shelf {
        items,
        bottom: bottom.is_some_and(|b| b != 0),
    })
}

/// What kind of block a block entity belongs to, when it is one that is read here.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Sign,
    Banner,
    Pot,
    Shelf,
}

impl Kind {
    /// The kind of a block entity with this id.
    pub(crate) fn of_id(id: &str) -> Option<Kind> {
        match short(id) {
            "sign" | "hanging_sign" => Some(Kind::Sign),
            "banner" => Some(Kind::Banner),
            "decorated_pot" => Some(Kind::Pot),
            "shelf" => Some(Kind::Shelf),
            _ => None,
        }
    }

    /// Whether a block of this name can have such a block entity; one left over from another
    /// block says nothing.
    pub(crate) fn fits(self, block: &str) -> bool {
        match self {
            Kind::Sign => block.ends_with("sign"),
            Kind::Banner => block.ends_with("_banner"),
            Kind::Pot => short(block) == "decorated_pot",
            Kind::Shelf => block.ends_with("_shelf"),
        }
    }

    /// What the block entity carries; `None` when it has nothing to say.
    pub(crate) fn data(self, tag: &Tag, version: i32) -> Option<Data> {
        match self {
            Kind::Sign => sign(tag, version),
            Kind::Banner => banner(tag),
            Kind::Pot => pot(tag, version),
            Kind::Shelf => shelf(tag, version),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compound(fields: &[(&str, Tag)]) -> Tag {
        Tag::Compound(
            fields
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
        )
    }

    fn read(id: &str, key: &str, value: Tag) -> bool {
        let id = Tag::String(format!("minecraft:{id}"));
        item(&compound(&[("id", id), (key, value)]), 4000)
            .unwrap()
            .enchanted
    }

    #[test]
    fn every_stored_form_of_the_shine() {
        let levels = compound(&[("minecraft:sharpness", Tag::Int(5))]);
        let list = Tag::List(vec![compound(&[])]);
        let components = |name: &str, value: Tag| compound(&[(name, value)]);
        for stored in [
            levels.clone(),
            compound(&[
                ("levels", levels.clone()),
                ("show_in_tooltip", Tag::Byte(0)),
            ]),
        ] {
            for name in ["minecraft:enchantments", "minecraft:stored_enchantments"] {
                let value = components(name, stored.clone());
                assert!(read("stick", "components", value));
            }
        }
        for name in ["Enchantments", "StoredEnchantments"] {
            assert!(read("stick", "tag", components(name, list.clone())));
            assert!(!read("stick", "tag", components(name, Tag::List(vec![]))));
        }
        for empty in [
            compound(&[]),
            compound(&[("levels", compound(&[])), ("show_in_tooltip", Tag::Byte(0))]),
        ] {
            let value = components("minecraft:enchantments", empty);
            assert!(!read("stick", "components", value));
        }
        assert!(!read("stick", "count", Tag::Int(1)));
        assert!(read("nether_star", "count", Tag::Int(1)));
        let outright = |v| components("minecraft:enchantment_glint_override", Tag::Byte(v));
        assert!(read("stick", "components", outright(1)));
        assert!(!read("nether_star", "components", outright(0)));
    }

    #[test]
    fn signs_are_listed_in_one_line_and_blank_ones_left_out() {
        let text = |v: &str| Tag::String(v.to_owned());
        let sign = |x: i32, lines: [&str; 2]| {
            compound(&[
                ("id", text("minecraft:sign")),
                ("x", Tag::Int(x)),
                ("y", Tag::Int(64)),
                ("z", Tag::Int(-3)),
                ("Text1", text(lines[0])),
                ("Text3", text(lines[1])),
            ])
        };
        let list = vec![
            sign(1, [r#""Old  Town""#, r#"{"text":"Hall"}"#]),
            sign(2, [r#""""#, r#""  ""#]),
        ];
        let level = compound(&[("TileEntities", Tag::List(list))]);
        assert_eq!(
            sign_texts(&level, 2000),
            [([1, 64, -3], "Old Town Hall".to_owned())]
        );
    }
}
