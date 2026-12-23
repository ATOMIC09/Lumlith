//! What a face shows at a point: the rules every drawer shares.
//!
//! A drawer finds where a ray meets a face, turns that into a position on the face
//! ([`face_position`], [`quad_position`]), then into a texel ([`unrotate`], [`texel_index`]) and
//! finally into a colour and an opacity ([`texel_colour`], [`texel_alpha`]). The texture convention
//! itself is described on [`crate::ModelFace`].

use crate::{Face, Opacity, Tint};

/// A point or direction in block units (or 1/16 block, as the caller chooses).
pub type Vec3 = [f32; 3];

/// The dot product.
pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The difference `a - b`.
pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// The cross product.
pub fn cross3(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The unit normal of a face.
pub fn normal(face: Face) -> Vec3 {
    match face {
        Face::Up => [0.0, 1.0, 0.0],
        Face::Down => [0.0, -1.0, 0.0],
        Face::North => [0.0, 0.0, -1.0],
        Face::South => [0.0, 0.0, 1.0],
        Face::East => [1.0, 0.0, 0.0],
        Face::West => [-1.0, 0.0, 0.0],
    }
}

/// The axis (0 x, 1 y, 2 z) a face is perpendicular to, and whether it lies on the max side.
pub fn plane(face: Face) -> (usize, bool) {
    match face {
        Face::Up => (1, true),
        Face::Down => (1, false),
        Face::North => (2, false),
        Face::South => (2, true),
        Face::East => (0, true),
        Face::West => (0, false),
    }
}

/// The hit of a ray on a quad, if any: the distance along `dir` and the position on the quad's
/// own image (`s` along first to second corner, `t` along first to fourth), both 0 to 1.
///
/// `dir` must be a unit vector. Both sides count; only a ray parallel to the plane misses.
pub fn quad_hit(corners: &[Vec3; 4], origin: Vec3, dir: Vec3) -> Option<(f32, f32, f32)> {
    let right = sub(corners[1], corners[0]);
    let down = sub(corners[3], corners[0]);
    let normal = cross3(right, down);
    let denominator = dot(normal, dir);
    // `dir` is a unit vector, so this is a relative test on the angle to the plane.
    if denominator.abs() < 1e-6 * dot(normal, normal).sqrt() {
        return None;
    }
    let t = dot(normal, sub(corners[0], origin)) / denominator;
    let point = [0, 1, 2].map(|k| origin[k] + dir[k] * t);
    // Solve point - corner0 = s * right + v * down.
    let w = sub(point, corners[0]);
    let (a, b, c) = (dot(right, right), dot(right, down), dot(down, down));
    let (e, f) = (dot(w, right), dot(w, down));
    let det = a * c - b * b;
    if det.abs() < 1e-9 {
        return None;
    }
    let s = (e * c - b * f) / det;
    let v = (a * f - b * e) / det;
    let range = -1e-4..=1.0 + 1e-4;
    (range.contains(&s) && range.contains(&v)).then_some((t, s, v))
}

/// The position on a quad (`a` to the right, `b` downwards, both 0 to 1) for a ray that hit it
/// at (`s`, `v`) as given by [`quad_hit`].
///
/// The texel is the one at the hit point from either side: seen from the back the image is
/// mirrored, but a point of the quad always has the same texel. `dir` is kept for callers.
pub fn quad_position(_corners: &[Vec3; 4], _dir: Vec3, s: f32, v: f32) -> (f32, f32) {
    (s, v.clamp(0.0, 1.0))
}

/// The position on a box face as the viewer outside sees it: `a` to the right, `b` downwards,
/// both 0 to 1 across the face. `min` and `max` are the box corners and `point` lies on the face.
pub fn face_position(face: Face, min: Vec3, max: Vec3, point: Vec3) -> (f32, f32) {
    let frac = |k: usize| {
        let size = max[k] - min[k];
        if size <= 0.0 {
            0.5
        } else {
            ((point[k] - min[k]) / size).clamp(0.0, 1.0)
        }
    };
    let (fx, fy, fz) = (frac(0), frac(1), frac(2));
    match face {
        Face::South => (fx, 1.0 - fy),
        Face::North => (1.0 - fx, 1.0 - fy),
        Face::East => (1.0 - fz, 1.0 - fy),
        Face::West => (fz, 1.0 - fy),
        Face::Up => (fx, fz),
        Face::Down => (1.0 - fx, fz),
    }
}

/// The image position (0 to 1 across the selected region) shown at viewer position (`a`, `b`)
/// when the image is turned clockwise by `rotation` degrees.
pub fn unrotate(a: f32, b: f32, rotation: u16) -> (f32, f32) {
    match rotation % 360 {
        90 => (b, 1.0 - a),
        180 => (1.0 - a, 1.0 - b),
        270 => (1.0 - b, a),
        _ => (a, b),
    }
}

/// The texel (column, row) of a `width` x `height` image at image position (`u`, `v`) of the
/// region `uv` (`u0 v0 u1 v1` in texels of a 16-texel image, scaled to the real size).
///
/// Only the top square of a strip (taller than wide) is used. `width` must be at least 1.
pub fn texel_index(uv: [f32; 4], u: f32, v: f32, width: u32, height: u32) -> (u32, u32) {
    let side_h = height.min(width).max(1);
    let iu = uv[0] + u * (uv[2] - uv[0]);
    let iv = uv[1] + v * (uv[3] - uv[1]);
    let x = ((iu / 16.0 * width as f32).floor().max(0.0) as u32).min(width.saturating_sub(1));
    let y = ((iv / 16.0 * side_h as f32).floor().max(0.0) as u32).min(side_h - 1);
    (x, y)
}

/// The colours the tints stand for: one per kind of biome tint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TintColours {
    /// Grass.
    pub grass: [u8; 3],
    /// Leaves that use the foliage map.
    pub foliage: [u8; 3],
    /// Birch leaves.
    pub birch: [u8; 3],
    /// Spruce (evergreen) leaves.
    pub evergreen: [u8; 3],
    /// Dry foliage.
    pub dry_foliage: [u8; 3],
    /// Water.
    pub water: [u8; 3],
    /// The share of the light a water surface covers (the biome's water transparency, 0 to 1).
    pub water_coverage: f32,
}

impl Default for TintColours {
    /// The placeholder colours used when no biome is chosen (and by the model sheet).
    fn default() -> TintColours {
        TintColours {
            grass: [0x79, 0xc0, 0x5a],
            foliage: [0x59, 0xae, 0x30],
            birch: [0x80, 0xa7, 0x55],
            evergreen: [0x61, 0x99, 0x61],
            dry_foliage: [0xa0, 0x84, 0x3f],
            water: [0x44, 0xaf, 0xf5],
            water_coverage: 0.65,
        }
    }
}

impl TintColours {
    /// The colour of a tint: white for none, the fixed colour for a fixed tint.
    pub fn colour(&self, tint: Tint) -> [u8; 3] {
        match tint {
            Tint::None => [255; 3],
            Tint::Grass => self.grass,
            Tint::Foliage => self.foliage,
            Tint::Birch => self.birch,
            Tint::Evergreen => self.evergreen,
            Tint::DryFoliage => self.dry_foliage,
            Tint::Water => self.water,
            Tint::Fixed(c) => c.0,
        }
    }
}

/// The colour a texel gives, multiplied by `tint` (a [`TintColours::colour`]).
///
/// On an overlay face the texel's alpha is a mask: the tint applies only where alpha is above 0.
pub fn texel_colour(overlay: bool, tint: [u8; 3], texel: [u8; 4]) -> [u8; 3] {
    let [r, g, b, alpha] = texel;
    let multiply =
        |c: [u8; 3]| [0, 1, 2].map(|k| ((u16::from(c[k]) * u16::from(tint[k]) + 127) / 255) as u8);
    if overlay && alpha == 0 {
        [r, g, b]
    } else {
        multiply([r, g, b])
    }
}

/// The varying tint colours of one block column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnTint {
    /// Grass.
    pub grass: [u8; 3],
    /// Leaves that use the foliage map.
    pub foliage: [u8; 3],
    /// Dry foliage.
    pub dry_foliage: [u8; 3],
    /// Water.
    pub water: [u8; 3],
    /// The water coverage of the column's own biome (not blended).
    pub water_coverage: f32,
}

impl ColumnTint {
    /// The varying colours of a biome.
    pub fn of(t: &TintColours) -> ColumnTint {
        ColumnTint {
            grass: t.grass,
            foliage: t.foliage,
            dry_foliage: t.dry_foliage,
            water: t.water,
            water_coverage: t.water_coverage,
        }
    }

    /// The colour of a tint that varies by column; `None` for the others.
    pub fn colour(&self, tint: Tint) -> Option<[u8; 3]> {
        match tint {
            Tint::Grass => Some(self.grass),
            Tint::Foliage => Some(self.foliage),
            Tint::DryFoliage => Some(self.dry_foliage),
            Tint::Water => Some(self.water),
            _ => None,
        }
    }
}

/// The margin, in columns, that [`blend_columns`] needs around the area on each side.
pub const TINT_MARGIN: usize = 2;

/// The tint colours of a rectangle of block columns.
#[derive(Clone, Debug, PartialEq)]
pub struct ColumnTints {
    /// The x of the first column.
    pub origin_x: i32,
    /// The z of the first column.
    pub origin_z: i32,
    /// The columns along x.
    pub width: usize,
    /// The columns along z.
    pub depth: usize,
    /// One entry per column, x fastest.
    pub columns: Vec<ColumnTint>,
}

impl ColumnTints {
    /// The tint of the column (x, z); `None` outside the rectangle.
    pub fn at(&self, x: i64, z: i64) -> Option<&ColumnTint> {
        let dx = x - i64::from(self.origin_x);
        let dz = z - i64::from(self.origin_z);
        if dx < 0 || dz < 0 || dx >= self.width as i64 || dz >= self.depth as i64 {
            return None;
        }
        self.columns.get(dz as usize * self.width + dx as usize)
    }
}

/// Blends the biome colours over the 5 x 5 columns around each column.
///
/// `biomes` holds the biome colours of the rectangle plus [`TINT_MARGIN`] columns on every side:
/// `width + 4` columns along x, `depth + 4` along z, x fastest, starting at
/// (`origin_x - 2`, `origin_z - 2`); `None` is a column with no biome. Each varying colour of a
/// column is the mean over those of the 25 columns that have a biome, per channel, as
/// `(sum + n / 2) / n`; with none it is the `default` biome's. `water_coverage` is the column's
/// own, or the default's. Panics when `biomes` has the wrong length.
pub fn blend_columns(
    origin_x: i32,
    origin_z: i32,
    width: usize,
    depth: usize,
    biomes: &[Option<TintColours>],
    default: &TintColours,
) -> ColumnTints {
    let stride = width + 2 * TINT_MARGIN;
    assert_eq!(biomes.len(), stride * (depth + 2 * TINT_MARGIN));
    let mut columns = Vec::with_capacity(width * depth);
    for z in 0..depth {
        for x in 0..width {
            // The column itself is at (x + 2, z + 2) in `biomes`.
            let mut sums = [[0u32; 3]; 4];
            let mut n = 0u32;
            for bz in z..z + 2 * TINT_MARGIN + 1 {
                for bx in x..x + 2 * TINT_MARGIN + 1 {
                    let Some(b) = &biomes[bz * stride + bx] else {
                        continue;
                    };
                    n += 1;
                    for (sum, c) in
                        sums.iter_mut()
                            .zip([b.grass, b.foliage, b.dry_foliage, b.water])
                    {
                        for k in 0..3 {
                            sum[k] += u32::from(c[k]);
                        }
                    }
                }
            }
            let own = biomes[(z + TINT_MARGIN) * stride + x + TINT_MARGIN]
                .as_ref()
                .unwrap_or(default);
            let mut tint = ColumnTint::of(default);
            if n > 0 {
                let mean = |s: [u32; 3]| s.map(|v| ((v + n / 2) / n) as u8);
                tint.grass = mean(sums[0]);
                tint.foliage = mean(sums[1]);
                tint.dry_foliage = mean(sums[2]);
                tint.water = mean(sums[3]);
            }
            tint.water_coverage = own.water_coverage;
            columns.push(tint);
        }
    }
    ColumnTints {
        origin_x,
        origin_z,
        width,
        depth,
        columns,
    }
}

/// The opacity (0 to 255) a texel gives on a part of `opacity`.
///
/// An overlay face and an opaque part are always 255; a cut-out part is 0 below alpha 128 and 255
/// otherwise; a blend part keeps the alpha.
pub fn texel_alpha(opacity: Opacity, overlay: bool, alpha: u8) -> u8 {
    if overlay {
        return 255;
    }
    match opacity {
        Opacity::Opaque => 255,
        Opacity::Cutout => {
            if alpha < 128 {
                0
            } else {
                255
            }
        }
        Opacity::Blend => alpha,
    }
}

/// How far (in 1/16 block) a hit point may lie outside a liquid surface's edges.
const LIQUID_SLACK: f32 = 1e-4;

/// The height of the top of a liquid column with corner `heights` (north-west, north-east,
/// south-east, south-west) along its `face` edge, at `along` (x for North and South, z for East
/// and West; 0 to 16). The edge runs straight between its two corners. Up and Down give the
/// highest corner.
pub fn liquid_edge_height(heights: &[f32; 4], face: Face, along: f32) -> f32 {
    let f = (along / 16.0).clamp(0.0, 1.0);
    let lerp = |a: f32, b: f32| a + (b - a) * f;
    match face {
        Face::North => lerp(heights[0], heights[1]),
        Face::East => lerp(heights[1], heights[2]),
        Face::South => lerp(heights[3], heights[2]),
        Face::West => lerp(heights[0], heights[3]),
        Face::Up | Face::Down => heights.iter().copied().fold(0.0, f32::max),
    }
}

/// One surface of a liquid column met by a ray.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiquidHit {
    /// The distance along the ray.
    pub t: f32,
    /// The bottom, a side, or [`Face::Up`] for either top triangle.
    pub face: Face,
    /// The unit normal facing outwards.
    pub normal: Vec3,
    /// The position on the face as the viewer sees it, see [`face_position`].
    pub position: (f32, f32),
}

/// Calls `each` for every surface of the liquid column with corner `heights` (see
/// [`liquid_edge_height`]) that the line from `origin` along `dir` meets and that faces the
/// ray (a surface seen from behind is not reported). The column is 0 to 16 in x and z.
///
/// With a `flow` (see [`liquid_flow`]) the position on a top surface is [`flow_position`].
pub fn liquid_hits(
    heights: &[f32; 4],
    flow: Option<[f32; 2]>,
    origin: Vec3,
    dir: Vec3,
    mut each: impl FnMut(LiquidHit),
) {
    let (min, max) = ([0.0; 3], [16.0; 3]);
    let s = LIQUID_SLACK;
    let within = |v: f32| v >= -s && v <= 16.0 + s;
    // The bottom and the four sides.
    for face in [Face::Down, Face::North, Face::South, Face::East, Face::West] {
        if dot(normal(face), dir) >= 0.0 {
            continue;
        }
        let (axis, high) = plane(face);
        let t = ((if high { 16.0 } else { 0.0 }) - origin[axis]) / dir[axis];
        let p: Vec3 = std::array::from_fn(|k| origin[k] + dir[k] * t);
        let inside = if face == Face::Down {
            within(p[0]) && within(p[2])
        } else {
            let along = if axis == 2 { p[0] } else { p[2] };
            within(along) && p[1] >= -s && p[1] <= liquid_edge_height(heights, face, along) + s
        };
        if inside {
            each(LiquidHit {
                t,
                face,
                normal: normal(face),
                position: face_position(face, min, max, p),
            });
        }
    }
    // The two top triangles: north-west, north-east, south-east (where x >= z), and
    // north-west, south-east, south-west (where z >= x).
    let [nw, ne, se, sw] = *heights;
    let planes = [
        // y = nw + a x + b z
        ((ne - nw) / 16.0, (se - ne) / 16.0, true),
        ((se - sw) / 16.0, (sw - nw) / 16.0, false),
    ];
    for (a, b, first) in planes {
        let n = [-a, 1.0, -b];
        let denominator = dot(n, dir);
        if denominator >= 0.0 {
            continue;
        }
        let t = (nw + a * origin[0] + b * origin[2] - origin[1]) / denominator;
        let p: Vec3 = std::array::from_fn(|k| origin[k] + dir[k] * t);
        let in_triangle = if first {
            p[0] >= p[2] - s
        } else {
            p[2] >= p[0] - s
        };
        if in_triangle && within(p[0]) && within(p[2]) {
            let len = dot(n, n).sqrt();
            each(LiquidHit {
                t,
                face: Face::Up,
                normal: n.map(|c| c / len),
                position: match flow {
                    Some(f) => flow_position(f, p[0], p[2]),
                    None => face_position(Face::Up, min, max, p),
                },
            });
        }
    }
}

/// The area in (1/16 block)^2 of each top triangle of a liquid column, see [`liquid_hits`].
fn liquid_top_areas(heights: &[f32; 4]) -> [f32; 2] {
    let [nw, ne, se, sw] = *heights;
    [(ne - nw, se - ne), (se - sw, sw - nw)]
        .map(|(a, b)| 128.0 * (1.0 + (a * a + b * b) / 256.0).sqrt())
}

/// The area in (1/16 block)^2 of the `face` surface of a liquid column ([`Face::Up`] is both
/// top triangles).
pub fn liquid_face_area(heights: &[f32; 4], face: Face) -> f32 {
    match face {
        Face::Down => 256.0,
        Face::Up => liquid_top_areas(heights).iter().sum(),
        _ => {
            8.0 * (liquid_edge_height(heights, face, 0.0) + liquid_edge_height(heights, face, 16.0))
        }
    }
}

/// The point (1/16 block) and outward unit normal on the `face` surface of a liquid column for
/// two uniform numbers `a` and `b` in [0, 1); points are uniform over the area.
pub fn liquid_face_point(heights: &[f32; 4], face: Face, a: f32, b: f32) -> (Vec3, Vec3) {
    let [nw, ne, se, sw] = *heights;
    match face {
        Face::Down => ([16.0 * a, 0.0, 16.0 * b], normal(face)),
        Face::Up => {
            // `a` picks the triangle and is then used again within it.
            let [first, second] = liquid_top_areas(heights);
            let pick = a * (first + second);
            let (mut u, x, y, slope) = if pick < first {
                let slope = (ne - nw, se - ne);
                (pick / first, [16.0, ne, 0.0], [16.0, se, 16.0], slope)
            } else {
                let slope = (se - sw, sw - nw);
                (
                    (pick - first) / second,
                    [16.0, se, 16.0],
                    [0.0, sw, 16.0],
                    slope,
                )
            };
            let mut v = b;
            if u + v > 1.0 {
                (u, v) = (1.0 - u, 1.0 - v);
            }
            let corner = [0.0, nw, 0.0];
            let p = std::array::from_fn(|k| {
                corner[k] + u * (x[k] - corner[k]) + v * (y[k] - corner[k])
            });
            let n = [-slope.0 / 16.0, 1.0, -slope.1 / 16.0];
            let len = dot(n, n).sqrt();
            (p, n.map(|c| c / len))
        }
        _ => {
            let h0 = liquid_edge_height(heights, face, 0.0);
            let h1 = liquid_edge_height(heights, face, 16.0);
            // The density along the edge grows with its height.
            let d = h1 - h0;
            let t = if d.abs() < 0.01 {
                a
            } else {
                ((h0 * h0 + a * (h1 * h1 - h0 * h0)).sqrt() - h0) / d
            };
            let (along, y) = (16.0 * t, b * (h0 + d * t));
            let p = match face {
                Face::North => [along, y, 0.0],
                Face::South => [along, y, 16.0],
                Face::East => [16.0, y, along],
                _ => [0.0, y, along],
            };
            (p, normal(face))
        }
    }
}

/// The turn of the flowing image on a sloped water top: 0 or 180 degrees. Flip it when the
/// ripples of the image point uphill.
pub const FLOW_IMAGE_TURN_DEGREES: u16 = 0;

/// The smallest slope (1/16 block) that gives a liquid top a flow direction.
const FLOW_MIN_SLOPE: f32 = 0.001;

/// The unit vector (x, z) a liquid top with corner `heights` (north-west, north-east, south-east,
/// south-west) runs downhill; `None` for a flat or saddle top.
pub fn liquid_flow(heights: &[f32; 4]) -> Option<[f32; 2]> {
    let [nw, ne, se, sw] = *heights;
    let gx = ((ne + se) - (nw + sw)) / 2.0;
    let gz = ((sw + se) - (nw + ne)) / 2.0;
    let len = gx.hypot(gz);
    if len < FLOW_MIN_SLOPE {
        None
    } else {
        Some([-gx / len, -gz / len])
    }
}

/// 1/16 blocks per width of the flowing image: 32 shows the centre half of the image per block,
/// so the texels are as large as those of still water.
const FLOW_IMAGE_SPAN: f32 = 32.0;

/// The image position (0 to 1, tiling) of the flowing image at (`x`, `z`) of a liquid top that
/// runs downhill along `flow`: the image's `v` runs downhill.
pub fn flow_position(flow: [f32; 2], x: f32, z: f32) -> (f32, f32) {
    let (px, pz) = (x - 8.0, z - 8.0);
    let v = 0.5 + (px * flow[0] + pz * flow[1]) / FLOW_IMAGE_SPAN;
    let u = 0.5 + (-px * flow[1] + pz * flow[0]) / FLOW_IMAGE_SPAN;
    let (u, v) = (u - u.floor(), v - v.floor());
    if FLOW_IMAGE_TURN_DEGREES == 180 {
        (1.0 - u, 1.0 - v)
    } else {
        (u, v)
    }
}

/// The height of the top of a liquid column with corner `heights` at (`x`, `z`), 0 to 16.
pub fn liquid_top_height(heights: &[f32; 4], x: f32, z: f32) -> f32 {
    let [nw, ne, se, sw] = *heights;
    if x >= z {
        nw + (ne - nw) * x / 16.0 + (se - ne) * z / 16.0
    } else {
        nw + (sw - nw) * z / 16.0 + (se - sw) * x / 16.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_follow_the_convention() {
        let (min, max) = ([0.0; 3], [16.0; 3]);
        let at = |face, p: Vec3| face_position(face, min, max, p);
        // South: u along +x, v down from the top.
        assert_eq!(at(Face::South, [4.0, 12.0, 16.0]), (0.25, 0.25));
        assert_eq!(at(Face::North, [4.0, 12.0, 0.0]), (0.75, 0.25));
        assert_eq!(at(Face::East, [16.0, 12.0, 4.0]), (0.75, 0.25));
        assert_eq!(at(Face::West, [0.0, 12.0, 4.0]), (0.25, 0.25));
        assert_eq!(at(Face::Up, [4.0, 16.0, 12.0]), (0.25, 0.75));
        assert_eq!(at(Face::Down, [4.0, 0.0, 12.0]), (0.75, 0.75));
        // A box that covers part of the block: the position is across the box face.
        let (min, max) = ([4.0, 0.0, 0.0], [12.0, 8.0, 16.0]);
        assert_eq!(
            face_position(Face::South, min, max, [8.0, 4.0, 16.0]),
            (0.5, 0.5)
        );
    }

    #[test]
    fn a_sloped_top_flows_downhill() {
        let near =
            |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3;
        // Down to the east.
        let east = liquid_flow(&[16.0, 8.0, 8.0, 16.0]).unwrap();
        assert!(near(east, [1.0, 0.0]));
        // Down diagonally to the south-east.
        let diagonal = liquid_flow(&[16.0, 8.0, 0.0, 8.0]).unwrap();
        assert!(near(diagonal, [std::f32::consts::FRAC_1_SQRT_2; 2]));
        // Flat and saddle tops have none.
        assert_eq!(liquid_flow(&[10.0; 4]), None);
        assert_eq!(liquid_flow(&[16.0, 0.0, 16.0, 0.0]), None);
    }

    #[test]
    fn the_flow_position_runs_downhill() {
        let flow = [1.0, 0.0];
        let (u, v) = flow_position(flow, 8.0, 8.0);
        assert!((u - 0.5).abs() < 1e-6 && (v - 0.5).abs() < 1e-6);
        // Four sixteenths downhill adds an eighth to v (the turn constant is 0 here).
        let (u, v) = flow_position(flow, 12.0, 8.0);
        assert!((u - 0.5).abs() < 1e-6 && (v - 0.625).abs() < 1e-6);
        // The image tiles.
        let (_, v) = flow_position(flow, 16.0, 8.0);
        assert!((0.0..1.0).contains(&v));
    }

    #[test]
    fn one_block_shows_the_centre_half_of_the_image() {
        for (x, z) in [(0.0, 0.0), (16.0, 0.0), (0.0, 16.0), (16.0, 16.0)] {
            let (u, v) = flow_position([1.0, 0.0], x, z);
            assert!((0.25..=0.75).contains(&u) && (0.25..=0.75).contains(&v));
        }
    }

    #[test]
    fn rotation_turns_clockwise() {
        // The top-left image corner goes to the top-right, bottom-right, bottom-left.
        assert_eq!(unrotate(1.0, 0.0, 90), (0.0, 0.0));
        assert_eq!(unrotate(1.0, 1.0, 180), (0.0, 0.0));
        assert_eq!(unrotate(0.0, 1.0, 270), (0.0, 0.0));
        assert_eq!(unrotate(0.25, 0.75, 0), (0.25, 0.75));
        assert_eq!(unrotate(0.25, 0.75, 360), (0.25, 0.75));
    }

    #[test]
    fn texel_index_scales_and_clamps() {
        let full = [0.0, 0.0, 16.0, 16.0];
        assert_eq!(texel_index(full, 0.0, 0.0, 16, 16), (0, 0));
        assert_eq!(texel_index(full, 1.0, 1.0, 16, 16), (15, 15));
        assert_eq!(texel_index(full, 0.5, 0.25, 32, 32), (16, 8));
        // The right half of the image across the face.
        assert_eq!(
            texel_index([8.0, 0.0, 16.0, 16.0], 0.0, 0.0, 16, 16),
            (8, 0)
        );
        // A strip: rows count only in the top square.
        assert_eq!(texel_index(full, 1.0, 1.0, 16, 64), (15, 15));
        assert_eq!(texel_index(full, 0.0, 0.5, 1, 2), (0, 0));
    }

    #[test]
    fn colour_and_alpha_rules() {
        let white = [255; 3];
        assert_eq!(texel_colour(false, white, [10, 20, 30, 0]), [10, 20, 30]);
        let orange = [255, 128, 0];
        assert_eq!(
            texel_colour(false, orange, [200, 200, 200, 255]),
            [200, 100, 0]
        );
        // An overlay tints only where the mask is set.
        assert_eq!(
            texel_colour(true, orange, [200, 200, 200, 255]),
            [200, 100, 0]
        );
        assert_eq!(texel_colour(true, orange, [10, 20, 30, 0]), [10, 20, 30]);

        assert_eq!(texel_alpha(Opacity::Opaque, false, 0), 255);
        assert_eq!(texel_alpha(Opacity::Cutout, false, 127), 0);
        assert_eq!(texel_alpha(Opacity::Cutout, false, 128), 255);
        assert_eq!(texel_alpha(Opacity::Blend, false, 77), 77);
        assert_eq!(texel_alpha(Opacity::Blend, true, 77), 255);
        assert_eq!(texel_alpha(Opacity::Cutout, true, 0), 255);
    }

    #[test]
    fn quad_hits_from_both_sides() {
        // A quad in the plane z = 8, front towards +z.
        let corners = [
            [0.0, 16.0, 8.0],
            [16.0, 16.0, 8.0],
            [16.0, 0.0, 8.0],
            [0.0, 0.0, 8.0],
        ];
        let front = [0.0, 0.0, -1.0];
        let (t, s, v) = quad_hit(&corners, [4.0, 12.0, 20.0], front).unwrap();
        assert!((t - 12.0).abs() < 1e-5 && (s - 0.25).abs() < 1e-5 && (v - 0.25).abs() < 1e-5);
        assert_eq!(quad_position(&corners, front, s, v), (0.25, 0.25));
        // From behind, the same point of the quad has the same texel.
        let back = [0.0, 0.0, 1.0];
        let (_, s, v) = quad_hit(&corners, [4.0, 12.0, 0.0], back).unwrap();
        assert_eq!(quad_position(&corners, back, s, v), (0.25, 0.25));
        // Outside the outline and parallel to the plane: no hit.
        assert!(quad_hit(&corners, [20.0, 12.0, 20.0], front).is_none());
        assert!(quad_hit(&corners, [4.0, 12.0, 20.0], [1.0, 0.0, 0.0]).is_none());
    }

    fn liquid_list(heights: &[f32; 4], origin: Vec3, dir: Vec3) -> Vec<LiquidHit> {
        let mut out = Vec::new();
        liquid_hits(heights, None, origin, dir, |h| out.push(h));
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        out
    }

    #[test]
    fn a_liquid_top_is_two_triangles() {
        // North-west 4, north-east 12, south-east 8, south-west 0.
        let heights = [4.0, 12.0, 8.0, 0.0];
        let down = [0.0, -1.0, 0.0];
        // In the triangle x >= z: the plane y = 4 + x/2 - z/4.
        let hits = liquid_list(&heights, [12.0, 30.0, 4.0], down);
        // The bottom faces away from a ray that comes down: only the top is met.
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0].face, Face::Up);
        assert!((hits[0].t - (30.0 - 9.0)).abs() < 1e-4);
        assert!((liquid_top_height(&heights, 12.0, 4.0) - 9.0).abs() < 1e-5);
        let n = hits[0].normal;
        assert!(n[1] > 0.0 && n[0] < 0.0 && n[2] > 0.0, "{n:?}");
        assert_eq!(hits[0].position, (0.75, 0.25));
        // In the triangle z >= x: the plane y = 4 - z/4 + ... (north-west, south-east, south-west).
        let hits = liquid_list(&heights, [4.0, 30.0, 12.0], down);
        let expected = liquid_top_height(&heights, 4.0, 12.0);
        assert!((expected - (4.0 - 4.0 * 12.0 / 16.0 + 8.0 * 4.0 / 16.0)).abs() < 1e-5);
        assert!((hits[0].t - (30.0 - expected)).abs() < 1e-4);
        // From below, the bottom is the first surface met (the top faces away).
        let hits = liquid_list(&heights, [4.0, -10.0, 12.0], [0.0, 1.0, 0.0]);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0].face, Face::Down);
        assert!((hits[0].t - 10.0).abs() < 1e-4);
        // The top is a plain plane at the corners: the two triangles agree on the diagonal.
        let (a, b) = (
            liquid_top_height(&heights, 8.0 + 1e-3, 8.0),
            liquid_top_height(&heights, 8.0, 8.0 + 1e-3),
        );
        assert!((a - b).abs() < 1e-2);
    }

    #[test]
    fn a_liquid_side_follows_its_sloped_edge() {
        // The east edge runs from 4 at the north-east corner to 12 at the south-east corner.
        let heights = [8.0, 4.0, 12.0, 8.0];
        let west = [-1.0, 0.0, 0.0];
        // From the east at z = 8 the edge is 8 high: 7 is under it, 9 is above it.
        let hits = liquid_list(&heights, [30.0, 7.0, 8.0], west);
        assert_eq!(hits[0].face, Face::East);
        assert!((hits[0].t - 14.0).abs() < 1e-4);
        assert_eq!(hits[0].normal, [1.0, 0.0, 0.0]);
        assert_eq!(hits[0].position, (0.5, 1.0 - 7.0 / 16.0));
        // Above the edge the ray misses the side; it passes over the top.
        let hits = liquid_list(&heights, [30.0, 9.0, 8.0], west);
        assert!(hits.iter().all(|h| h.face != Face::East), "{hits:?}");
        // Near the north-east corner the edge is lower: 6 is above it at z = 2 (edge 5).
        let hits = liquid_list(&heights, [30.0, 6.0, 2.0], west);
        assert!(hits.iter().all(|h| h.face != Face::East), "{hits:?}");
        let hits = liquid_list(&heights, [30.0, 4.0, 2.0], west);
        assert_eq!(hits[0].face, Face::East);
    }

    #[test]
    fn a_liquid_is_not_drawn_from_behind() {
        let heights = [8.0; 4];
        // From inside, looking out through the east side, the bottom and the top.
        // Surfaces behind the ray's start (negative distance) are the caller's to drop.
        let from_inside = |dir: Vec3| {
            let mut hits = liquid_list(&heights, [8.0, 4.0, 8.0], dir);
            hits.retain(|h| h.t >= 0.0);
            hits
        };
        assert!(from_inside([1.0, 0.0, 0.0]).is_empty());
        assert!(from_inside([0.0, 1.0, 0.0]).is_empty());
        assert!(from_inside([0.0, -1.0, 0.0]).is_empty());
        // From outside, the far side is behind the near one and faces away.
        let hits = liquid_list(&heights, [-10.0, 4.0, 8.0], [1.0, 0.0, 0.0]);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].face, Face::West);
        // Parallel to the top, nothing of the top.
        let hits = liquid_list(&heights, [-10.0, 8.0, 8.0], [1.0, 0.0, 0.0]);
        assert!(hits.iter().all(|h| h.face != Face::Up));
    }

    fn biome(grass: u8, water: u8, coverage: f32) -> TintColours {
        TintColours {
            grass: [grass; 3],
            water: [water; 3],
            water_coverage: coverage,
            ..TintColours::default()
        }
    }

    #[test]
    fn blend_of_a_uniform_grid_is_the_biome() {
        let b = biome(100, 50, 0.4);
        let grid = vec![Some(b); 7 * 6];
        let t = blend_columns(10, -3, 3, 2, &grid, &TintColours::default());
        assert_eq!(t.columns.len(), 6);
        for c in &t.columns {
            assert_eq!(*c, ColumnTint::of(&b));
        }
        assert_eq!(t.at(10, -3), Some(&ColumnTint::of(&b)));
        assert_eq!(t.at(13, -3), None);
        assert_eq!(t.at(9, -3), None);
    }

    #[test]
    fn blend_at_a_border_is_the_mean_of_25_columns() {
        // Width 6, depth 1: the left 5 columns of the 10 x 5 grid are biome a, the rest b.
        let (a, b) = (biome(10, 0, 0.1), biome(200, 255, 0.9));
        let grid: Vec<Option<TintColours>> = (0..5)
            .flat_map(|_| (0..10).map(|x| Some(if x < 5 { a } else { b })))
            .collect();
        let t = blend_columns(0, 0, 6, 1, &grid, &TintColours::default());
        // Column 0 sees grid x 0..=4: all a. Column 1 sees x 1..=5: 4 of a and 1 of b.
        assert_eq!(t.columns[0].grass, [10; 3]);
        assert_eq!(t.columns[1].grass, [((4 * 10 + 200 + 2) / 5) as u8; 3]);
        // Column 3 sees x 3..=7: 2 of a, 3 of b: (20 + 600 + 2) / 5.
        assert_eq!(t.columns[3].grass, [((2 * 10 + 3 * 200 + 2) / 5) as u8; 3]);
        // Water coverage is the column's own: column 2 is grid x 4 (a), column 3 is x 5 (b).
        assert_eq!(t.columns[2].water_coverage, 0.1);
        assert_eq!(t.columns[3].water_coverage, 0.9);
    }

    #[test]
    fn blend_skips_columns_without_a_biome() {
        let d = biome(77, 66, 0.5);
        let b = biome(20, 20, 0.2);
        let mut grid = vec![None; 5 * 5];
        let t = blend_columns(0, 0, 1, 1, &grid, &d);
        assert_eq!(t.columns[0], ColumnTint::of(&d));
        grid[0] = Some(b);
        grid[1] = Some(b);
        let t = blend_columns(0, 0, 1, 1, &grid, &d);
        assert_eq!(t.columns[0].grass, [20; 3]);
        // The own column has none: the default's coverage.
        assert_eq!(t.columns[0].water_coverage, 0.5);
    }
}
