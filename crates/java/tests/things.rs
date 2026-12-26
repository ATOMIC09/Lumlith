//! Banners, pots, shelves and entities of worlds built here.

mod built;
mod common;

use built::*;
use common::*;
use java::things::{ARMOR_STAND, DATA, Data, ITEM_FRAME, Item, PAINTING, SHOWS};
use java::{JavaWorld, Tag};
use world::AIR;

fn banner(patterns: (&str, Tag)) -> Vec<(&str, Tag)> {
    vec![patterns]
}

fn new_patterns() -> Tag {
    list(vec![
        compound(vec![
            ("pattern", text("minecraft:stripe_top")),
            ("color", text("black")),
        ]),
        compound(vec![
            (
                "pattern",
                compound(vec![("asset_id", text("minecraft:custom"))]),
            ),
            ("color", text("red")),
        ]),
    ])
}

#[test]
fn banners_of_both_forms_reach_into_the_cells_beside() {
    let standing = block("minecraft:red_banner", &[("rotation", "3")]);
    let wall = block("minecraft:blue_wall_banner", &[("facing", "north")]);
    let old = list(vec![
        compound(vec![("Pattern", text("ts")), ("Color", int(15))]),
        compound(vec![("Pattern", text("??")), ("Color", int(1))]),
        compound(vec![("Pattern", text("sc")), ("Color", int(14))]),
    ]);
    // Banners at the top and the bottom of section 0, and one below a section not stored.
    let root = chunk_of(
        NEW,
        vec![blocks_at(
            0,
            &[([1, 15, 1], standing.clone()), ([2, 0, 2], wall.clone())],
        )],
        vec![
            block_entity(
                "minecraft:banner",
                [1, 15, 1],
                banner(("patterns", new_patterns())),
            ),
            block_entity("minecraft:banner", [2, 0, 2], banner(("Patterns", old))),
        ],
    );
    let (_temp, world) = world_of("banners", NEW, &[(0, 0, root)], &[]);
    let chunk = read(&world, 0, 0);
    let ys: Vec<i8> = chunk.sections.iter().map(|s| s.y).collect();
    assert_eq!(ys, [-1, 0, 1]);

    let Some(Data::Banner { patterns }) = data_at(&chunk, [1, 15, 1]) else {
        panic!("no banner");
    };
    let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    assert_eq!(
        patterns,
        [pair("stripe_top", "black"), pair("custom", "red")]
    );
    let above = at(&chunk, [1, 16, 1]).unwrap();
    assert_eq!(above.name, AIR);
    let shown = shows_at(&chunk, [1, 16, 1]);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].at, [0, -1, 0]);
    assert_eq!(shown[0].name, "minecraft:red_banner");
    assert_eq!(value(&shown[0], "rotation"), Some("3"));
    assert_eq!(
        value(&shown[0], DATA),
        property(at(&chunk, [1, 15, 1]).unwrap(), DATA)
    );

    let Some(Data::Banner { patterns }) = data_at(&chunk, [2, 0, 2]) else {
        panic!("no banner");
    };
    assert_eq!(
        patterns,
        [pair("stripe_top", "black"), pair("straight_cross", "red")]
    );
    let below = shows_at(&chunk, [2, -1, 2]);
    assert_eq!(below[0].at, [0, 1, 0]);
    assert_eq!(below[0].name, "minecraft:blue_wall_banner");
}

#[test]
fn plain_banners_pots_and_blank_signs_carry_nothing() {
    let sherds = list(vec![
        text("minecraft:brick"),
        text("minecraft:angler_pottery_sherd"),
        text("minecraft:brick"),
        text("minecraft:skull_pottery_sherd"),
    ]);
    let item = compound(vec![
        ("Slot", byte(1)),
        ("id", text("minecraft:filled_map")),
        ("count", int(1)),
        ("components", compound(vec![("minecraft:map_id", int(7))])),
    ]);
    let dyed = compound(vec![
        ("Slot", byte(2)),
        ("id", text("minecraft:leather_boots")),
        ("Count", byte(1)),
        (
            "tag",
            compound(vec![("display", compound(vec![("color", int(0x12_3456))]))]),
        ),
    ]);
    let root = chunk_of(
        NEW,
        vec![blocks_at(
            0,
            &[
                ([0, 0, 0], block("minecraft:decorated_pot", &[])),
                ([1, 0, 0], block("minecraft:decorated_pot", &[])),
                ([2, 0, 0], block("minecraft:oak_shelf", &[])),
                ([3, 0, 0], block("minecraft:oak_shelf", &[])),
                ([4, 0, 0], block("minecraft:oak_sign", &[])),
                ([5, 0, 0], block("minecraft:white_banner", &[])),
                ([6, 0, 0], block("minecraft:stone", &[])),
            ],
        )],
        vec![
            block_entity("decorated_pot", [0, 0, 0], vec![("sherds", sherds)]),
            block_entity("decorated_pot", [1, 0, 0], vec![]),
            block_entity(
                "shelf",
                [2, 0, 0],
                vec![
                    ("Items", list(vec![item, dyed])),
                    ("align_items_to_bottom", byte(1)),
                ],
            ),
            block_entity("shelf", [3, 0, 0], vec![("Items", list(vec![]))]),
            block_entity("sign", [4, 0, 0], vec![("front_text", compound(vec![]))]),
            block_entity("banner", [5, 0, 0], vec![]),
            // Left over from another block, and outside the chunk.
            block_entity("sign", [6, 0, 0], vec![("Text1", text("x"))]),
            block_entity("sign", [400, 0, 0], vec![("Text1", text("x"))]),
        ],
    );
    let (_temp, world) = world_of("carried", NEW, &[(0, 0, root)], &[]);
    let chunk = read(&world, 0, 0);
    let sherd = |s: &str| Some(format!("{s}_pottery_sherd"));
    assert_eq!(
        data_at(&chunk, [0, 0, 0]),
        Some(Data::Pot {
            sherds: [None, sherd("angler"), None, sherd("skull")]
        })
    );
    let item = |id: &str, map, colour| {
        Some(Item {
            id: id.to_owned(),
            map,
            colour,
            ..Item::default()
        })
    };
    assert_eq!(
        data_at(&chunk, [2, 0, 0]),
        Some(Data::Shelf {
            items: [
                None,
                item("filled_map", Some(7), None),
                item("leather_boots", None, Some(0x12_3456)),
            ],
            bottom: true,
        })
    );
    for x in [1, 3, 4, 5, 6] {
        assert_eq!(data_at(&chunk, [x, 0, 0]), None, "{x}");
    }
    // A plain banner reaches up all the same.
    assert_eq!(shows_at(&chunk, [5, 1, 0]).len(), 1);
}

fn painting(variant: &str, facing: i8, pos: [f64; 3]) -> Tag {
    compound(vec![
        ("id", text("minecraft:painting")),
        ("Pos", doubles(pos)),
        ("facing", byte(facing)),
        ("variant", text(variant)),
    ])
}

fn stand(pos: [f64; 3], rest: Vec<(&str, Tag)>) -> Tag {
    let mut entries = vec![("id", text("minecraft:armor_stand")), ("Pos", doubles(pos))];
    entries.extend(rest);
    compound(entries)
}

fn frame(id: &str, cell: [i32; 3], facing: i8, rest: Vec<(&str, Tag)>) -> Tag {
    let mut entries = vec![
        ("id", text(id)),
        ("Pos", doubles(cell.map(|v| f64::from(v) + 0.5))),
        ("block_pos", Tag::IntArray(cell.to_vec())),
        ("Facing", byte(facing)),
    ];
    entries.extend(rest);
    compound(entries)
}

fn empty_chunk(version: i32) -> Tag {
    chunk_of(version, vec![], vec![])
}

#[test]
fn a_large_painting_on_a_corner_is_seen_in_four_chunks() {
    // 4 x 3, facing south, its middle on the corner in x, on the wall north of z = 0.
    let found = painting("minecraft:donkey_kong", 0, [0.0, 65.5, 0.03125]);
    let chunks: Vec<(i32, i32, Tag)> = [(-1, -1), (0, -1), (-1, 0), (0, 0)]
        .map(|(x, z)| (x, z, empty_chunk(NEW)))
        .to_vec();
    let (_temp, world) = world_of("painting", NEW, &chunks, &[(0, 0, vec![found.clone()])]);
    for x in [-2, -1, 0, 1] {
        let (chunk, local) = if x < 0 { (-1, x + 16) } else { (0, x) };
        let chunk = read(&world, chunk, 0);
        for y in [64, 65, 66] {
            let shown = shows_at(&chunk, [local, y, 0]);
            assert_eq!(shown.len(), 1, "{x} {y}");
            assert_eq!(shown[0].name, PAINTING);
            assert_eq!(shown[0].at, [-x, 65 - y, 0]);
            assert_eq!(value(&shown[0], "facing"), Some("south"));
            assert_eq!(value(&shown[0], "variant"), Some("donkey_kong"));
            let place = ["x", "y", "z"].map(|k| value(&shown[0], k).unwrap());
            assert_eq!(place, ["0", "8", "1"]);
        }
        assert!(at(&chunk, [local, 67, 0]).is_none());
    }
    // And one across all four chunks: on the floor of the corner, a stand.
    let found = stand([0.0, 64.0, 0.0], vec![]);
    let (_temp, world) = world_of("corner", NEW, &chunks, &[(0, 0, vec![found])]);
    for (x, z) in [(-1, -1), (0, -1), (-1, 0), (0, 0)] {
        let cell = [if x < 0 { 15 } else { 0 }, 64, if z < 0 { 15 } else { 0 }];
        let shown = shows_at(&read(&world, x, z), cell);
        assert_eq!(shown.len(), 1, "{x} {z}");
    }
}

#[test]
fn an_armor_stand_on_a_chunk_edge() {
    let item = compound(vec![
        ("id", text("minecraft:iron_helmet")),
        ("count", int(1)),
    ]);
    let found = stand(
        [15.75, 64.0, 8.5],
        vec![
            ("Rotation", list(vec![Tag::Float(-90.4), Tag::Float(0.0)])),
            ("ShowArms", byte(1)),
            (
                "Pose",
                compound(vec![(
                    "Head",
                    list(vec![Tag::Float(1.4), Tag::Float(2.6), Tag::Float(-3.0)]),
                )]),
            ),
            ("equipment", compound(vec![("head", item)])),
        ],
    );
    let small = stand([4.5, 64.0, 4.5], vec![("Small", byte(1))]);
    let chunks = [(0, 0, empty_chunk(NEW)), (1, 0, empty_chunk(NEW))];
    let (_temp, world) = world_of("stand", NEW, &chunks, &[(0, 0, vec![found, small])]);
    // The other chunk first: it must not matter.
    let beside = read(&world, 1, 0);
    let own = read(&world, 0, 0);
    for y in 64..=66 {
        assert_eq!(shows_at(&own, [15, y, 8]).len(), 1);
        let shown = shows_at(&beside, [0, y, 8]);
        assert_eq!(shown[0].at, [-1, 64 - y, 0]);
    }
    assert!(at(&own, [15, 67, 8]).is_none());
    let shown = &shows_at(&own, [15, 64, 8])[0];
    assert_eq!(shown.name, ARMOR_STAND);
    for (key, is) in [
        ("x", "12"),
        ("y", "0"),
        ("z", "8"),
        ("yaw", "270"),
        ("arms", "true"),
        ("base", "true"),
        ("small", "false"),
        ("invisible", "false"),
        ("pose", "[1,3,-3,0,0,0,-10,0,-10,-15,0,10,-1,0,-1,1,0,1]"),
    ] {
        assert_eq!(value(shown, key), Some(is), "{key}");
    }
    let head = Item::from_text(value(shown, "head").unwrap()).unwrap();
    assert_eq!(head.id, "iron_helmet");
    assert_eq!(value(shown, "main"), None);
    assert_eq!(shows_at(&own, [4, 65, 4]).len(), 1);
    assert!(at(&own, [4, 66, 4]).is_none());
}

#[test]
fn frames_share_a_cell_and_a_cell_with_water() {
    let map = compound(vec![
        ("id", text("minecraft:filled_map")),
        ("Count", byte(1)),
        ("tag", compound(vec![("map", int(4))])),
    ]);
    let frames = vec![
        frame("minecraft:item_frame", [3, 0, 3], 3, vec![]),
        frame(
            "minecraft:glow_item_frame",
            [3, 0, 3],
            1,
            vec![("Item", map), ("ItemRotation", byte(9))],
        ),
        frame("minecraft:item_frame", [5, 0, 5], 2, vec![]),
    ];
    let coral = block("minecraft:tube_coral", &[("waterlogged", "true")]);
    let root = chunk_of(NEW, vec![blocks_at(0, &[([5, 0, 5], coral)])], vec![]);
    let (_temp, world) = world_of("frames", NEW, &[(0, 0, root)], &[(0, 0, frames)]);
    let chunk = read(&world, 0, 0);
    let two = shows_at(&chunk, [3, 0, 3]);
    assert_eq!(two.len(), 2);
    assert!(
        two.iter()
            .all(|s| s.name == ITEM_FRAME && s.at == [0, 0, 0])
    );
    assert!(two[0] < two[1]);
    assert_eq!(value(&two[0], "facing"), Some("south"));
    assert_eq!(value(&two[1], "facing"), Some("up"));
    assert_eq!(value(&two[1], "glow"), Some("true"));
    assert_eq!(value(&two[1], "rotation"), Some("1"));
    let item = Item::from_text(value(&two[1], "item").unwrap()).unwrap();
    assert_eq!((item.id.as_str(), item.map), ("filled_map", Some(4)));

    assert_eq!(at(&chunk, [5, 0, 5]).unwrap().name, "minecraft:tube_coral");
    assert_eq!(shows_at(&chunk, [5, 0, 5]).len(), 1);
    assert_eq!(chunk.block(1, 5, 0, 5).unwrap().name, "minecraft:water");
    assert!(property(chunk.block(1, 5, 0, 5).unwrap(), SHOWS).is_none());
}

#[test]
fn an_old_world_keeps_entities_in_its_chunks() {
    let old = |found: Vec<Tag>| {
        compound(vec![
            ("DataVersion", int(OLD)),
            (
                "Level",
                compound(vec![
                    ("Status", text("full")),
                    ("Sections", list(vec![])),
                    ("Entities", list(found)),
                ]),
            ),
        ])
    };
    let found = stand([15.75, 64.0, 8.5], vec![]);
    let hung = compound(vec![
        ("id", text("minecraft:painting")),
        ("Pos", doubles([16.5, 70.5, 3.5])),
        ("Facing", byte(1)),
        ("Motive", text("minecraft:kebab")),
    ]);
    let chunks = [(0, 0, old(vec![found])), (1, 0, old(vec![hung]))];
    let (temp, world) = world_of("old-entities", OLD, &chunks, &[]);
    for again in 0..2 {
        // Read in one order, then in the other with nothing kept.
        let world = if again == 0 {
            &world
        } else {
            &JavaWorld::open(&temp.0).unwrap()
        };
        let order = if again == 0 { [0, 1] } else { [1, 0] };
        for x in order {
            let chunk = read(world, x, 0);
            let cell = [if x == 0 { 15 } else { 0 }, 64, 8];
            assert_eq!(shows_at(&chunk, cell).len(), 1, "{again} {x}");
            if x == 1 {
                let hung = &shows_at(&chunk, [0, 70, 3])[0];
                assert_eq!(value(hung, "facing"), Some("west"));
                assert_eq!(value(hung, "variant"), Some("kebab"));
            }
        }
    }
}

#[test]
fn damaged_entries_are_passed_over_and_many_are_bounded() {
    let damaged = vec![
        compound(vec![]),
        compound(vec![("id", int(3))]),
        compound(vec![("id", text("minecraft:item_frame"))]),
        frame("minecraft:item_frame", [1, 0, 1], 9, vec![]),
        painting("minecraft:kebab", 7, [1.0, 1.0, 1.0]),
        stand([f64::NAN, 0.0, 0.0], vec![]),
        stand([0.0, 1.0e9, 0.0], vec![]),
        compound(vec![
            ("id", text("minecraft:armor_stand")),
            ("Pos", list(vec![text("a")])),
        ]),
    ];
    let mut found = damaged.clone();
    found.extend((0..100).map(|_| frame("minecraft:item_frame", [2, 0, 2], 0, vec![])));
    let root = chunk_of(
        NEW,
        vec![blocks_at(
            0,
            &[([0, 0, 0], block("minecraft:oak_sign", &[]))],
        )],
        vec![
            compound(vec![]),
            compound(vec![("id", text("minecraft:sign"))]),
            block_entity("sign", [0, 0, 0], vec![("front_text", int(3))]),
        ],
    );
    let chunks = [(0, 0, root), (1, 0, empty_chunk(NEW))];
    let (temp, world) = world_of("damaged", NEW, &chunks, &[(0, 0, found), (1, 0, damaged)]);
    let chunk = read(&world, 0, 0);
    assert_eq!(data_at(&chunk, [0, 0, 0]), None);
    assert_eq!(shows_at(&chunk, [2, 0, 2]).len(), 64);
    assert!(at(&chunk, [1, 0, 1]).is_none());

    // An entity file that cannot be unpacked is no error of the chunk.
    let path = temp.0.join("entities").join("r.0.0.mca");
    let mut file = std::fs::read(&path).unwrap();
    file[8192..].fill(0xFF);
    std::fs::write(&path, file).unwrap();
    let world = JavaWorld::open(&temp.0).unwrap();
    assert!(read(&world, 0, 0).sections.len() == 1);
}
