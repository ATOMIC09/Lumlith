//! What the examples share: opening the game and listing the states of its blocks.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use java::versions::newest;
use java::{GameFiles, newest_name};
use serde_json::Value;
use world::{BlockState, PropValue};

/// Opens a jar, or the newest release of a `.minecraft` folder.
pub fn open(path: &Path) -> Result<GameFiles, String> {
    let jar = if path.is_file() {
        path.to_path_buf()
    } else {
        newest(path)
            .ok_or("no release from 1.20 on is installed")?
            .jar
    };
    GameFiles::open(&jar).map_err(|e| e.to_string())
}

/// The newest names of the blocks with a block state file, without the namespace.
#[allow(dead_code)] // The sheet names its blocks itself.
pub fn blocks(files: &GameFiles) -> Vec<String> {
    let mut names: Vec<String> = files
        .names("assets/minecraft/blockstates/")
        .filter_map(|n| {
            let file = n.rsplit('/').next()?;
            // The world gives the newest name, whatever the file of this game is called.
            file.strip_suffix(".json")
                .map(|name| newest_name(name).to_string())
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

/// A state from a name and `key=value` pairs.
pub fn state(name: &str, properties: &[(String, String)]) -> BlockState {
    let properties = properties
        .iter()
        .map(|(k, v)| (k.clone(), PropValue::Str(v.clone())))
        .collect();
    BlockState::new(format!("minecraft:{name}"), properties)
}

type Values = BTreeMap<String, BTreeSet<String>>;

fn add(values: &mut Values, key: &str, value: &str) {
    values
        .entry(key.to_string())
        .or_default()
        .extend(value.split('|').map(str::to_string));
}

fn add_condition(values: &mut Values, when: &Value) {
    let Some(object) = when.as_object() else {
        return;
    };
    for (key, value) in object {
        match value {
            Value::Array(list) => list.iter().for_each(|w| add_condition(values, w)),
            Value::String(s) => add(values, key, s),
            other => add(values, key, &other.to_string()),
        }
    }
}

/// Every combination of the values the block's file names for its properties.
pub fn states(files: &GameFiles, name: &str) -> Vec<BlockState> {
    let json = files
        .json(&files.blockstate_entry(name))
        .unwrap_or_default();
    let mut values = Values::new();
    for key in json["variants"].as_object().into_iter().flatten() {
        for (k, v) in key.0.split(',').filter_map(|pair| pair.split_once('=')) {
            add(&mut values, k, v);
        }
    }
    for part in json["multipart"].as_array().into_iter().flatten() {
        add_condition(&mut values, &part["when"]);
    }
    // A multipart file names only the values that show something.
    for set in values.values_mut() {
        if set.contains("true") || set.contains("false") {
            set.extend(["true".to_string(), "false".to_string()]);
        }
        if set.contains("low") || set.contains("side") {
            set.insert("none".to_string());
        }
    }
    let mut combinations = vec![Vec::new()];
    for (key, set) in &values {
        combinations = combinations
            .iter()
            .flat_map(|have: &Vec<(String, String)>| {
                set.iter().map(move |value| {
                    let mut next = have.clone();
                    next.push((key.clone(), value.clone()));
                    next
                })
            })
            .collect();
    }
    combinations.iter().map(|p| state(name, p)).collect()
}
