//! The neighbour pass on big-town: stored stair corners against the computed ones (needs
//! `CHUNKRAY_DATA`).

use std::path::PathBuf;

use bedrock::BedrockWorld;
use bedrock::models::Corner;
use bedrock::neighbours::{run, table_text};
use world::Dimension;

#[test]
fn big_town_stair_corners_and_liquids() {
    let Some(data) = std::env::var_os("CHUNKRAY_DATA").map(PathBuf::from) else {
        eprintln!("CHUNKRAY_DATA is not set; skipping");
        return;
    };
    let world = BedrockWorld::open(&data.join("big-town")).unwrap();
    let r = run(&world, Dimension::Overworld).unwrap();
    println!("{}", table_text(&r));

    assert_eq!(r.chunks, 49_011);
    // The rules agree with the corners the game stored.
    assert!(r.agreement() >= 95.0, "{}", r.agreement());
    assert_eq!(r.stored_checked(), 16_477);
    assert_eq!(r.stored_agreeing(), 16_475);
    let outer_left = Corner::OuterLeft.index();
    let inner_right = Corner::InnerRight.index();
    assert_eq!(r.stored[outer_left][outer_left], 254);
    assert_eq!(r.stored[inner_right][inner_right], 182);
    // Left and right are not swapped: no stored left corner is computed as a right one.
    assert_eq!(r.stored[outer_left][Corner::OuterRight.index()], 0);
    assert_eq!(r.stored[Corner::InnerLeft.index()][inner_right], 0);
    assert_eq!(r.unstored_checked(), 38_236);
    assert_eq!(r.unstored, [36_220, 860, 875, 166, 115]);
    assert_eq!(r.stairs_skipped, 15_647);
    assert_eq!(r.water, (42_337_192, 36_235_398));
    assert_eq!(r.lava, (1_730_570, 1_049_161));
    assert_eq!(r.liquid_skipped, 13_494_251);

    // A second run gives the same counts.
    assert_eq!(run(&world, Dimension::Overworld).unwrap(), r);
}
