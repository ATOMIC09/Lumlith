//! The text on a sign, stored as JSON up to 1.21.4 and as data from 1.21.5 on.

use serde_json::{Map, Value};

use crate::nbt::Tag;
use crate::things::Run;

/// From this data version on (1.21.5) a stored text is the text itself and never JSON.
const DATA_TEXT_FROM: i32 = 4325;
/// Bounds against damaged or made-up data: nesting, parts and characters of one line.
const MAX_DEPTH: usize = 32;
const MAX_PARTS: usize = 256;
const MAX_CHARS: usize = 1024;

/// The colour names of texts; they are not the dyes, so they are given as `#rrggbb`.
const COLOURS: [(&str, &str); 16] = [
    ("black", "#000000"),
    ("dark_blue", "#0000aa"),
    ("dark_green", "#00aa00"),
    ("dark_aqua", "#00aaaa"),
    ("dark_red", "#aa0000"),
    ("dark_purple", "#aa00aa"),
    ("gold", "#ffaa00"),
    ("gray", "#aaaaaa"),
    ("dark_gray", "#555555"),
    ("blue", "#5555ff"),
    ("green", "#55ff55"),
    ("aqua", "#55ffff"),
    ("red", "#ff5555"),
    ("light_purple", "#ff55ff"),
    ("yellow", "#ffff55"),
    ("white", "#ffffff"),
];

/// Data as the value the same text has in JSON.
fn value_of(tag: &Tag, depth: usize) -> Value {
    if depth > MAX_DEPTH {
        return Value::Null;
    }
    match tag {
        Tag::String(s) => Value::String(s.clone()),
        Tag::List(items) => Value::Array(
            items
                .iter()
                .take(MAX_PARTS)
                .map(|i| value_of(i, depth + 1))
                .collect(),
        ),
        Tag::Compound(entries) => Value::Object(
            entries
                .iter()
                .take(MAX_PARTS)
                .map(|(k, v)| (k.clone(), value_of(v, depth + 1)))
                .collect(),
        ),
        Tag::Float(v) => Value::from(*v),
        Tag::Double(v) => Value::from(*v),
        Tag::Long(v) => Value::from(*v),
        other => other.as_int().map_or(Value::Null, Value::from),
    }
}

/// A compound whose only key is the empty text stands for its value.
fn bare(mut value: &Value) -> &Value {
    while let Value::Object(map) = value {
        match map.get("") {
            Some(inner) if map.len() == 1 => value = inner,
            _ => break,
        }
    }
    value
}

fn colour(name: &str) -> Option<String> {
    if let Some(hex) = name.strip_prefix('#') {
        let good = hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit());
        return good.then(|| name.to_ascii_lowercase());
    }
    COLOURS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, hex)| (*hex).to_owned())
}

/// The style of a part: its own where it says something, else its parent's.
fn styled(map: &Map<String, Value>, parent: &Run) -> Run {
    let flag = |key: &str, else_: bool| match map.get(key).map(bare) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        _ => else_,
    };
    Run {
        text: String::new(),
        colour: match map.get("color").map(bare).and_then(Value::as_str) {
            Some(name) => colour(name),
            None => parent.colour.clone(),
        },
        bold: flag("bold", parent.bold),
        italic: flag("italic", parent.italic),
        underlined: flag("underlined", parent.underlined),
        strikethrough: flag("strikethrough", parent.strikethrough),
        obfuscated: flag("obfuscated", parent.obfuscated),
    }
}

struct Line {
    runs: Vec<Run>,
    parts: usize,
    chars: usize,
}

impl Line {
    fn push(&mut self, text: &str, style: &Run) {
        let text: String = text.chars().take(MAX_CHARS - self.chars).collect();
        if text.is_empty() {
            return;
        }
        self.chars += text.chars().count();
        self.runs.push(Run {
            text,
            ..style.clone()
        });
    }

    fn walk(&mut self, value: &Value, parent: &Run, depth: usize) {
        self.parts += 1;
        if depth > MAX_DEPTH || self.parts > MAX_PARTS {
            return;
        }
        match bare(value) {
            Value::String(text) => self.push(text, parent),
            Value::Number(n) => self.push(&n.to_string(), parent),
            Value::Array(items) => {
                // The first part is the parent of the others.
                let Some((first, rest)) = items.split_first() else {
                    return;
                };
                self.walk(first, parent, depth + 1);
                let style = match bare(first) {
                    Value::Object(map) => styled(map, parent),
                    _ => parent.clone(),
                };
                rest.iter().for_each(|i| self.walk(i, &style, depth + 1));
            }
            Value::Object(map) => {
                let style = styled(map, parent);
                let word = |key: &str| map.get(key).map(bare);
                match word("text") {
                    Some(Value::String(text)) => self.push(text, &style),
                    Some(Value::Number(n)) => self.push(&n.to_string(), &style),
                    _ => {
                        if let Some(key) = word("translate").and_then(Value::as_str) {
                            let fallback = word("fallback").and_then(Value::as_str);
                            self.push(fallback.unwrap_or(key), &style);
                        }
                    }
                }
                if let Some(Value::Array(extra)) = word("extra") {
                    extra.iter().for_each(|i| self.walk(i, &style, depth + 1));
                }
            }
            Value::Bool(_) | Value::Null => {}
        }
    }
}

/// The runs of one stored line of a chunk of the given data version.
pub(crate) fn runs(tag: &Tag, version: i32) -> Vec<Run> {
    let value = match tag {
        Tag::String(s) if version < DATA_TEXT_FROM => match serde_json::from_str::<Value>(s) {
            // The line "null" is how an empty one was written.
            Ok(Value::Null) => Value::Null,
            Ok(v @ (Value::String(_) | Value::Array(_) | Value::Object(_))) => v,
            _ => Value::String(s.clone()),
        },
        other => value_of(other, 0),
    };
    let mut line = Line {
        runs: Vec::new(),
        parts: 0,
        chars: 0,
    };
    line.walk(&value, &Run::default(), 0);
    line.runs
}
