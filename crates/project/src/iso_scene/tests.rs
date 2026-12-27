//! A small word buffer that regions cut up; needs a graphics card.

use world::RegionPos;

use super::*;

/// The most bytes the word buffer of these tests takes.
const ROOM: u64 = 4 << 20;

/// A region of about 540 KiB of words, which brings tables of `faces` words.
fn prepared(x: i32, faces: usize) -> IsoPrepared {
    let mut models = trace::ModelWords::default();
    let mut flags = Vec::new();
    if faces > 0 {
        models.models = vec![0, 0];
        models.faces = vec![trace::NO_TEXTURE; faces / trace::FACE_WORDS * trace::FACE_WORDS];
        flags.push(0);
    }
    IsoPrepared {
        models,
        flags,
        images: Vec::new(),
        sides: iso::ALL_SIDES,
        tops: Box::new([]),
        region: gpu::PreparedRegion::new([x, 0], 1, 8, |_, _, _, _| Some(0), |_, _| [0; 5]),
        missing: Vec::new(),
    }
}

#[test]
fn shared_tables_get_room_from_regions_that_cut_the_buffer_up() {
    let gpu = match gpu::Gpu::open(None) {
        Ok(gpu) => gpu,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("no GPU adapter; skipping");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let mut scene = IsoScene::new(&gpu, (0, 8), 512 << 20, 1).unwrap();
    scene.word_room = ROOM;
    // The later a region lies, the less urgent it is.
    let rank = |r: RegionPos| (0, (r.x + 1) as usize, 0);
    let add = |scene: &mut IsoScene, x, faces| scene.add(&prepared(x, faces), u64::MAX, &rank);
    for x in 0..12 {
        add(&mut scene, x, 0).unwrap();
    }
    let full = scene.held.len();
    assert!((4..12).contains(&full), "{full} regions fill the buffer");
    // A table that no hole between the regions holds.
    assert!(add(&mut scene, -1, 300 << 10).unwrap());
    assert!(scene.removed > 0 && scene.held.len() < full);
    assert!(scene.holds(RegionPos { x: -1, z: 0 }));
    // One that does not fit beside its old self: only with the tables packed anew.
    add(&mut scene, 20, 500 << 10).unwrap();
    // More than the buffer takes.
    let e = add(&mut scene, 21, 2 << 20).unwrap_err();
    assert!(e.contains("the tables do not fit"), "{e}");
}
