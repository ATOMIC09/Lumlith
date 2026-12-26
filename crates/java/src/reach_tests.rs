//! `offsets` against the shapes of all states of the installed game.
//!
//! Runs when `LUMLITH_JAVA` names the game's folder. The states come from a list taken from the
//! game (block and properties; tabs between) under `out/`, which is not part of the repository.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use blocks::image::RgbaImage;
use blocks::{Face, ModelFace, Shape};
use world::{BlockState, PropValue};

use super::offsets;
use crate::faces::box_corners;
use crate::state::short_name;
use crate::versions::installed;
use crate::{GameFiles, attach, build};

const LIST: &str = "out/v12/facts/run-26.4.1/states.tsv";
const VERSIONS: [&str; 2] = ["26.4.1", "1.21.5"];

/// How far, in 1/16 block, a shape must go past its cell to be seen there.
const SEEN: f32 = 0.5;
/// Samples of a face in every 1/16 block.
const FINE: f32 = 2.0;

/// Blocks of which a cell may be missing, each with why.
const EXCEPTIONS: [(&str, &str); 5] = [
    ("wall_torch", TORCH),
    ("soul_wall_torch", TORCH),
    ("redstone_wall_torch", TORCH),
    ("copper_wall_torch", TORCH),
    (
        "nether_wart",
        "it grows on soul sand only, whose model is a full cube that hides what hangs into it",
    ),
];

const TORCH: &str = "the foot of the stick goes less than a sixteenth back into the block it \
                     hangs on, whose full side covers it";

type Cells = BTreeSet<[i32; 3]>;

fn list() -> Option<String> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find_map(|dir| std::fs::read_to_string(dir.join(LIST)).ok())
}

/// The state as a world gives it, without `waterlogged`.
fn state(name: &str, properties: &str) -> BlockState {
    let properties = properties
        .split(',')
        .filter_map(|pair| pair.split_once('='))
        .filter(|(k, _)| *k != "waterlogged")
        .map(|(k, v)| (k.to_string(), PropValue::Str(v.to_string())))
        .collect();
    BlockState::new(format!("minecraft:{name}"), properties)
}

/// The pictures already read; `None` for one that moves or is missing.
type Pictures = HashMap<String, Option<Arc<RgbaImage>>>;

/// True when the picture point is not wholly clear; a picture that moves counts as shown.
fn shows(files: &GameFiles, pictures: &mut Pictures, key: &str, [u, v]: [f32; 2]) -> bool {
    let picture = pictures.entry(key.to_string()).or_insert_with(|| {
        let still = !files.moves(key);
        still
            .then(|| files.texture(key).ok().map(Arc::new))
            .flatten()
    });
    picture.as_ref().is_none_or(|p| {
        let at = |v: f32, side: u32| ((v / 16.0 * side as f32) as u32).min(side - 1);
        let i = (at(v, p.height) * p.width + at(u, p.width)) as usize * 4;
        p.pixels[i + 3] > 0
    })
}

/// The cell a coordinate is seen in; 0 up to a little past the own cell's sides.
fn cell(v: f32) -> i32 {
    if v > 16.0 + SEEN {
        ((v - SEEN) / 16.0).floor() as i32
    } else if v < -SEEN {
        ((v + SEEN) / 16.0).floor() as i32
    } else {
        0
    }
}

/// Adds the cells beside its own in which a face shows something.
fn sample(
    files: &GameFiles,
    pictures: &mut Pictures,
    corners: [[f32; 3]; 4],
    face: &ModelFace,
    found: &mut Cells,
) {
    if corners.iter().all(|c| c.iter().all(|&v| cell(v) == 0)) {
        return;
    }
    let [u0, v0, u1, v1] = face.uv;
    let points = [[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
    let turns = usize::from(face.rotation / 90);
    let uvs: [[f32; 2]; 4] = std::array::from_fn(|i| points[(i + 4 - turns) % 4]);
    let steps = |to: usize| {
        let length: f32 = (0..3)
            .map(|k| (corners[to][k] - corners[0][k]).powi(2))
            .sum::<f32>()
            .sqrt();
        ((length * FINE).ceil() as u32).max(1)
    };
    let (across, down) = (steps(1), steps(3));
    for j in 0..down {
        for i in 0..across {
            // The middle of each piece, so that no sample lies on the line between texels.
            let s = (i as f32 + 0.5) / across as f32;
            let t = (j as f32 + 0.5) / down as f32;
            let weights = [(1.0 - s) * (1.0 - t), s * (1.0 - t), s * t, (1.0 - s) * t];
            let mix = |values: [f32; 4]| (0..4).map(|n| values[n] * weights[n]).sum::<f32>();
            let at: [i32; 3] = std::array::from_fn(|k| cell(mix(corners.map(|c| c[k]))));
            let uv = std::array::from_fn(|k| mix(uvs.map(|p| p[k])));
            if at != [0; 3] && !found.contains(&at) && shows(files, pictures, &face.image, uv) {
                found.insert(at);
            }
        }
    }
}

/// The cells beside its own in which any look of the state shows something.
fn needed(files: &GameFiles, pictures: &mut Pictures, state: &BlockState) -> Cells {
    let mut found = Cells::new();
    for choice in 0..build::choices(files, state) {
        let (_, model) = build::model(files, state, choice);
        if model.fallback {
            continue;
        }
        for part in &model.parts {
            match &part.shape {
                Shape::Box { min, max, faces } => {
                    for (side, face) in Face::ALL.into_iter().zip(faces) {
                        if let Some(face) = face {
                            let corners = box_corners(side, *min, *max);
                            sample(files, pictures, corners, face, &mut found);
                        }
                    }
                }
                Shape::Quad { corners, face } => {
                    sample(files, pictures, *corners, face, &mut found);
                }
                Shape::Liquid { .. } => {}
            }
        }
    }
    found
}

/// Per block and cell: how many states, and the properties of one.
type Differences = BTreeMap<(String, [i32; 3]), (u32, String)>;

fn note(into: &mut Differences, name: &str, at: [i32; 3], properties: &str) {
    let entry = into.entry((name.to_string(), at));
    entry.or_insert_with(|| (0, properties.to_string())).0 += 1;
}

fn print(title: &str, found: &Differences) {
    println!("{title}: {}", found.len());
    for ((name, at), (states, example)) in found {
        println!("  {name} {at:?}: {states} states, e.g. {example}");
    }
}

#[test]
fn every_state_is_listed_where_its_shape_shows() {
    let Some(game) = std::env::var_os("LUMLITH_JAVA").map(PathBuf::from) else {
        eprintln!("LUMLITH_JAVA is not set: skipped");
        return;
    };
    let Some(list) = list() else {
        eprintln!("no list of states: skipped");
        return;
    };
    let mut unknown = Vec::new();
    for version in VERSIONS {
        let Some(found) = installed(&game).into_iter().find(|v| v.id == version) else {
            eprintln!("no {version}: skipped");
            continue;
        };
        let files = GameFiles::open(&found.jar).unwrap();
        let mut pictures = Pictures::new();
        let (mut checked, mut missing, mut idle) = (0, Differences::new(), Differences::new());
        let mut reaching: BTreeMap<String, Cells> = BTreeMap::new();
        for line in list.lines() {
            let fields: Vec<&str> = line.split('\t').collect();
            let [name, properties, ..] = fields[..] else {
                panic!("a line has four columns: {line}");
            };
            // The same as the line without the water.
            if properties.contains("waterlogged=true") {
                continue;
            }
            let file = format!("assets/minecraft/blockstates/{name}.json");
            if files.json(&file).is_err() {
                continue;
            }
            checked += 1;
            let state = state(name, properties);
            let need = needed(&files, &mut pictures, &state);
            let mut listed: Cells = offsets(&state).into_iter().collect();
            listed.extend(attach::banner_step(short_name(&state)).map(|y| [0, y, 0]));
            if !need.is_empty() {
                reaching.entry(name.to_string()).or_default().extend(&need);
            }
            for &at in need.difference(&listed) {
                note(&mut missing, name, at, properties);
            }
            for &at in listed.difference(&need) {
                note(&mut idle, name, at, properties);
            }
        }
        println!("== {version}: states checked {checked}");
        println!("blocks that reach: {}", reaching.len());
        for (name, cells) in &reaching {
            println!("  {name} {cells:?}");
        }
        print("missing", &missing);
        print("listed for nothing", &idle);
        unknown.extend(
            missing
                .into_keys()
                .filter(|(name, _)| !EXCEPTIONS.iter().any(|(known, _)| known == name))
                .map(|(name, at)| format!("{version} {name} {at:?}")),
        );
    }
    for (name, why) in EXCEPTIONS {
        println!("exception {name}: {why}");
    }
    assert!(unknown.is_empty(), "{} missing: {unknown:?}", unknown.len());
}
