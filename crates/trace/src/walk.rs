//! Finding the first surface a ray meets in a scene.
//!
//! The walk goes brick by brick through the scene (a 3D digital differential analyser), skips
//! empty bricks, and inside a stored or uniform brick goes cell by cell. In each cell the ray is
//! tested against every part of the cell's model in cell coordinates (1/16 block, 0 to 16).
//!
//! Parts are assumed to lie inside their cell: a part is only hit inside its own cell, so a part
//! that sticks out is cut at the cell's border (and a ray that meets only the outside piece
//! misses it).
//!
//! The parts of a model with many of them come in groups with a box each (`group_parts` in
//! `compiled.rs`); a ray that misses a box skips the group's parts, which changes nothing in what
//! it meets.

use blocks::atlas::Atlas;
use blocks::surface::{
    ColumnTints, TintColours, Vec3, cross3, dot, face_position, liquid_edge_height, liquid_hits,
    liquid_top_height, normal, plane, quad_hit, quad_position, sub, texel_alpha, texel_colour,
    texel_index, unrotate,
};
use blocks::{Face, Medium, Opacity, Registry};
use scene::{BRICK, Brick, Scene};

use crate::aim::EmitterIndex;
use crate::colour::srgb_table;
use crate::reach::Reach;
use std::cell::Cell;
use std::sync::OnceLock;

use crate::path::OFFSET;
use crate::water::MAX_WATER_CELLS;

use crate::compiled::{CFace, CModel, CPart, CShape, compile, emitter_cells, luminance};

/// The colour of a fallback face or one whose image is not in the atlas.
const MAGENTA: [u8; 3] = [255, 0, 255];

/// A texel with alpha below this is skipped on a cut-out or blend part.
const ALPHA_CUT: u8 = 128;

/// How many partial surfaces a ray is followed through.
pub(crate) const MAX_PARTIAL: u32 = 16;

/// How far (in 1/16 block) a hit may lie outside the ray's segment in its cell. Neighbouring
/// cells share their border, and rounding must not open a gap there.
const SEGMENT_SLACK: f32 = 1e-3;

/// How far (in 1/16 block) a hit point may lie outside a box face's edges.
const EDGE_SLACK: f32 = 1e-4;

/// The first surface a ray met.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    /// The distance from the ray origin, in blocks (the direction is a unit vector).
    pub t: f64,
    /// The colour of the surface, in sRGB.
    pub rgb: [u8; 3],
    /// True when the surface is a fallback (empty image) or its image is not in the atlas.
    pub fallback: bool,
    /// The colour of the surface in linear light: the texel times the tint, each linearised.
    pub albedo: [f32; 3],
    /// The unit normal of the surface, on the side the ray came from.
    pub normal: [f32; 3],
    /// The normal light shades with: `normal`, or straight up on an upright plant.
    pub shade_normal: [f32; 3],
    /// The scene cell (relative to the box minimum) and the part within its model that was hit.
    pub spot: Spot,
    /// True when the part gives off light: `albedo` is then the colour it is seen with.
    pub emits: bool,
    /// The grey radiance the part casts from this texel (0 when it does not emit).
    pub cast: f32,
    /// The share of the light the surface covers at this texel, above 0 and at most 1; below 1
    /// the surface is see-through there.
    pub coverage: f32,
    /// The index of refraction of the part (0 for none).
    pub ior: f32,
    /// True when the part holds water.
    pub water: bool,
    /// True when the part blends and holds no liquid, as stained glass does: light that gets
    /// through takes its colour.
    pub stains: bool,
}

impl Hit {
    /// The light that gets through a partial surface of stained stuff, per channel: the hue of
    /// its texel with the luminance `1 - coverage`, as far as the hue allows. `None` for other
    /// surfaces and for grey glass, which let `1 - coverage` of every channel pass.
    pub(crate) fn stain(&self) -> Option<[f32; 3]> {
        let c = self.albedo;
        let most = c[0].max(c[1]).max(c[2]);
        if !self.stains || most <= 0.0 || (c[0] == c[1] && c[1] == c[2]) {
            return None;
        }
        let hue = c.map(|v| v / most);
        let k = ((1.0 - self.coverage) / luminance(hue) as f32).min(1.0);
        Some(hue.map(|v| v * k))
    }

    /// The share of the light that gets through a partial surface, per channel.
    pub(crate) fn through(&self) -> [f32; 3] {
        self.stain().unwrap_or([1.0 - self.coverage; 3])
    }
}

/// A part of a model in a cell of the scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spot {
    /// The cell, relative to the box minimum.
    pub cell: [i64; 3],
    /// The index of the part within the cell's model.
    pub part: u32,
}

/// A surface as sampled: colours and whether it is a fallback.
pub(crate) struct Surface {
    rgb: [u8; 3],
    albedo: [f32; 3],
    /// The luminance of the texel in linear light, without the tint.
    pub luminance: f32,
    fallback: bool,
    /// See [`Hit::coverage`].
    pub coverage: f32,
}

/// A ray in box coordinates: origin, unit direction and the part it ignores.
struct Ray {
    o: [f64; 3],
    d: [f64; 3],
    skip: Option<Spot>,
    /// How many faces the same-medium rule has skipped.
    skipped: Cell<u32>,
}

/// A scene with its models and atlas, ready to trace rays.
pub struct Tracer<'a> {
    pub(crate) scene: &'a Scene,
    pub(crate) models: Vec<CModel>,
    pub(crate) atlas: &'a Atlas,
    pub(crate) emitters: EmitterIndex,
    /// The lamp lists of the aimed rays, made on first use; see [`Tracer::reach`].
    pub(crate) reach: OnceLock<Reach>,
    pub(crate) aimed: bool,
    /// sRGB byte to linear light.
    linear: [f32; 256],
    /// Per-column tints; `None` tints every face with the colours it was compiled with.
    pub(crate) columns: Option<ColumnTints>,
    /// The words of [`crate::sky_pictures`]; empty without the pictures.
    pub(crate) sky_pictures: Vec<u32>,
}

impl<'a> Tracer<'a> {
    /// Prepares the models of `scene` (from `registry`) and their textures (from `atlas`); tints take their
    /// colours from `tints`.
    ///
    /// A face whose image is empty or not in the atlas will be magenta.
    pub fn new(
        scene: &'a Scene,
        registry: &Registry,
        atlas: &'a Atlas,
        tints: &TintColours,
    ) -> Tracer<'a> {
        let models = compile(scene, registry, atlas, tints);
        Tracer {
            scene,
            emitters: EmitterIndex::build(scene, &models),
            models,
            reach: OnceLock::new(),
            aimed: true,
            atlas,
            linear: srgb_table(),
            columns: None,
            sky_pictures: Vec::new(),
        }
    }

    /// Gives the sky its pictures of the sun and the moon, the words of [`crate::sky_pictures`].
    pub fn with_sky_pictures(mut self, words: Vec<u32>) -> Tracer<'a> {
        self.sky_pictures = words;
        self
    }

    /// How far the ray from `origin` along the unit vector `dir` goes before it enters the box: 0
    /// from inside, and for a ray that misses it.
    pub(crate) fn entry_distance(&self, origin: [f64; 3], dir: [f64; 3]) -> f64 {
        let bbox = self.scene.bbox();
        let o: [f64; 3] = std::array::from_fn(|a| origin[a] - f64::from(bbox.min[a]));
        let size = bbox.size().map(|s| s as f64);
        clip(o, dir, size).map_or(0.0, |(enter, _)| enter)
    }

    /// The words of [`Tracer::with_sky_pictures`]; empty without them.
    pub(crate) fn sky_pictures(&self) -> &[u32] {
        &self.sky_pictures
    }

    /// Tints the grass, foliage, dry foliage and water faces by the column of the cell they are
    /// in, from `columns` (a face in a column outside the grid keeps its compiled colour).
    pub fn with_column_tints(mut self, columns: ColumnTints) -> Tracer<'a> {
        self.columns = Some(columns);
        self
    }

    /// How many cells of the scene hold a model with an emitting part.
    pub fn emitter_cells(&self) -> u64 {
        emitter_cells(self.scene, &self.models)
    }

    /// The table from an sRGB byte to linear light.
    pub fn linear_table(&self) -> &[f32; 256] {
        &self.linear
    }

    /// The first surface met by the ray from `origin` (block coordinates) along `dir`, if any.
    ///
    /// The direction need not be a unit vector. A cut-out texel with alpha below 128 and a blend
    /// texel with coverage 0 are passed through; a blend surface with coverage below 1 is
    /// returned like any other (see [`Hit::coverage`]). `None` when the ray leaves the scene's
    /// box without meeting anything.
    pub fn trace(&self, origin: [f64; 3], dir: [f64; 3]) -> Option<Hit> {
        self.trace_skipping(origin, dir, None)
    }

    /// Like [`Tracer::trace`], but the part `skip` is invisible to the ray (an upright plant
    /// must not shadow itself when it is lit as if it faced up).
    pub fn trace_skipping(
        &self,
        origin: [f64; 3],
        dir: [f64; 3],
        skip: Option<Spot>,
    ) -> Option<Hit> {
        self.trace_counting(origin, dir, skip).0
    }

    /// Like [`Tracer::trace_skipping`], and how many faces the same-medium rule skipped on the way.
    pub(crate) fn trace_counting(
        &self,
        origin: [f64; 3],
        dir: [f64; 3],
        skip: Option<Spot>,
    ) -> (Option<Hit>, u32) {
        let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
        if len == 0.0 || !len.is_finite() {
            return (None, 0);
        }
        let d = dir.map(|c| c / len);
        let bbox = self.scene.bbox();
        // Work relative to the box minimum, so bricks and cells sit on whole numbers.
        let o: [f64; 3] = std::array::from_fn(|a| origin[a] - f64::from(bbox.min[a]));
        let size = self.scene.size().map(|s| s as f64);
        let Some((t_enter, t_exit)) = clip(o, d, size) else {
            return (None, 0);
        };
        let grid = self.scene.grid().map(|g| g as i64);
        let ray = Ray {
            o,
            d,
            skip,
            skipped: Cell::new(0),
        };
        let mut bricks = Dda::new(o, d, t_enter, BRICK as f64, [0; 3], grid);
        let mut t_in = t_enter;
        loop {
            let c = bricks.cell;
            let t_out = bricks.t_exit().min(t_exit).max(t_in);
            let brick = self
                .scene
                .brick(c[0] as usize, c[1] as usize, c[2] as usize);
            if brick != Brick::Empty
                && let Some(hit) = self.walk_brick(&brick, c, &ray, t_in, t_out)
            {
                return (Some(hit), ray.skipped.get());
            }
            if t_out >= t_exit || !bricks.advance() {
                return (None, ray.skipped.get());
            }
            t_in = t_out;
        }
    }

    /// Goes cell by cell through one brick for the part of the ray from `t_in` to `t_out`.
    fn walk_brick(
        &self,
        brick: &Brick<'_>,
        at: [i64; 3],
        ray: &Ray,
        t_in: f64,
        t_out: f64,
    ) -> Option<Hit> {
        let (o, d) = (ray.o, ray.d);
        let lo = at.map(|b| b * BRICK as i64);
        let hi = lo.map(|l| l + BRICK as i64);
        let mut cells = Dda::new(o, d, t_in, 1.0, lo, hi);
        let mut c_in = t_in;
        loop {
            let c = cells.cell;
            let id = match brick {
                Brick::Empty => 0,
                Brick::Uniform(id) => *id,
                Brick::Stored(ids) => {
                    let (x, y, z) = (c[0] - lo[0], c[1] - lo[1], c[2] - lo[2]);
                    ids[((y << 6) | (z << 3) | x) as usize]
                }
            };
            let c_out = cells.t_exit().min(t_out).max(c_in);
            if id != 0
                && let Some(model) = self.models.get(usize::from(id) - 1)
                && let Some(hit) = self.hit_cell(model, id, c, ray, c_in, c_out)
            {
                return Some(hit);
            }
            if c_out >= t_out || !cells.advance() {
                return None;
            }
            c_in = c_out;
        }
    }

    /// Tests the ray's segment from `t_in` to `t_out` inside cell `cell` against its model.
    fn hit_cell(
        &self,
        model: &CModel,
        id: u16,
        cell: [i64; 3],
        ray: &Ray,
        t_in: f64,
        t_out: f64,
    ) -> Option<Hit> {
        let (o, d) = (ray.o, ray.d);
        let skip_part = ray.skip.filter(|s| s.cell == cell).map(|s| s.part);
        // The segment in cell coordinates; its start is the local origin, for precision.
        let local_o: Vec3 =
            std::array::from_fn(|a| ((o[a] + d[a] * t_in - cell[a] as f64) * 16.0) as f32);
        let local_d: Vec3 = d.map(|c| c as f32);
        let length = ((t_out - t_in) * 16.0) as f32;
        let mut after = (f32::NEG_INFINITY, 0u32);
        // Take the nearest surface after the last skipped one, until one is solid.
        while let Some(cand) = nearest(model, local_o, local_d, length, after, skip_part) {
            if let Some(face) = cand.box_face
                && cand.part.opacity == Opacity::Blend
                && let Some(extent) = match &cand.part.shape {
                    CShape::Box { min, max, .. } => Some((*min, *max)),
                    // A liquid column fills its cell from the floor; its sides are on the border.
                    CShape::Liquid { .. } => Some(([0.0; 3], [16.0; 3])),
                    CShape::Quad { .. } => None,
                }
            {
                let point: Vec3 = std::array::from_fn(|k| local_o[k] + local_d[k] * cand.t);
                if self.same_across(id, cand.part, face, extent, cell, point) {
                    ray.skipped.set(ray.skipped.get() + 1);
                    after = (cand.t, cand.index);
                    continue;
                }
            }
            if let Some(surface) = self.colour(cand.face, cand.part, cand.position, cell) {
                let mut n = match (&cand.part.shape, cand.box_face) {
                    _ if cand.normal.is_some() => cand.normal.unwrap_or([0.0, 1.0, 0.0]),
                    (CShape::Box { .. } | CShape::Liquid { .. }, Some(face)) => normal(face),
                    (CShape::Quad { corners, .. }, _) => {
                        let n = cross3(sub(corners[1], corners[0]), sub(corners[3], corners[0]));
                        let len = dot(n, n).sqrt().max(1e-12);
                        n.map(|c| c / len)
                    }
                    _ => [0.0, 1.0, 0.0],
                };
                // The side facing the ray.
                if dot(n, local_d) > 0.0 {
                    n = n.map(|c| -c);
                }
                return Some(Hit {
                    t: t_in + f64::from(cand.t) / 16.0,
                    rgb: surface.rgb,
                    fallback: surface.fallback,
                    albedo: surface.albedo,
                    normal: n,
                    shade_normal: if cand.part.shade_up {
                        [0.0, 1.0, 0.0]
                    } else {
                        n
                    },
                    spot: Spot {
                        cell,
                        part: cand.index / 6,
                    },
                    emits: cand.part.emits,
                    cast: cand.part.cast_scale * surface.luminance,
                    coverage: surface.coverage,
                    ior: cand.part.ior,
                    water: cand.part.medium == Medium::Water,
                    stains: cand.part.opacity == Opacity::Blend && cand.part.medium == Medium::None,
                });
            }
            after = (cand.t, cand.index);
        }
        None
    }

    /// True when the face `face` of a blend box or liquid part `part` (box `min` to `max`) in `cell` lies
    /// inside a body of the same stuff: the face is on the cell's border and the cell across it
    /// holds, where `point` (cell coordinates) lies, the same medium (for a part with a medium)
    /// or the same scene id `id` (for a part without).
    fn same_across(
        &self,
        id: u16,
        part: &CPart,
        face: Face,
        (min, max): (Vec3, Vec3),
        cell: [i64; 3],
        point: Vec3,
    ) -> bool {
        let (axis, high) = plane(face);
        let border = if high { 16.0 } else { 0.0 };
        if (if high { max[axis] } else { min[axis] }) != border {
            return false;
        }
        let mut next = cell;
        next[axis] += if high { 1 } else { -1 };
        // Cells outside the render box are never neighbours.
        let size = self.scene.size();
        if (0..3).any(|a| next[a] < 0 || next[a] >= size[a] as i64) {
            return false;
        }
        let at = self.scene.bbox().min;
        let nid = self.scene.cell(
            at[0] + next[0] as i32,
            at[1] + next[1] as i32,
            at[2] + next[2] as i32,
        );
        if nid == 0 {
            return false;
        }
        if part.medium == Medium::None {
            return nid == id;
        }
        let Some(model) = self.models.get(usize::from(nid) - 1) else {
            return false;
        };
        model.parts.iter().any(|p| {
            if p.medium != part.medium {
                return false;
            }
            match &p.shape {
                CShape::Box {
                    min: nmin,
                    max: nmax,
                    ..
                } => {
                    // The box touches the shared border and covers the point on it.
                    let touches = if high {
                        nmin[axis] == 0.0
                    } else {
                        nmax[axis] == 16.0
                    };
                    touches
                        && (0..3).all(|k| {
                            k == axis
                                || (point[k] >= nmin[k] - EDGE_SLACK
                                    && point[k] <= nmax[k] + EDGE_SLACK)
                        })
                }
                CShape::Liquid { heights, .. } => match face {
                    // The neighbour's edge facing us: the surface must reach the point.
                    Face::North | Face::South | Face::East | Face::West => {
                        let edge = match face {
                            Face::North => Face::South,
                            Face::South => Face::North,
                            Face::East => Face::West,
                            _ => Face::East,
                        };
                        let along = if axis == 2 { point[0] } else { point[2] };
                        point[1] <= liquid_edge_height(heights, edge, along) + EDGE_SLACK
                    }
                    // Above, the column starts at the floor of its cell; below, its top must
                    // reach this cell's floor at the point.
                    _ => {
                        high || liquid_top_height(heights, point[0], point[2]) >= 16.0 - EDGE_SLACK
                    }
                },
                CShape::Quad { .. } => false,
            }
        })
    }

    /// True when the cell at world coordinates holds water, also beside a plant or in a block.
    pub(crate) fn holds_water(&self, cell: [i64; 3]) -> bool {
        let id = self
            .scene
            .cell(cell[0] as i32, cell[1] as i32, cell[2] as i32);
        usize::from(id)
            .checked_sub(1)
            .and_then(|i| self.models.get(i))
            .is_some_and(|m| m.parts.iter().any(|p| p.medium == Medium::Water))
    }

    /// The length of a ray's way through water, from `point` on a water surface with normal
    /// `normal` (facing the ray's origin) along the unit vector `dir`: cell by cell while they
    /// hold water, at most `most` and [`MAX_WATER_CELLS`] cells.
    pub(crate) fn water_length(
        &self,
        point: [f64; 3],
        normal: [f64; 3],
        dir: [f64; 3],
        most: f64,
    ) -> f64 {
        // The point lies on the surface; the first cell is the one behind it.
        let mut cell: [i64; 3] =
            std::array::from_fn(|a| (point[a] - normal[a] * OFFSET).floor() as i64);
        let mut length = 0.0f64;
        for _ in 0..MAX_WATER_CELLS {
            if !self.holds_water(cell) {
                break;
            }
            let (mut exit, mut axis) = (f64::INFINITY, 0);
            for a in 0..3 {
                if dir[a] != 0.0 {
                    let border = cell[a] + i64::from(dir[a] > 0.0);
                    let at = (border as f64 - point[a]) / dir[a];
                    if at < exit {
                        (exit, axis) = (at, a);
                    }
                }
            }
            if exit >= most {
                return most;
            }
            length = length.max(exit);
            cell[axis] += if dir[axis] > 0.0 { 1 } else { -1 };
        }
        length
    }

    /// The fraction of light that gets along a ray through see-through surfaces, per channel:
    /// each partial surface met lets (1 - coverage) pass, stained glass in its colour. A
    /// coverage-1 surface, or more than 16 partial ones, block (0). `skip` is the part the ray
    /// starts out ignoring.
    pub fn transmittance(&self, origin: [f64; 3], dir: [f64; 3], skip: Option<Spot>) -> [f32; 3] {
        let (mut o, mut skip, mut left) = (origin, skip, [1.0f32; 3]);
        for _ in 0..=MAX_PARTIAL {
            let Some(hit) = self.trace_skipping(o, dir, skip) else {
                return left;
            };
            if hit.coverage >= 1.0 {
                return [0.0; 3];
            }
            for (l, t) in left.iter_mut().zip(hit.through()) {
                *l *= t;
            }
            o = std::array::from_fn(|a| o[a] + dir[a] * hit.t);
            skip = Some(hit.spot);
        }
        [0.0; 3]
    }

    /// The colour of `face` of `part` at `position`, `None` when the texel is see-through.
    pub(crate) fn colour(
        &self,
        face: &CFace,
        part: &CPart,
        position: (f32, f32),
        cell: [i64; 3],
    ) -> Option<Surface> {
        // With a column grid the tint and the water coverage come from the cell's column.
        let min = self.scene.bbox().min;
        let column = self
            .columns
            .as_ref()
            .and_then(|g| g.at(i64::from(min[0]) + cell[0], i64::from(min[2]) + cell[2]));
        let tint = column
            .and_then(|c| c.colour(face.kind))
            .unwrap_or(face.tint);
        let coverage_k = match column {
            Some(c) if part.medium == Medium::Water => c.water_coverage.clamp(0.0, 1.0),
            _ => part.coverage_k,
        };
        self.colour_of(face, tint, part.opacity, coverage_k, position)
    }

    fn colour_of(
        &self,
        face: &CFace,
        tint: [u8; 3],
        opacity: Opacity,
        coverage_k: f32,
        position: (f32, f32),
    ) -> Option<Surface> {
        let Some(tex) = face.tex else {
            return Some(Surface {
                rgb: MAGENTA,
                albedo: [1.0, 0.0, 1.0],
                luminance: 0.0,
                fallback: true,
                coverage: 1.0,
            });
        };
        let (u, v) = unrotate(position.0, position.1, face.rotation);
        let (x, y) = texel_index(face.uv, u, v, tex.w, tex.h);
        let at = ((tex.y + y) as usize * self.atlas.width as usize + (tex.x + x) as usize) * 4;
        let p = &self.atlas.levels[0][at..at + 4];
        let texel = [p[0], p[1], p[2], p[3]];
        let alpha = texel_alpha(opacity, face.overlay, texel[3]);
        // A blend texel covers in proportion to its alpha; any other is all or nothing.
        let coverage = if opacity == Opacity::Blend {
            f32::from(alpha) / 255.0 * coverage_k
        } else if alpha < ALPHA_CUT {
            0.0
        } else {
            1.0
        };
        if coverage <= 0.0 {
            return None;
        }
        // The tint applies unless this is an overlay texel with alpha 0 (see `texel_colour`).
        let albedo = if face.overlay && texel[3] == 0 {
            [0, 1, 2].map(|k| self.linear[usize::from(texel[k])])
        } else {
            [0, 1, 2]
                .map(|k| self.linear[usize::from(texel[k])] * self.linear[usize::from(tint[k])])
        };
        let plain = [0, 1, 2].map(|k| self.linear[usize::from(texel[k])]);
        Some(Surface {
            rgb: texel_colour(face.overlay, tint, texel),
            albedo,
            luminance: luminance(plain) as f32,
            fallback: false,
            coverage,
        })
    }
}

/// One surface met by a ray inside a cell.
struct Candidate<'m> {
    /// Distance from the segment start, in 1/16 block.
    t: f32,
    /// A number for the surface within the model, to order equal distances.
    index: u32,
    face: &'m CFace,
    part: &'m CPart,
    /// The face of a box part that was hit.
    box_face: Option<Face>,
    /// Across the face as the viewer sees it, see [`face_position`].
    position: (f32, f32),
    /// The unit normal of a sloped liquid top; `None` for the other surfaces.
    normal: Option<Vec3>,
}

/// The nearest surface of `model` met by the ray, strictly after `after` (distance, index) and
/// within the segment of `length`.
fn nearest<'m>(
    model: &'m CModel,
    o: Vec3,
    d: Vec3,
    length: f32,
    after: (f32, u32),
    skip_part: Option<u32>,
) -> Option<Candidate<'m>> {
    let mut best: Option<Candidate<'m>> = None;
    let consider = |best: &mut Option<Candidate<'m>>,
                    t: f32,
                    index: u32,
                    face: &'m CFace,
                    part: &'m CPart,
                    box_face: Option<Face>,
                    position,
                    top_normal: Option<Vec3>| {
        let later = t > after.0 || (t == after.0 && index > after.1);
        let sooner = best
            .as_ref()
            .is_none_or(|b| t < b.t || (t == b.t && index < b.index));
        if later && sooner && (-SEGMENT_SLACK..=length + SEGMENT_SLACK).contains(&t) {
            *best = Some(Candidate {
                t,
                index,
                face,
                part,
                box_face,
                position,
                normal: top_normal,
            });
        }
    };
    // Only for the group boxes; a direction of 0 along an axis is taken as a tiny one.
    let inv: Vec3 = d.map(|c| if c.abs() < 1e-9 { 1e9 } else { 1.0 / c });
    let mut groups = model.groups.iter();
    // The first part of the next group.
    let mut next = 0;
    let mut pi = 0;
    while pi < model.parts.len() {
        if pi == next
            && let Some(group) = groups.next()
        {
            next += group.count as usize;
            // Nothing behind the best surface so far can take its place.
            let far = best.as_ref().map_or(length + SEGMENT_SLACK, |b| b.t);
            if !meets_box(group.min, group.max, o, inv, far) {
                pi = next;
                continue;
            }
        }
        let (at, part) = (pi, &model.parts[pi]);
        pi += 1;
        if skip_part == Some(at as u32) {
            continue;
        }
        let base = at as u32 * 6;
        match &part.shape {
            CShape::Box { min, max, faces } => {
                for face in Face::ALL {
                    let Some(f) = &faces[face.index()] else {
                        continue;
                    };
                    // A face seen from behind is not drawn.
                    if dot(normal(face), d) >= 0.0 {
                        continue;
                    }
                    let (axis, high) = plane(face);
                    let at = if high { max[axis] } else { min[axis] };
                    let t = (at - o[axis]) / d[axis];
                    let point: Vec3 = std::array::from_fn(|k| o[k] + d[k] * t);
                    let inside = (0..3).all(|k| {
                        k == axis
                            || (point[k] >= min[k] - EDGE_SLACK && point[k] <= max[k] + EDGE_SLACK)
                    });
                    if inside {
                        let position = face_position(face, *min, *max, point);
                        consider(
                            &mut best,
                            t,
                            base + face.index() as u32,
                            f,
                            part,
                            Some(face),
                            position,
                            None,
                        );
                    }
                }
            }
            CShape::Quad { corners, face } => {
                if let Some((t, s, v)) = quad_hit(corners, o, d) {
                    let position = quad_position(corners, d, s, v);
                    consider(&mut best, t, base, face, part, None, position, None);
                }
            }
            CShape::Liquid {
                heights,
                flow,
                faces,
            } => {
                liquid_hits(heights, *flow, o, d, |h| {
                    let Some(f) = &faces[h.face.index()] else {
                        return;
                    };
                    // Both top triangles share the Up index; a sloped top has its own normal.
                    let (box_face, top_normal) = if h.face == Face::Up {
                        (None, Some(h.normal))
                    } else {
                        (Some(h.face), None)
                    };
                    let index = base + h.face.index() as u32;
                    consider(
                        &mut best, h.t, index, f, part, box_face, h.position, top_normal,
                    );
                });
            }
        }
    }
    best
}

/// Whether the ray from `o`, with `inv` one over its direction, is in the box `min` to `max`
/// anywhere from just before its start to `far`.
fn meets_box(min: Vec3, max: Vec3, o: Vec3, inv: Vec3, far: f32) -> bool {
    let (mut near, mut far) = (-SEGMENT_SLACK, far);
    for k in 0..3 {
        let (a, b) = ((min[k] - o[k]) * inv[k], (max[k] - o[k]) * inv[k]);
        near = near.max(a.min(b));
        far = far.min(a.max(b));
    }
    near <= far
}

/// The part of the ray inside the box from the origin to `size`: `(t_enter, t_exit)`, with
/// `t_enter` at least 0. `None` when the ray misses the box.
pub(crate) fn clip(o: [f64; 3], d: [f64; 3], size: [f64; 3]) -> Option<(f64, f64)> {
    let (mut t0, mut t1) = (0.0f64, f64::INFINITY);
    for a in 0..3 {
        if d[a] == 0.0 {
            if o[a] < 0.0 || o[a] > size[a] {
                return None;
            }
            continue;
        }
        let (mut near, mut far) = ((0.0 - o[a]) / d[a], (size[a] - o[a]) / d[a]);
        if near > far {
            std::mem::swap(&mut near, &mut far);
        }
        t0 = t0.max(near);
        t1 = t1.min(far);
        if t0 > t1 {
            return None;
        }
    }
    Some((t0, t1))
}

/// A walk through a grid of cubes of side `size`, one cell at a time along a ray.
struct Dda {
    /// The cell the walk is in.
    cell: [i64; 3],
    step: [i64; 3],
    /// The ray distance at which each axis leaves its cell.
    t_max: [f64; 3],
    t_delta: [f64; 3],
    lo: [i64; 3],
    hi: [i64; 3],
}

impl Dda {
    /// Starts at ray distance `t0`, in the cell (kept within `lo` to `hi`, exclusive) that holds
    /// the ray there.
    fn new(o: [f64; 3], d: [f64; 3], t0: f64, size: f64, lo: [i64; 3], hi: [i64; 3]) -> Dda {
        let mut dda = Dda {
            cell: [0; 3],
            step: [0; 3],
            t_max: [f64::INFINITY; 3],
            t_delta: [f64::INFINITY; 3],
            lo,
            hi,
        };
        for a in 0..3 {
            let p = o[a] + d[a] * t0;
            let c = ((p / size).floor() as i64).clamp(lo[a], hi[a] - 1);
            dda.cell[a] = c;
            if d[a] > 0.0 {
                dda.step[a] = 1;
                dda.t_max[a] = ((c + 1) as f64 * size - o[a]) / d[a];
                dda.t_delta[a] = size / d[a];
            } else if d[a] < 0.0 {
                dda.step[a] = -1;
                dda.t_max[a] = (c as f64 * size - o[a]) / d[a];
                dda.t_delta[a] = -size / d[a];
            }
        }
        dda
    }

    /// The ray distance at which the walk leaves the current cell.
    fn t_exit(&self) -> f64 {
        self.t_max[0].min(self.t_max[1]).min(self.t_max[2])
    }

    /// Moves to the next cell; false when that is outside `lo` to `hi`.
    fn advance(&mut self) -> bool {
        let t = self.t_max;
        let axis = if t[0] <= t[1] && t[0] <= t[2] {
            0
        } else if t[1] <= t[2] {
            1
        } else {
            2
        };
        self.cell[axis] += self.step[axis];
        self.t_max[axis] += self.t_delta[axis];
        (0..3).all(|a| self.cell[a] >= self.lo[a] && self.cell[a] < self.hi[a])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiled::{CGroup, group_parts};

    /// Numbers that look random, the same every run.
    struct Numbers(u32);

    impl Numbers {
        /// From 0 up to `n`.
        fn next(&mut self, n: f32) -> f32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) as f32 / (1 << 24) as f32 * n
        }

        fn point(&mut self, n: f32) -> Vec3 {
            std::array::from_fn(|_| self.next(n))
        }
    }

    fn face() -> CFace {
        CFace {
            tex: None,
            uv: [0.0, 0.0, 16.0, 16.0],
            rotation: 0,
            overlay: false,
            tint: [255; 3],
            kind: blocks::Tint::None,
        }
    }

    fn part(shape: CShape) -> CPart {
        CPart {
            shape,
            opacity: Opacity::Cutout,
            medium: Medium::None,
            coverage_k: 1.0,
            shade_up: false,
            ior: 0.0,
            emits: false,
            cast_scale: 0.0,
        }
    }

    fn quad(at: Vec3, a: Vec3, b: Vec3) -> CPart {
        let corners = [
            at,
            std::array::from_fn(|k| at[k] + a[k]),
            std::array::from_fn(|k| at[k] + a[k] + b[k]),
            std::array::from_fn(|k| at[k] + b[k]),
        ];
        part(CShape::Quad {
            corners,
            face: face(),
        })
    }

    /// Every surface of the model along the ray, nearest first.
    fn all(model: &CModel, o: Vec3, d: Vec3, length: f32) -> Vec<(u32, u32)> {
        let mut after = (f32::NEG_INFINITY, 0);
        let mut met = Vec::new();
        while let Some(c) = nearest(model, o, d, length, after, None) {
            after = (c.t, c.index);
            met.push((c.t.to_bits(), c.index));
        }
        met
    }

    /// The grouped model and the plain loop over all its parts meet the same surfaces.
    fn same(model: &CModel, o: Vec3, d: Vec3, length: f32) -> usize {
        let plain = CModel {
            parts: model.parts.clone(),
            ..CModel::default()
        };
        let met = all(&plain, o, d, length);
        assert_eq!(all(model, o, d, length), met, "from {o:?} along {d:?}");
        met.len()
    }

    fn unit(d: Vec3) -> Vec3 {
        let len = dot(d, d).sqrt().max(1e-12);
        d.map(|c| c / len)
    }

    fn grouped(parts: Vec<CPart>) -> CModel {
        let groups = group_parts(&parts);
        assert!(!groups.is_empty());
        let held: u32 = groups.iter().map(|g: &CGroup| g.count).sum();
        assert_eq!(held as usize, parts.len());
        assert!(groups.iter().all(|g| g.count > 0));
        CModel {
            parts,
            groups,
            ..CModel::default()
        }
    }

    #[test]
    fn groups_change_nothing_a_ray_meets_among_200_quads() {
        let mut n = Numbers(7);
        // Small turned squares in bunches of six, as the faces of cubes come, and one box.
        let mut parts = Vec::new();
        while parts.len() < 200 {
            let at = n.point(14.0);
            for _ in 0..6 {
                let shift = n.point(1.0);
                let at = std::array::from_fn(|k| at[k] + shift[k]);
                let (a, b) = (n.point(4.0), n.point(4.0));
                parts.push(quad(at, a.map(|c| c - 2.0), b.map(|c| c - 2.0)));
            }
        }
        parts.insert(
            100,
            part(CShape::Box {
                min: [2.0, 3.0, 4.0],
                max: [6.0, 5.0, 9.0],
                faces: std::array::from_fn(|_| Some(face())),
            }),
        );
        let model = grouped(parts);
        let mut met = 0;
        for _ in 0..3000 {
            // Some start inside the groups' boxes, some end before they reach them.
            let o = n.point(16.0);
            let d = unit(n.point(2.0).map(|c| c - 1.0));
            met += same(&model, o, d, n.next(28.0));
        }
        // Rays along each axis, both ways.
        for axis in 0..3 {
            for _ in 0..500 {
                let mut o = n.point(16.0);
                let mut d = [0.0; 3];
                d[axis] = if n.next(1.0) < 0.5 { 1.0 } else { -1.0 };
                o[axis] = if d[axis] > 0.0 { 0.0 } else { 16.0 };
                met += same(&model, o, d, 16.0);
            }
        }
        assert!(met > 1000, "{met}");
    }

    #[test]
    fn a_ray_that_grazes_a_group_s_box_meets_what_the_plain_loop_meets() {
        // Upright and level squares of side 2 in a row: their edges are the edges of the boxes.
        let parts: Vec<CPart> = (0..24)
            .map(|i| {
                let x = (i % 8) as f32 * 2.0;
                let z = (i / 8) as f32 * 4.0;
                quad([x, 2.0, z], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0])
            })
            .collect();
        let model = grouped(parts);
        let mut met = 0;
        // Along the planes of the edges and a hair to either side.
        for edge in [0.0, 2.0, 4.0, 16.0] {
            for off in [-1e-3, -5e-5, 0.0, 5e-5, 1e-3] {
                let at = edge + off;
                met += same(&model, [at, 3.0, -1.0], [0.0, 0.0, 1.0], 20.0);
                met += same(&model, [3.0, at, -1.0], [0.0, 0.0, 1.0], 20.0);
                // Within a square's own plane, and across it from a slant.
                met += same(&model, [-1.0, at, 4.0], [1.0, 0.0, 0.0], 20.0);
                let d = unit([at - 8.0, 2.0 - 3.0, 4.0 - 14.0]);
                met += same(&model, [8.0, 3.0, 14.0], d, 24.0);
                // From a start on the surface.
                met += same(&model, [at, 3.0, 4.0], [0.0, 0.0, -1.0], 20.0);
            }
        }
        assert!(met > 50, "{met}");
    }

    #[test]
    fn ray_against_the_box() {
        let size = [10.0, 10.0, 10.0];
        // From outside, along +x through the middle: enters at 5, leaves at 15.
        let (a, b) = clip([-5.0, 5.0, 5.0], [1.0, 0.0, 0.0], size).unwrap();
        assert_eq!((a, b), (5.0, 15.0));
        // From inside: starts at 0.
        let (a, b) = clip([2.0, 5.0, 5.0], [0.0, 1.0, 0.0], size).unwrap();
        assert_eq!((a, b), (0.0, 5.0));
        // Pointing away from the box, passing beside it, and running along a face plane outside.
        assert!(clip([-5.0, 5.0, 5.0], [-1.0, 0.0, 0.0], size).is_none());
        assert!(clip([-5.0, 15.0, 5.0], [1.0, 0.0, 0.0], size).is_none());
        assert!(clip([-1.0, 5.0, 5.0], [0.0, 1.0, 0.0], size).is_none());
        // A diagonal that clips a corner.
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let (a, b) = clip([-1.0, 5.0, 5.0], [s, -s, 0.0], size).unwrap();
        assert!((a - 2f64.sqrt()).abs() < 1e-9 && (b - 5.0 * 2f64.sqrt()).abs() < 1e-9);
    }

    #[test]
    fn dda_visits_every_cell_in_order() {
        // From (0.5, 0.5, 0.5) along (1, 1, 0) normalised, in unit cells of a 4 x 4 x 1 grid.
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let mut dda = Dda::new([0.5; 3], [s, s, 0.0], 0.0, 1.0, [0; 3], [4, 4, 1]);
        let mut seen = vec![dda.cell];
        while dda.advance() {
            seen.push(dda.cell);
        }
        // The ray hits the corner (1, 1) exactly; the walk goes through x first, then y.
        assert_eq!(
            seen,
            [
                [0, 0, 0],
                [1, 0, 0],
                [1, 1, 0],
                [2, 1, 0],
                [2, 2, 0],
                [3, 2, 0],
                [3, 3, 0]
            ]
        );
        // A negative direction walks down.
        let mut dda = Dda::new(
            [3.5, 0.5, 0.5],
            [-1.0, 0.0, 0.0],
            0.0,
            1.0,
            [0; 3],
            [4, 1, 1],
        );
        let mut n = 1;
        assert_eq!(dda.cell, [3, 0, 0]);
        while dda.advance() {
            n += 1;
        }
        assert_eq!((n, dda.cell[0]), (4, -1));
    }

    /// A partial surface of stained stuff with the linear colour `albedo`.
    fn pane(albedo: [f32; 3], coverage: f32) -> Hit {
        Hit {
            t: 1.0,
            rgb: [0; 3],
            fallback: false,
            albedo,
            normal: [0.0, 1.0, 0.0],
            shade_normal: [0.0, 1.0, 0.0],
            spot: Spot {
                cell: [0; 3],
                part: 0,
            },
            emits: false,
            cast: 0.0,
            coverage,
            ior: 0.0,
            water: false,
            stains: true,
        }
    }

    #[test]
    fn stained_glass_lets_as_much_light_through_in_its_colour() {
        // Red: the grey share would be 0.6, more than its hue can carry, so it is the hue.
        assert_eq!(pane([0.4, 0.0, 0.0], 0.4).through(), [1.0, 0.0, 0.0]);
        // A light red keeps the luminance 1 - a.
        let t = pane([0.8, 0.2, 0.2], 0.8).through();
        assert!((luminance(t) - 0.2).abs() < 1e-6, "{t:?}");
        assert!((t[0] / t[1] - 4.0).abs() < 1e-5 && t[1] == t[2], "{t:?}");
        // White and grey glass let grey light through, as does a surface that stains nothing.
        for albedo in [[0.9; 3], [0.1; 3], [0.0; 3]] {
            assert_eq!(pane(albedo, 0.4).through(), [1.0 - 0.4; 3]);
            assert_eq!(pane(albedo, 0.4).stain(), None);
        }
        let mut water = pane([0.8, 0.2, 0.2], 0.4);
        water.stains = false;
        assert_eq!(water.through(), [1.0 - 0.4; 3]);
        // Tinted glass is dense and barely coloured: little light, a little of its colour.
        let t = pane([0.02, 0.015, 0.025], 0.9).through();
        assert!((luminance(t) - 0.1).abs() < 1e-6, "{t:?}");
        assert!(t[2] > t[0] && t[0] > t[1], "{t:?}");
    }
}
