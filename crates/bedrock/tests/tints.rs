//! Loads the biome tints of the installed game when `CHUNKRAY_PACKS` is set.
//!
//! The behaviour packs are read from the folder `behavior_packs` beside it.

use std::path::PathBuf;

use bedrock::packs::PackStack;
use bedrock::tints::BiomeTints;

fn packs_dir() -> Option<PathBuf> {
    match std::env::var_os("CHUNKRAY_PACKS") {
        Some(dir) => Some(PathBuf::from(dir)),
        None => {
            eprintln!("CHUNKRAY_PACKS is not set; skipping");
            None
        }
    }
}

#[test]
fn plains_and_names() {
    let Some(dir) = packs_dir() else {
        return;
    };
    let stack = PackStack::open(&dir).unwrap();
    let tints = BiomeTints::load(&dir, &stack).unwrap();
    assert!(tints.len() > 60);
    let plains = tints.get("plains").unwrap();
    assert_eq!(tints.get("minecraft:plains"), Some(plains));
    assert!((plains.temperature - 0.8).abs() < 1e-6);
    assert!((plains.downfall - 0.4).abs() < 1e-6);
    // The colour map pixel for plains is about (51, 173); allow the neighbours.
    let near = |c: [u8; 3], want: [i32; 3]| {
        c.iter()
            .zip(want)
            .all(|(&a, w)| (i32::from(a) - w).abs() <= 3)
    };
    assert!(near(plains.grass, [145, 188, 88]), "{:?}", plains.grass);
    assert!(near(plains.foliage, [119, 171, 47]), "{:?}", plains.foliage);
    assert!(
        near(plains.dry_foliage, [163, 117, 70]),
        "{:?}",
        plains.dry_foliage
    );
    assert!(tints.get("no_such_biome").is_none());
}

#[test]
fn leaf_colours_and_biome_lookup() {
    let Some(dir) = packs_dir() else {
        return;
    };
    let stack = PackStack::open(&dir).unwrap();
    let tints = BiomeTints::load(&dir, &stack).unwrap();
    let plains = tints.get("plains").unwrap();
    eprintln!(
        "plains birch {:?} evergreen {:?}",
        plains.birch, plains.evergreen
    );
    let c = tints.colours("plains").unwrap();
    assert_eq!(c.birch, plains.birch);
    assert_eq!(c.evergreen, plains.evergreen);
    assert_ne!(tints.colours("desert").unwrap().grass, c.grass);
    assert!(tints.colours("plain").unwrap_err().contains("plains"));
}

#[test]
fn every_named_biome_is_known_to_the_game() {
    let Some(dir) = packs_dir() else {
        return;
    };
    let stack = PackStack::open(&dir).unwrap();
    let tints = BiomeTints::load(&dir, &stack).unwrap();
    let unknown: Vec<&str> = bedrock::biome_names::BIOME_NAMES
        .iter()
        .map(|e| e.1)
        .filter(|n| tints.get(n).is_none())
        .collect();
    assert!(unknown.is_empty(), "not in the game's files: {unknown:?}");
}
