//! Chunks of the form from 26.3 on, and chunks an upgrade converted.

mod common;

use common::*;
use java::biomes::id_of;
use java::{JavaWorld, Tag};
use world::{Chunk, ChunkPos, Dimension, PropValue, WorldSource};

/// A world whose overworld holds the given chunks of region 0, 0.
fn world_of(tag: &str, chunks: &[Stored]) -> (Temp, JavaWorld) {
    let temp = Temp::new(tag);
    write_level(&temp.0, vec![("DataVersion", Tag::Int(5141))]);
    write_region(&temp.0.join("region"), chunks);
    let world = JavaWorld::open(&temp.0).unwrap();
    (temp, world)
}

fn read(world: &JavaWorld, x: i32) -> Option<Chunk> {
    world
        .read_chunk(Dimension::Overworld, ChunkPos { x, z: 0 })
        .unwrap()
}

/// A chunk of the new form, with `extra` fields.
fn new_chunk(status: &str, sections: Vec<Tag>, extra: Vec<(&str, Tag)>) -> Tag {
    let mut fields = vec![
        ("DataVersion", Tag::Int(5141)),
        ("status", text(status)),
        ("sections", Tag::List(sections)),
    ];
    fields.extend(extra);
    compound(fields)
}

fn palette_of(entries: Vec<Tag>, data: Option<Vec<i64>>) -> Tag {
    let mut fields = vec![("palette", Tag::List(entries))];
    fields.extend(data.map(|d| ("data", Tag::LongArray(d))));
    compound(fields)
}

/// How a list of mixed kinds holds a text.
fn wrapped(value: &str) -> Tag {
    compound(vec![("", text(value))])
}

fn stone_section(y: i8, extra: Vec<(&str, Tag)>) -> Tag {
    let mut fields = vec![
        ("Y", Tag::Byte(y)),
        (
            "block_states",
            palette_of(vec![text("minecraft:stone")], None),
        ),
    ];
    fields.extend(extra);
    compound(fields)
}

#[test]
fn entries_of_a_mixed_list() {
    let fence = compound(vec![
        ("id", text("minecraft:oak_fence")),
        (
            "properties",
            compound(vec![
                ("east", text("true")),
                ("north", text("false")),
                ("south", text("false")),
                ("west", text("false")),
                ("waterlogged", text("true")),
            ]),
        ),
    ]);
    let palette = vec![
        wrapped("minecraft:stone"),
        fence,
        wrapped("minecraft:oak_log"),
    ];
    let values: Vec<u16> = (0..4096).map(|i| (i % 3) as u16).collect();
    let section = compound(vec![
        ("Y", Tag::Byte(0)),
        (
            "block_states",
            palette_of(palette, Some(pack(&values, 4, false))),
        ),
    ]);
    let root = new_chunk("minecraft:full", vec![section], vec![]);
    let (_temp, world) = world_of("mixed", &[Stored::new(0, 0, &root)]);
    let chunk = read(&world, 0).unwrap();

    let name = |x| chunk.block(0, x, 0, 0).unwrap().name.as_str();
    assert_eq!(
        [name(0), name(1), name(2)],
        [
            "minecraft:stone",
            "minecraft:oak_fence",
            "minecraft:oak_log"
        ]
    );
    let log = chunk.block(0, 2, 0, 0).unwrap();
    assert_eq!(
        log.properties,
        [("axis".to_owned(), PropValue::Str("y".to_owned()))]
    );
    assert!(chunk.block(1, 1, 0, 0).is_some());
    assert!(chunk.block(1, 2, 0, 0).is_none());
}

#[test]
fn converted_chunks_that_are_to_become_full_are_read() {
    let sections = || vec![stone_section(0, vec![])];
    let target = |status: &str| compound(vec![("target_status", text(status))]);
    let chunks = [
        new_chunk("minecraft:full", sections(), vec![]),
        new_chunk(
            "minecraft:empty",
            sections(),
            vec![("retrogen", target("minecraft:full"))],
        ),
        new_chunk(
            "minecraft:empty",
            sections(),
            vec![("retrogen", target("minecraft:noise"))],
        ),
        new_chunk(
            "minecraft:empty",
            sections(),
            vec![("below_zero_retrogen", target("minecraft:full"))],
        ),
        new_chunk(
            "minecraft:empty",
            sections(),
            vec![("below_zero_retrogen", target("minecraft:features"))],
        ),
        new_chunk("minecraft:features", sections(), vec![]),
    ];
    let stored: Vec<Stored> = (0..)
        .zip(&chunks)
        .map(|(x, c)| Stored::new(x, 0, c))
        .collect();
    let (_temp, world) = world_of("retrogen", &stored);
    let shown: Vec<bool> = (0..6).map(|x| read(&world, x).is_some()).collect();
    assert_eq!(shown, [true, true, false, true, false, false]);
}

#[test]
fn a_biome_for_every_block() {
    let names = |list: &[&str]| list.iter().map(|n| text(n)).collect::<Vec<_>>();
    // Block (1, 2, 3) is the desert, and the top layer is all river. 3 names take 2 bits,
    // 2 names 1 bit: no minimum of 4.
    let mut cells = vec![0u16; 4096];
    cells[(2 << 8) | (3 << 4) | 1] = 1;
    cells[15 << 8..].fill(2);
    let three = names(&["minecraft:plains", "minecraft:desert", "minecraft:river"]);
    let lower = stone_section(
        -1,
        vec![("biomes", palette_of(three, Some(pack(&cells, 2, false))))],
    );
    let upper = stone_section(
        1,
        vec![("biomes", palette_of(names(&["minecraft:jungle"]), None))],
    );
    // A converted chunk has both forms, and the old one is right.
    let both = stone_section(
        0,
        vec![
            ("biomes", palette_of(names(&["minecraft:plains"]), None)),
            ("noise_biomes", {
                let mut cells = vec![0u16; 64];
                cells[(1 << 4) | (2 << 2) | 3] = 1;
                let two = names(&["minecraft:swamp", "minecraft:forest"]);
                palette_of(two, Some(pack(&cells, 1, false)))
            }),
        ],
    );
    let finished = new_chunk("minecraft:full", vec![lower, upper], vec![]);
    let converted = new_chunk("minecraft:full", vec![both], vec![]);
    let (_temp, world) = world_of(
        "per-block",
        &[Stored::new(0, 0, &finished), Stored::new(1, 0, &converted)],
    );
    let biomes = |x| {
        world
            .chunk_biomes(Dimension::Overworld, ChunkPos { x, z: 0 })
            .unwrap()
            .unwrap()
    };
    let id = |name: &str| Some(i32::from(id_of(name)));

    let new = biomes(0);
    assert_eq!(new.id_at(1, -16 + 2, 3), id("desert"));
    assert_eq!(new.id_at(2, -16 + 2, 3), id("plains"));
    assert_eq!(new.id_at(1, -16 + 3, 3), id("plains"));
    assert_eq!(new.id_at(9, -1, 9), id("river"));
    // Section 0 is as near to both: the lower one's top layer.
    assert_eq!(new.id_at(1, 7, 3), id("river"));
    assert_eq!(new.id_at(1, 16, 3), id("jungle"));
    assert_eq!(new.id_at(1, 4000, 3), id("jungle"));
    assert_eq!(new.id_at(1, -4000, 3), id("plains"));
    let converted = biomes(1);
    assert_eq!(converted.id_at(12, 4, 8), id("forest"));
    assert_eq!(converted.id_at(15, 7, 11), id("forest"));
    assert_eq!(converted.id_at(12, 8, 8), id("swamp"));
}

#[test]
fn a_default_state_that_reaches_across_a_side_shows_beside() {
    // A spore blossom has no property and spreads to all sides; its name is all the chunk beside
    // can find in the bytes.
    let section = compound(vec![
        ("Y", Tag::Byte(0)),
        (
            "block_states",
            palette_of(vec![text("minecraft:spore_blossom")], None),
        ),
    ]);
    let air = compound(vec![
        ("Y", Tag::Byte(0)),
        (
            "block_states",
            palette_of(vec![text("minecraft:air")], None),
        ),
    ]);
    let flower = new_chunk("minecraft:full", vec![section], vec![]);
    let beside = new_chunk("minecraft:full", vec![air], vec![]);
    let (_temp, world) = world_of(
        "across",
        &[Stored::new(0, 0, &flower), Stored::new(1, 0, &beside)],
    );
    // The chunk beside is read first, so the flower's chunk is looked at from its bytes.
    let chunk = read(&world, 1).unwrap();
    assert!(
        !chunk.sections.is_empty(),
        "the flowers show in the cells beside"
    );
}
