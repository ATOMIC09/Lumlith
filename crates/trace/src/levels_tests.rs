use std::sync::atomic::{AtomicU64, Ordering};

use blocks::{Family, Material, Medium, Model, ModelFace, Opacity, Part};
use scene::{RenderBox, Unwatched};
use world::{BlockState, Dimension};

use super::*;

const AIR: u16 = 0;
const STONE: u16 = 1;
const TORCH: u16 = 2;
const WATER: u16 = 3;
const LEAVES: u16 = 4;
const LOW_SLAB: u16 = 5;
const HIGH_SLAB: u16 = 6;
const STAIRS: u16 = 7;
const TINTED: u16 = 8;

type Bounds = ([f32; 3], [f32; 3]);

fn part(bounds: Bounds, material: Material) -> Part {
    let faces = std::array::from_fn(|_| Some(ModelFace::new("t")));
    Part::boxed(bounds.0, bounds.1, faces, material)
}

/// The blocks of the ids above, in their order.
fn registry() -> (Registry, Vec<blocks::ModelId>) {
    let opaque = Material::plain(Opacity::Opaque);
    let cube: Bounds = ([0.0; 3], [16.0; 3]);
    let low: Bounds = ([0.0; 3], [16.0, 8.0, 16.0]);
    let high: Bounds = ([0.0, 8.0, 0.0], [16.0; 3]);
    let back: Bounds = ([0.0, 8.0, 0.0], [16.0, 16.0, 8.0]);
    let lamp = Material {
        emission: 14.0,
        ..Material::plain(Opacity::Cutout)
    };
    let water = Material {
        medium: Medium::Water,
        ..Material::plain(Opacity::Blend)
    };
    let kinds = [
        ("stone", vec![part(cube, opaque)]),
        (
            "torch",
            vec![part(([7.0, 0.0, 7.0], [9.0, 10.0, 9.0]), lamp)],
        ),
        ("water", vec![part(cube, water)]),
        (
            "oak_leaves",
            vec![part(cube, Material::plain(Opacity::Cutout))],
        ),
        ("oak_slab", vec![part(low, opaque)]),
        ("stone_slab", vec![part(high, opaque)]),
        ("oak_stairs", vec![part(low, opaque), part(back, opaque)]),
        (
            "tinted_glass",
            vec![part(cube, Material::plain(Opacity::Blend))],
        ),
    ];
    let mut registry = Registry::new();
    let ids = kinds
        .into_iter()
        .map(|(name, parts)| {
            let state = BlockState::new(format!("minecraft:{name}"), vec![]);
            registry.model(&state, |_| {
                let model = Model {
                    parts,
                    fallback: false,
                };
                (Family::Special, model)
            })
        })
        .collect();
    (registry, ids)
}

fn levels(size: [i32; 3], open_sky: bool, cell: impl Fn(i32, i32, i32) -> u16) -> Levels {
    let (registry, ids) = registry();
    let bbox = RenderBox::new(Dimension::Overworld, [0; 3], size).unwrap();
    let scene = Scene::from_cells(bbox, ids, cell).unwrap();
    Levels::of(&scene, &registry, open_sky, &Unwatched).unwrap()
}

fn sky(levels: &Levels, x: i32, y: i32, z: i32) -> u8 {
    levels.get(x, y, z) >> 4
}

fn block(levels: &Levels, x: i32, y: i32, z: i32) -> u8 {
    levels.get(x, y, z) & 15
}

#[test]
fn a_torch_in_the_open_and_behind_a_wall() {
    let torch = |x, y, z| {
        if [x, y, z] == [10, 10, 10] {
            TORCH
        } else {
            AIR
        }
    };
    let open = levels([32, 32, 32], false, torch);
    for x in 0..32i32 {
        assert_eq!(
            block(&open, x, 10, 10),
            14u8.saturating_sub((x - 10).unsigned_abs() as u8)
        );
    }
    assert_eq!(block(&open, 12, 13, 9), 8);
    // A wall 5 by 5 one step east of the torch: light goes round its edge.
    let walled = levels([32, 32, 32], false, |x, y, z| {
        if x == 11 && (8..13).contains(&y) && (8..13).contains(&z) {
            STONE
        } else {
            torch(x, y, z)
        }
    });
    assert_eq!(block(&walled, 11, 10, 10), 0);
    assert_eq!(block(&walled, 12, 10, 10), 14 - 8);
}

#[test]
fn a_shaft_takes_the_sky_straight_down() {
    let l = levels([20, 40, 20], true, |x, y, z| {
        // Stone up to the top, a shaft and a side tunnel at its foot.
        let shaft = x == 10 && z == 10 && y >= 2;
        let tunnel = y == 2 && z == 10 && (10..16).contains(&x);
        if shaft || tunnel { AIR } else { STONE }
    });
    assert_eq!(sky(&l, 10, 2, 10), 15);
    assert_eq!(sky(&l, 13, 2, 10), 12);
    assert_eq!(sky(&l, 9, 2, 10), 0);
}

#[test]
fn water_leaves_and_tinted_glass_take_from_the_sky() {
    let floor = |ceiling: u16| {
        // A closed room of stone inside the box, its roof of one kind.
        move |x: i32, y: i32, z: i32| {
            let inside = (2..6).contains(&x) && (2..6).contains(&z);
            match y {
                5 if inside => ceiling,
                1..5 if inside => AIR,
                _ => STONE,
            }
        }
    };
    let leaves = levels([8, 6, 8], true, floor(LEAVES));
    assert_eq!(sky(&leaves, 3, 5, 3), 14);
    assert_eq!(sky(&leaves, 3, 4, 3), 13);
    assert_eq!(sky(&levels([8, 6, 8], true, floor(TINTED)), 3, 4, 3), 0);
    let water = levels([8, 12, 8], true, |x, y, z| match (x, y, z) {
        (3, 2.., 3) => WATER,
        _ => STONE,
    });
    assert_eq!(sky(&water, 3, 11, 3), 14);
    assert_eq!(sky(&water, 3, 8, 3), 11);
}

#[test]
fn slabs_over_a_room() {
    let room = |roof: u16| {
        move |x: i32, y: i32, z: i32| {
            let inside = (2..6).contains(&x) && (2..6).contains(&z);
            match y {
                4 if inside => roof,
                1..4 if inside => AIR,
                5 => AIR,
                _ => STONE,
            }
        }
    };
    let low = levels([8, 6, 8], true, room(LOW_SLAB));
    assert_eq!(sky(&low, 3, 4, 3), 15);
    assert_eq!(sky(&low, 3, 3, 3), 0);
    let high = levels([8, 6, 8], true, room(HIGH_SLAB));
    assert_eq!(sky(&high, 3, 4, 3), 0);
    assert_eq!(sky(&high, 3, 3, 3), 0);
}

#[test]
fn stairs_stop_light_below_and_behind() {
    // A tunnel along z with the stairs in it, a torch south of them.
    let l = levels([3, 3, 9], false, |x, y, z| match (x, y, z) {
        (1, 1, 4) => STAIRS,
        (1, 1, 6) => TORCH,
        (1, 1, _) => AIR,
        _ => STONE,
    });
    assert_eq!(block(&l, 1, 1, 4), 12);
    // Its back is north, so nothing goes on.
    assert_eq!(block(&l, 1, 1, 3), 0);
}

#[test]
fn a_lamp_at_the_side_and_the_sky_around_the_box() {
    let l = levels([9, 9, 9], true, |x, y, z| match (x, y, z) {
        (0, 4, 4) => TORCH,
        (_, 0, _) => AIR,
        _ => STONE,
    });
    assert_eq!(block(&l, 0, 4, 4), 14);
    assert_eq!(block(&l, 1, 4, 4), 0);
    // Past the box is open air, and it lights the lowest layer from below and from the sides.
    assert_eq!(sky(&l, -1, 4, 4), 15);
    assert_eq!(sky(&l, 4, 0, 4), 14);
    let nether = levels([9, 9, 9], false, |_, _, _| AIR);
    assert_eq!(nether.get(4, 4, 4), 0);
    assert_eq!(nether.get(-1, 4, 4), 0);
    assert!(nether.pool().is_empty());
}

#[test]
fn cancelling_gives_nothing() {
    /// Stops once it has been asked this often.
    struct After(AtomicU64);
    impl Watch for After {
        fn progress(&self, _done: u64, _total: u64) {}

        fn cancelled(&self) -> bool {
            self.0
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                .is_err()
        }
    }
    let (registry, ids) = registry();
    let bbox = RenderBox::new(Dimension::Overworld, [0; 3], [16; 3]).unwrap();
    let scene = Scene::from_cells(bbox, ids, |_, _, _| AIR).unwrap();
    for asked in [0, 6, 12] {
        let watch = After(AtomicU64::new(asked));
        assert!(
            Levels::of(&scene, &registry, true, &watch).is_none(),
            "{asked}"
        );
    }
}
