//! Every state of a list taken from the game, against our light table and the built models.
//!
//! The game's folder is named by `LUMLITH_JAVA`. The list (block, properties, light level, full
//! opaque cube; tabs between) lies under `out/`, which is not part of the repository.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use blocks::{Opacity, Shape};
use java::versions::installed;
use java::{GameFiles, build, light};
use world::{BlockState, PropValue};

const LIST: &str = "out/v12/facts/run-26.4.1/states.tsv";
const VERSION: &str = "26.4.1";

/// The blocks that are a whole opaque cube in the game but not one in our model, or the other
/// way round, each with why.
const EXCEPTIONS: [(&str, &str); 3] = [
    (
        "end_gateway",
        "a whole cube of stars; the game draws it apart and lets light past it",
    ),
    (
        "chiseled_bookshelf",
        "its front is six pieces, one per slot, so the model is not one box",
    ),
    (
        "test_instance_block",
        "six opaque pictures on a full cube; the game lets light past it all the same",
    ),
];

fn list() -> Option<String> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find_map(|dir| std::fs::read_to_string(dir.join(LIST)).ok())
}

fn state(name: &str, properties: &str) -> BlockState {
    let properties = properties
        .split(',')
        .filter_map(|pair| pair.split_once('='))
        .map(|(k, v)| (k.to_string(), PropValue::Str(v.to_string())))
        .collect();
    BlockState::new(format!("minecraft:{name}"), properties)
}

#[test]
fn light_and_full_cubes_agree_with_the_game() {
    let Some(game) = std::env::var_os("LUMLITH_JAVA").map(PathBuf::from) else {
        eprintln!("LUMLITH_JAVA is not set: skipped");
        return;
    };
    let version = installed(&game).into_iter().find(|v| v.id == VERSION);
    let (Some(list), Some(version)) = (list(), version) else {
        eprintln!("no list of states or no {VERSION}: skipped");
        return;
    };
    let files = GameFiles::open(&version.jar).unwrap();
    let (mut checked, mut lights) = (0, Vec::new());
    // Per block: states with a wrong cube answer.
    let mut cubes: BTreeMap<String, u32> = BTreeMap::new();
    for line in list.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        let [name, properties, level, full] = fields[..] else {
            panic!("a line has four columns: {line}");
        };
        checked += 1;
        let state = state(name, properties);
        // The list holds dry sea pickles too, which give no light.
        if light::level(&state) != level.parse::<u8>().unwrap() {
            lights.push(format!("{name} {properties}: {level}"));
        }
        let (_, model) = build::model(&files, &state, 0);
        let cube = !model.fallback
            && matches!(model.parts.as_slice(), [p] if p.material.opacity == Opacity::Opaque
                && matches!(&p.shape, Shape::Box { min, max, faces } if *min == [0.0; 3]
                    && *max == [16.0; 3] && faces.iter().all(Option::is_some)));
        if cube != (full == "1") {
            *cubes.entry(format!("{name} (game {full})")).or_default() += 1;
        }
    }
    println!("states checked {checked}");
    println!("light differences {}", lights.len());
    for line in lights.iter().take(40) {
        println!("  {line}");
    }
    println!("full cube differences, {} blocks: {cubes:#?}", cubes.len());
    assert!(lights.is_empty(), "light levels differ");
    let unknown: Vec<&String> = cubes
        .keys()
        .filter(|key| {
            !EXCEPTIONS
                .iter()
                .any(|(name, _)| key.starts_with(&format!("{name} ")))
        })
        .collect();
    for (name, why) in EXCEPTIONS {
        println!("exception {name}: {why}");
    }
    assert!(unknown.is_empty(), "{unknown:?}");
}
