//! Every state each game has, read as a world of that game and drawn with that game's own files:
//! it must be what the files give for the state under the names and values they use. `cover`
//! cannot see this, as it takes its names from the jar it checks.

use std::path::{Path, PathBuf};

use blocks::{ModelFace, Shape, Tint};
use rayon::prelude::*;
use serde_json::Value;
use world::{BlockState, PropValue};

use crate::nbt::Tag;
use crate::{GameFiles, build, discover, stored};

/// The data version of release 1.14.
const FIRST: i32 = 1952;

/// The boxes and pictures of every look of a state. Tints are left out: they follow today's
/// names, which the direct way does not use.
fn looks(files: &GameFiles, state: &BlockState) -> Vec<Vec<Shape>> {
    (0..build::choices(files, state))
        .map(|choice| {
            let (_, model) = build::model(files, state, choice);
            model.parts.into_iter().map(|p| untinted(p.shape)).collect()
        })
        .collect()
}

fn untinted(mut shape: Shape) -> Shape {
    let faces: Vec<&mut ModelFace> = match &mut shape {
        Shape::Box { faces, .. } | Shape::Liquid { faces, .. } => {
            faces.iter_mut().flatten().collect()
        }
        Shape::Quad { face, .. } => vec![face],
    };
    for face in faces {
        face.tint = Tint::None;
    }
    shape
}

/// Why a state is rightly drawn otherwise than the files say when asked directly.
fn right(name: &str, properties: &[(String, String)], version: i32) -> Option<&'static str> {
    let is = |key: &str, value: &str| properties.iter().any(|(k, v)| k == key && v == value);
    match name {
        // `stored.rs` takes `waterlogged` out of every state: water belongs to the cell.
        "sea_pickle" if is("waterlogged", "false") => Some("a dry pickle is drawn as a wet one"),
        // Since 1.16 a wire with no connection is a cross; the game turns old worlds' dots too.
        "redstone_wire"
            if version < 2529
                && ["north", "east", "south", "west"]
                    .iter()
                    .all(|side| is(side, "none")) =>
        {
            Some("a lone wire is read as today's cross")
        }
        // The old files name a cube of soul sand for the pieces of a broken skull.
        "skeleton_skull"
        | "skeleton_wall_skull"
        | "wither_skeleton_skull"
        | "wither_skeleton_wall_skull"
            if version < 2566 =>
        {
            Some("the skull is drawn, not the soul sand its file names")
        }
        _ => None,
    }
}

/// The differences of one game, and how many states were compared.
fn compare(folder: &Path, jar: &Path, name: &str, version: i32) -> (usize, Vec<String>) {
    let report = folder.join(format!("run-{name}/gen/reports/blocks.json"));
    let report: Value = serde_json::from_slice(&std::fs::read(report).unwrap()).unwrap();
    let read = GameFiles::open(jar).unwrap();
    let mut direct = GameFiles::open(jar).unwrap();
    direct.as_written = true;
    let mut states = 0;
    let mut wrong = Vec::new();
    for (block, data) in report.as_object().unwrap() {
        for state in data["states"].as_array().unwrap() {
            states += 1;
            let properties: Vec<(String, String)> = state["properties"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
                .collect();
            let short = block.strip_prefix("minecraft:").unwrap_or(block);
            if right(short, &properties, version).is_some() {
                continue;
            }
            let stored = properties
                .iter()
                .map(|(k, v)| (k.clone(), Tag::String(v.clone())));
            let entry = Tag::Compound(
                [
                    ("Name".to_owned(), Tag::String(block.clone())),
                    ("Properties".to_owned(), Tag::Compound(stored.collect())),
                ]
                .into_iter()
                .collect(),
            );
            let (today, _) = stored::state(&entry, version).expect("a good entry");
            let own = properties
                .iter()
                .map(|(k, v)| (k.clone(), PropValue::Str(v.clone())));
            let own = BlockState::new(block.clone(), own.collect());
            if looks(&read, &today) != looks(&direct, &own) {
                wrong.push(format!("{name} {short} {properties:?}"));
            }
        }
    }
    (states, wrong)
}

#[test]
#[ignore = "needs the state lists and jars of the games"]
fn older_games_by_their_own_names() {
    let folder =
        PathBuf::from(std::env::var_os("LUMLITH_JAVA_STATES").expect("LUMLITH_JAVA_STATES is set"));
    let installed = std::env::var_os("LUMLITH_JAVA")
        .map(PathBuf::from)
        .or_else(|| discover::default_folders().into_iter().next());
    let list = std::fs::read_to_string(folder.join("fix/versions.tsv")).unwrap();
    let games: Vec<(&str, i32, PathBuf)> = list
        .lines()
        .filter_map(|line| {
            let (name, number) = line.split_once('\t')?;
            let number: i32 = number.trim().parse().ok()?;
            let own = folder.join(format!("jars/{name}.jar"));
            let other = installed
                .as_ref()
                .map(|f| f.join(format!("versions/{name}/{name}.jar")));
            let jar = std::iter::once(own).chain(other).find(|j| j.is_file());
            if number < FIRST {
                return None;
            }
            if jar.is_none() {
                println!("{name}: no jar, left out");
            }
            Some((name, number, jar?))
        })
        .collect();
    let found: Vec<(usize, Vec<String>)> = games
        .par_iter()
        .map(|(name, number, jar)| compare(&folder, jar, name, *number))
        .collect();
    let mut wrong = Vec::new();
    for ((name, ..), (states, differences)) in games.iter().zip(found) {
        println!("{name}: states {states}, differences {}", differences.len());
        wrong.extend(differences);
    }
    println!("versions: {}, differences: {}", games.len(), wrong.len());
    for line in &wrong {
        println!("  {line}");
    }
    assert!(wrong.is_empty());
}
