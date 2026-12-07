//! Block textures of the installed game against a world (needs `CHUNKRAY_PACKS` and
//! `CHUNKRAY_DATA`).

use std::path::PathBuf;

use bedrock::BedrockWorld;
use bedrock::blockdata::{coverage, summarize};
use bedrock::census;
use bedrock::packs::PackStack;
use world::WorldSource;

fn env_dir(name: &str) -> Option<PathBuf> {
    let dir = std::env::var_os(name).map(PathBuf::from);
    if dir.is_none() {
        eprintln!("{name} is not set; skipping");
    }
    dir
}

#[test]
fn big_town_texture_coverage() {
    let (Some(packs), Some(data)) = (env_dir("CHUNKRAY_PACKS"), env_dir("CHUNKRAY_DATA")) else {
        return;
    };
    let stack = PackStack::open(&packs).unwrap();
    let world = BedrockWorld::open(&data.join("big-town")).unwrap();
    let dims = world.dimensions();
    let result = census::run(&world, &dims).unwrap();
    let rows = coverage(&stack, &result);
    let s = summarize(&rows);
    println!("{s:#?}");
    assert_eq!(s.names, 778);
    assert_eq!((s.exact, s.camel_case, s.alias, s.unknown), (769, 4, 2, 3));
    assert_eq!((s.unknown_states, s.unknown_blocks), (11, 149));
    assert_eq!(
        (s.missing_terrain, s.missing_images, s.other_errors),
        (0, 0, 0)
    );
    assert_eq!((s.one, s.three, s.six), (584, 118, 73));
    // The brief says 125 here. That is the number of names using a terrain key written as a
    // list (21 of them have a one-item list); names with a key of more than one variant are 104.
    assert_eq!(s.multi_variant, 104);
    let unknown: Vec<&str> = rows
        .iter()
        .filter(|r| r.result.is_err())
        .map(|r| r.name.as_str())
        .collect();
    assert_eq!(rows.iter().filter(|r| r.result.is_err()).count(), 3);
    for name in [
        "minecraft:stone_block_slab",
        "minecraft:stone_block_slab4",
        "minecraft:double_stone_block_slab",
    ] {
        assert!(unknown.contains(&name), "{name}");
    }
}
