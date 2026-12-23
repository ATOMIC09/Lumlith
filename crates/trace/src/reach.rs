//! Which emitters' light reaches which place: every emitter cell sends rays from its emitting
//! faces, and it joins the list of each place where they arrive. A place is a cell of 4 x 4 x 4
//! blocks together with the way a surface in it looks. The aimed rays of a path point are sent only
//! at the emitters on the list of its place.
//!
//! A list that misses an emitter costs noise, not light: a bounce ray that meets an emitter that
//! is not a candidate counts in full.
//!
//! The lists are kept as the words the GPU reads (section 8 of `pack.rs`).

use blocks::surface::plane;
use blocks::{Face, Opacity};
use rayon::prelude::*;

use crate::aim::{Emitter, FacePoint};
use crate::compiled::{CModel, CShape, EFace};
use crate::path::{OFFSET, frame, random};
use crate::render::mix;
use crate::walk::{MAX_PARTIAL, Spot, Tracer};
use scene::BRICK;

/// The rays of an emitter cell, when all cells together stay within `RAY_BUDGET`.
const MOST_RAYS: usize = 4096;
/// The rays an emitter cell never goes below.
const LEAST_RAYS: usize = 64;
/// About the most rays of all emitters together.
const RAY_BUDGET: usize = 20_000_000;
/// The most emitters of a brick's list.
const MOST_LISTED: usize = 64;
/// The seed of the rays, fixed so that the lists of a scene are always the same.
const SEED: u64 = 0x4c41_4d50;

/// The side of the cell of a place, in blocks.
const CELL: usize = 4;
/// Cells of places along one side of a brick.
const CELLS: usize = BRICK / CELL;
/// The places of a brick: its cells, each with the six directions.
pub(crate) const SLOTS: usize = CELLS * CELLS * CELLS * 6;
/// How much larger another component of a normal must be to take the direction from y, or from x
/// before z, so that the CPU and the GPU agree on slanted faces.
const TIE: f64 = 1e-3;

/// Per place, the emitters whose light arrives there.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Reach {
    /// Per brick (x fastest, then z, then y) the word of its block, 0 when nothing arrives in the
    /// brick. Then the blocks: [`SLOTS`] + 1 words, the words where the lists of the brick's places
    /// start and the last one ends. Then the lists: indices of emitters, in cell order. Empty
    /// without emitters.
    pub(crate) words: Vec<u32>,
    /// What the limit of a list left out.
    pub(crate) stats: ReachStats,
}

/// How full the lamp lists of a scene are.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct ReachStats {
    /// Lists with at least one emitter.
    pub lists: usize,
    /// Lists that reach the limit.
    pub full: usize,
    /// The share of the estimated light arriving at places whose emitter is not on the list.
    pub dropped: f64,
}

/// An emitter and how many of its rays arrived in a place.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Arrival {
    emitter: u32,
    rays: u32,
}

/// The direction (0 to 5: +x, -x, +y, -y, +z, -z) of the largest component of a shading normal.
fn direction(n: [f64; 3]) -> usize {
    let a = n.map(f64::abs);
    let axis = if a[1] >= a[0].max(a[2]) - TIE {
        1
    } else if a[0] >= a[2] - TIE {
        0
    } else {
        2
    };
    axis * 2 + usize::from(n[axis] < 0.0)
}

impl Reach {
    /// The candidates of a point at `place` (see [`Tracer::place_of`]).
    pub(crate) fn candidates(&self, place: usize) -> &[u32] {
        match self.words.get(place / SLOTS) {
            Some(&block) if block != 0 => {
                let at = block as usize + place % SLOTS;
                &self.words[self.words[at] as usize..self.words[at + 1] as usize]
            }
            _ => &[],
        }
    }

    /// Sends the rays of every emitter of `tracer`, on the threads of the pool it is called in.
    pub(crate) fn build(tracer: &Tracer<'_>) -> Reach {
        let emitters = &tracer.emitters.emitters;
        if emitters.is_empty() {
            return Reach::default();
        }
        let rays = (RAY_BUDGET / emitters.len()).clamp(LEAST_RAYS, MOST_RAYS);
        // Per emitter the places its rays arrived in, with how many did.
        let arrived: Vec<Vec<(u32, u32)>> = emitters
            .par_iter()
            .enumerate()
            .map(|(i, e)| tracer.arrivals(i, e, rays))
            .collect();
        // Only the bricks where something arrives get a block, in brick order.
        let grid = tracer.scene.grid();
        let bricks = grid[0] * grid[1] * grid[2];
        let mut block_of = vec![u32::MAX; bricks];
        for &(place, _) in arrived.iter().flatten() {
            block_of[place as usize / SLOTS] = 0;
        }
        let mut blocks = 0;
        for b in block_of.iter_mut().filter(|b| **b != u32::MAX) {
            *b = blocks as u32;
            blocks += 1;
        }
        // Turned round: per place the emitters, in their own order, which is cell order.
        let slot =
            |place: u32| block_of[place as usize / SLOTS] as usize * SLOTS + place as usize % SLOTS;
        let mut start = vec![0usize; blocks * SLOTS + 1];
        for &(place, _) in arrived.iter().flatten() {
            start[slot(place) + 1] += 1;
        }
        for s in 1..start.len() {
            start[s] += start[s - 1];
        }
        let mut next = start.clone();
        let mut all = vec![Arrival::default(); start[blocks * SLOTS]];
        for (i, of_one) in arrived.into_iter().enumerate() {
            for (place, rays) in of_one {
                let at = &mut next[slot(place)];
                all[*at] = Arrival {
                    emitter: i as u32,
                    rays,
                };
                *at += 1;
            }
        }
        let power = |e: u32| tracer.models[emitters[e as usize].model as usize].emit_power;
        let lists: Vec<(Vec<u32>, f64, f64)> = (0..blocks * SLOTS)
            .into_par_iter()
            .map(|s| {
                let of_place = &all[start[s]..start[s + 1]];
                let list = strongest(of_place, power);
                let (mut total, mut dropped) = (0.0, 0.0);
                for a in of_place {
                    let light = power(a.emitter) * f64::from(a.rays);
                    total += light;
                    if list.binary_search(&a.emitter).is_err() {
                        dropped += light;
                    }
                }
                (list, total, dropped)
            })
            .collect();

        let mut words: Vec<u32> = block_of
            .iter()
            .map(|&b| match b {
                u32::MAX => 0,
                b => (bricks + b as usize * (SLOTS + 1)) as u32,
            })
            .collect();
        let mut at = bricks + blocks * (SLOTS + 1);
        for of_block in lists.chunks(SLOTS) {
            words.push(at as u32);
            for (list, _, _) in of_block {
                at += list.len();
                words.push(at as u32);
            }
        }
        let mut stats = ReachStats::default();
        let (mut total, mut dropped) = (0.0, 0.0);
        for (list, of_all, of_dropped) in lists {
            stats.lists += usize::from(!list.is_empty());
            stats.full += usize::from(list.len() == MOST_LISTED);
            total += of_all;
            dropped += of_dropped;
            words.extend(list);
        }
        stats.dropped = if total > 0.0 { dropped / total } else { 0.0 };
        Reach { words, stats }
    }
}

/// The at most [`MOST_LISTED`] emitters of `arrived` with the largest estimated light in the
/// brick (power times the rays that arrived; all emitters send as many), in their order.
fn strongest(arrived: &[Arrival], power: impl Fn(u32) -> f64) -> Vec<u32> {
    let mut kept = arrived.to_vec();
    if kept.len() > MOST_LISTED {
        let light = |a: &Arrival| power(a.emitter) * f64::from(a.rays);
        // Equal light: the earlier emitter.
        kept.select_nth_unstable_by(MOST_LISTED - 1, |a, b| {
            light(b)
                .total_cmp(&light(a))
                .then(a.emitter.cmp(&b.emitter))
        });
        kept.truncate(MOST_LISTED);
    }
    let mut list: Vec<u32> = kept.iter().map(|a| a.emitter).collect();
    list.sort_unstable();
    list
}

/// True when the model fills its cell with opaque faces: no light gets in or out through any side.
fn fills_cell(model: &CModel) -> bool {
    model.parts.iter().any(|p| {
        p.opacity == Opacity::Opaque
            && match &p.shape {
                CShape::Box { min, max, faces } => {
                    *min == [0.0; 3] && *max == [16.0; 3] && faces.iter().all(Option::is_some)
                }
                CShape::Liquid { heights, faces, .. } => {
                    *heights == [16.0; 4] && faces.iter().all(Option::is_some)
                }
                CShape::Quad { .. } => false,
            }
    })
}

/// The side of the cell that emitting face `ef` of `model` lies flush against, if it does.
fn flush_side(model: &CModel, ef: EFace) -> Option<Face> {
    let face = ef.face?;
    let (axis, high) = plane(face);
    let border = if high { 16.0 } else { 0.0 };
    let flush = match &model.parts[ef.part as usize].shape {
        CShape::Box { min, max, .. } => (if high { max[axis] } else { min[axis] }) == border,
        CShape::Liquid { heights, .. } => face != Face::Up || *heights == [16.0; 4],
        CShape::Quad { .. } => false,
    };
    flush.then_some(face)
}

impl Tracer<'_> {
    /// Which sides of `cell`, by the number of the face, have a neighbour that fills its cell.
    fn covered_sides(&self, cell: [i64; 3]) -> [bool; 6] {
        let size = self.scene.size();
        let min = self.scene.bbox().min;
        let mut covered = [false; 6];
        for face in Face::ALL {
            let (axis, high) = plane(face);
            let mut next = cell;
            next[axis] += if high { 1 } else { -1 };
            if next[axis] < 0 || next[axis] >= size[axis] as i64 {
                continue;
            }
            let [x, y, z] = std::array::from_fn(|a| min[a] + next[a] as i32);
            let id = self.scene.cell(x, y, z);
            covered[face.index()] =
                id != 0 && self.models.get(usize::from(id) - 1).is_some_and(fills_cell);
        }
        covered
    }

    /// The place of a point (block coordinates) with shading normal `shade`, kept inside the
    /// grid: `SLOTS` times its brick, plus 6 times its cell within the brick, plus the direction.
    pub(crate) fn place_of(&self, point: [f64; 3], shade: [f64; 3]) -> usize {
        let min = self.scene.bbox().min;
        let grid = self.scene.grid();
        let cell: [usize; 3] = std::array::from_fn(|a| {
            let rel = point[a] - f64::from(min[a]);
            let most = (grid[a] * CELLS) as i64 - 1;
            ((rel / CELL as f64).floor() as i64).clamp(0, most) as usize
        });
        let at = cell.map(|c| c / CELLS);
        let brick = (at[1] * grid[2] + at[2]) * grid[0] + at[0];
        let [x, y, z] = cell.map(|c| c % CELLS);
        brick * SLOTS + ((y * CELLS + z) * CELLS + x) * 6 + direction(shade)
    }

    /// The lamp lists, made on the first call with the threads of the pool it is made in. Not to
    /// be first called from several threads of one pool at once.
    pub(crate) fn reach(&self) -> &Reach {
        self.reach.get_or_init(|| Reach::build(self))
    }

    /// The size in bytes of the lamp lists of the aimed rays, which are made now if they are not
    /// yet.
    pub fn reach_list_bytes(&self) -> usize {
        self.reach().words.len() * 4
    }

    /// How full the lamp lists are; they are made now if they are not yet.
    pub fn reach_list_stats(&self) -> ReachStats {
        self.reach().stats
    }

    /// Sends `rays` rays of emitter `e` (number `index`) and gives the places they arrived in,
    /// each with how many times.
    fn arrivals(&self, index: usize, e: &Emitter, rays: usize) -> Vec<(u32, u32)> {
        let model = &self.models[e.model as usize];
        let min = self.scene.bbox().min;
        let key = mix(SEED ^ (index as u64) << 16);
        let mut places = Vec::new();
        // Rays from a face that a block covers meet that block at once: they are not sent.
        let covered = self.covered_sides(e.cell);
        let is_covered =
            |ef: EFace| flush_side(model, ef).is_some_and(|side| covered[side.index()]);
        if model.emit_faces.iter().all(|&ef| is_covered(ef)) {
            return Vec::new();
        }
        for ray in 0..rays {
            let key = mix(key.wrapping_add(ray as u64));
            let (face, side) = random(key, 0, 0);
            let (a, b) = random(key, 0, 1);
            let ef = model.emit_face(face);
            if is_covered(ef) {
                continue;
            }
            let Some(FacePoint {
                local, mut normal, ..
            }) = model.face_point(ef, a as f32, b as f32)
            else {
                continue;
            };
            // A quad shines to both sides.
            if ef.face.is_none() && side < 0.5 {
                normal = normal.map(|c| -c);
            }
            // Just inside the lamp, so that a block flush against the face is met.
            let start: [f64; 3] = std::array::from_fn(|k| {
                f64::from(min[k]) + e.cell[k] as f64 + local[k] / 16.0 - normal[k] * OFFSET
            });
            let (u1, u2) = random(key, 0, 2);
            let r = u1.sqrt();
            let (s, c) = (u2 * std::f64::consts::TAU).sin_cos();
            let (t, bt) = frame(normal);
            let z = (1.0 - u1).max(0.0).sqrt();
            let dir: [f64; 3] =
                std::array::from_fn(|k| t[k] * r * c + bt[k] * r * s + normal[k] * z);
            let mut skip = Some(Spot {
                cell: e.cell,
                part: ef.part,
            });
            let (mut from, mut travelled, mut crossed) = (start, 0.0, 0);
            while let Some(hit) = self.trace_skipping(from, dir, skip) {
                travelled += hit.t;
                // A surface flush against the face has no place for a path between them.
                if travelled * z > 2.0 * OFFSET {
                    let point = std::array::from_fn(|k| {
                        start[k] + dir[k] * travelled + f64::from(hit.normal[k]) * OFFSET
                    });
                    let shade = hit.shade_normal.map(f64::from);
                    places.push(self.place_of(point, shade) as u32);
                }
                if hit.coverage >= 1.0 || crossed >= MAX_PARTIAL {
                    break;
                }
                from = std::array::from_fn(|k| start[k] + dir[k] * travelled);
                skip = Some(hit.spot);
                crossed += 1;
            }
        }
        places.sort_unstable();
        places
            .chunk_by(|a, b| a == b)
            .map(|run| (run[0], run.len() as u32))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blocks::atlas::{Atlas, AtlasBuilder};
    use blocks::surface::TintColours;
    use blocks::{Family, Material, Model, ModelFace, Registry};
    use scene::{RenderBox, Scene};
    use world::{BlockState, Dimension};

    /// Scene ids of the test scenes.
    const AIR: u16 = 0;
    const STONE: u16 = 1;
    const LAMP: u16 = 2;

    fn atlas() -> Atlas {
        let mut b = AtlasBuilder::new();
        b.add("white", 16, 16, [255u8; 4].repeat(256)).unwrap();
        b.build(4)
    }

    /// A scene of `size` cells with stone and lamp cubes, and its registry.
    fn scene(size: [i32; 3], cell: impl Fn(i32, i32, i32) -> u16) -> (Scene, Registry) {
        let mut registry = Registry::new();
        let models = [("t:stone", 0.0), ("t:lamp", 15.0)]
            .map(|(name, emission)| {
                registry.model(&BlockState::new(name, vec![]), |_| {
                    let mut material = Material::plain(Opacity::Opaque);
                    material.emission = emission;
                    let faces = Face::ALL.map(|_| ModelFace::new("white"));
                    (Family::Cube, Model::cube(faces, material))
                })
            })
            .to_vec();
        let bbox = RenderBox::new(Dimension::Overworld, [0; 3], size).unwrap();
        (Scene::from_cells(bbox, models, cell).unwrap(), registry)
    }

    /// The bricks with a list that holds emitter `e`.
    fn bricks_of(tracer: &Tracer<'_>, e: u32) -> Vec<usize> {
        let grid = tracer.scene.grid();
        (0..grid[0] * grid[1] * grid[2])
            .filter(|&b| (0..SLOTS).any(|s| tracer.reach().candidates(b * SLOTS + s).contains(&e)))
            .collect()
    }

    /// Stone on the outside of the cube of 8 cells at x = 0, air within.
    fn shell(x: i32, y: i32, z: i32) -> bool {
        [x, y, z].iter().any(|&v| v == 0 || v == 7)
    }

    #[test]
    fn a_lamp_in_a_closed_room_is_on_no_list_outside() {
        // A room in the first brick, and a floor outside it in the others.
        let (scene, registry) = scene([24, 16, 16], |x, y, z| {
            if x < 8 && y < 8 && z < 8 {
                if [x, y, z] == [3, 3, 3] {
                    LAMP
                } else if shell(x, y, z) {
                    STONE
                } else {
                    AIR
                }
            } else if y == 0 {
                STONE
            } else {
                AIR
            }
        });
        let atlas = atlas();
        let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
        assert_eq!(bricks_of(&tracer, 0), [0]);
    }

    #[test]
    fn two_rooms_with_a_wall_between_have_their_own_lamps() {
        let (scene, registry) = scene([16, 8, 8], |x, y, z| {
            if [y, z] == [3, 3] && x % 8 == 3 {
                LAMP
            } else if shell(x % 8, y, z) {
                STONE
            } else {
                AIR
            }
        });
        let atlas = atlas();
        let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
        assert_eq!(bricks_of(&tracer, 0), [0]);
        assert_eq!(bricks_of(&tracer, 1), [1]);
    }

    #[test]
    fn a_covered_lamp_sends_nothing() {
        let (scene, registry) = scene([8, 8, 8], |x, y, z| {
            let d = (x - 3).abs() + (y - 3).abs() + (z - 3).abs();
            match d {
                0 => LAMP,
                1 => STONE,
                _ => AIR,
            }
        });
        let atlas = atlas();
        let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
        assert!(tracer.reach().words.iter().all(|&w| w == 0));
    }

    #[test]
    fn a_list_keeps_the_strongest_emitters() {
        let arrived: Vec<Arrival> = (0..100)
            .map(|i| Arrival {
                emitter: i,
                rays: i + 1,
            })
            .collect();
        let kept = strongest(&arrived, |_| 1.0);
        assert_eq!(kept, (36..100).collect::<Vec<_>>());
        // Power counts as much as the rays: the first emitter is far the brightest.
        let kept = strongest(&arrived, |e| if e == 0 { 1000.0 } else { 1.0 });
        assert_eq!(kept.len(), MOST_LISTED);
        assert_eq!((kept[0], kept[1]), (0, 37));
    }

    #[test]
    fn the_lists_are_the_same_for_any_number_of_threads() {
        // A floor under many lamps, more than a list holds.
        let (scene, registry) = scene([32, 8, 32], |x, y, z| match y {
            0 => STONE,
            5 if x % 3 == 0 && z % 3 == 0 => LAMP,
            _ => AIR,
        });
        let atlas = atlas();
        let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
        let build = |threads| {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap();
            pool.install(|| Reach::build(&tracer))
        };
        let one = build(1);
        assert!(one.stats.full > 0 && one.stats.dropped > 0.0);
        assert_eq!(one, build(20));
    }

    #[test]
    fn the_two_sides_of_a_wall_have_their_own_lists() {
        // A wall at x = 4 within one brick, a lamp on each side.
        let (scene, registry) = scene([8, 8, 8], |x, y, z| match x {
            4 => STONE,
            1 | 6 if [y, z] == [3, 3] => LAMP,
            _ => AIR,
        });
        let atlas = atlas();
        let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
        let list = |x, shade| {
            tracer
                .reach()
                .candidates(tracer.place_of([x, 3.5, 3.5], shade))
        };
        assert_eq!(list(3.999, [-1.0, 0.0, 0.0]), [0]);
        assert_eq!(list(5.001, [1.0, 0.0, 0.0]), [1]);
    }

    #[test]
    fn a_lamp_behind_the_surface_has_no_weight() {
        // A floor under the lamp.
        let (scene, registry) = scene([8, 8, 8], |x, y, z| match y {
            1 => STONE,
            5 if [x, z] == [3, 3] => LAMP,
            _ => AIR,
        });
        let atlas = atlas();
        let tracer = Tracer::new(&scene, &registry, &atlas, &TintColours::default());
        let at = [3.5, 2.0, 3.5];
        let place = tracer.place_of(at, [0.0, 1.0, 0.0]);
        let u = [0.5, 0.3, 0.5, 0.5];
        let density = |shade| tracer.aim_density(at, place, shade, [3, 5, 3], 3.0, 1.0);
        // The floor below the lamp aims at it; a ceiling there does not.
        assert!(density([0.0, 1.0, 0.0]) > 0.0);
        assert!(tracer.aim(at, place, [0.0, 1.0, 0.0], None, u) > 0.0);
        assert_eq!(density([0.0, -1.0, 0.0]), 0.0);
        assert_eq!(tracer.aim(at, place, [0.0, -1.0, 0.0], None, u), 0.0);
    }
}
