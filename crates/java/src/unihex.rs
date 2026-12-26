//! The wide font of dot rows in hexadecimal, and the launcher's assets it lies among.

use std::collections::HashMap;
use std::fs;
use std::sync::OnceLock;

use serde_json::Value;

use crate::GameFiles;
use crate::font::Glyph;
use crate::zip::Archive;

/// The rows of every character.
const ROWS: u32 = 16;

/// The bytes of a file of the launcher's assets, named as its index names it; `None` when the
/// game folder around the jar does not have it.
pub(crate) fn asset(files: &GameFiles, name: &str) -> Option<Vec<u8>> {
    fs::read(asset_path(files, name)?).ok()
}

fn asset_path(files: &GameFiles, name: &str) -> Option<std::path::PathBuf> {
    let jar = &files.version().jar;
    // `<game>/versions/<version>/<version>.jar`.
    let assets = jar.ancestors().nth(3)?.join("assets");
    let version: Value =
        serde_json::from_slice(&fs::read(jar.with_extension("json")).ok()?).ok()?;
    let id = version["assetIndex"]["id"].as_str()?;
    let index = fs::read(assets.join("indexes").join(format!("{id}.json"))).ok()?;
    let index: Value = serde_json::from_slice(&index).ok()?;
    let hash = index["objects"][name]["hash"].as_str()?;
    let plain = hash.len() > 2 && hash.bytes().all(|b| b.is_ascii_hexdigit());
    plain.then(|| assets.join("objects").join(&hash[..2]).join(hash))
}

/// Columns a range of characters takes instead of those with dots.
struct Override {
    from: char,
    to: char,
    left: u32,
    right: u32,
}

/// The hexadecimal digits of each character, all in one text.
struct Lines {
    digits: String,
    places: HashMap<u32, (usize, usize)>,
}

fn lines(archive: &Archive) -> Lines {
    let mut all = Lines {
        digits: String::new(),
        places: HashMap::new(),
    };
    let names: Vec<&str> = archive.names().collect();
    for name in names {
        let Ok(bytes) = archive.read(name) else {
            continue;
        };
        for line in String::from_utf8_lossy(&bytes).lines() {
            let Some((code, digits)) = line.trim().split_once(':') else {
                continue;
            };
            let Ok(code) = u32::from_str_radix(code, 16) else {
                continue;
            };
            let at = all.digits.len();
            all.digits.push_str(digits);
            all.places.entry(code).or_insert((at, digits.len()));
        }
    }
    all
}

/// One `unihex` provider; its file is read when a character is first asked for.
pub(crate) struct Unihex {
    file: String,
    overrides: Vec<Override>,
    lines: OnceLock<Option<Lines>>,
}

impl Unihex {
    pub(crate) fn new(provider: &Value) -> Option<Unihex> {
        let file = provider.get("hex_file")?.as_str()?;
        let file = file.strip_prefix("minecraft:").unwrap_or(file);
        let list = provider.get("size_overrides").and_then(Value::as_array);
        let overrides = list
            .into_iter()
            .flatten()
            .filter_map(|o| {
                let end = |key| o.get(key)?.as_str()?.chars().next();
                let column = |key| u32::try_from(o.get(key)?.as_u64()?).ok();
                Some(Override {
                    from: end("from")?,
                    to: end("to")?,
                    left: column("left")?,
                    right: column("right")?,
                })
            })
            .collect();
        Some(Unihex {
            file: format!("minecraft/{file}"),
            overrides,
            lines: OnceLock::new(),
        })
    }

    pub(crate) fn glyph(&self, files: &GameFiles, c: char) -> Option<Glyph> {
        let lines = self
            .lines
            .get_or_init(|| {
                let path = asset_path(files, &self.file)?;
                let archive = Archive::open(&path, |n| n.ends_with(".hex")).ok()?;
                Some(lines(&archive))
            })
            .as_ref()?;
        let &(at, length) = lines.places.get(&u32::from(c))?;
        let digits = lines.digits.get(at..at + length)?;
        // 16 rows of 8, 16, 24 or 32 dots.
        let per_row = length / ROWS as usize;
        if !matches!(per_row, 2 | 4 | 6 | 8) || per_row * ROWS as usize != length {
            return None;
        }
        let wide = per_row as u32 * 4;
        let rows: Vec<u32> = (0..ROWS as usize)
            .map(|y| u32::from_str_radix(&digits[y * per_row..(y + 1) * per_row], 16))
            .collect::<Result<_, _>>()
            .ok()?;
        let dotted = |x: u32| x < wide && rows.iter().any(|r| r >> (wide - 1 - x) & 1 != 0);
        let fixed = self.overrides.iter().find(|o| o.from <= c && c <= o.to);
        let (left, right) = match fixed {
            Some(o) if o.left <= o.right && o.right < 64 => (o.left, o.right + 1),
            _ => match (0..wide).find(|&x| dotted(x)) {
                Some(left) => (left, (0..wide).rev().find(|&x| dotted(x))? + 1),
                None => (0, 0),
            },
        };
        let columns = right - left;
        let dots = rows
            .iter()
            .flat_map(|&r| (left..right).map(move |x| x < wide && r >> (wide - 1 - x) & 1 != 0))
            .collect();
        Some(Glyph {
            columns,
            rows: ROWS,
            dots,
            dot: 0.5,
            top: 0.0,
            advance: columns as f32 / 2.0 + 1.0,
            fine: true,
        })
    }
}
