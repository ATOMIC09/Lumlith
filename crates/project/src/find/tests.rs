use world::{AIR, BlockState, ChunkPos, Dimension, Section, SectionLayer};

use super::*;
use crate::Folders;

fn demo() -> OpenWorld {
    Folders::default().open_world("synthetic:demo").unwrap()
}

fn read(world: &OpenWorld) -> Holdings {
    Holdings::read(world, Dimension::Overworld, &JobState::default())
        .unwrap()
        .unwrap()
}

fn block(name: &str, number: u64) -> BlockHeld {
    BlockHeld {
        name: name.to_owned(),
        ids: vec![format!(
            "minecraft:{}",
            name.to_lowercase().replace(' ', "_")
        )],
        number,
    }
}

fn sign(text: &str, x: i32) -> SignHeld {
    SignHeld {
        text: text.to_owned(),
        pos: [x, 64, 0],
    }
}

fn names(group: &Group<BlockHeld>) -> Vec<&str> {
    group.shown.iter().map(|b| b.name.as_str()).collect()
}

#[test]
fn whole_names_come_first_then_beginnings_then_the_rest_by_number() {
    let held = Holdings {
        // As read: the most frequent first.
        blocks: vec![
            block("Mossy stone", 90),
            block("Stone bricks", 80),
            block("Stone", 1),
            block("Stone slab", 100),
            block("Sandstone", 500),
        ],
        ..Holdings::default()
    };
    let mut held = held;
    held.blocks.sort_by_key(|b| std::cmp::Reverse(b.number));
    let hits = held.search("STONE", [0, 0]);
    let want = ["Stone", "Stone slab", "Stone bricks", "Mossy stone"];
    // A part of a word is not the beginning of one.
    assert_eq!(names(&hits.blocks), want);
    assert_eq!(hits.blocks.more, 0);
}

#[test]
fn every_typed_word_begins_a_word_of_the_name() {
    let held = Holdings {
        blocks: vec![block("Cherry leaves", 3), block("Cherry log", 2)],
        ..Holdings::default()
    };
    for typed in ["cher lea", "leaves cherry", "CHERRY_LEA", "  lea  "] {
        assert_eq!(names(&held.search(typed, [0, 0]).blocks), ["Cherry leaves"]);
    }
    assert_eq!(held.search("cher", [0, 0]).blocks.shown.len(), 2);
    for typed in ["", "  ", "herry", "cherry x"] {
        assert!(
            held.search(typed, [0, 0]).blocks.shown.is_empty(),
            "{typed}"
        );
    }
}

#[test]
fn signs_are_found_by_any_part_and_the_nearest_first() {
    let held = Holdings {
        signs: (0..8)
            .map(|i| sign(&format!("Old Cherry Street {i}"), 100 - i * 10))
            .chain([sign("Cherry", 1000)])
            .collect(),
        ..Holdings::default()
    };
    let hits = held.search("erry", [0, 0]);
    assert_eq!(hits.signs.shown.len(), HIT_LIMIT);
    assert_eq!(hits.signs.more, 4);
    assert_eq!(hits.signs.shown[0].pos[0], 30);
    // The whole text before any part, however far.
    assert_eq!(held.search("cherry", [0, 0]).signs.shown[0].text, "Cherry");
}

#[test]
fn coordinates_are_two_or_three_whole_numbers() {
    let at = |x, y, z| Some(TypedPlace { x, y, z });
    assert_eq!(parse_place("120 -340"), at(120, None, -340));
    assert_eq!(parse_place(" 120, -340 "), at(120, None, -340));
    assert_eq!(parse_place("120,-340"), at(120, None, -340));
    assert_eq!(parse_place("1 2 3"), at(1, Some(2), 3));
    for text in ["", "120", "1 2 3 4", "~1 2", "1.5 2", "a b", "1 2 stone"] {
        assert_eq!(parse_place(text), None, "{text}");
    }
}

#[test]
fn a_world_is_read_and_its_blocks_are_found_nearest_first() {
    let world = demo();
    let held = read(&world);
    let number = |name: &str| held.blocks.iter().find(|b| b.name == name).unwrap().number;
    // One fence at the corner of each of the 16 chunks.
    assert_eq!(number("Oak fence"), 16);
    assert!(!held.biomes.is_empty());
    let counts = world.count(2, &JobState::default()).unwrap().unwrap();
    assert!(held.blocks.iter().map(|b| b.number).sum::<u64>() <= counts.blocks);

    let spots = world
        .spots(
            Dimension::Overworld,
            Sought::Block("oak fence"),
            [17, 1],
            &JobState::default(),
        )
        .unwrap()
        .unwrap();
    assert_eq!(spots.total, 16);
    assert_eq!(spots.nearest.len(), 16);
    assert_eq!(spots.nearest[0], [16, 63, 0]);
    assert_eq!(spots.chunks.len(), 16);
    assert!(spots.chunks.iter().all(|&(_, n)| n == 1));
}

#[test]
fn only_the_nearest_ten_thousand_are_kept() {
    let world = demo();
    let near = [3, -5];
    let spots = world
        .spots(
            Dimension::Overworld,
            Sought::Block("minecraft:stone"),
            near,
            &JobState::default(),
        )
        .unwrap()
        .unwrap();
    assert!(spots.total > MOST_SPOTS as u64);
    assert_eq!(spots.nearest.len(), MOST_SPOTS);
    assert_eq!(
        spots.total,
        spots.chunks.iter().map(|&(_, n)| u64::from(n)).sum::<u64>()
    );
    let distance = |p: &[i32; 3]| (p[0] - near[0]).pow(2) + (p[2] - near[1]).pow(2);
    assert!(
        spots
            .nearest
            .windows(2)
            .all(|w| distance(&w[0]) <= distance(&w[1]))
    );
    // Some 126 blocks of stone lie in each column, so 10,000 end about 5 blocks out.
    assert!(distance(&spots.nearest[MOST_SPOTS - 1]) < 50);
}

#[test]
fn a_biome_is_found_in_columns_at_the_surface() {
    let world = demo();
    let biome = read(&world).biomes[0].id.clone();
    let spots = world
        .spots(
            Dimension::Overworld,
            Sought::Biome(&biome),
            [0, 0],
            &JobState::default(),
        )
        .unwrap()
        .unwrap();
    assert!(spots.total > 0 && spots.total <= 16 * 256);
    assert!(spots.nearest.iter().all(|p| p[1] >= 62), "{biome}");
}

#[test]
fn a_cave_biome_counts_at_its_highest_height_below_the_surface() {
    let layer = SectionLayer {
        palette: vec![BlockState::new("minecraft:stone", vec![])],
        indices: Vec::new(),
    };
    let air = SectionLayer {
        palette: vec![BlockState::new(AIR, vec![])],
        indices: Vec::new(),
    };
    let sections = [
        Section {
            y: 0,
            layers: vec![layer],
        },
        Section {
            y: 1,
            layers: vec![air],
        },
    ];
    let mut found = Default::default();
    spots::find_columns(
        &mut found,
        &sections,
        ChunkPos { x: 0, z: 0 },
        [0, 0],
        &std::sync::atomic::AtomicU64::new(u64::MAX),
        &|_, y, _| y < 8,
    );
    let spots = spots::gather(vec![found], &std::sync::atomic::AtomicU64::new(u64::MAX));
    assert_eq!(spots.total, 256);
    assert_eq!(spots.nearest[0], [0, 7, 0]);
}

#[test]
fn cancelling_gives_nothing() {
    let world = demo();
    let state = JobState::default();
    state.cancel();
    let dim = Dimension::Overworld;
    assert_eq!(Holdings::read(&world, dim, &state).unwrap(), None);
    let spots = world.spots(dim, Sought::Block("stone"), [0, 0], &state);
    assert_eq!(spots.unwrap(), None);
}

/// The groups of single blocks of stone, asked from 0 0, as number and nearest block.
fn groups_of(blocks: &[[i32; 3]]) -> Vec<(u64, [i32; 3])> {
    let mut chunks: std::collections::BTreeMap<(i32, i32), Vec<Section>> = Default::default();
    for &[x, y, z] in blocks {
        let sections = chunks.entry((x >> 4, z >> 4)).or_default();
        let sy = (y >> 4) as i8;
        let at = sections.iter().position(|s| s.y == sy).unwrap_or_else(|| {
            let palette = [AIR, "minecraft:stone"].map(|n| BlockState::new(n, vec![]));
            sections.push(Section {
                y: sy,
                layers: vec![SectionLayer {
                    palette: palette.to_vec(),
                    indices: vec![0; 4096],
                }],
            });
            sections.len() - 1
        });
        let cell = (y & 15) << 8 | (z & 15) << 4 | (x & 15);
        sections[at].layers[0].indices[cell as usize] = 1;
    }
    let bound = std::sync::atomic::AtomicU64::new(u64::MAX);
    let mut found = Default::default();
    for ((x, z), sections) in &chunks {
        let pos = ChunkPos { x: *x, z: *z };
        spots::find_blocks(&mut found, sections, pos, [0, 0], &bound, &|id| {
            id == "minecraft:stone"
        });
    }
    let spots = spots::gather(vec![found], &bound);
    spots.groups.iter().map(|g| (g.number, g.nearest)).collect()
}

#[test]
fn cells_that_touch_by_a_corner_are_one_group() {
    // In one section, and across a section's and a chunk's border, on both sides of 0.
    for (a, b) in [
        ([3, 3, 3], [4, 4, 4]),
        ([15, 15, 15], [16, 16, 16]),
        ([0, 0, 0], [-1, -1, -1]),
        ([-17, -17, -17], [-16, -16, -16]),
        ([15, 0, 0], [16, -1, -1]),
        ([0, 0, 15], [-1, 0, 16]),
    ] {
        let groups = groups_of(&[a, b]);
        assert_eq!(groups.len(), 1, "{a:?} {b:?}");
        assert_eq!(groups[0].0, 2);
    }
}

#[test]
fn a_gap_of_one_empty_cell_parts_groups() {
    // Two parts of one section, the nearer first.
    assert_eq!(
        groups_of(&[[8, 0, 0], [9, 0, 0], [0, 0, 0]]),
        [(1, [0, 0, 0]), (2, [8, 0, 0])]
    );
    for far in [[0, 8, 0], [0, 0, 8], [24, 0, 0], [-5, 0, 0], [0, 24, 0]] {
        assert_eq!(groups_of(&[[0, 0, 0], far]).len(), 2, "{far:?}");
    }
    // Neighbouring sections whose cells do not touch.
    assert_eq!(groups_of(&[[11, 0, 0], [16, 0, 0]]).len(), 2);
    assert_eq!(groups_of(&[[12, 0, 0], [16, 0, 0]]).len(), 1);
}

fn spots_of(world: &OpenWorld, what: &str) -> Spots {
    let state = JobState::default();
    let dim = Dimension::Overworld;
    world
        .spots(dim, Sought::Block(what), [3, -5], &state)
        .unwrap()
        .unwrap()
}

#[test]
fn groups_do_not_depend_on_the_threads() {
    let world = demo();
    let on = |threads| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads);
        pool.build()
            .unwrap()
            .install(|| ["stone", "oak fence"].map(|what| spots_of(&world, what)))
    };
    assert_eq!(on(1), on(8));
}

#[test]
fn the_blocks_of_a_group_are_the_same_read_or_held() {
    let world = demo();
    let dim = Dimension::Overworld;
    let sought = Sought::Block("oak fence");
    let held = spots_of(&world, "oak fence");
    let numbers = held.groups.iter().map(|g| g.number).sum::<u64>();
    assert_eq!(numbers, held.total);
    // Told that not all are held, it reads the chunks.
    let read = Spots {
        total: MOST_SPOTS as u64 + 1,
        ..held.clone()
    };
    for (index, group) in held.groups.iter().enumerate() {
        let [a, b] = [&held, &read].map(|spots| {
            let state = JobState::default();
            world
                .group_blocks(dim, sought, spots, index, &state)
                .unwrap()
                .unwrap()
        });
        assert_eq!(a, b);
        assert_eq!(a.len() as u64, group.number);
        assert_eq!(a[0], group.nearest);
    }
    let state = JobState::default();
    state.cancel();
    for spots in [&held, &read] {
        let blocks = world.group_blocks(dim, sought, spots, 0, &state);
        assert_eq!(blocks.unwrap(), None);
    }
}

#[test]
fn a_group_of_more_than_the_most_spots_gives_the_nearest() {
    let world = demo();
    let spots = spots_of(&world, "stone");
    assert_eq!(spots.groups.len(), 1);
    assert_eq!(spots.groups[0].number, spots.total);
    let blocks = world
        .group_blocks(
            Dimension::Overworld,
            Sought::Block("stone"),
            &spots,
            0,
            &JobState::default(),
        )
        .unwrap()
        .unwrap();
    assert_eq!(blocks, spots.nearest);
}
