//! Models of the states of a world (needs `CHUNKRAY_PACKS` and `CHUNKRAY_DATA`).

use std::path::PathBuf;

use bedrock::BedrockWorld;
use bedrock::census;
use bedrock::models::{coverage, summarize, table_text};
use bedrock::packs::PackStack;
use blocks::Family;
use world::WorldSource;

fn env_dir(name: &str) -> Option<PathBuf> {
    let dir = std::env::var_os(name).map(PathBuf::from);
    if dir.is_none() {
        eprintln!("{name} is not set; skipping");
    }
    dir
}

#[test]
fn big_town_models() {
    let (Some(packs), Some(data)) = (env_dir("CHUNKRAY_PACKS"), env_dir("CHUNKRAY_DATA")) else {
        return;
    };
    let stack = PackStack::open(&packs).unwrap();
    let world = BedrockWorld::open(&data.join("big-town")).unwrap();
    let result = census::run(&world, &world.dimensions()).unwrap();
    let rows = coverage(&stack, &result);
    let s = summarize(&rows);
    for f in &s.families {
        println!(
            "{:<20} {:>5} states {:>13} blocks {}",
            f.family.name(),
            f.states,
            f.blocks,
            f.kind()
        );
    }
    println!("{s:#?}");

    assert_eq!(s.non_air_blocks, 1_703_326_304);
    assert_eq!(s.non_air_blocks, result.non_air(0) + result.non_air(1));
    assert_eq!((s.error_states, s.error_blocks), (0, 0));
    assert_eq!(s.real_states + s.fallback_states, rows.len() - 1);
    assert_eq!(s.real_blocks + s.fallback_blocks, s.non_air_blocks);
    // Real models are exactly the Cube and Leaves states.
    let totals = |family: Family| {
        s.families
            .iter()
            .find(|f| f.family == family)
            .map(|f| (f.states, f.blocks, f.fallback_states))
    };
    assert_eq!(totals(Family::Leaves), Some((29, 8_084_933, 0)));
    assert_eq!(totals(Family::Cube), Some((475, 1_628_792_672, 0)));
    assert_eq!(s.real_blocks, 1_636_877_605);
    let share = s.real_blocks as f64 * 100.0 / s.non_air_blocks as f64;
    assert_eq!(format!("{share:.2}"), "96.10");
    assert_eq!(totals(Family::Liquid).map(|t| t.1), Some(60_863_760));
    assert_eq!(totals(Family::CrossPlant).map(|t| t.1), Some(2_751_291));
    // The three old stone slab names contain "slab", so the slab rule takes them first.
    assert_eq!(totals(Family::Unknown), None);
    assert!(rows.iter().all(|r| r.family != Family::Unknown));

    // A second build gives the same table.
    let again = coverage(&stack, &result);
    assert_eq!(table_text(&rows), table_text(&again));
}
