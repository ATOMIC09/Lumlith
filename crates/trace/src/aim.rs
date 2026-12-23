//! Aimed rays: a ray from a diffuse hit towards a nearby emitter, so the light of small emitters
//! converges quickly.
//!
//! The emitter cells are grouped by regions of 16 x 16 x 16 cells. The candidates of a point are
//! the emitters of the 3 x 3 x 3 regions around its region, in cell order, so the set depends only
//! on the region.
//!
//! The aimed ray and the bounce ray can reach the same point of a candidate. Each carries the
//! weight `p / (p_a + p_b)` of its own density per solid angle (the balance heuristic), so the
//! two together count the light once and the sum keeps the mean of the bounce rays alone. A
//! bounce ray that meets an emitter that is not a candidate counts in full. The aimed ray alone
//! would be unbounded where a surface lies close to a large emitter.

use blocks::surface::{
    cross3, face_position, flow_position, liquid_face_point, normal, quad_position, sub,
};
use scene::{BRICK, Brick, Scene};

use crate::compiled::{CModel, CShape};
use crate::walk::{MAX_PARTIAL, Spot, Tracer};

/// The side of a region, in cells.
const REGION: i64 = 16;

/// How far (in blocks) the shadow ray's hit may lie from the chosen point.
const TOLERANCE: f64 = 2e-3;

/// One cell of the scene whose model gives light.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Emitter {
    /// The cell, relative to the box minimum.
    pub(crate) cell: [i64; 3],
    /// The index of the model in the tracer's table.
    pub(crate) model: u32,
}

/// The emitter cells and, per region, the candidates around it.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct EmitterIndex {
    pub(crate) emitters: Vec<Emitter>,
    /// Regions per axis.
    pub(crate) grid: [i64; 3],
    /// Per region (x fastest, then z, then y), the indices into `emitters` of the 3 x 3 x 3
    /// regions around it.
    pub(crate) near: Vec<Vec<u32>>,
}

fn region_of_cell(cell: [i64; 3]) -> [i64; 3] {
    cell.map(|c| c.div_euclid(REGION))
}

impl EmitterIndex {
    /// Finds the emitter cells of `scene`.
    pub(crate) fn build(scene: &Scene, models: &[CModel]) -> EmitterIndex {
        let usable = |id: u16| {
            id != 0
                && models
                    .get(usize::from(id) - 1)
                    .is_some_and(|m| m.emit_power > 0.0 && m.emit_area > 0.0)
        };
        let size = scene.size();
        let grid = scene.grid();
        let mut emitters = Vec::new();
        let mut push = |cell: [i64; 3], id: u16| {
            if (0..3).all(|a| (cell[a] as usize) < size[a]) {
                emitters.push(Emitter {
                    cell,
                    model: u32::from(id) - 1,
                });
            }
        };
        for by in 0..grid[1] {
            for bz in 0..grid[2] {
                for bx in 0..grid[0] {
                    let lo = [bx, by, bz].map(|b| (b * BRICK) as i64);
                    match scene.brick(bx, by, bz) {
                        Brick::Empty => {}
                        Brick::Uniform(id) => {
                            if usable(id) {
                                for i in 0..BRICK * BRICK * BRICK {
                                    push(brick_cell(lo, i), id);
                                }
                            }
                        }
                        Brick::Stored(ids) => {
                            for (i, &id) in ids.iter().enumerate() {
                                if usable(id) {
                                    push(brick_cell(lo, i), id);
                                }
                            }
                        }
                    }
                }
            }
        }
        // Cell order: y, then z, then x.
        emitters.sort_by_key(|e| (e.cell[1], e.cell[2], e.cell[0]));
        let grid = size.map(|s| (s as i64 + REGION - 1) / REGION);
        let mut near = Vec::new();
        if !emitters.is_empty() {
            near = vec![Vec::new(); (grid[0] * grid[1] * grid[2]) as usize];
            for (i, e) in emitters.iter().enumerate() {
                let r = region_of_cell(e.cell);
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        for dx in -1..=1 {
                            let n = [r[0] + dx, r[1] + dy, r[2] + dz];
                            if (0..3).all(|a| n[a] >= 0 && n[a] < grid[a]) {
                                near[((n[1] * grid[2] + n[2]) * grid[0] + n[0]) as usize]
                                    .push(i as u32);
                            }
                        }
                    }
                }
            }
        }
        EmitterIndex {
            emitters,
            grid,
            near,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.emitters.is_empty()
    }

    /// The region holding a point given relative to the box minimum, kept inside the grid.
    fn region_of(&self, rel: [f64; 3]) -> [i64; 3] {
        std::array::from_fn(|a| {
            ((rel[a] / REGION as f64).floor() as i64).clamp(0, (self.grid[a] - 1).max(0))
        })
    }

    fn candidates(&self, region: [i64; 3]) -> &[u32] {
        let i = (region[1] * self.grid[2] + region[2]) * self.grid[0] + region[0];
        self.near.get(i as usize).map_or(&[], |v| v.as_slice())
    }
}

/// The cell (relative to the box) at index `i` of the brick at `lo`.
fn brick_cell(lo: [i64; 3], i: usize) -> [i64; 3] {
    [
        lo[0] + (i & 7) as i64,
        lo[1] + (i >> 6) as i64,
        lo[2] + ((i >> 3) & 7) as i64,
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Tracer<'_> {
    /// Turns the aimed emitter rays on or off (on by default). Off, a bounce ray that meets an
    /// emitter receives its light, as without aiming.
    pub fn set_aimed_rays(&mut self, on: bool) {
        self.aimed = on;
    }

    /// True when aimed rays are on and the scene has emitters.
    pub(crate) fn aims(&self) -> bool {
        self.aimed && !self.emitters.is_empty()
    }

    /// The region of a point (block coordinates) for the candidate set.
    pub(crate) fn region_of(&self, point: [f64; 3]) -> [i64; 3] {
        let min = self.scene.bbox().min;
        self.emitters
            .region_of(std::array::from_fn(|a| point[a] - f64::from(min[a])))
    }

    /// The density per solid angle with which an aimed ray from `point` (in `region`) would have
    /// gone along `dir` to the emitter in `cell`, which it meets at distance `dist` on a face
    /// with cosine `cos_e`; 0 when the emitter is not a candidate.
    pub(crate) fn aim_density(
        &self,
        point: [f64; 3],
        region: [i64; 3],
        cell: [i64; 3],
        dist: f64,
        cos_e: f64,
    ) -> f64 {
        let list = self.emitters.candidates(region);
        let key = |i: u32| {
            let c = self.emitters.emitters[i as usize].cell;
            (c[1], c[2], c[0])
        };
        let Ok(at) = list.binary_search_by_key(&(cell[1], cell[2], cell[0]), |&i| key(i)) else {
            return 0.0;
        };
        if cos_e <= 0.0 {
            return 0.0;
        }
        let min = self.scene.bbox().min;
        let rel: [f64; 3] = std::array::from_fn(|a| point[a] - f64::from(min[a]));
        let total: f64 = list.iter().map(|&i| self.candidate_weight(i, rel)).sum();
        if total <= 0.0 {
            return 0.0;
        }
        let model = &self.models[self.emitters.emitters[list[at] as usize].model as usize];
        self.candidate_weight(list[at], rel) / total * dist * dist / (model.emit_area * cos_e)
    }

    /// The weight of candidate `i` for a point `rel` (relative to the box): its power over the
    /// squared distance to its cell centre, which is at least 1.
    fn candidate_weight(&self, i: u32, rel: [f64; 3]) -> f64 {
        let e = &self.emitters.emitters[i as usize];
        let d2: f64 = (0..3)
            .map(|a| {
                let d = e.cell[a] as f64 + 0.5 - rel[a];
                d * d
            })
            .sum();
        self.models[e.model as usize].emit_power / d2.max(1.0)
    }

    /// The grey radiance factor of one aimed ray from `point` (shading normal `shade`, in
    /// region `region`) to a candidate emitter: the reflected radiance of a surface of albedo `c`
    /// is `c` times this, for the light of the emitter chosen with `u` (four values in [0, 1)).
    /// `skip` is the part the shadow ray ignores.
    pub(crate) fn aim(
        &self,
        point: [f64; 3],
        region: [i64; 3],
        shade: [f64; 3],
        skip: Option<Spot>,
        u: [f64; 4],
    ) -> f64 {
        let list = self.emitters.candidates(region);
        if list.is_empty() {
            return 0.0;
        }
        let min = self.scene.bbox().min;
        let rel: [f64; 3] = std::array::from_fn(|a| point[a] - f64::from(min[a]));
        let weight = |i: u32| self.candidate_weight(i, rel);
        let total: f64 = list.iter().map(|&i| weight(i)).sum();
        if total <= 0.0 {
            return 0.0;
        }
        let target = u[0] * total;
        let mut acc = 0.0;
        let mut chosen = (list[list.len() - 1], weight(list[list.len() - 1]));
        for &i in list {
            let w = weight(i);
            acc += w;
            if target < acc {
                chosen = (i, w);
                break;
            }
        }
        let p_j = chosen.1 / total;
        let e = self.emitters.emitters[chosen.0 as usize];
        let model = &self.models[e.model as usize];
        // A face in proportion to its area, then a uniform point on it.
        let mut left = u[1] * model.emit_area;
        let mut ef = model.emit_faces[model.emit_faces.len() - 1];
        for f in &model.emit_faces {
            if left < f.area {
                ef = *f;
                break;
            }
            left -= f.area;
        }
        let part = &model.parts[ef.part as usize];
        let (a, b) = (u[2] as f32, u[3] as f32);
        // The point in cell coordinates (1/16 block), the unit normal, and the image position;
        // for a quad the position depends on the side the point is seen from.
        let (local, n_e, cface, position) = match (&part.shape, ef.face) {
            (CShape::Box { min, max, faces }, Some(face)) => {
                use blocks::Face;
                let (fx, fy, fz) = match face {
                    Face::South => (a, 1.0 - b, 1.0),
                    Face::North => (1.0 - a, 1.0 - b, 0.0),
                    Face::East => (1.0, 1.0 - b, 1.0 - a),
                    Face::West => (0.0, 1.0 - b, a),
                    Face::Up => (a, 1.0, b),
                    Face::Down => (1.0 - a, 0.0, b),
                };
                let f = [fx, fy, fz];
                let p: [f64; 3] = std::array::from_fn(|k| {
                    f64::from(min[k]) + f64::from(f[k]) * f64::from(max[k] - min[k])
                });
                let Some(cf) = faces[face.index()].as_ref() else {
                    return 0.0;
                };
                (p, normal(face).map(f64::from), cf, (a, b))
            }
            (CShape::Quad { corners, face }, None) => {
                let right = sub(corners[1], corners[0]);
                let down = sub(corners[3], corners[0]);
                let p: [f64; 3] = std::array::from_fn(|k| {
                    f64::from(corners[0][k]) + f64::from(a * right[k] + b * down[k])
                });
                let n = cross3(right, down).map(f64::from);
                let l = dot(n, n).sqrt().max(1e-12);
                // The viewer direction is only known after the point; fill the position below.
                (p, n.map(|c| c / l), face, (a, b))
            }
            (
                CShape::Liquid {
                    heights,
                    flow,
                    faces,
                },
                Some(face),
            ) => {
                let Some(cf) = faces[face.index()].as_ref() else {
                    return 0.0;
                };
                let (p, n) = liquid_face_point(heights, face, a, b);
                let position = match flow {
                    Some(f) if face == blocks::Face::Up => flow_position(*f, p[0], p[2]),
                    _ => face_position(face, [0.0; 3], [16.0; 3], p),
                };
                (p.map(f64::from), n.map(f64::from), cf, position)
            }
            _ => return 0.0,
        };
        let world: [f64; 3] = std::array::from_fn(|k| e.cell[k] as f64 + local[k] / 16.0);
        let v: [f64; 3] = std::array::from_fn(|k| world[k] - rel[k]);
        let dist2 = dot(v, v);
        if dist2 < 1e-12 {
            return 0.0;
        }
        let dist = dist2.sqrt();
        let dir = v.map(|c| c / dist);
        let cos_x = dot(shade, dir);
        if cos_x <= 0.0 {
            return 0.0;
        }
        let mut cos_e = -dot(n_e, dir);
        if ef.face.is_none() {
            cos_e = cos_e.abs();
        }
        if cos_e <= 0.0 {
            return 0.0;
        }
        let position = match &part.shape {
            CShape::Quad { corners, .. } => quad_position(corners, dir.map(|c| c as f32), a, b),
            _ => position,
        };
        let Some(surface) = self.colour(cface, part, position, e.cell) else {
            return 0.0;
        };
        let cast = f64::from(part.cast_scale) * f64::from(surface.luminance);
        if cast <= 0.0 {
            return 0.0;
        }
        // The shadow ray must meet the emitter's cell at the chosen point first.
        // Partial surfaces on the way let part of the light through.
        let (mut from, mut skip, mut travelled, mut crossed) = (point, skip, 0.0, 0);
        let mut through = 1.0f64;
        loop {
            match self.trace_skipping(from, dir, skip) {
                Some(h)
                    if h.emits
                        && h.spot.cell == e.cell
                        && (h.t + travelled - dist).abs() < TOLERANCE =>
                {
                    break;
                }
                Some(h) if h.coverage < 1.0 && crossed < MAX_PARTIAL => {
                    through *= f64::from(1.0 - h.coverage);
                    travelled += h.t;
                    from = std::array::from_fn(|a| point[a] + dir[a] * travelled);
                    skip = Some(h.spot);
                    crossed += 1;
                }
                _ => return 0.0,
            }
        }
        // Balance heuristic against the cosine-weighted bounce ray, which can meet the same
        // point: `p_a` and `p_b` are the two densities of the direction, per solid angle. This
        // keeps the estimate finite where the point is close to the emitter.
        let p_a = p_j * dist2 / (model.emit_area * cos_e);
        let p_b = cos_x / std::f64::consts::PI;
        cast * p_b / (p_a + p_b) * through
    }
}
