//! The game's font: which dots a character has and how far it moves the pen.
//!
//! Lengths are in font pixels; a line of text is 8 of them high.

use std::collections::HashMap;
use std::sync::OnceLock;

use blocks::image::RgbaImage;
use serde_json::Value;

use crate::GameFiles;
use crate::unihex::{Pages, Unihex};

/// The deepest chain of references between font files.
const MAX_DEPTH: usize = 8;
/// The pen's way for a space where no provider says one, as before the game had space files.
const SPACE: f32 = 4.0;

/// One character as dots.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Glyph {
    pub columns: u32,
    pub rows: u32,
    /// `columns * rows` dots, rows from the top.
    pub dots: Vec<bool>,
    /// The side of a dot.
    pub dot: f32,
    /// Where the top row lies under the top of the line.
    pub top: f32,
    /// How far the next character starts to the right.
    pub advance: f32,
    /// True when it has two dots for one font pixel.
    pub fine: bool,
}

impl Glyph {
    fn empty(advance: f32) -> Glyph {
        Glyph {
            columns: 0,
            rows: 0,
            dots: Vec::new(),
            dot: 1.0,
            top: 0.0,
            advance,
            fine: false,
        }
    }

    /// The hollow box of a character no provider has.
    fn missing() -> Glyph {
        let (columns, rows) = (5, 8);
        let dots = (0..columns * rows)
            .map(|i| {
                let (x, y) = (i % columns, i / columns);
                x == 0 || y == 0 || x == columns - 1 || y == rows - 1
            })
            .collect();
        Glyph {
            columns,
            rows,
            dots,
            advance: 6.0,
            ..Glyph::empty(0.0)
        }
    }

    /// The dot under the point, which is measured from the glyph's top left.
    pub(crate) fn at(&self, x: f32, y: f32) -> bool {
        let (column, row) = ((x / self.dot) as u32, (y / self.dot) as u32);
        x >= 0.0
            && y >= 0.0
            && column < self.columns
            && row < self.rows
            && self.dots[(row * self.columns + column) as usize]
    }
}

/// A picture of characters in equal cells.
struct Bitmap {
    picture: RgbaImage,
    cell: (u32, u32),
    /// The column and row of each character.
    places: HashMap<char, (u32, u32)>,
    height: u32,
    ascent: i32,
}

impl Bitmap {
    fn new(files: &GameFiles, provider: &Value) -> Option<Bitmap> {
        let file = provider.get("file")?.as_str()?;
        let picture = files.image(file.strip_suffix(".png")?).ok()?;
        let rows: Vec<Vec<char>> = provider
            .get("chars")?
            .as_array()?
            .iter()
            .map(|row| row.as_str().unwrap_or_default().chars().collect())
            .collect();
        let across = rows.iter().map(Vec::len).max()?;
        let cell = (
            picture.width / u32::try_from(across.max(1)).ok()?,
            picture.height / u32::try_from(rows.len().max(1)).ok()?,
        );
        if cell.0 == 0 || cell.1 == 0 {
            return None;
        }
        let mut places = HashMap::new();
        for (y, row) in rows.iter().enumerate() {
            for (x, &c) in row.iter().enumerate() {
                if c != '\0' {
                    places.entry(c).or_insert((x as u32, y as u32));
                }
            }
        }
        let number = |key| provider.get(key).and_then(Value::as_i64);
        Some(Bitmap {
            picture,
            cell,
            places,
            height: u32::try_from(number("height").unwrap_or(8)).ok()?.min(256),
            ascent: i32::try_from(number("ascent")?).ok()?,
        })
    }

    fn glyph(&self, c: char) -> Option<Glyph> {
        let &(column, row) = self.places.get(&c)?;
        let (width, height) = self.cell;
        let alpha = |x: u32, y: u32| {
            let at = (row * height + y) * self.picture.width + column * width + x;
            self.picture.pixels[at as usize * 4 + 3] > 0
        };
        let dots: Vec<bool> = (0..height)
            .flat_map(|y| (0..width).map(move |x| alpha(x, y)))
            .collect();
        let used = (0..width)
            .rev()
            .find(|&x| (0..height).any(|y| alpha(x, y)))
            .map_or(0, |x| x + 1);
        let dot = self.height as f32 / height as f32;
        Some(Glyph {
            columns: width,
            rows: height,
            dots,
            dot,
            top: (7 - self.ascent) as f32,
            advance: (0.5 + used as f32 * dot).floor() + 1.0,
            fine: false,
        })
    }
}

enum Provider {
    Space(HashMap<char, f32>),
    Bitmap(Box<Bitmap>),
    Unihex(Unihex),
    /// Games before 1.20.
    Pages(Pages),
    /// A font file the jar leaves empty; the launcher's assets hold it.
    Launcher(String, OnceLock<Vec<Provider>>),
}

/// The providers of the default font, read once.
pub(crate) struct Font(Vec<Provider>);

impl Font {
    pub(crate) fn new(files: &GameFiles) -> Font {
        let mut providers = Vec::new();
        if let Ok(value) = files.json("assets/minecraft/font/default.json") {
            read(files, &value, 0, &mut providers);
        }
        // Games before 1.19 name no space: the empty cell of their picture is not its width.
        let said = |p: &Provider| matches!(p, Provider::Space(_) | Provider::Launcher(..));
        if !providers.iter().any(said) {
            let advances = HashMap::from([(' ', SPACE)]);
            providers.insert(0, Provider::Space(advances));
        }
        Font(providers)
    }

    /// The character's dots; the box when no provider has it.
    pub(crate) fn glyph(&self, files: &GameFiles, c: char) -> Glyph {
        find(files, &self.0, c).unwrap_or_else(|| {
            if c == ' ' {
                Glyph::empty(SPACE)
            } else {
                Glyph::missing()
            }
        })
    }
}

/// The first provider that has the character wins.
fn find(files: &GameFiles, providers: &[Provider], c: char) -> Option<Glyph> {
    providers.iter().find_map(|provider| match provider {
        Provider::Space(advances) => advances.get(&c).map(|&a| Glyph::empty(a)),
        Provider::Bitmap(bitmap) => bitmap.glyph(c),
        Provider::Unihex(unihex) => unihex.glyph(files, c),
        Provider::Pages(pages) => pages.glyph(files, c),
        Provider::Launcher(path, read_once) => {
            let inner = read_once.get_or_init(|| {
                let mut providers = Vec::new();
                if let Some(value) =
                    crate::unihex::asset(files, path).and_then(|bytes| lenient(&bytes))
                {
                    read(files, &value, MAX_DEPTH, &mut providers);
                }
                providers
            });
            find(files, inner, c)
        }
    })
}

/// JSON as the game reads it: a comma may stand before a closing bracket, as one of the game's
/// font files has it.
fn lenient(bytes: &[u8]) -> Option<Value> {
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let (mut quoted, mut escaped) = (false, false);
    for &b in bytes {
        if quoted {
            quoted = escaped || b != b'"';
            escaped = !escaped && b == b'\\';
        } else if b == b'"' {
            quoted = true;
        } else if matches!(b, b']' | b'}') {
            let last = out.iter().rposition(|c| !c.is_ascii_whitespace());
            if let Some(at) = last.filter(|&at| out[at] == b',') {
                out.remove(at);
            }
        }
        out.push(b);
    }
    serde_json::from_slice(&out).ok()
}

/// True when a provider is only used with a font option the player has to turn on.
fn optional(provider: &Value) -> bool {
    let filter = provider.get("filter").and_then(Value::as_object);
    filter.is_some_and(|f| f.values().any(|v| v.as_bool() == Some(true)))
}

/// Adds the providers of a font file, following its references.
fn read(files: &GameFiles, value: &Value, depth: usize, out: &mut Vec<Provider>) {
    let list = value.get("providers").and_then(Value::as_array);
    for provider in list.into_iter().flatten() {
        if optional(provider) {
            continue;
        }
        match provider.get("type").and_then(Value::as_str) {
            Some("reference") => {
                let Some(id) = provider.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let id = id.strip_prefix("minecraft:").unwrap_or(id);
                let path = format!("font/{id}.json");
                let inner = files.json(&format!("assets/minecraft/{path}")).ok();
                let empty = |v: &Value| v["providers"].as_array().is_none_or(Vec::is_empty);
                match inner {
                    Some(inner) if !empty(&inner) && depth < MAX_DEPTH => {
                        read(files, &inner, depth + 1, out);
                    }
                    _ if depth < MAX_DEPTH => out.push(Provider::Launcher(
                        format!("minecraft/{path}"),
                        OnceLock::new(),
                    )),
                    _ => {}
                }
            }
            Some("space") => {
                let advances = provider.get("advances").and_then(Value::as_object);
                out.push(Provider::Space(
                    advances
                        .into_iter()
                        .flatten()
                        .filter_map(|(k, v)| Some((k.chars().next()?, v.as_f64()? as f32)))
                        .collect(),
                ));
            }
            Some("bitmap") => {
                if let Some(bitmap) = Bitmap::new(files, provider) {
                    out.push(Provider::Bitmap(Box::new(bitmap)));
                }
            }
            Some("unihex") => out.extend(Unihex::new(provider).map(Provider::Unihex)),
            Some("legacy_unicode") => out.extend(Pages::new(files, provider).map(Provider::Pages)),
            _ => {}
        }
    }
}
