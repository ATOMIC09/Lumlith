//! What blocks carry and what shows in a cell beside its block, and their one form as text.
//!
//! The texts are JSON. Their keys are always written in the same order, so equal things give
//! equal texts.

use serde_json::{Value, json};

/// The property of a block's own state that holds its [`Data`].
pub const DATA: &str = "lumlith:data";
/// The property of any cell that lists what shows in it, as a list of [`Shown`].
pub const SHOWS: &str = "lumlith:shows";
/// The name of a shown item frame.
pub const ITEM_FRAME: &str = "lumlith:item_frame";
/// The name of a shown painting.
pub const PAINTING: &str = "lumlith:painting";
/// The name of a shown armor stand.
pub const ARMOR_STAND: &str = "lumlith:armor_stand";

/// A piece of a sign's line in one style.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    /// The name of a dye or `#rrggbb`; `None` for the side's colour.
    pub colour: Option<String>,
    pub bold: bool,
    pub italic: bool,
    pub underlined: bool,
    pub strikethrough: bool,
    pub obfuscated: bool,
}

/// One side of a sign.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Side {
    /// The name of a dye.
    pub colour: String,
    pub glowing: bool,
    pub lines: [Vec<Run>; 4],
}

impl Default for Side {
    fn default() -> Side {
        Side {
            colour: "black".to_owned(),
            glowing: false,
            lines: Default::default(),
        }
    }
}

/// An item, as far as it is seen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    /// Without `minecraft:`.
    pub id: String,
    /// The number of a filled map.
    pub map: Option<i32>,
    /// A dyed colour, `0xrrggbb`.
    pub colour: Option<u32>,
    /// The dye a shield is painted with.
    pub base: Option<String>,
    /// A shield's pairs of pattern (without `minecraft:`) and dye, bottom first.
    pub patterns: Vec<(String, String)>,
    /// Whether it shines as an enchanted item does.
    pub enchanted: bool,
}

/// What a block itself carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Data {
    Sign {
        front: Side,
        back: Side,
    },
    /// Pairs of pattern (without `minecraft:`) and dye, bottom first.
    Banner {
        patterns: Vec<(String, String)>,
    },
    /// Back, left, right and front; `None` is a plain brick.
    Pot {
        sherds: [Option<String>; 4],
    },
    Shelf {
        items: [Option<Item>; 3],
        bottom: bool,
    },
}

/// Something that shows in a cell without being its block: a block that reaches out of its
/// cell, or an entity.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Shown {
    /// Where the thing's own cell lies, seen from the cell it shows in.
    pub at: [i32; 3],
    pub name: String,
    /// Sorted by key.
    pub properties: Vec<(String, String)>,
}

fn run_value(run: &Run) -> Value {
    json!({
        "text": run.text,
        "colour": run.colour,
        "bold": run.bold,
        "italic": run.italic,
        "underlined": run.underlined,
        "strikethrough": run.strikethrough,
        "obfuscated": run.obfuscated,
    })
}

fn run_of(value: &Value) -> Option<Run> {
    let flag = |key| value.get(key).and_then(Value::as_bool);
    Some(Run {
        text: value.get("text")?.as_str()?.to_owned(),
        colour: optional(value.get("colour")?, |v| v.as_str().map(str::to_owned))?,
        bold: flag("bold")?,
        italic: flag("italic")?,
        underlined: flag("underlined")?,
        strikethrough: flag("strikethrough")?,
        obfuscated: flag("obfuscated")?,
    })
}

/// `null` as `Some(None)`; `None` when the value is something else than `read` takes.
fn optional<T>(value: &Value, read: impl Fn(&Value) -> Option<T>) -> Option<Option<T>> {
    if value.is_null() {
        Some(None)
    } else {
        read(value).map(Some)
    }
}

fn list<T>(value: &Value, read: impl Fn(&Value) -> Option<T>) -> Option<Vec<T>> {
    value.as_array()?.iter().map(read).collect()
}

fn side_value(side: &Side) -> Value {
    let lines: Vec<Vec<Value>> = side
        .lines
        .iter()
        .map(|line| line.iter().map(run_value).collect())
        .collect();
    json!({ "colour": side.colour, "glowing": side.glowing, "lines": lines })
}

fn side_of(value: &Value) -> Option<Side> {
    let lines = list(value.get("lines")?, |line| list(line, run_of))?;
    Some(Side {
        colour: value.get("colour")?.as_str()?.to_owned(),
        glowing: value.get("glowing")?.as_bool()?,
        lines: lines.try_into().ok()?,
    })
}

impl Side {
    /// The side as text.
    pub fn to_text(&self) -> String {
        side_value(self).to_string()
    }

    /// The side a text of [`Side::to_text`] stands for.
    pub fn from_text(text: &str) -> Option<Side> {
        side_of(&serde_json::from_str(text).ok()?)
    }
}

/// Pairs of pattern and dye as written by their list.
fn pairs_of(value: &Value) -> Option<Vec<(String, String)>> {
    list(value, |pair| {
        Some((
            pair.get(0)?.as_str()?.to_owned(),
            pair.get(1)?.as_str()?.to_owned(),
        ))
    })
}

fn item_value(item: &Item) -> Value {
    let mut value = json!({ "id": item.id, "map": item.map, "colour": item.colour });
    // Only where there is something, so that other items read as they did.
    if let Some(base) = &item.base {
        value["base"] = json!(base);
    }
    if !item.patterns.is_empty() {
        value["patterns"] = json!(item.patterns);
    }
    if item.enchanted {
        value["enchanted"] = json!(true);
    }
    value
}

fn item_of(value: &Value) -> Option<Item> {
    Some(Item {
        id: value.get("id")?.as_str()?.to_owned(),
        map: optional(value.get("map")?, |v| i32::try_from(v.as_i64()?).ok())?,
        colour: optional(value.get("colour")?, |v| u32::try_from(v.as_u64()?).ok())?,
        base: match value.get("base") {
            Some(base) => Some(base.as_str()?.to_owned()),
            None => None,
        },
        patterns: match value.get("patterns") {
            Some(patterns) => pairs_of(patterns)?,
            None => Vec::new(),
        },
        enchanted: match value.get("enchanted") {
            Some(enchanted) => enchanted.as_bool()?,
            None => false,
        },
    })
}

impl Item {
    /// The item as text.
    pub fn to_text(&self) -> String {
        item_value(self).to_string()
    }

    /// The item a text of [`Item::to_text`] stands for.
    pub fn from_text(text: &str) -> Option<Item> {
        item_of(&serde_json::from_str(text).ok()?)
    }
}

impl Data {
    /// The value of the property [`DATA`].
    pub fn to_text(&self) -> String {
        match self {
            Data::Sign { front, back } => {
                json!({ "sign": { "front": side_value(front), "back": side_value(back) } })
            }
            Data::Banner { patterns } => json!({ "banner": { "patterns": patterns } }),
            Data::Pot { sherds } => json!({ "pot": { "sherds": sherds } }),
            Data::Shelf { items, bottom } => {
                let items: Vec<Option<Value>> =
                    items.iter().map(|i| i.as_ref().map(item_value)).collect();
                json!({ "shelf": { "items": items, "bottom": bottom } })
            }
        }
        .to_string()
    }

    /// The data a text of [`Data::to_text`] stands for.
    pub fn from_text(text: &str) -> Option<Data> {
        let value: Value = serde_json::from_str(text).ok()?;
        if let Some(sign) = value.get("sign") {
            return Some(Data::Sign {
                front: side_of(sign.get("front")?)?,
                back: side_of(sign.get("back")?)?,
            });
        }
        if let Some(banner) = value.get("banner") {
            let patterns = pairs_of(banner.get("patterns")?)?;
            return Some(Data::Banner { patterns });
        }
        if let Some(pot) = value.get("pot") {
            let sherds = list(pot.get("sherds")?, |v| {
                optional(v, |v| v.as_str().map(str::to_owned))
            })?;
            return Some(Data::Pot {
                sherds: sherds.try_into().ok()?,
            });
        }
        let shelf = value.get("shelf")?;
        let items = list(shelf.get("items")?, |v| optional(v, item_of))?;
        Some(Data::Shelf {
            items: items.try_into().ok()?,
            bottom: shelf.get("bottom")?.as_bool()?,
        })
    }
}

/// The value of the property [`SHOWS`].
pub fn shown_to_text(shown: &[Shown]) -> String {
    let values: Vec<Value> = shown
        .iter()
        .map(|s| json!({ "at": s.at, "name": s.name, "properties": s.properties }))
        .collect();
    Value::Array(values).to_string()
}

/// The list a text of [`shown_to_text`] stands for.
pub fn shown_from_text(text: &str) -> Option<Vec<Shown>> {
    list(&serde_json::from_str(text).ok()?, |value| {
        let at = list(value.get("at")?, |v| i32::try_from(v.as_i64()?).ok())?;
        let properties = list(value.get("properties")?, |pair| {
            Some((
                pair.get(0)?.as_str()?.to_owned(),
                pair.get(1)?.as_str()?.to_owned(),
            ))
        })?;
        Some(Shown {
            at: at.try_into().ok()?,
            name: value.get("name")?.as_str()?.to_owned(),
            properties,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_form_goes_to_text_and_back() {
        let mut front = Side {
            colour: "red".to_owned(),
            glowing: true,
            ..Side::default()
        };
        front.lines[1].push(Run {
            text: "a".to_owned(),
            colour: Some("#00ff00".to_owned()),
            bold: true,
            ..Run::default()
        });
        let item = Item {
            id: "filled_map".to_owned(),
            map: Some(3),
            colour: Some(0xff_0000),
            ..Item::default()
        };
        let shield = Item {
            id: "shield".to_owned(),
            base: Some("blue".to_owned()),
            patterns: vec![("cross".to_owned(), "white".to_owned())],
            ..Item::default()
        };
        for data in [
            Data::Sign {
                front,
                back: Side::default(),
            },
            Data::Banner {
                patterns: vec![("stripe_top".to_owned(), "black".to_owned())],
            },
            Data::Pot {
                sherds: [None, Some("angler_pottery_sherd".to_owned()), None, None],
            },
            Data::Shelf {
                items: [None, Some(item.clone()), None],
                bottom: true,
            },
        ] {
            assert_eq!(Data::from_text(&data.to_text()), Some(data));
        }
        assert_eq!(Item::from_text(&item.to_text()), Some(item.clone()));
        assert_eq!(Item::from_text(&shield.to_text()), Some(shield));
        let shining = Item {
            enchanted: true,
            ..item.clone()
        };
        assert_eq!(Item::from_text(&shining.to_text()), Some(shining));
        assert!(!item.to_text().contains("enchanted"));
        // A text without a shield's parts is as it was before there were any.
        let plain = r#"{"colour":null,"id":"apple","map":null}"#;
        let read = Item::from_text(plain).unwrap();
        assert_eq!(read.to_text(), plain);
        let shown = vec![Shown {
            at: [0, -1, 0],
            name: PAINTING.to_owned(),
            properties: vec![("facing".to_owned(), "south".to_owned())],
        }];
        assert_eq!(shown_from_text(&shown_to_text(&shown)), Some(shown));
        assert_eq!(Data::from_text("{}"), None);
        assert_eq!(shown_from_text("[{}]"), None);
    }
}
