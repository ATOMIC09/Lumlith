//! The pass on small made-up scenes.

use blocks::ModelId;
use scene::{RenderBox, Scene};
use world::Dimension;

use crate::*;

const AIR: u16 = 0;
const STONE: u16 = 1;
const GLASS: u16 = 2;
const OCCLUDING: [bool; 3] = [false, true, false];

fn scene(size: [i32; 3], cell: impl Fn(i32, i32, i32) -> u16) -> Scene {
    let bbox = RenderBox::new(Dimension::Overworld, [0; 3], size).unwrap();
    Scene::from_cells(bbox, vec![ModelId(0), ModelId(1)], cell).unwrap()
}

fn visited(scene: &Scene) -> Volume {
    visited_cells(scene, &OCCLUDING, &DIRECTIONS)
}

#[test]
fn flat_ground_keeps_the_surface_and_hides_the_depth() {
    let s = scene([64, 48, 64], |_, y, _| if y < 24 { STONE } else { AIR });
    let cells = visited(&s);
    assert!(cells.get(32, 23, 32) && cells.get(32, 24, 32) && cells.get(32, 47, 32));
    assert!(!cells.get(32, 22, 32));
    let keep = visible_bricks(&s, &OCCLUDING);
    for x in 0..8 {
        for z in 0..8 {
            assert!(keep.get(x, 2, z) && keep.get(x, 3, z) && keep.get(x, 5, z));
        }
    }
    assert!(!keep.get(3, 0, 3) && !keep.get(4, 1, 4));
    // Rays meet the cut sides of the box.
    assert!(keep.get(0, 0, 3) && keep.get(7, 0, 3) && keep.get(3, 0, 0) && keep.get(3, 0, 7));
}

#[test]
fn overhang_is_seen_under_as_far_as_the_rays_reach() {
    // A floor up to y 3 and a roof at y 12: a ray under the roof falls 8 blocks, which takes it
    // 9.8 blocks along x and z.
    let roof = |x: i32, z: i32| (16..112).contains(&x) && (16..112).contains(&z);
    let s = scene([128, 32, 128], |x, y, z| {
        if y < 4 || (y == 12 && roof(x, z)) {
            STONE
        } else {
            AIR
        }
    });
    let cells = visited(&s);
    assert!(cells.get(16 + 6, 3, 64) && cells.get(111 - 6, 3, 64));
    assert!(cells.get(64, 3, 16 + 6) && cells.get(64, 3, 111 - 6));
    assert!(!cells.get(16 + 16, 3, 64) && !cells.get(64, 3, 64));
    assert!(!visible_bricks(&s, &OCCLUDING).get(8, 0, 8));
}

#[test]
fn closed_cave_is_hidden() {
    let s = scene([64, 48, 64], |x, y, z| {
        let cave = (24..32).contains(&x) && (8..16).contains(&y) && (24..32).contains(&z);
        if y < 32 && !cave { STONE } else { AIR }
    });
    assert!(!visited(&s).get(28, 12, 28));
    assert!(!visible_bricks(&s, &OCCLUDING).get(3, 1, 3));
}

#[test]
fn shaft_is_seen_only_near_its_mouth() {
    let shaft = |x: i32, z: i32| (30..34).contains(&x) && (30..34).contains(&z);
    let s = scene([64, 48, 64], |x, y, z| {
        if y < 40 && !shaft(x, z) { STONE } else { AIR }
    });
    let cells = visited(&s);
    assert!(cells.get(31, 39, 31) && cells.get(32, 38, 32));
    assert!(!cells.get(31, 30, 31) && !cells.get(32, 20, 32));
}

/// A stone room on a floor whose wall towards +x is `wall`.
fn room(wall: u16) -> Scene {
    scene([64, 32, 64], move |x, y, z| {
        let inside = |v: i32| (16..48).contains(&v);
        if y < 4 {
            STONE
        } else if y > 14 || !inside(x) || !inside(z) {
            AIR
        } else if x == 47 {
            wall
        } else if y == 14 || x == 16 || z == 16 || z == 47 {
            STONE
        } else {
            AIR
        }
    })
}

#[test]
fn glass_window_shows_what_is_behind_it() {
    assert!(visited(&room(GLASS)).get(40, 3, 32));
    assert!(!visited(&room(STONE)).get(40, 3, 32));
}

#[test]
fn each_direction_sees_from_its_own_side() {
    // Only rays that go towards -x get in through the open side at +x: yaw 45 and 135.
    let s = room(AIR);
    for (i, direction) in DIRECTIONS.into_iter().enumerate() {
        let cells = visited_cells(&s, &OCCLUDING, &[direction]);
        assert_eq!(cells.get(40, 3, 32), i < 2, "direction {i}");
    }
}

/// A small random number generator.
struct Random(u64);

impl Random {
    fn unit(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// The cells a ray from `from` along `dir` visits, up to the first occluding one.
fn ray_cells(s: &Scene, from: [f64; 3], dir: [f64; 3]) -> Vec<[usize; 3]> {
    let size = s.size().map(|v| v as i64);
    let mut cell: [i64; 3] =
        std::array::from_fn(|a| (from[a].floor() as i64).clamp(0, size[a] - 1));
    let step = dir.map(|d| if d > 0.0 { 1 } else { -1 });
    let mut next: [f64; 3] = std::array::from_fn(|a| {
        let edge = cell[a] + i64::from(step[a] > 0);
        (edge as f64 - from[a]) / dir[a]
    });
    let mut out = Vec::new();
    loop {
        out.push(cell.map(|c| c as usize));
        let [x, y, z] = cell.map(|c| c as i32);
        if OCCLUDING[usize::from(s.cell(x, y, z))] {
            return out;
        }
        let a = (0..3).min_by(|&a, &b| next[a].total_cmp(&next[b])).unwrap();
        next[a] += 1.0 / dir[a].abs();
        cell[a] += i64::from(step[a]);
        if cell[a] < 0 || cell[a] >= size[a] {
            return out;
        }
    }
}

#[test]
fn single_rays_only_visit_kept_cells() {
    let mut random = Random(7);
    let size = [40i32, 32, 40];
    let side = 1.5f64.sqrt();
    for round in 0..24 {
        let density = 0.02 + 0.6 * random.unit() * random.unit();
        let ids: Vec<u16> = (0..size[0] * size[1] * size[2])
            .map(|_| match random.unit() {
                r if r < density => STONE,
                r if r < density + 0.02 => GLASS,
                _ => AIR,
            })
            .collect();
        let s = scene(size, |x, y, z| {
            ids[((y * size[2] + z) * size[0] + x) as usize]
        });
        for direction in DIRECTIONS {
            let cells = visited_cells(&s, &OCCLUDING, &[direction]);
            let keep = bricks_near(&cells);
            let near = |p: [usize; 3]| {
                (0..27).any(|i| {
                    let q: [usize; 3] =
                        std::array::from_fn(|a| (p[a] + i / [1, 3, 9][a] % 3).wrapping_sub(1));
                    cells.get(q[0], q[1], q[2])
                })
            };
            let sign = |low: bool| if low { -side } else { side };
            let dir = [sign(direction.to_low_x), -1.0, sign(direction.to_low_z)];
            for ray in 0..3000 {
                // From the top, or from one of the two sides the rays come in through.
                let mut from: [f64; 3] =
                    std::array::from_fn(|a| random.unit() * f64::from(size[a]));
                match ray % 4 {
                    0 | 1 => from[1] = f64::from(size[1]),
                    2 => from[0] = if direction.to_low_x { 40.0 } else { 0.0 },
                    _ => from[2] = if direction.to_low_z { 40.0 } else { 0.0 },
                }
                for p in ray_cells(&s, from, dir) {
                    assert!(near(p), "round {round} {direction:?} from {from:?}: {p:?}");
                    assert!(keep.get(p[0] / 8, p[1] / 8, p[2] / 8));
                }
            }
        }
    }
}

#[test]
fn hidden_bricks_become_the_cover() {
    let s = scene([64, 48, 64], |_, y, _| if y < 24 { STONE } else { AIR });
    let keep = visible_bricks(&s, &OCCLUDING);
    let hidden = hide_bricks(&s, &keep, ModelId(2)).unwrap();
    assert_eq!(hidden.cell(28, 4, 28), 3);
    assert_eq!(hidden.cell(28, 23, 28), STONE);
    assert_eq!(hidden.cell(28, 30, 28), AIR);
    assert_eq!(hidden.model_id(3), Some(ModelId(2)));
}

#[test]
fn only_full_opaque_cubes_occlude() {
    use blocks::{Model, Registry};
    let mut registry = Registry::new();
    let cover = cover_model(&mut registry);
    assert!(is_occluding(registry.get(cover)));
    assert!(!is_occluding(&Model::air()));
    let glass = {
        let mut m = registry.get(cover).clone();
        m.parts[0].material.opacity = blocks::Opacity::Cutout;
        m
    };
    assert!(!is_occluding(&glass));
}
