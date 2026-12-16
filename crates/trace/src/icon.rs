//! Top-down icons: a 16 x 16 picture of one block model seen from straight above, made by the
//! tracer itself, with mips.

use blocks::ModelId;
use blocks::Registry;
use blocks::atlas::Atlas;
use blocks::surface::TintColours;
use scene::Scene;

use crate::Tracer;
use crate::render::{Accum, SKY, accumulate, add, sky_rounded};

/// Texels along one side of level 0.
const SIDE: usize = 16;

/// The direction of the second try for a model nothing of which is seen from straight above.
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
    /// True when the icon was made with the tilted rays because straight down saw nothing.
    pub tilted: bool,
    /// The highest point, in cell units above the cell's floor, that a straight-down ray hits
    /// with coverage above 0 (0 when nothing is hit). A tilted icon keeps the straight-down
    /// value, 0.
    pub top: f32,
    /// The mean coverage of level 0 (1 minus the mean of `left`); 0 for a tilted icon.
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

/// The icon of `model`: a one-cell scene with only that model, seen from straight above.
///
/// When nothing is seen, the icon is made again with slanted parallel rays and marked `tilted`.
pub fn make_icon(registry: &Registry, atlas: &Atlas, tints: &TintColours, model: ModelId) -> Icon {
    let scene = Scene::single(model);
    let tracer = Tracer::new(&scene, registry, atlas, tints);
    let is_empty = |l: &IconLevel| l.left.iter().all(|&v| v == 1.0);
    let (mut level, mut fallback, top) = shoot_level(&tracer, false);
    let cover = 1.0 - level.left.iter().sum::<f32>() / level.left.len() as f32;
    let mut empty = is_empty(&level);
    let mut tilted = false;
    if empty {
        let (t, f, _) = shoot_level(&tracer, true);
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
        top,
        cover,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blocks::atlas::AtlasBuilder;
    use blocks::{Face, Family, Material, Model, ModelFace, Opacity, cross, model_of};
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
}
