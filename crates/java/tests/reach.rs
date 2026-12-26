//! Blocks that reach out of their cells, within a chunk and across its sides.

mod built;
mod common;

use built::*;
use common::*;
use java::things::{DATA, Shown};
use java::{JavaWorld, Tag};
use world::Chunk;

/// The blocks of one chunk: local place, name and properties.
type Placed<'a> = [([usize; 3], &'a str, &'a [(&'a str, &'a str)])];

/// A world with a chunk at each place of `chunks`; the block entities are those of chunk 0 0.
fn world(tag: &str, chunks: &[(i32, i32, &Placed)], entities: Vec<Tag>) -> (Temp, JavaWorld) {
    let chunks: Vec<(i32, i32, Tag)> = chunks
        .iter()
        .map(|(x, z, placed)| {
            let placed: Vec<_> = placed
                .iter()
                .map(|(at, name, properties)| {
                    (*at, block(&format!("minecraft:{name}"), properties))
                })
                .collect();
            let own = entities.clone();
            let own = if (*x, *z) == (0, 0) { own } else { Vec::new() };
            (*x, *z, chunk_of(NEW, vec![blocks_at(0, &placed)], own))
        })
        .collect();
    world_of(tag, NEW, &chunks, &[])
}

/// The names and places of what shows in a cell.
fn seen(chunk: &Chunk, cell: [i32; 3]) -> Vec<(String, [i32; 3])> {
    shows_at(chunk, cell)
        .into_iter()
        .map(|s: Shown| (s.name.replace("minecraft:", ""), s.at))
        .collect()
}

fn thing(name: &str, at: [i32; 3]) -> (String, [i32; 3]) {
    (name.to_owned(), at)
}

#[test]
fn signs_fire_and_campfires_show_in_the_cell_above() {
    let lit: &[(&str, &str)] = &[("lit", "true")];
    let placed: &Placed = &[
        ([1, 0, 1], "oak_sign", &[("rotation", "3")]),
        ([2, 0, 1], "fire", &[]),
        ([3, 0, 1], "soul_fire", &[]),
        ([4, 0, 1], "campfire", lit),
        ([5, 0, 1], "soul_campfire", lit),
        ([6, 0, 1], "campfire", &[("lit", "false")]),
        ([7, 0, 1], "oak_wall_sign", &[]),
        ([8, 0, 1], "oak_hanging_sign", &[]),
        // Under a full block and under one that is not.
        ([9, 0, 1], "fire", &[]),
        ([9, 1, 1], "oak_planks", &[]),
        ([10, 0, 1], "fire", &[]),
        ([10, 1, 1], "oak_fence", &[]),
        // In the top row of the section.
        ([11, 15, 1], "fire", &[]),
    ];
    let line = text(r#"{"text":"hi"}"#);
    let sign = block_entity("minecraft:sign", [1, 0, 1], vec![("Text1", line)]);
    let (_temp, world) = world("reach-up", &[(0, 0, placed)], vec![sign]);
    let chunk = read(&world, 0, 0);
    let names = ["oak_sign", "fire", "soul_fire", "campfire", "soul_campfire"];
    for (x, name) in (1..).zip(names) {
        assert_eq!(seen(&chunk, [x, 1, 1]), [thing(name, [0, -1, 0])]);
    }
    for x in 6..=9 {
        assert!(shows_at(&chunk, [x, 1, 1]).is_empty(), "{x}");
    }
    assert_eq!(seen(&chunk, [10, 1, 1]), [thing("fire", [0, -1, 0])]);
    assert_eq!(seen(&chunk, [11, 16, 1]), [thing("fire", [0, -1, 0])]);
    // The text goes with the sign.
    let shown = shows_at(&chunk, [1, 1, 1]);
    assert_eq!(value(&shown[0], "rotation"), Some("3"));
    assert_eq!(
        value(&shown[0], DATA),
        property(at(&chunk, [1, 0, 1]).unwrap(), DATA)
    );
    assert!(value(&shown[0], DATA).is_some());
}

#[test]
fn pistons_and_dragon_heads_reach_across_chunk_sides() {
    let long: &[(&str, &str)] = &[("facing", "east"), ("short", "false")];
    let west: &Placed = &[
        // Its arm goes back to the west, into this chunk's base.
        ([8, 0, 8], "piston_head", long),
        ([7, 0, 8], "sticky_piston", &[]),
        // Before the wall it hangs on: east, into the next chunk.
        ([15, 2, 2], "dragon_wall_head", &[("facing", "east")]),
        (
            [4, 4, 4],
            "piston_head",
            &[("facing", "up"), ("short", "true")],
        ),
    ];
    let east: &Placed = &[
        // Back to the west: into the chunk at x 0.
        ([0, 0, 5], "piston_head", long),
        // Its snout points north at no turn, west after a quarter.
        ([0, 5, 9], "dragon_head", &[("rotation", "12")]),
    ];
    let chunks: &[(i32, i32, &Placed)] = &[(0, 0, west), (1, 0, east)];
    // Whichever chunk is read first.
    for (turn, order) in [[0, 1], [1, 0]].into_iter().enumerate() {
        let (_temp, world) = world(&format!("reach-over-{turn}"), chunks, Vec::new());
        let mut read_in: Vec<(i32, Chunk)> =
            order.into_iter().map(|x| (x, read(&world, x, 0))).collect();
        read_in.sort_by_key(|(x, _)| *x);
        let (first, second) = (&read_in[0].1, &read_in[1].1);
        assert_eq!(seen(first, [7, 0, 8]), [thing("piston_head", [1, 0, 0])]);
        assert!(shows_at(first, [4, 3, 4]).is_empty());
        assert_eq!(seen(first, [15, 0, 5]), [thing("piston_head", [1, 0, 0])]);
        assert_eq!(seen(first, [15, 5, 9]), [thing("dragon_head", [1, 0, 0])]);
        assert_eq!(
            seen(second, [0, 2, 2]),
            [thing("dragon_wall_head", [-1, 0, 0])]
        );
    }
}

#[test]
fn a_dragon_head_reaches_by_its_turn() {
    let head: &Placed = &[([8, 0, 8], "dragon_head", &[("rotation", "0")])];
    let (_temp, world) = world("reach-dragon", &[(0, 0, head)], Vec::new());
    let chunk = read(&world, 0, 0);
    assert_eq!(seen(&chunk, [8, 0, 7]), [thing("dragon_head", [0, 0, 1])]);
    assert!(shows_at(&chunk, [8, 0, 9]).is_empty());
    assert!(shows_at(&chunk, [7, 0, 8]).is_empty());
}

#[test]
fn plants_and_statues_reach_by_their_shapes() {
    let placed: &Placed = &[
        ([1, 2, 1], "wheat", &[]),
        ([3, 2, 1], "copper_golem_statue", &[]),
        ([5, 2, 1], "rail", &[("shape", "ascending_east")]),
        ([7, 2, 1], "rail", &[("shape", "north_south")]),
    ];
    let (_temp, world) = world("reach-shapes", &[(0, 0, placed)], Vec::new());
    let chunk = read(&world, 0, 0);
    assert_eq!(seen(&chunk, [1, 1, 1]), [thing("wheat", [0, 1, 0])]);
    let statue = [thing("copper_golem_statue", [0, -1, 0])];
    assert_eq!(seen(&chunk, [3, 3, 1]), statue);
    assert_eq!(seen(&chunk, [5, 3, 1]), [thing("rail", [0, -1, 0])]);
    assert!(shows_at(&chunk, [7, 3, 1]).is_empty());
}

#[test]
fn what_spreads_reaches_across_chunk_sides() {
    let west: &Placed = &[
        ([15, 0, 2], "brain_coral_fan", &[]),
        ([15, 0, 6], "spore_blossom", &[]),
        (
            [15, 0, 10],
            "straw_bed",
            &[("facing", "north"), ("part", "head")],
        ),
    ];
    let (_temp, world) = world("reach-spread", &[(0, 0, west), (1, 0, &[])], Vec::new());
    let east = read(&world, 1, 0);
    for (z, name) in [
        (2, "brain_coral_fan"),
        (6, "spore_blossom"),
        (10, "straw_bed"),
    ] {
        assert_eq!(seen(&east, [0, 0, z]), [thing(name, [-1, 0, 0])]);
    }
}
