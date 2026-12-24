//! Top-down icons: a 16 x 16 picture of one block model seen from straight above, made by the
//! tracer itself, with mips.

use blocks::atlas::Atlas;
use blocks::surface::{ColumnTint, TintColours};
use blocks::{Medium, ModelFace, ModelId, Registry, Shape, Tint};
use scene::Scene;

use crate::Tracer;
use crate::render::{Accum, SKY, accumulate, add, sky_rounded};

/// Texels along one side of level 0.
const SIDE: usize = 16;

/// Rays along one side of a texel in the fine try.
const FINE: usize = 4;

/// The fewest texels the fine try must cover to make the icon: fewer are the tips of a model
/// that only reaches into the cell.
const FINE_LEAST: usize = 4;

/// The direction of the last try for a model nothing of which is seen from straight above.
const TILT: [f64; 3] = [0.3, -1.0, 0.2];

/// One mip level of an icon, `size * size` texels, rows from the top (north).
#[derive(Debug, Clone, PartialEq)]
pub struct IconLevel {
    /// Texels along one side.
    pub size: usize,
    /// The colour the model adds, in sRGB byte units, already weighted by its coverage.
    pub acc: Vec<[f32; 3]>,
    /// What the model does not cover: 1 for a texel nothing hits.
    pub left: Vec<f32>,
}

impl IconLevel {
    /// The level composited over [`SKY`], rounded to bytes as the albedo render does.
    pub fn over_sky(&self) -> Vec<[u8; 3]> {
        self.acc
            .iter()
            .zip(&self.left)
            .map(|(a, &l)| {
                let mut c = *a;
                add(&mut c, l, SKY);
                sky_rounded(c)
            })
            .collect()
    }
}

/// A top-down picture of one model.
#[derive(Debug, Clone, PartialEq)]
pub struct Icon {
    /// Level 0 (16 x 16) first, then each mip down to 1 x 1.
    pub levels: Vec<IconLevel>,
    /// True when nothing is seen from above (and from the tilted direction either).
    pub empty: bool,
    /// True when every texel of level 0 is fully covered.
    pub floor: bool,
    /// True when any texel's first hit is a fallback face.
    pub fallback: bool,
    /// True when the usual rays, straight down through the texel centres, saw nothing: the icon
    /// was made with the fine or the tilted rays.
    pub tilted: bool,
    /// True when the icon is the fine try's: the thing is seen from straight above after all,
    /// though it is too thin for the usual rays. `tilted` is set too.
    pub fine: bool,
    /// The highest point, in cell units above the cell's floor, that a straight-down ray hits
    /// with coverage above 0 (0 when nothing is hit). A tilted icon keeps the value of the
    /// usual rays, 0, as they saw nothing.
    pub top: f32,
    /// The mean coverage of level 0 (1 minus the mean of `left`) seen by the usual rays; 0 for
    /// a tilted icon, as they saw nothing.
    pub cover: f32,
}

/// The mean of each 2 x 2 block of `level`.
fn halve(level: &IconLevel) -> IconLevel {
    let size = level.size / 2;
    let mut acc = Vec::with_capacity(size * size);
    let mut left = Vec::with_capacity(size * size);
    for y in 0..size {
        for x in 0..size {
            let at = [
                (2 * y) * level.size + 2 * x,
                (2 * y) * level.size + 2 * x + 1,
            ]
            .into_iter()
            .chain([
                (2 * y + 1) * level.size + 2 * x,
                (2 * y + 1) * level.size + 2 * x + 1,
            ]);
            let (mut a, mut l) = ([0f32; 3], 0f32);
            for i in at {
                for (sum, v) in a.iter_mut().zip(level.acc[i]) {
                    *sum += v;
                }
                l += level.left[i];
            }
            acc.push(a.map(|v| v / 4.0));
            left.push(l / 4.0);
        }
    }
    IconLevel { size, acc, left }
}

/// Shoots one ray per texel of level 0: straight down, or along [`TILT`] when `tilted`. Each ray
/// passes through the texel centre on the cell's top plane y = 1.
///
/// Also returns the highest first hit above the cell floor (straight down only, else 0).
fn shoot_level(tracer: &Tracer<'_>, tilted: bool) -> (IconLevel, bool, f32) {
    let dir = if tilted { TILT } else { [0.0, -1.0, 0.0] };
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    let unit = dir.map(|c| c / len);
    let mut acc = Vec::with_capacity(SIDE * SIDE);
    let mut left = Vec::with_capacity(SIDE * SIDE);
    let mut fallback = false;
    let mut top = 0f64;
    for j in 0..SIDE {
        for i in 0..SIDE {
            let centre = [(i as f64 + 0.5) / 16.0, 1.0, (j as f64 + 0.5) / 16.0];
            // Start two units back along the ray, above the cell.
            let start: [f64; 3] = std::array::from_fn(|k| centre[k] - 2.0 * unit[k]);
            let Accum {
                acc: a,
                left: l,
                fallback: f,
                ..
            } = accumulate(tracer, start, unit);
            acc.push(a);
            left.push(l);
            fallback |= f;
            if !tilted && l < 1.0 {
                // The ray's first hit; it falls from y = start[1] along a unit vector.
                if let (Some(hit), _) = tracer.trace_counting(start, unit, None) {
                    top = top.max(start[1] + unit[1] * hit.t);
                }
            }
        }
    }
    (
        IconLevel {
            size: SIDE,
            acc,
            left,
        },
        fallback,
        top as f32,
    )
}

/// The fine try straight down, for things too thin for the usual rays. A texel looks at the
/// square from half a texel further than its own, so that a thing on the middle line of the
/// cell falls in one texel and not in two; [`FINE`] x [`FINE`] rays go through it, those
/// outside the cell left out. It shows the mean of the rays that hit.
fn shoot_fine(tracer: &Tracer<'_>) -> (IconLevel, bool) {
    let down = [0.0, -1.0, 0.0];
    let mut acc = Vec::with_capacity(SIDE * SIDE);
    let mut left = Vec::with_capacity(SIDE * SIDE);
    let mut fallback = false;
    for j in 0..SIDE {
        for i in 0..SIDE {
            let at = |t: usize, k: usize| (t as f64 + 0.5 + (k as f64 + 0.5) / FINE as f64) / 16.0;
            let (mut sum, mut open, mut hits) = ([0f32; 3], 0f32, 0u32);
            for b in 0..FINE {
                for a in 0..FINE {
                    let (x, z) = (at(i, a), at(j, b));
                    if x >= 1.0 || z >= 1.0 {
                        continue;
                    }
                    let ray = accumulate(tracer, [x, 3.0, z], down);
                    if ray.left < 1.0 {
                        for (s, v) in sum.iter_mut().zip(ray.acc) {
                            *s += v;
                        }
                        open += ray.left;
                        hits += 1;
                        fallback |= ray.fallback;
                    }
                }
            }
            let n = hits.max(1) as f32;
            acc.push(sum.map(|v| v / n));
            left.push(if hits == 0 { 1.0 } else { open / n });
        }
    }
    let level = IconLevel {
        size: SIDE,
        acc,
        left,
    };
    (level, fallback)
}

/// The icon of `model`: a one-cell scene with only that model, seen from straight above.
///
/// When nothing is seen, the icon is made again with finer rays, and if those cover fewer than
/// [`FINE_LEAST`] texels, with slanted parallel rays; either way it is marked `tilted`.
pub fn make_icon(registry: &Registry, atlas: &Atlas, tints: &TintColours, model: ModelId) -> Icon {
    let scene = Scene::single(model);
    let tracer = Tracer::new(&scene, registry, atlas, tints);
    let is_empty = |l: &IconLevel| l.left.iter().all(|&v| v == 1.0);
    let (mut level, mut fallback, top) = shoot_level(&tracer, false);
    let cover = 1.0 - level.left.iter().sum::<f32>() / level.left.len() as f32;
    let mut empty = is_empty(&level);
    let mut tilted = false;
    let mut fine = false;
    if empty {
        let (mut t, mut f) = shoot_fine(&tracer);
        fine = t.left.iter().filter(|&&v| v < 1.0).count() >= FINE_LEAST;
        if !fine {
            (t, f, _) = shoot_level(&tracer, true);
        }
        if !is_empty(&t) {
            (level, fallback, empty, tilted) = (t, f, false, true);
        }
    }
    let floor = level.left.iter().all(|&v| v == 0.0);
    let mut levels = vec![level];
    while levels.last().is_some_and(|l| l.size > 1) {
        let next = halve(levels.last().expect("one level"));
        levels.push(next);
    }
    Icon {
        levels,
        empty,
        floor,
        fallback,
        tilted,
        fine,
        top,
        cover,
    }
}

/// A tint colour that changes from column to column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vary {
    /// Grass.
    Grass,
    /// Foliage.
    Foliage,
    /// Dry foliage.
    DryFoliage,
    /// Water.
    Water,
}

impl Vary {
    /// Every varying kind.
    pub const ALL: [Vary; 4] = [Vary::Grass, Vary::Foliage, Vary::DryFoliage, Vary::Water];

    /// The varying kind of a face tint; `None` for the others.
    fn of(tint: Tint) -> Option<Vary> {
        match tint {
            Tint::Grass => Some(Vary::Grass),
            Tint::Foliage => Some(Vary::Foliage),
            Tint::DryFoliage => Some(Vary::DryFoliage),
            Tint::Water => Some(Vary::Water),
            _ => None,
        }
    }

    /// This kind's colour in a column's tint.
    fn pick(self, c: &ColumnTint) -> [u8; 3] {
        match self {
            Vary::Grass => c.grass,
            Vary::Foliage => c.foliage,
            Vary::DryFoliage => c.dry_foliage,
            Vary::Water => c.water,
        }
    }

    /// `base` with every varying colour black and only this kind white.
    fn only(self, base: &TintColours) -> TintColours {
        let mut t = black(base);
        match self {
            Vary::Grass => t.grass = [255; 3],
            Vary::Foliage => t.foliage = [255; 3],
            Vary::DryFoliage => t.dry_foliage = [255; 3],
            Vary::Water => t.water = [255; 3],
        }
        t
    }
}

/// `base` with every varying colour black.
fn black(base: &TintColours) -> TintColours {
    TintColours {
        grass: [0; 3],
        foliage: [0; 3],
        dry_foliage: [0; 3],
        water: [0; 3],
        ..*base
    }
}

/// What one varying kind adds to an icon: per level, per texel, the colour the icon gains when
/// that kind is white (the others black), in the same units as [`IconLevel::acc`].
#[derive(Debug, Clone, PartialEq)]
pub struct IconTerm {
    /// The kind.
    pub kind: Vary,
    /// Per level (as in [`Icon::levels`]), per texel.
    pub levels: Vec<Vec<[f32; 3]>>,
}

/// An icon split by tint: the plain part with the varying colours black, and one term per varying
/// kind the model uses. The colour of a texel in a column is the plain part plus each term times
/// the column's colour of that kind over 255 (the colour is linear in the tint).
#[derive(Debug, Clone, PartialEq)]
pub struct SplitIcon {
    /// The icon with every varying colour black; its flags and `left` are the model's.
    pub icon: Icon,
    /// The water coverage the icon was made with, for a model whose water depends on it.
    pub coverage: Option<f32>,
    /// One term per varying kind present.
    pub terms: Vec<IconTerm>,
}

impl SplitIcon {
    /// An icon with no varying kind.
    pub fn plain(icon: Icon) -> SplitIcon {
        SplitIcon {
            icon,
            coverage: None,
            terms: Vec::new(),
        }
    }

    /// The colour and the uncovered share of texel `t` of level index `level` in a column.
    pub fn texel(&self, level: usize, t: usize, tint: &ColumnTint) -> ([f32; 3], f32) {
        let base = &self.icon.levels[level];
        let mut acc = base.acc[t];
        for term in &self.terms {
            let c = term.kind.pick(tint);
            let d = term.levels[level][t];
            for k in 0..3 {
                acc[k] += d[k] * f32::from(c[k]) / 255.0;
            }
        }
        (acc, base.left[t])
    }
}

/// The varying kinds some face of `model` uses, and whether some part holds water.
fn varying_of(registry: &Registry, model: ModelId) -> (Vec<Vary>, bool) {
    let mut kinds: Vec<Vary> = Vec::new();
    let mut water = false;
    let mut note = |f: &ModelFace| {
        if let Some(k) = Vary::of(f.tint)
            && !kinds.contains(&k)
        {
            kinds.push(k);
        }
    };
    for part in &registry.get(model).parts {
        water |= part.material.medium == Medium::Water;
        match &part.shape {
            Shape::Box { faces, .. } | Shape::Liquid { faces, .. } => {
                faces.iter().flatten().for_each(&mut note);
            }
            Shape::Quad { face, .. } => note(face),
        }
    }
    (kinds, water)
}

/// The split icon of `model` for the water coverage in `tints`.
fn split_one(registry: &Registry, atlas: &Atlas, tints: &TintColours, model: ModelId) -> SplitIcon {
    let (kinds, water) = varying_of(registry, model);
    let icon = make_icon(registry, atlas, &black(tints), model);
    let terms = kinds
        .into_iter()
        .map(|kind| {
            let with = make_icon(registry, atlas, &kind.only(tints), model);
            let levels = with
                .levels
                .iter()
                .zip(&icon.levels)
                .map(|(w, p)| {
                    w.acc
                        .iter()
                        .zip(&p.acc)
                        .map(|(a, b)| [a[0] - b[0], a[1] - b[1], a[2] - b[2]])
                        .collect()
                })
                .collect();
            IconTerm { kind, levels }
        })
        .collect();
    SplitIcon {
        icon,
        coverage: water.then_some(tints.water_coverage),
        terms,
    }
}

/// The split icons of `model`: one, or for a model with water one per value of `coverages`
/// (the one in `tints` when `coverages` is empty). Colours other than the varying ones come from
/// `tints`.
pub fn make_split_icons(
    registry: &Registry,
    atlas: &Atlas,
    tints: &TintColours,
    model: ModelId,
    coverages: &[f32],
) -> Vec<SplitIcon> {
    let (_, water) = varying_of(registry, model);
    if !water || coverages.is_empty() {
        return vec![split_one(registry, atlas, tints, model)];
    }
    coverages
        .iter()
        .map(|&c| {
            let t = TintColours {
                water_coverage: c,
                ..*tints
            };
            split_one(registry, atlas, &t, model)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use blocks::atlas::AtlasBuilder;
    use blocks::{Face, Family, Material, Model, Opacity, cross, model_of};
    use world::BlockState;

    fn atlas() -> Atlas {
        let mut b = AtlasBuilder::new();
        let green: Vec<u8> = [10u8, 200, 30, 255].repeat(256);
        b.add("green", 16, 16, green).unwrap();
        b.build(4)
    }

    fn registry_with(model: Model) -> (Registry, ModelId) {
        let mut r = Registry::new();
        let id = r.model(&BlockState::new("test:block", vec![]), |_| {
            (Family::Cube, model)
        });
        (r, id)
    }

    #[test]
    fn an_opaque_cube_is_a_floor() {
        let cube = Model::cube(
            Face::ALL.map(|_| ModelFace::new("green")),
            Material::plain(Opacity::Opaque),
        );
        let (r, id) = registry_with(cube);
        let icon = make_icon(&r, &atlas(), &TintColours::default(), id);
        assert!(icon.floor && !icon.empty && !icon.tilted && !icon.fallback);
        assert_eq!(icon.levels.len(), 5);
        let top = &icon.levels[0];
        assert!(top.acc.iter().all(|a| *a == [10.0, 200.0, 30.0]));
        assert!(top.left.iter().all(|&l| l == 0.0));
        assert_eq!(icon.levels[4].size, 1);
        assert!((icon.top - 1.0).abs() < 1e-5 && icon.cover == 1.0);
    }

    #[test]
    fn a_cross_plant_is_empty_from_above_and_seen_tilted() {
        let plant = model_of(
            cross(16.0, &ModelFace::new("green")),
            Material::plain(Opacity::Cutout),
        );
        let (r, id) = registry_with(plant);
        let icon = make_icon(&r, &atlas(), &TintColours::default(), id);
        assert!(icon.tilted && !icon.empty && !icon.floor);
        assert!(icon.levels[0].left.iter().any(|&l| l < 1.0));
        assert_eq!((icon.top, icon.cover), (0.0, 0.0));
    }

    /// A flat quad with these corners, green on both sides.
    fn quad(corners: [[f32; 3]; 4]) -> Model {
        let face = ModelFace::new("green");
        model_of(
            [Shape::Quad { corners, face }],
            Material::plain(Opacity::Cutout),
        )
    }

    #[test]
    fn a_strand_on_the_middle_line_fills_one_row_or_column() {
        let (lo, hi, y) = (7.75, 8.25, 3.5);
        let along_x = [[0.0, y, lo], [16.0, y, lo], [16.0, y, hi], [0.0, y, hi]];
        let along_z = [[lo, y, 16.0], [lo, y, 0.0], [hi, y, 0.0], [hi, y, 16.0]];
        for (corners, row) in [(along_x, true), (along_z, false)] {
            let (r, id) = registry_with(quad(corners));
            let icon = make_icon(&r, &atlas(), &TintColours::default(), id);
            assert!(icon.tilted && icon.fine && !icon.empty && !icon.floor);
            assert_eq!((icon.top, icon.cover), (0.0, 0.0));
            let top = &icon.levels[0];
            for (t, (acc, &left)) in top.acc.iter().zip(&top.left).enumerate() {
                let line = if row { t / 16 } else { t % 16 };
                if line == 7 {
                    assert_eq!((*acc, left), ([10.0, 200.0, 30.0], 0.0), "{t}");
                } else {
                    assert_eq!(left, 1.0, "{t}");
                }
            }
        }
    }

    #[test]
    fn the_fine_picture_needs_four_texels() {
        // A strand from the west edge: it covers the first three texels, or four.
        for (end, fine) in [(3.4, false), (4.4, true)] {
            let (lo, hi, y) = (7.75, 8.25, 3.5);
            let corners = [[0.0, y, lo], [end, y, lo], [end, y, hi], [0.0, y, hi]];
            let (r, id) = registry_with(quad(corners));
            let atlas = atlas();
            let tints = TintColours::default();
            let icon = make_icon(&r, &atlas, &tints, id);
            assert_eq!(icon.fine, fine, "{end}");
            let scene = Scene::single(id);
            let tracer = Tracer::new(&scene, &r, &atlas, &tints);
            if !fine {
                assert_eq!(icon.levels[0], shoot_level(&tracer, true).0);
            }
        }
    }

    #[test]
    fn what_the_usual_rays_see_keeps_its_icon() {
        // Half the cell, with an edge inside a texel of the fine try.
        let corners = [
            [0.0, 8.0, 0.0],
            [9.0, 8.0, 0.0],
            [9.0, 8.0, 16.0],
            [0.0, 8.0, 16.0],
        ];
        let (r, id) = registry_with(quad(corners));
        let atlas = atlas();
        let tints = TintColours::default();
        let icon = make_icon(&r, &atlas, &tints, id);
        let scene = Scene::single(id);
        let (usual, _, _) = shoot_level(&Tracer::new(&scene, &r, &atlas, &tints), false);
        assert!(!icon.tilted);
        assert_eq!(icon.levels[0], usual);
    }

    #[test]
    fn a_quad_flat_on_a_wall_is_still_seen_tilted() {
        let z = 15.75;
        let corners = [
            [0.0, 16.0, z],
            [16.0, 16.0, z],
            [16.0, 0.0, z],
            [0.0, 0.0, z],
        ];
        let (r, id) = registry_with(quad(corners));
        let atlas = atlas();
        let tints = TintColours::default();
        let icon = make_icon(&r, &atlas, &tints, id);
        let scene = Scene::single(id);
        let tracer = Tracer::new(&scene, &r, &atlas, &tints);
        assert!(shoot_fine(&tracer).0.left.iter().all(|&l| l == 1.0));
        let (slanted, _, _) = shoot_level(&tracer, true);
        assert!(icon.tilted && !icon.empty);
        assert_eq!(icon.levels[0], slanted);
    }

    #[test]
    fn halving_takes_the_mean_of_two_by_two() {
        let level = IconLevel {
            size: 2,
            acc: vec![[4.0, 0.0, 0.0], [8.0, 0.0, 0.0], [0.0; 3], [4.0, 4.0, 0.0]],
            left: vec![0.0, 1.0, 1.0, 0.0],
        };
        let half = halve(&level);
        assert_eq!(half.size, 1);
        assert_eq!(half.acc, vec![[4.0, 1.0, 0.0]]);
        assert_eq!(half.left, vec![0.5]);
    }

    fn grass_cube() -> Model {
        let mut face = ModelFace::new("green");
        face.tint = Tint::Grass;
        Model::cube(
            Face::ALL.map(|_| face.clone()),
            Material::plain(Opacity::Opaque),
        )
    }

    #[test]
    fn a_split_icon_with_the_plains_colours_is_the_plains_icon() {
        let (r, id) = registry_with(grass_cube());
        let plains = TintColours::default();
        let whole = make_icon(&r, &atlas(), &plains, id);
        let split = make_split_icons(&r, &atlas(), &plains, id, &[])
            .pop()
            .unwrap();
        assert_eq!(split.terms.len(), 1);
        let tint = ColumnTint::of(&plains);
        for (li, level) in whole.levels.iter().enumerate() {
            for t in 0..level.acc.len() {
                let (acc, left) = split.texel(li, t, &tint);
                assert_eq!(left, level.left[t]);
                for (k, (a, b)) in acc.iter().zip(level.acc[t]).enumerate() {
                    assert!((a - b).abs() <= 1.0, "{li} {t} {k}");
                }
            }
        }
    }

    #[test]
    fn a_split_icon_with_black_tints_is_its_plain_part() {
        let (r, id) = registry_with(grass_cube());
        let split = make_split_icons(&r, &atlas(), &TintColours::default(), id, &[])
            .pop()
            .unwrap();
        let mut tint = ColumnTint::of(&TintColours::default());
        tint.grass = [0; 3];
        for (li, level) in split.icon.levels.iter().enumerate() {
            for t in 0..level.acc.len() {
                assert_eq!(split.texel(li, t, &tint), (level.acc[t], level.left[t]));
            }
        }
    }
}
