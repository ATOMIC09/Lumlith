//! The neighbour pass on big-town: stored stair corners, fence and pane connections against the
//! computed ones (needs `CHUNKRAY_DATA`).

use std::path::PathBuf;

use bedrock::BedrockWorld;
use bedrock::models::Corner;
use bedrock::neighbours::{run, table_text};
use world::Dimension;

#[test]
fn big_town_stairs_liquids_fences_panes_and_gates() {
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

    // Fences and panes with stored connections: the rules agree with what the game stored.
    let f = &r.fences;
    assert_eq!(
        (f.cells, f.sides_agreeing, f.cells_agreeing),
        (18_851, 75_357, 18_809)
    );
    assert!(f.cell_agreement() >= 95.0 && f.side_agreement() >= 95.0);
    assert_eq!(f.unstored, [9_484, 108_508, 1_267, 151, 99]);
    assert_eq!(f.skipped, 43_854);
    let p = &r.panes;
    assert_eq!(
        (p.cells, p.sides_agreeing, p.cells_agreeing),
        (14_305, 57_037, 14_213)
    );
    assert!(p.cell_agreement() >= 95.0 && p.side_agreement() >= 95.0);
    assert_eq!(p.unstored, [31, 235, 1_757, 9_796, 13]);
    assert_eq!(p.skipped, 5_537);
    // Fence gates: facing south or north (0, 2) they have fences and walls mostly on the east and
    // west; facing west or east (1, 3) mostly on the north and south.
    assert_eq!(r.gates.values().map(|g| g.cells).sum::<u64>(), 200);
    assert_eq!(r.gates_skipped, 33);
    for (direction, across) in [(0, [2, 3]), (2, [2, 3]), (1, [0, 1]), (3, [0, 1])] {
        let g = r.gates[&direction];
        let along = [0, 1, 2, 3].into_iter().filter(|i| !across.contains(i));
        for i in across {
            assert!(g.with_fence_or_wall[i] * 2 > g.cells, "{direction} {i}");
        }
        for i in along {
            assert!(g.with_fence_or_wall[i] * 4 < g.cells, "{direction} {i}");
        }
    }

    // A second run gives the same counts.
    assert_eq!(run(&world, Dimension::Overworld).unwrap(), r);
}
