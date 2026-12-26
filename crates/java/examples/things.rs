//! Counts what blocks carry and what shows in cells: signs, banners, pots, shelves, item
//! frames, paintings and armor stands.
//!
//! `cargo run --release -p java --example things -- <world folder> [<dim>] [--list <name>]`
//!
//! `<dim>` is `overworld`, `nether` or `end`; all without it. `--list` also prints each thing
//! of that name with its place.

use std::collections::BTreeMap;
use std::path::PathBuf;

use java::JavaWorld;
use java::things::{DATA, Data, SHOWS, shown_from_text};
use rayon::prelude::*;
use world::{BlockState, Chunk, Dimension, PropValue, WorldError, WorldSource};

/// A name that is counted, where it was found and what it says.
type Found = (String, &'static str, [i32; 3], String);

fn property<'a>(state: &'a BlockState, key: &str) -> Option<&'a str> {
    state.properties.iter().find_map(|(k, v)| match v {
        PropValue::Str(v) if k == key => Some(v.as_str()),
        _ => None,
    })
}

fn block_kind(name: &str) -> Option<&'static str> {
    if name.ends_with("sign") {
        Some("sign")
    } else if name.ends_with("_banner") {
        Some("banner")
    } else if name.ends_with("_shelf") {
        Some("shelf")
    } else if name == "minecraft:decorated_pot" {
        Some("pot")
    } else {
        None
    }
}

/// What one cell adds: `block`, `data`, `entity` (in its own cell only) or `reaching`.
fn of_cell(state: &BlockState, place: [i32; 3], found: &mut Vec<Found>) {
    if let Some(kind) = block_kind(&state.name) {
        found.push((kind.to_owned(), "block", place, state.name.clone()));
    }
    if let Some(text) = property(state, DATA) {
        let kind = match Data::from_text(text) {
            Some(Data::Sign { .. }) => "sign",
            Some(Data::Banner { .. }) => "banner",
            Some(Data::Pot { .. }) => "pot",
            Some(Data::Shelf { .. }) => "shelf",
            None => "unreadable",
        };
        found.push((kind.to_owned(), "data", place, text.to_owned()));
    }
    let shown = property(state, SHOWS).and_then(shown_from_text);
    for thing in shown.unwrap_or_default() {
        let says: Vec<String> = thing
            .properties
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        let says = says.join(" ");
        match thing.name.strip_prefix("lumlith:") {
            Some(name) if thing.at == [0, 0, 0] => {
                if thing
                    .properties
                    .iter()
                    .any(|p| p.0 == "glow" && p.1 == "true")
                {
                    found.push((format!("{name} glowing"), "entity", place, says.clone()));
                }
                found.push((name.to_owned(), "entity", place, says));
            }
            Some(_) => {}
            None => found.push(("banner".to_owned(), "reaching", place, says)),
        }
    }
}

fn of_chunk(chunk: &Chunk) -> Vec<Found> {
    let mut found = Vec::new();
    for section in &chunk.sections {
        let Some(layer) = section.layers.first() else {
            continue;
        };
        let wanted: Vec<bool> = layer
            .palette
            .iter()
            .map(|s| {
                block_kind(&s.name).is_some()
                    || property(s, DATA).is_some()
                    || property(s, SHOWS).is_some()
            })
            .collect();
        if !wanted.contains(&true) {
            continue;
        }
        for i in 0..4096 {
            let at = usize::from(layer.indices.get(i).copied().unwrap_or(0));
            if wanted[at] {
                let place = [
                    chunk.pos.x * 16 + (i % 16) as i32,
                    i32::from(section.y) * 16 + (i / 256) as i32,
                    chunk.pos.z * 16 + (i / 16 % 16) as i32,
                ];
                of_cell(&layer.palette[at], place, &mut found);
            }
        }
    }
    found
}

fn usage() -> ! {
    eprintln!("usage: things <world folder> [overworld|nether|end] [--list <name>]");
    std::process::exit(2);
}

fn main() -> Result<(), WorldError> {
    let mut args = std::env::args().skip(1);
    let (mut folder, mut only, mut list) = (None, None, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--list" => list = Some(args.next().unwrap_or_else(|| usage())),
            "overworld" if folder.is_some() => only = Some(Dimension::Overworld),
            "nether" if folder.is_some() => only = Some(Dimension::Nether),
            "end" if folder.is_some() => only = Some(Dimension::End),
            _ if folder.is_none() => folder = Some(PathBuf::from(arg)),
            _ => usage(),
        }
    }
    let world = JavaWorld::open(&folder.unwrap_or_else(|| usage()))?;
    let list = list.map(|l| l.trim_start_matches("lumlith:").to_owned());
    for dim in world.dimensions() {
        if only.is_some_and(|o| o != dim) {
            continue;
        }
        let parts: Vec<Vec<Found>> = world
            .chunks(dim)?
            .par_iter()
            .map(|&pos| match world.read_chunk(dim, pos) {
                Ok(chunk) => chunk.as_ref().map(of_chunk).unwrap_or_default(),
                Err(e) => {
                    eprintln!("chunk {} {}: {e}", pos.x, pos.z);
                    Vec::new()
                }
            })
            .collect();
        let mut found: Vec<Found> = parts.into_iter().flatten().collect();
        found.sort();
        let mut counts: BTreeMap<(&str, &str), u64> = BTreeMap::new();
        for (name, class, ..) in &found {
            *counts.entry((class, name)).or_default() += 1;
        }
        println!("{dim:?}:");
        for ((class, name), count) in counts {
            println!("  {class} {name}: {count}");
        }
        for (name, class, [x, y, z], says) in &found {
            if list.as_deref() == Some(name) {
                println!("{class} {name} at {x} {y} {z}: {says}");
            }
        }
    }
    Ok(())
}
