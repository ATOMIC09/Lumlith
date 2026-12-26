//! World folders built here, read through `JavaWorld`.

mod common;

use common::*;
use java::biomes::id_of;
use java::{JavaWorld, Tag};
use world::{Chunk, ChunkPos, Dimension, PropValue, WorldSource};

const AT: ChunkPos = ChunkPos { x: 0, z: 0 };

/// A world whose overworld holds the given chunks of region 0, 0.
fn world_of(tag: &str, chunks: &[Stored]) -> (Temp, JavaWorld) {
    let temp = Temp::new(tag);
    write_level(&temp.0, vec![("DataVersion", Tag::Int(3000))]);
    write_region(&temp.0.join("region"), chunks);
    let world = JavaWorld::open(&temp.0).unwrap();
    (temp, world)
}

fn read(world: &JavaWorld, x: i32) -> Option<Chunk> {
    world
        .read_chunk(Dimension::Overworld, ChunkPos { x, z: 0 })
        .unwrap()
}

fn name_at(chunk: &Chunk, layer: usize, x: usize, y: i32, z: usize) -> Option<&str> {
    chunk.block(layer, x, y, z).map(|s| s.name.as_str())
}

#[test]
fn both_packings_at_4_5_and_6_bits() {
    for count in [16usize, 20, 40] {
        let bits = if count == 16 {
            4
        } else if count == 20 {
            5
        } else {
            6
        };
        let palette: Vec<Tag> = (0..count)
            .map(|i| block(&format!("test:b{i}"), &[]))
            .collect();
        let values: Vec<u16> = (0..4096).map(|i| (i * 7 % count) as u16).collect();
        // The last pair of each is the form the version does not usually write.
        for (version, spanning) in [(2500, true), (2586, false), (2500, false), (2586, true)] {
            let section = compound(vec![
                ("Y", Tag::Byte(1)),
                ("Palette", Tag::List(palette.clone())),
                ("BlockStates", Tag::LongArray(pack(&values, bits, spanning))),
            ]);
            let root = old_chunk(version, vec![section], vec![]);
            let (_temp, world) = world_of("packing", &[Stored::new(0, 0, &root)]);
            let chunk = read(&world, 0).unwrap();
            let layer = &chunk.sections[0].layers[0];
            assert_eq!(layer.indices, values, "{bits} bits, version {version}");
        }
    }
}

#[test]
fn water_renames_and_equal_states() {
    let palette = vec![
        block("minecraft:cave_air", &[]),
        block("minecraft:void_air", &[]),
        block(
            "minecraft:oak_fence",
            &[("waterlogged", "true"), ("east", "true")],
        ),
        block(
            "minecraft:oak_fence",
            &[("waterlogged", "false"), ("east", "true")],
        ),
        block("minecraft:kelp", &[]),
        block("minecraft:grass", &[]),
        block("minecraft:grass_path", &[]),
        block("minecraft:chain", &[]),
    ];
    let values: Vec<u16> = (0..4096).map(|i| (i % 8) as u16).collect();
    let mixed = section(0, palette, Some(pack(&values, 4, false)));
    let air = section(1, vec![block("minecraft:air", &[])], None);
    let light_only = compound(vec![("Y", Tag::Byte(2))]);
    let sea = section(-1, vec![block("minecraft:seagrass", &[])], None);
    let root = chunk(vec![mixed, air, light_only, sea]);
    let (_temp, world) = world_of("water", &[Stored::new(0, 0, &root)]);
    let chunk = read(&world, 0).unwrap();

    let ys: Vec<i8> = chunk.sections.iter().map(|s| s.y).collect();
    assert_eq!(ys, [-1, 0]);
    // Air, the fence, kelp and three renamed blocks.
    assert_eq!(chunk.sections[1].layers[0].palette.len(), 6);
    let names: Vec<_> = (0..8).map(|x| name_at(&chunk, 0, x, 0, 0)).collect();
    assert_eq!(
        names,
        [
            None,
            None,
            Some("minecraft:oak_fence"),
            Some("minecraft:oak_fence"),
            Some("minecraft:kelp"),
            Some("minecraft:short_grass"),
            Some("minecraft:dirt_path"),
            Some("minecraft:iron_chain"),
        ]
    );
    // The sides that are not stored have the fence's defaults.
    let fence = chunk.block(0, 2, 0, 0).unwrap();
    let sides = [
        ("east", "true"),
        ("north", "false"),
        ("south", "false"),
        ("west", "false"),
    ];
    assert_eq!(
        fence.properties,
        sides.map(|(k, v)| (k.to_owned(), PropValue::Str(v.to_owned())))
    );
    let wet: Vec<bool> = (0..8).map(|x| chunk.block(1, x, 0, 0).is_some()).collect();
    assert_eq!(wet, [false, false, true, false, true, false, false, false]);
    let water = chunk.block(1, 2, 0, 0).unwrap();
    assert_eq!(water.name, "minecraft:water");
    assert_eq!(
        water.properties,
        [("level".to_owned(), PropValue::Str("0".to_owned()))]
    );
    assert_eq!(name_at(&chunk, 1, 5, -3, 5), Some("minecraft:water"));
}

#[test]
fn biomes_of_both_forms() {
    let stone = || vec![block("minecraft:stone", &[])];
    let section_with = |y: i8, names: &[&str], data: Option<Vec<i64>>| {
        let mut biomes = vec![(
            "palette",
            Tag::List(names.iter().map(|n| text(n)).collect()),
        )];
        biomes.extend(data.map(|d| ("data", Tag::LongArray(d))));
        compound(vec![
            ("Y", Tag::Byte(y)),
            (
                "block_states",
                compound(vec![("palette", Tag::List(stone()))]),
            ),
            ("biomes", compound(biomes)),
        ])
    };
    // Cell (1, 2, 3) of section -1 is the second biome.
    let mut cells = vec![0u16; 64];
    cells[(2 << 4) | (3 << 2) | 1] = 1;
    let new = chunk(vec![
        section_with(
            -1,
            &["minecraft:plains", "minecraft:desert"],
            Some(pack(&cells, 1, false)),
        ),
        section_with(0, &["minecraft:river"], None),
    ]);
    // Cells from height 0: cell layer 1, z 2, x 3 is a jungle (21).
    let mut numbers = vec![1; 1024];
    numbers[(1 << 4) | (2 << 2) | 3] = 21;
    let tall = old_chunk(2586, vec![], vec![("Biomes", Tag::IntArray(numbers))]);
    let mut columns = vec![2; 256];
    columns[(5 << 4) | 4] = 4;
    let flat = old_chunk(1976, vec![], vec![("Biomes", Tag::IntArray(columns))]);
    let none = old_chunk(1976, vec![], vec![]);
    let (_temp, world) = world_of(
        "biomes",
        &[
            Stored::new(0, 0, &new),
            Stored::new(1, 0, &tall),
            Stored::new(2, 0, &flat),
            Stored::new(3, 0, &none),
        ],
    );
    let biomes = |x| {
        world
            .chunk_biomes(Dimension::Overworld, ChunkPos { x, z: 0 })
            .unwrap()
            .unwrap()
    };
    let id = |name: &str| Some(i32::from(id_of(name)));

    let new = biomes(0);
    assert_eq!(new.id_at(4, -8, 12), id("desert"));
    assert_eq!(new.id_at(4, -12, 12), id("plains"));
    assert_eq!(new.id_at(0, 3, 0), id("river"));
    assert_eq!(new.id_at(0, 4000, 0), id("river"));
    assert_eq!(new.id_at(0, -4000, 0), id("plains"));
    let tall = biomes(1);
    assert_eq!(tall.id_at(12, 5, 8), id("jungle"));
    assert_eq!(tall.id_at(12, 9, 8), id("plains"));
    let flat = biomes(2);
    assert_eq!(flat.id_at(4, 100, 5), id("forest"));
    assert_eq!(flat.id_at(5, 100, 5), id("desert"));
    assert_eq!(biomes(3).id_at(0, 0, 0), None);

    let chunk = read(&world, 2).unwrap();
    assert_eq!(chunk.biomes.get(4, 5), "minecraft:forest");
    assert_eq!(chunk.biomes.get(0, 0), "minecraft:desert");
}

#[test]
fn unfinished_and_damaged_parts() {
    let good = section(0, vec![block("minecraft:stone", &[])], None);
    let two = vec![block("minecraft:stone", &[]), block("minecraft:dirt", &[])];
    let too_short = section(1, two, Some(vec![0; 3]));
    let finished = chunk(vec![good.clone(), too_short]);
    let unfinished = compound(vec![
        ("DataVersion", Tag::Int(3000)),
        ("Status", text("minecraft:features")),
        ("sections", Tag::List(vec![good])),
    ]);
    let (_temp, world) = world_of(
        "status",
        &[Stored::new(0, 0, &finished), Stored::new(1, 0, &unfinished)],
    );
    assert_eq!(read(&world, 0).unwrap().sections.len(), 1);
    assert!(read(&world, 1).is_none());
    let pos = ChunkPos { x: 1, z: 0 };
    assert!(
        world
            .chunk_biomes(Dimension::Overworld, pos)
            .unwrap()
            .is_none()
    );
    assert!(
        world
            .chunk_nbt(Dimension::Overworld, pos)
            .unwrap()
            .is_some()
    );
    assert_eq!(world.chunks(Dimension::Overworld).unwrap().len(), 2);
}

#[test]
fn biomes_and_blocks_unpack_a_chunk_once() {
    let root = chunk(vec![section(0, vec![block("minecraft:stone", &[])], None)]);
    let (temp, world) = world_of("once", &[Stored::new(0, 0, &root)]);
    assert!(
        world
            .chunk_biomes(Dimension::Overworld, AT)
            .unwrap()
            .is_some()
    );
    // Spoil the data but not the tables: only what was kept can answer.
    let path = temp.0.join("region").join("r.0.0.mca");
    let mut file = std::fs::read(&path).unwrap();
    file[8192..].fill(0xFF);
    std::fs::write(&path, file).unwrap();
    assert!(read(&world, 0).is_some());
    assert!(
        world
            .chunk_biomes(Dimension::Overworld, AT)
            .unwrap()
            .is_some()
    );
}
