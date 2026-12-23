//! Height cues for the flat map: column heights, slope shading and sun shadows.

use std::collections::BTreeMap;
use std::sync::Arc;

use rayon::prelude::*;
use world::RegionPos;

use crate::scan::{Layer, PaletteEntry, RegionColumns};
use crate::table::{Class, Look};
use crate::{REGION_BLOCKS, REGION_COLUMNS};

/// The height of a column that has none (no chunk, or no layer that stops the eye).
pub const NO_HEIGHT: f32 = -1.0e9;

/// Columns of neighbours kept around a region: the longest shadow (32 blocks) and one more.
pub const HALO: usize = 33;

/// The longest shadow, in blocks.
const SHADOW_BLOCKS: f32 = 32.0;
/// The horizontal step along the sun ray, in blocks.
const SHADOW_STEP: f32 = 0.5;
/// What a shadow multiplies the light by.
pub const SHADOW: f32 = 0.55;

/// The constants of the shadow test that depend only on the sun, made once in f64 and cast to f32
/// where [`HeightGrid::factor`] does its own arithmetic in f32. Another drawer (the GPU) takes
/// them from here, so that it decides every shadow step as the CPU does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowRay {
    /// The horizontal unit vector towards the sun: x (east).
    pub ux: f32,
    /// The horizontal unit vector towards the sun: z (south).
    pub uz: f32,
    /// The height the ray gains per block of horizontal distance.
    pub rise: f32,
    /// False when the sun is straight above (no horizontal direction): nothing is shadowed.
    pub active: bool,
}

/// The shadow-test constants of `sun`.
pub fn shadow_ray(sun: [f64; 3]) -> ShadowRay {
    let sxz = (sun[0] * sun[0] + sun[2] * sun[2]).sqrt();
    if sxz < 1e-9 {
        return ShadowRay {
            ux: 0.0,
            uz: 0.0,
            rise: 0.0,
            active: false,
        };
    }
    ShadowRay {
        ux: (sun[0] / sxz) as f32,
        uz: (sun[2] / sxz) as f32,
        rise: (sun[1] / sxz) as f32,
        active: true,
    }
}

/// How the map is shaded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadeOptions {
    /// The unit vector towards the sun (x east, y up, z south).
    pub sun: [f64; 3],
    /// How much water is darkened by its depth: 0 not at all, 1 fully.
    pub water_depth: f32,
}

/// True when `h` is a real height.
pub fn has_height(h: f32) -> bool {
    h > NO_HEIGHT / 2.0
}

/// The height of the column (x, z) of a region: y plus the icon's `top` of the first layer that
/// covers at least half (a tilted layer never counts); else of the floor; else none.
pub fn column_height(region: &RegionColumns, looks: &[Arc<Look>], x: usize, z: usize) -> f32 {
    if region.is_missing(x, z) {
        return NO_HEIGHT;
    }
    layers_height(region.column(x, z), &region.palette, looks)
}

/// [`column_height`] of the layers of a column of a chunk the world has.
pub(crate) fn layers_height(col: &[Layer], palette: &[PaletteEntry], looks: &[Arc<Look>]) -> f32 {
    for l in col {
        let look = &looks[l.palette as usize];
        if !look.tilted && look.cover >= 0.5 {
            return l.y as f32 + look.top;
        }
    }
    for l in col {
        if palette[l.palette as usize].class == Class::Floor {
            return l.y as f32 + looks[l.palette as usize].top;
        }
    }
    NO_HEIGHT
}

/// The heights of all columns of a region, x fastest.
pub fn region_heights(region: &RegionColumns, looks: &[Arc<Look>]) -> Vec<f32> {
    let mut out = vec![NO_HEIGHT; REGION_COLUMNS];
    out.par_chunks_mut(REGION_BLOCKS)
        .enumerate()
        .for_each(|(z, row)| {
            for (x, h) in row.iter_mut().enumerate() {
                *h = column_height(region, looks, x, z);
            }
        });
    out
}

/// Column heights over a rectangle of the world; outside it, and where it was not filled, a
/// column has no height.
pub struct HeightGrid {
    x0: i32,
    z0: i32,
    w: usize,
    h: usize,
    data: Vec<f32>,
    max: f32,
}

impl HeightGrid {
    /// A grid of `w * h` columns whose north-west column is (`x0`, `z0`), all without height.
    pub fn new(x0: i32, z0: i32, w: usize, h: usize) -> HeightGrid {
        HeightGrid {
            x0,
            z0,
            w,
            h,
            data: vec![NO_HEIGHT; w * h],
            max: NO_HEIGHT,
        }
    }

    /// The grid of a region and the [`HALO`] columns around it, from the heights of the regions
    /// (see [`region_heights`]) that are known.
    pub fn around(region: RegionPos, heights: &BTreeMap<RegionPos, Vec<f32>>) -> HeightGrid {
        let side = REGION_BLOCKS as i32;
        let halo = HALO as i32;
        let n = REGION_BLOCKS + 2 * HALO;
        let mut grid = HeightGrid::new(region.x * side - halo, region.z * side - halo, n, n);
        // The 3 x 3 neighbourhood, row by row.
        let near: Vec<Option<&Vec<f32>>> = (-1..=1)
            .flat_map(|dz| (-1..=1).map(move |dx| (dx, dz)))
            .map(|(dx, dz)| {
                heights.get(&RegionPos {
                    x: region.x + dx,
                    z: region.z + dz,
                })
            })
            .collect();
        // The columns of one row in the west, middle and east region: where they start in the
        // region and how many they are.
        let parts = [(REGION_BLOCKS - HALO, HALO), (0, REGION_BLOCKS), (0, HALO)];
        let mut max = NO_HEIGHT;
        for (zz, row) in grid.data.chunks_mut(n).enumerate() {
            let z = grid.z0 + zz as i32;
            let (rz, lz) = (z.div_euclid(side) - region.z, z.rem_euclid(side) as usize);
            let mut at = 0;
            for (rx, &(from, len)) in parts.iter().enumerate() {
                if let Some(h) = near[(rz + 1) as usize * 3 + rx] {
                    let values = &h[lz * REGION_BLOCKS + from..][..len];
                    row[at..at + len].copy_from_slice(values);
                    max = values.iter().fold(max, |m, &v| m.max(v));
                }
                at += len;
            }
        }
        grid.max = max;
        grid
    }

    /// The heights of the grid, row by row from the north-west column, x fastest.
    pub fn values(&self) -> &[f32] {
        &self.data
    }

    /// The largest height in the grid ([`NO_HEIGHT`] when it has none).
    pub fn max_height(&self) -> f32 {
        self.max
    }

    /// Sets the height of the column (x, z); ignored outside the grid.
    pub fn set(&mut self, x: i32, z: i32, height: f32) {
        let (gx, gz) = (x - self.x0, z - self.z0);
        if gx >= 0 && gz >= 0 && (gx as usize) < self.w && (gz as usize) < self.h {
            self.data[gz as usize * self.w + gx as usize] = height;
            self.max = self.max.max(height);
        }
    }

    /// The height of the column (x, z).
    pub fn get(&self, x: i32, z: i32) -> f32 {
        let (gx, gz) = (x - self.x0, z - self.z0);
        if gx < 0 || gz < 0 || gx as usize >= self.w || gz as usize >= self.h {
            return NO_HEIGHT;
        }
        self.data[gz as usize * self.w + gx as usize]
    }

    /// The light factor at the world point (`px`, `pz`): the slope of its column against the
    /// sun, times the shadow factor when something between it and the sun is higher.
    /// A column without height is not shaded (1).
    pub fn factor(&self, sun: [f64; 3], px: f64, pz: f64) -> f32 {
        let (x, z) = (px.floor() as i32, pz.floor() as i32);
        let h = self.get(x, z);
        if !has_height(h) {
            return 1.0;
        }
        let slope = self.slope(sun, x, z, h);
        if self.shadowed(sun, px, pz, h) {
            slope * SHADOW
        } else {
            slope
        }
    }

    /// The factor from the tilt of the column against its west and north neighbours.
    fn slope(&self, sun: [f64; 3], x: i32, z: i32, h: f32) -> f32 {
        slope_factor(
            sun,
            height_step(h, self.get(x - 1, z)),
            height_step(h, self.get(x, z - 1)),
        )
    }

    /// True when a column towards the sun is higher than the ray from the point at the height
    /// of its column.
    fn shadowed(&self, sun: [f64; 3], px: f64, pz: f64, h: f32) -> bool {
        let ShadowRay {
            ux,
            uz,
            rise,
            active,
        } = shadow_ray(sun);
        if !active {
            return false;
        }
        let (px, pz) = (px as f32, pz as f32);
        let start = h + 0.01;
        let steps = (SHADOW_BLOCKS / SHADOW_STEP) as usize;
        for k in 1..=steps {
            let d = k as f32 * SHADOW_STEP;
            let ray = start + rise * d;
            if ray > self.max {
                return false;
            }
            let c = self.get((px + ux * d).floor() as i32, (pz + uz * d).floor() as i32);
            if c > ray {
                return true;
            }
        }
        false
    }
}

/// The step from a neighbour `other` up to a column of height `h` as the slope sees it: a step of
/// more than a block is a cliff, not a slope, and counts as 0.
pub fn height_step(h: f32, other: f32) -> f32 {
    let d = h - other;
    if d.abs() > 1.0 { 0.0 } else { d }
}

/// The slope factor of a column whose steps up from its west and north neighbours are `dx` and
/// `dz` (see [`height_step`]), against `sun`: 1 on flat ground, clamped to 0.75 to 1.25. It
/// depends on the two steps only, so another drawer can tabulate it for the steps it meets.
pub fn slope_factor(sun: [f64; 3], dx: f32, dz: f32) -> f32 {
    let (dx, dz) = (f64::from(dx), f64::from(dz));
    let len = (dx * dx + 1.0 + dz * dz).sqrt();
    let dot = (-dx * sun[0] + sun[1] - dz * sun[2]) / len;
    (1.0 + 0.6 * (dot / sun[1] - 1.0)).clamp(0.75, 1.25) as f32
}

/// The share of light a water layer of depth `d` (1 to 8) keeps: the colour factor.
pub fn water_colour_factor(d: u32) -> f32 {
    1.0 - 0.45 * (d.clamp(1, 8) - 1) as f32 / 7.0
}

/// A water texel (`acc` weighted by its coverage, `left` what it does not cover) seen through
/// `d` blocks of water: more opaque and darker. Depth 1 changes nothing.
pub fn water_texel(acc: [f32; 3], left: f32, d: u32) -> ([f32; 3], f32) {
    let a = 1.0 - left;
    if a <= 0.0 || d <= 1 {
        return (acc, left);
    }
    let d = d.clamp(1, 8);
    let new_a = 1.0 - left.powi(d as i32);
    let k = water_colour_factor(d) * new_a / a;
    (acc.map(|c| c * k), 1.0 - new_a)
}
