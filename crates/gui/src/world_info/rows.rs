//! What the panel under the world's name says, row by row.

use std::path::{Component, MAIN_SEPARATOR_STR, Path};

use project::{Counts, Edition, Facts, Textures};
use world::Dimension;

/// The counting of a world's chunks, as far as it has come.
#[derive(Clone, Copy, Debug)]
pub enum Counted<'a> {
    /// Under way, at this many per cent.
    Running(u64),
    /// It will not come.
    Failed,
    /// Done.
    Done(&'a Counts),
}

/// What is known when the panel is drawn.
pub struct Known<'a> {
    /// The world's edition; `None` for the synthetic world.
    pub edition: Option<Edition>,
    /// `None` until they are read.
    pub facts: Option<&'a Facts>,
    /// `None` until they are read.
    pub textures: Option<&'a Textures>,
    pub counted: Counted<'a>,
    /// The dimensions that list chunks.
    pub dims: &'a [Dimension],
    /// The name of the graphics card.
    pub card: &'a str,
}

/// The value at the right of a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// Said in the text's colour; cut at its end if too long.
    Said(String),
    /// A folder, cut in front if too long.
    Folder(String),
    /// Said in the quiet colour.
    Quiet(String),
}

/// One row of the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// A part's heading.
    Heading(&'static str),
    /// A label and its value; no value while it is being read.
    Fact(&'static str, Option<Value>),
    /// The line between the parts.
    Line,
    /// The button.
    Copy,
}

/// A whole number with commas between the thousands.
pub fn commas(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// A size in MB, or in GB from 1,024 MB on, with one decimal.
pub fn size(bytes: u64) -> String {
    const MB: u64 = 1 << 20;
    let (unit, name) = if bytes < 1024 * MB {
        (MB, "MB")
    } else {
        (1024 * MB, "GB")
    };
    let tenths = (bytes as f64 * 10.0 / unit as f64).round() as u64;
    format!("{}.{} {name}", commas(tenths / 10), tenths % 10)
}

/// The last two parts of a folder.
pub fn last_two(folder: &Path) -> String {
    let parts: Vec<_> = folder
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy()),
            _ => None,
        })
        .collect();
    parts[parts.len().saturating_sub(2)..].join(MAIN_SEPARATOR_STR)
}

fn kinds(n: usize) -> String {
    let word = if n == 1 { "kind" } else { "kinds" };
    format!("{} {word}", commas(n as u64))
}

/// The rows, from the top. A row every world has keeps its place while its value is read.
pub fn rows(known: &Known<'_>) -> Vec<Row> {
    let mut rows = vec![Row::Heading("World")];
    // A row whose value is not read yet stays; one whose value is not known goes.
    let mut fact = |label, value: Option<Option<Value>>| match value {
        None => rows.push(Row::Fact(label, None)),
        Some(Some(value)) => rows.push(Row::Fact(label, Some(value))),
        Some(None) => {}
    };
    let facts = known.facts;
    // The synthetic world has no version and no folder.
    if let Some(edition) = known.edition {
        let saved = facts.map(|f| {
            f.saved_by
                .as_ref()
                .map(|v| Value::Said(format!("{} {v}", edition.name())))
        });
        fact("Saved by", saved);
        let folder = facts.map(|f| (f.folder.as_deref()).map(|dir| Value::Folder(last_two(dir))));
        fact("Folder", folder);
        let bytes = facts.map(|f| f.size.map(|n| Value::Said(size(n))));
        fact("Size", bytes);
    }
    if let Some(mods) = facts.map(|f| &f.mods).filter(|m| !m.is_empty()) {
        fact("Mods", Some(Some(Value::Said(mods.join(", ")))));
    }
    let counting = |percent| Some(Some(Value::Quiet(format!("Counting, {percent} %"))));
    let mut counted = |label, said: &dyn Fn(&Counts) -> String| match known.counted {
        Counted::Running(percent) => fact(label, counting(percent)),
        Counted::Done(counts) => fact(label, Some(Some(Value::Said(said(counts))))),
        Counted::Failed => {}
    };
    for &dim in known.dims {
        let label = match dim {
            Dimension::Overworld => "Overworld",
            Dimension::Nether => "Nether",
            Dimension::End => "End",
        };
        counted(label, &|c| {
            let n = c.chunks.iter().find(|(d, _)| *d == dim).map_or(0, |c| c.1);
            let word = if n == 1 { "chunk" } else { "chunks" };
            format!("{} {word}", commas(n))
        });
    }
    counted("Blocks", &|c| {
        format!("{} of {}", commas(c.blocks), kinds(c.kinds))
    });
    counted("Biomes", &|c| kinds(c.biomes));
    rows.push(Row::Line);
    rows.push(Row::Heading("Drawn with"));
    let textures = known.textures;
    let said = |value: String| Some(Value::Said(value));
    rows.push(Row::Fact(
        "Textures",
        textures.and_then(|t| said(t.name.clone())),
    ));
    rows.push(Row::Fact(
        "Folder",
        textures.map(|t| Value::Folder(last_two(&t.folder))),
    ));
    rows.push(Row::Fact("Graphics card", said(known.card.to_string())));
    rows.push(Row::Fact(
        "Lumlith",
        said(env!("CARGO_PKG_VERSION").to_string()),
    ));
    rows.push(Row::Copy);
    rows
}
