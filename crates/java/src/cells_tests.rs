use std::collections::HashSet;

use blocks::{Context, Face, Family, Medium, Registry, Shape};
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
    let mut registry = Registry::new();
    let mut cells = JavaCells::new(&files, &mut registry);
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

#[test]
fn added_properties_change_no_shape_and_shown_air_is_air() {
    let states = [("dirt", json!({"variants": {"": {"model": "m"}}}))];
    let (_dir, files) = game("added", &states, &[("m", json!({}))], &[]);
    let mut registry = Registry::new();
    let mut cells = JavaCells::new(&files, &mut registry);
    let signed = state("dirt", &[("lumlith:data", "{}"), ("lumlith:shows", "[]")]);
    let plain = cells.model(&state("dirt", &[]), None, Context::NONE);
    let with = cells.model(&signed, None, Context::NONE);
    assert_eq!(with.fallback, plain.fallback);
    let shown = BlockState::new(world::AIR, Vec::new());
    let shown = cells.model(&shown, None, Context::NONE);
    assert!(!shown.fallback);
    assert_eq!(cells.registry().family(shown.id), Family::Air);
}

#[test]
fn water_and_lava_take_their_shape_from_level_and_neighbours() {
    let (_dir, files) = game("liquid", &[], &[], &[]);
    let mut registry = Registry::new();
    let mut cells = JavaCells::new(&files, &mut registry);
    let water = state("water", &[("level", "0")]);
    let lava = state("lava", &[("level", "3")]);
    assert!(cells.rules().needs_context(&water));

    let built = cells.model(&lava, None, Context::NONE);
    let part = cells.registry().get(built.id).parts[0].clone();
    assert_eq!(part.material.medium, Medium::Lava);
    assert_eq!(part.material.emission, 15.0);
    let Shape::Box { max, faces, .. } = part.shape else {
        panic!("not a box");
    };
    assert_eq!(max[1], 16.0 * 5.0 / 9.0);
    let side = faces[Face::East.index()].as_ref().unwrap();
    assert_eq!(side.image, "block/lava_flow");
    // Half the picture across, and the lower part of that half.
    assert_eq!(side.uv, [0.0, (16.0 - max[1]) / 2.0, 8.0, 8.0]);
    let top = faces[Face::Up.index()].as_ref().unwrap();
    assert_eq!((top.image.as_str(), top.uv[2]), ("block/lava_still", 16.0));

    // Alone among empty cells a source slopes; with water above, in layer 1, it is full.
    let rules = cells.rules();
    assert!(rules.context([0; 3], &water, None, &air).layer0 > 1);
    let weed = state("seagrass", &[]);
    let covered = |_: i32, dy: i32, _: i32| {
        if dy > 0 {
            [Some(&weed), Some(&water)]
        } else {
            [None, None]
        }
    };
    let context = rules.context([0; 3], &weed, Some(&water), &covered);
    assert_eq!(context.layer1, blocks::liquid::FILLS_CELL);
    let both = cells.model(&water, Some(&water), Context::NONE);
    assert_eq!(cells.registry().get(both.id).parts.len(), 1);
}

#[test]
fn what_shows_is_drawn_and_the_rules_look_at_the_block_alone() {
    let face = json!({"texture": "#t"});
    let cube = json!({"textures": {"t": "block/t"}, "elements": [{"from": [0, 0, 0],
        "to": [16, 16, 16], "faces": {"up": face, "down": face, "north": face,
        "south": face, "east": face, "west": face}}]});
    let states = [
        ("stone", json!({"variants": {"": {"model": "cube"}}})),
        (
            "item_frame",
            json!({"variants": {"map=false": {"model": "cube"}}}),
        ),
    ];
    let pictures = [("block/t", [255; 4])];
    let (_dir, files) = game("shows", &states, &[("cube", cube)], &pictures);
    let mut registry = Registry::new();
    let mut cells = JavaCells::new(&files, &mut registry);
    let shows = |at: &str| {
        let text = format!(
            r#"[{{"at":[0,0,0],"name":"lumlith:item_frame","properties":[["facing","{at}"]]}}]"#
        );
        state("stone", &[("lumlith:shows", &text)])
    };
    let parts = |cells: &JavaCells, id| cells.registry().get(id).parts.len();

    let mut air = shows("south");
    air.name = world::AIR.into();
    let air = cells.model(&air, None, Context::NONE);
    assert!(parts(&cells, air.id) > 0);

    let water = state("water", &[("level", "0")]);
    let mut wet = shows("south");
    wet.name = "minecraft:water".into();
    wet.properties.extend(water.properties.clone());
    let wet = cells.model(&wet, None, Context::NONE);
    let plain = cells.model(&water, None, Context::NONE);
    assert!(parts(&cells, wet.id) > parts(&cells, plain.id));

    let (north, south) = (shows("north"), shows("south"));
    let rules = JavaRules::new(&files);
    assert!(rules.is_cube(&north) && rules.is_cube(&south));
    assert_eq!(rules.cubes.read().unwrap().len(), 1);
}
