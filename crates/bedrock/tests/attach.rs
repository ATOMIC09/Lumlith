//! The attachment check on big-town: the side of the cell with a solid block is the side the
//! cover is on (needs `CHUNKRAY_DATA`).

use std::path::PathBuf;

use bedrock::BedrockWorld;
use bedrock::attach::{AttachResult, attach_many};
use blocks::Face;
use world::Dimension;

/// Checks that the state with `key` set to `value` has its `side` solid in at least 70% of
/// its cells and every other side in under 50%.
fn check_single(result: &AttachResult, key: &str, value: i32, side: Face) {
    let state = format!("[{key}={value}]");
    let row = result
        .rows
        .iter()
        .find(|r| r.state.ends_with(&state))
        .unwrap_or_else(|| panic!("no state {state}"));
    assert!(row.cells >= 500, "{state}: {} cells", row.cells);
    for face in Face::ALL {
        let p = row.percent(face);
        if face == side {
            assert!(p >= 70.0, "{state} {face:?} {p}");
        } else {
            assert!(p < 50.0, "{state} {face:?} {p}");
        }
    }
}

#[test]
fn big_town_attachment() {
    let Some(data) = std::env::var_os("CHUNKRAY_DATA").map(PathBuf::from) else {
        eprintln!("CHUNKRAY_DATA is not set; skipping");
        return;
    };
    let world = BedrockWorld::open(&data.join("big-town")).unwrap();
    let names = ["vine", "glow_lichen", "sculk_vein", "ladder"];
    let results = attach_many(&world, Dimension::Overworld, &names).unwrap();
    for (name, result) in names.iter().zip(&results) {
        println!("{}", bedrock::attach::table_text(name, result));
    }
    let [vine, lichen, sculk, ladder] = results.as_slice() else {
        panic!("four results");
    };
    assert_eq!(vine.chunks, 49_011);
    assert_eq!(
        [vine.checked, lichen.checked, sculk.checked, ladder.checked],
        [368_407, 103_092, 256_181, 4_214]
    );

    // vine_direction_bits: 1 South, 2 West, 4 North, 8 East; none set: hangs from above.
    for (bits, side) in [
        (1, Face::South),
        (2, Face::West),
        (4, Face::North),
        (8, Face::East),
    ] {
        check_single(vine, "vine_direction_bits", bits, side);
    }
    let hanging = vine
        .rows
        .iter()
        .find(|r| r.state.ends_with("[vine_direction_bits=0]"))
        .unwrap();
    assert_eq!(hanging.percent(Face::Up), 100.0);

    // multi_face_direction_bits: 1 Down, 2 Up, 4 South, 8 West, 16 North, 32 East.
    for result in [lichen, sculk] {
        for (bits, side) in [
            (1, Face::Down),
            (2, Face::Up),
            (4, Face::South),
            (8, Face::West),
            (16, Face::North),
            (32, Face::East),
        ] {
            check_single(result, "multi_face_direction_bits", bits, side);
        }
    }

    // facing_direction 2 north, 3 south, 4 west, 5 east: on the opposite side.
    for (facing, side) in [
        (2, Face::South),
        (3, Face::North),
        (4, Face::East),
        (5, Face::West),
    ] {
        check_single(ladder, "facing_direction", facing, side);
    }
}
