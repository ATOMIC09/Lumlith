use std::collections::HashSet;

use blocks::Context;
use scene::{Cell, CellModels, CellRules};
use serde_json::json;
use world::BlockState;

use super::{JavaCells, JavaRules};
use crate::build::tests::{game, state};

fn air<'a>(_: i32, _: i32, _: i32) -> Cell<'a> {
    [None, None]
}

#[test]
fn the_choice_follows_the_place_and_the_weights() {
    let states = [
        (
            "a",
            json!({"variants": {"": [
                {"model": "m", "weight": 1},
                {"model": "m", "y": 90, "weight": 2},
                {"model": "m", "y": 180, "weight": 7},
            ]}}),
        ),
        ("one", json!({"variants": {"": {"model": "m"}}})),
    ];
    let (_dir, files) = game("place", &states, &[("m", json!({}))], &[]);
    let rules = JavaRules::new(&files);
    let a = state("a", &[]);
    assert!(rules.needs_context(&a));
    assert!(!rules.needs_context(&state("one", &[])));
    let at = |x, y, z| rules.context([x, y, z], &a, None, &air).layer0;
    let mut counts = [0u32; 3];
    let mut rows = Vec::new();
    for z in 0..100 {
        for y in 0..10 {
            let row: Vec<u32> = (-50..50).map(|x| at(x, y, z)).collect();
            row.iter().for_each(|&n| counts[n as usize] += 1);
            rows.push(row);
        }
    }
    for (count, share) in counts.iter().zip([0.1, 0.2, 0.7]) {
        let got = f64::from(*count) / 100_000.0;
        assert!((got - share).abs() < 0.02, "{counts:?}");
    }
    // No two rows alike, so none repeats beside, above or anywhere else.
    let distinct: HashSet<&Vec<u32>> = rows.iter().collect();
    assert_eq!(distinct.len(), rows.len());
    assert_eq!(at(3, -4, 5), at(3, -4, 5));
}

#[test]
fn a_buried_cell_keeps_the_first_look() {
    let face = json!({"texture": "#t"});
    let cube = json!({"textures": {"t": "block/t"}, "elements": [{"from": [0, 0, 0],
        "to": [16, 16, 16], "faces": {"up": face, "down": face, "north": face,
        "south": face, "east": face, "west": face}}]});
    let states = [
        (
            "stone",
            json!({"variants": {"": [{"model": "cube"}, {"model": "cube", "y": 180}]}}),
        ),
        ("dirt", json!({"variants": {"": {"model": "cube"}}})),
    ];
    let pictures = [("block/t", [255; 4])];
    let (_dir, files) = game("buried", &states, &[("cube", cube)], &pictures);
    let mut cells = JavaCells::new(&files);
    let (stone, dirt) = (state("stone", &[]), state("dirt", &[]));
    let numbers = |above: Option<&BlockState>| {
        (0..64)
            .map(|x| {
                let lookup = |_: i32, dy: i32, _: i32| {
                    let cell = if dy > 0 { above } else { Some(&stone) };
                    [cell, None]
                };
                cells
                    .rules()
                    .context([x, 0, 0], &stone, None, &lookup)
                    .layer0
            })
            .collect::<HashSet<u32>>()
    };
    assert_eq!(numbers(Some(&stone)), HashSet::from([0]));
    assert_eq!(numbers(Some(&dirt)), HashSet::from([0]));
    assert_eq!(numbers(None), HashSet::from([0, 1]));
    let turned = Context {
        layer0: 1,
        layer1: 0,
    };
    let first = cells.model(&stone, None, Context::NONE);
    let second = cells.model(&stone, None, turned);
    assert_ne!(first.id, second.id);
    assert!(!second.fallback);
    assert_eq!(cells.registry().len(), 2);
}
