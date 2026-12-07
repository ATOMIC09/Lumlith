//! Reads the big-town `level.dat` when `CHUNKRAY_DATA` is set.

use std::path::PathBuf;

use bedrock::LevelDat;
use bedrock::nbt::{Tag, read_root};

#[test]
fn big_town_level_dat() {
    let Some(dir) = std::env::var_os("CHUNKRAY_DATA") else {
        println!("CHUNKRAY_DATA is not set: skipping big-town level.dat test");
        return;
    };
    let world = PathBuf::from(dir).join("big-town");
    let level = LevelDat::read(&world.join("level.dat")).unwrap();
    assert_eq!(level.storage_version, 10);

    let Tag::Compound(entries) = &level.root else {
        panic!("root is not a compound");
    };
    // The root name must be empty; read it again from the raw bytes.
    let bytes = std::fs::read(world.join("level.dat")).unwrap();
    let (root_name, _, _) = read_root(&bytes[8..]).unwrap();
    assert_eq!(root_name, "");

    let expected = std::fs::read_to_string(world.join("levelname.txt")).unwrap();
    let matches = level.level_name.as_deref() == Some(expected.trim());
    assert!(matches, "LevelName differs from levelname.txt");
    assert!(matches!(
        level.root.get("StorageVersion"),
        Some(Tag::Int(_))
    ));

    println!(
        "big-town level.dat: storage version {}, {} top-level tags, LevelName matches levelname.txt: {}",
        level.storage_version,
        entries.len(),
        matches
    );
}
