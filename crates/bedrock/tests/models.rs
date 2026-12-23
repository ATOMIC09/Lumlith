//! Models of the states of a world (needs `CHUNKRAY_PACKS` and `CHUNKRAY_DATA`).

use std::path::PathBuf;

use bedrock::BedrockWorld;
use bedrock::atlas::{build_atlas, model_image_keys};
use bedrock::blockdata::block_entry;
use bedrock::census;
use bedrock::models::{
    coverage, coverage_models, fallback_table_text, pair_rows, pair_rows_in, pairs_table_text,
    summarize, summarize_pairs, table_text,
};
use bedrock::packs::PackStack;
use blocks::{Family, ModelId};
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
    // Real models: Cube, Leaves, Liquid, Slab, Stairs, SnowLayer, Carpet, path, farmland, the
    // plants, the flat covers, the rails, fences, walls, panes and bars, gates, torches, buttons,
    // plates, levers and hooks, doors, trapdoors and coral wall fans.
    let totals = |family: Family| {
        s.families
            .iter()
            .find(|f| f.family == family)
            .map(|f| (f.states, f.blocks, f.fallback_states))
    };
    assert_eq!(totals(Family::Leaves), Some((29, 8_084_933, 0)));
    assert_eq!(totals(Family::Cube), Some((471, 1_628_772_187, 0)));
    assert_eq!(s.real_blocks, 1_703_314_252);
    let share = s.real_blocks as f64 * 100.0 / s.non_air_blocks as f64;
    assert_eq!(format!("{share:.2}"), "100.00");
    assert_eq!(totals(Family::Liquid).map(|t| t.1), Some(60_863_760));
    assert_eq!(totals(Family::Liquid), Some((62, 60_863_760, 0)));
    assert_eq!(totals(Family::SnowLayer), Some((9, 626_492, 0)));
    assert_eq!(totals(Family::Carpet), Some((55, 55_730, 0)));
    // Path and farmland are real; the rest of Special is not, so the family is mixed.
    let special = totals(Family::Special).unwrap();
    assert!(special.2 > 0 && special.2 < special.0);
    let blocks_of = |name: &str| -> u64 {
        rows.iter()
            .filter(|r| r.state.starts_with(&format!("minecraft:{name}")) && !r.fallback)
            .map(|r| r.blocks)
            .sum()
    };
    assert_eq!(blocks_of("grass_path"), 28_065);
    assert_eq!(blocks_of("farmland"), 4_966);
    // Campfires, fire and chains have families of their own, all with real models.
    // Sensors and shriekers, stonecutters, end portal frames, daylight detectors, spawners and
    // beacons too, and vaults, shelves and item frames.
    for family in [
        Family::Campfire,
        Family::Fire,
        Family::Chain,
        Family::Sculk,
        Family::Stonecutter,
        Family::EndPortalFrame,
        Family::DaylightDetector,
        Family::Spawner,
        Family::Beacon,
        Family::Vault,
        Family::Shelf,
        Family::ItemFrame,
    ] {
        assert_eq!(totals(family).map(|t| t.2), Some(0), "{family:?}");
    }
    assert_eq!(
        totals(Family::CrossPlant).map(|t| (t.1, t.2)),
        Some((2_734_783, 0))
    );
    assert_eq!(totals(Family::DoublePlant), Some((25, 143_873, 0)));
    assert_eq!(totals(Family::Crop), Some((60, 5_375, 0)));
    assert_eq!(totals(Family::SnowLayer), Some((9, 626_492, 0)));
    assert_eq!(totals(Family::FlatCover), Some((333, 1_363_581, 0)));
    assert_eq!(totals(Family::Rail), Some((20, 58_360, 0)));
    // The three old stone slab names contain "slab", so the slab rule takes them first; they are
    // upgraded to the current names, so every slab state is real.
    assert_eq!(totals(Family::Slab), Some((109, 32_004, 0)));
    assert_eq!(totals(Family::Stairs), Some((812, 84_960, 0)));
    // Fences, panes and bars, walls and gates are real.
    assert_eq!(totals(Family::Fence), Some((121, 185_714, 0)));
    assert_eq!(totals(Family::PaneBars), Some((121, 33_011, 0)));
    assert_eq!(totals(Family::Wall), Some((264, 4_854, 0)));
    assert_eq!(totals(Family::FenceGate), Some((60, 252, 0)));
    assert_eq!(totals(Family::Torch), Some((21, 15_496, 0)));
    assert_eq!(totals(Family::ButtonPlateLever), Some((67, 7_638, 0)));
    assert_eq!(totals(Family::WallFan), Some((20, 7_522, 0)));
    assert_eq!(totals(Family::Door), Some((171, 1_846, 0)));
    assert_eq!(totals(Family::Trapdoor), Some((145, 4_752, 0)));
    // Pistons and the other redstone blocks, beds and chests are real since M3 T3 to T5.
    assert_eq!(totals(Family::Piston), Some((22, 433, 0)));
    assert_eq!(totals(Family::FacingCube), Some((25, 2_327, 0)));
    assert_eq!(totals(Family::Hopper), Some((10, 1_330, 0)));
    assert_eq!(totals(Family::RedstoneGate), Some((39, 335, 0)));
    assert_eq!(totals(Family::Bed), Some((8, 1_390, 0)));
    assert_eq!(totals(Family::Chest), Some((12, 4_037, 0)));
    // Only the rest of Special is still fallback.
    let still_fallback: Vec<Family> = s
        .families
        .iter()
        .filter(|f| f.fallback_states > 0)
        .map(|f| f.family)
        .collect();
    assert_eq!(still_fallback, vec![Family::Special]);
    assert_eq!(totals(Family::Unknown), None);
    assert!(rows.iter().all(|r| r.family != Family::Unknown));

    // A second build gives the same table.
    let again = coverage(&stack, &result);
    assert_eq!(table_text(&rows), table_text(&again));

    // Cell pairs: layer 1 is mostly water.
    let dims = world.dimensions();
    let pairs = census::pairs(&world, &dims).unwrap();
    let pair_table = pair_rows(&stack, &pairs);
    let ps = summarize_pairs(&pair_table);
    println!("{ps:#?}");
    assert_eq!(ps.cells, 1_016_921);
    assert_eq!(ps.cells, result.non_air(1));
    assert_eq!(ps.pairs, pairs.len());
    assert_eq!(ps.real_pairs + ps.fallback_pairs, ps.pairs);
    assert_eq!(ps.real_cells + ps.fallback_cells, ps.cells);
    // Plants in layer 1 are real, and so are the covers, rails, slabs, stairs, fences and panes
    // that share a cell with water, and so are the attached shapes; the rest stay fallback until
    // their shapes exist.
    assert_eq!((ps.real_pairs, ps.real_cells), (405, 1_015_554));
    assert!(ps.fallback_pairs > 0);
    assert!(pairs.windows(2).all(|w| w[0].cells >= w[1].cells));
    let again = pair_rows(&stack, &census::pairs(&world, &dims).unwrap());
    assert_eq!(pairs_table_text(&pair_table), pairs_table_text(&again));
}

#[test]
fn big_town_atlas() {
    let (Some(packs), Some(data)) = (env_dir("CHUNKRAY_PACKS"), env_dir("CHUNKRAY_DATA")) else {
        return;
    };
    let stack = PackStack::open(&packs).unwrap();
    let world = BedrockWorld::open(&data.join("big-town")).unwrap();
    let dims = world.dimensions();
    let result = census::run(&world, &dims).unwrap();
    let resolve = |name: &str| block_entry(&stack, name);
    let (rows, mut registry) = coverage_models(&resolve, &result);
    let pairs = census::pairs(&world, &dims).unwrap();
    pair_rows_in(&resolve, &pairs, &mut registry);

    let keys = model_image_keys(&registry);
    let packed = build_atlas(&stack, &keys);
    let atlas = &packed.atlas;
    println!(
        "atlas {} x {}, {} textures, {} levels, missing {:?}",
        atlas.width,
        atlas.height,
        atlas.places.len(),
        atlas.level_count(),
        packed.missing
    );
    assert!(packed.missing.is_empty(), "{:?}", packed.missing);
    assert_eq!(atlas.places.len(), keys.len());

    // Every face image of every model has an id, and every place lies inside the atlas.
    for i in 0..registry.len() {
        for part in &registry.get(ModelId(i as u32)).parts {
            for face in part.model_faces().filter(|f| !f.image.is_empty()) {
                assert!(atlas.id(&face.image).is_some(), "{}", face.image);
            }
        }
    }
    for p in &atlas.places {
        assert!(p.w > 0 && p.h > 0);
        assert!(p.x + p.w <= atlas.width && p.y + p.h <= atlas.height);
    }

    let s = summarize(&rows);
    assert_eq!((s.fallback_states, s.fallback_blocks), (146, 12_052));
    assert_eq!(fallback_table_text(&rows).lines().count(), 147);

    // A second build gives the same bytes.
    let again = build_atlas(&stack, &keys);
    assert_eq!(packed, again);
}
