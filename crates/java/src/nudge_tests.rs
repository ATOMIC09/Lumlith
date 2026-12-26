use blocks::{Registry, Shape};
use scene::{Cell, CellModels, CellRules};
use serde_json::{Value, json};
use world::{BlockState, PropValue};

use super::*;
use crate::build::tests::{game, state};
use crate::things::{SHOWS, Shown, shown_to_text};
use crate::{GameFiles, JavaCells, JavaRules};

fn air<'a>(_: i32, _: i32, _: i32) -> Cell<'a> {
    [None, None]
}

fn names() -> impl Iterator<Item = &'static str> {
    PLANTS.iter().flat_map(|row| row.2.iter().copied())
}

/// A game with these blocks: a flat cross for each, but a whole cube for `stone`.
fn files(test: &str, blocks: &[&str]) -> (crate::testing::TempDir, GameFiles) {
    let plane = |from: Value, to: Value| {
        json!({"from": from, "to": to, "faces": {
            "north": {"texture": "#t"}, "south": {"texture": "#t"}}})
    };
    let cross = json!({"textures": {"t": "block/t"}, "elements":
        [plane(json!([1, 0, 8]), json!([15, 16, 8]))]});
    let face = json!({"texture": "#t"});
    let cube = json!({"textures": {"t": "block/t"}, "elements": [{"from": [0, 0, 0],
        "to": [16, 16, 16], "faces": {"up": face, "down": face, "north": face,
        "south": face, "east": face, "west": face}}]});
    let states: Vec<(&str, Value)> = blocks
        .iter()
        .map(|&name| {
            let model = if name == "stone" { "cube" } else { "cross" };
            (name, json!({"variants": {"": {"model": model}}}))
        })
        .collect();
    let pictures = [("block/t", [255; 4])];
    game(
        test,
        &states,
        &[("cross", cross), ("cube", cube)],
        &pictures,
    )
}

fn context(rules: &JavaRules, state: &BlockState, pos: [i32; 3]) -> u32 {
    rules.context(pos, state, None, &air).layer0
}

/// The corners of all parts of the model the cells give the state at this place.
fn corners(cells: &mut JavaCells, state: &BlockState, pos: [i32; 3]) -> Vec<[f32; 3]> {
    let ctx = cells.rules().context(pos, state, None, &air);
    let id = cells.model(state, None, ctx).id;
    let parts = &cells.registry().get(id).parts;
    parts
        .iter()
        .flat_map(|part| match &part.shape {
            Shape::Quad { corners, .. } => corners.to_vec(),
            Shape::Box { min, max, .. } => vec![*min, *max],
            Shape::Liquid { .. } => Vec::new(),
        })
        .collect()
}

#[test]
fn both_halves_of_a_tall_plant_move_the_same() {
    let (_dir, files) = files("nudge-halves", &["tall_grass"]);
    let mut registry = Registry::new();
    let mut cells = JavaCells::new(&files, &mut registry);
    let half = |which: &str| state("tall_grass", &[("half", which)]);
    for x in 0..20 {
        let lower = corners(&mut cells, &half("lower"), [x, 4, 7]);
        let upper = corners(&mut cells, &half("upper"), [x, 5, 7]);
        assert_eq!(lower, upper);
    }
}

#[test]
fn every_move_stays_in_its_range() {
    for name in names() {
        let range = range(name).unwrap();
        assert!(range.side > 0.0 && range.side <= 4.0 && range.down <= 3.2);
        for number in 1..=MOVES {
            let [x, y, z] = offset(range, number);
            assert!(x.abs() <= range.side && z.abs() <= range.side, "{name}");
            assert!((-range.down..=0.0).contains(&y), "{name}");
        }
    }
    // The steps along z and down are each taken once.
    for steps in [Z, Y] {
        let mut sorted = steps;
        sorted.sort_unstable();
        assert!(sorted.iter().enumerate().all(|(i, &s)| usize::from(s) == i));
    }
}

#[test]
fn a_plant_has_at_most_sixteen_models_and_other_blocks_stay() {
    let (_dir, files) = files(
        "nudge-models",
        &["short_grass", "stone", "potted_poppy", "wheat"],
    );
    let mut registry = Registry::new();
    let mut cells = JavaCells::new(&files, &mut registry);
    for name in ["stone", "potted_poppy", "wheat"] {
        let state = state(name, &[]);
        assert!(!cells.rules().needs_context(&state), "{name}");
    }
    let grass = state("short_grass", &[]);
    assert!(cells.rules().needs_context(&grass));
    let mut models = std::collections::HashSet::new();
    for x in 0..40 {
        for z in 0..40 {
            let ctx = cells.rules().context([x, 0, z], &grass, None, &air);
            models.insert(cells.model(&grass, None, ctx).id);
        }
    }
    assert_eq!(models.len(), MOVES as usize);
    // The rules of the plain map keep every plant in the middle.
    let mut centred = Registry::new();
    let mut centred = JavaCells::centred(&files, &mut centred);
    assert!(!centred.rules().needs_context(&grass));
    let middle = corners(&mut centred, &grass, [3, 0, 9]);
    assert!(middle.iter().all(|c| c[0] == 1.0 || c[0] == 15.0));
}

#[test]
fn the_move_follows_x_and_z() {
    let (_dir, files) = files("nudge-place", &["short_grass"]);
    let rules = JavaRules::new(&files);
    let grass = state("short_grass", &[]);
    let at = |pos| context(&rules, &grass, pos);
    assert_eq!(at([3, 0, 9]), at([3, 80, 9]));
    assert!((0..20).any(|x| at([x, 0, 9]) != at([3, 0, 9])));
}

#[test]
fn a_half_that_reaches_into_the_other_cell_moves_with_it() {
    let plane = |low: i32| {
        json!({"textures": {"t": "block/t"}, "elements": [{"from": [3, low, 8],
            "to": [13, 11, 8], "faces": {"south": {"texture": "#t"}}}]})
    };
    let states = [(
        "pitcher_plant",
        json!({"variants": {
            "half=lower": {"model": "low"}, "half=upper": {"model": "high"}}}),
    )];
    let models = [("low", plane(0)), ("high", plane(-5))];
    let (_dir, files) = game("nudge-reaching", &states, &models, &[("block/t", [255; 4])]);
    let mut registry = Registry::new();
    let mut cells = JavaCells::new(&files, &mut registry);
    let upper = Shown {
        at: [0, 1, 0],
        name: "minecraft:pitcher_plant".into(),
        properties: vec![("half".into(), "upper".into())],
    };
    let mut lower = state("pitcher_plant", &[("half", "lower")]);
    lower
        .properties
        .push((SHOWS.to_string(), PropValue::Str(shown_to_text(&[upper]))));
    for x in 0..20 {
        let found = corners(&mut cells, &lower, [x, 4, 7]);
        let (own, above) = found.split_at(found.len() / 2);
        let left = |c: &[[f32; 3]]| c.iter().map(|p| p[0]).fold(f32::MAX, f32::min);
        assert!(!above.is_empty() && own.len() == above.len());
        assert_eq!(left(own), left(above));
    }
}
