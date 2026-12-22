//! A region scene with a small budget: what does not fit changes nothing, and places are reused.

use gpu::{PreparedRegion, RegionScene};

/// A region at (x, 0) with `stored` bricks of two kinds of cell, the others air.
fn region(x: i32, stored: usize) -> PreparedRegion {
    PreparedRegion::new(
        [x, 0],
        2,
        16,
        |bx, by, bz, ids| {
            if by == 0 && bz == 0 && bx < stored {
                ids.fill(0);
                ids[0] = 1;
                None
            } else {
                Some(0)
            }
        },
        |_, _| [0; 5],
    )
}

#[test]
fn a_region_that_does_not_fit_changes_nothing() {
    let _guard = gpu::test_lock();
    let device = match gpu::Gpu::open(None) {
        Ok(device) => device,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    // Room for 3 bricks of 1024 bytes.
    let mut scene = RegionScene::new(&device, 0, 16, 3 * 1024).unwrap();
    scene.add(&region(0, 2)).unwrap();
    let before = scene.stats();
    let e = scene.add(&region(1, 2)).unwrap_err();
    assert!(e.contains("does not fit"), "{e}");
    assert_eq!(scene.stats(), before);
    assert!(scene.add(&region(0, 1)).is_err(), "it is there already");
    scene.add(&region(1, 1)).unwrap();
    assert_eq!(scene.stats().brick_bytes, 3 * 1024);
    assert!(scene.remove([0, 0]));
    assert!(!scene.remove([0, 0]));
    scene.add(&region(2, 2)).unwrap();
    assert_eq!(scene.stats().brick_bytes, 3 * 1024);
    assert_eq!((scene.stats().regions, scene.top()), (2, 16));
    scene.wait().unwrap();
}
