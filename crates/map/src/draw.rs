//! Drawing the columns as a flat colour image.

use rayon::prelude::*;
use trace::SKY;
use world::WorldError;

use crate::scan::{MapModels, PaletteEntry, RegionColumns, ScanStats, resolve};
use crate::table::{ClassTable, pack};
use crate::{REGION_BLOCKS, REGION_COLUMNS};

/// What one palette entry adds to a column: the colour (sRGB byte units, weighted by its
/// coverage) and the share it leaves uncovered.
pub type Top = ([f32; 3], f32);

/// The colour of each entry of `palette`. Entries the table does not know yet (a region read
/// from the cache) are resolved through `models` the way the scan does, and their icons made.
pub fn palette_tops(
    classes: &mut ClassTable,
    models: &mut dyn MapModels,
    palette: &[PaletteEntry],
    stats: &mut ScanStats,
) -> Result<Vec<Top>, WorldError> {
    let mut keys = Vec::with_capacity(palette.len());
    for e in palette {
        let l0 = classes.intern(e.layer0.clone(), models.rules())?;
        let l1 = match &e.layer1 {
            Some(s) => classes.intern(s.clone(), models.rules())?,
            None => 0,
        };
        keys.push(pack(l0, l1, e.ctx.layer0, e.ctx.layer1));
    }
    let mut wanted: Vec<u128> = keys
        .iter()
        .copied()
        .filter(|k| !classes.entries.contains_key(k))
        .collect();
    if !wanted.is_empty() {
        wanted.sort_unstable();
        wanted.dedup();
        resolve(&wanted, models, classes, stats);
    }
    Ok(keys
        .iter()
        .map(|k| classes.tops[&classes.entries[k].model])
        .collect())
}

/// The colour of the column (x, z) of a region: its layers composited top to bottom, then over
/// the sky, rounded as the albedo render rounds. A column without a chunk is black.
pub fn column_colour(region: &RegionColumns, tops: &[Top], x: usize, z: usize) -> [u8; 3] {
    if region.is_missing(x, z) {
        return [0, 0, 0];
    }
    let mut acc = [0f32; 3];
    let mut left = 1f32;
    for l in region.column(x, z) {
        let (c, l_left) = tops[l.palette as usize];
        for (a, v) in acc.iter_mut().zip(c) {
            *a += left * v;
        }
        left *= l_left;
    }
    for (a, s) in acc.iter_mut().zip(SKY) {
        *a += left * f32::from(s);
    }
    acc.map(|c| c.round().clamp(0.0, 255.0) as u8)
}

/// The colours of all columns of a region, x fastest.
pub fn region_colours(region: &RegionColumns, tops: &[Top]) -> Vec<[u8; 3]> {
    let mut out = vec![[0u8; 3]; REGION_COLUMNS];
    out.par_chunks_mut(REGION_BLOCKS)
        .enumerate()
        .for_each(|(z, row)| {
            for (x, px) in row.iter_mut().enumerate() {
                *px = column_colour(region, tops, x, z);
            }
        });
    out
}

fn to_linear(c: u8) -> f32 {
    let v = f32::from(c) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(v: f32) -> u8 {
    let s = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

/// The image of an area, filled region by region.
pub struct Canvas {
    area: [i32; 4],
    n: usize,
    width: usize,
    height: usize,
    /// Final bytes when `n` is 1, black until painted.
    rgb: Vec<u8>,
    /// Sums in linear light and counts of the columns that have a chunk, when `n` is above 1.
    sums: Vec<[f32; 3]>,
    counts: Vec<u16>,
}

impl Canvas {
    /// A black canvas for the block area `[x0, z0, x1, z1]` (max exclusive), `n` blocks per pixel.
    pub fn new(area: [i32; 4], n: usize) -> Canvas {
        let w = (area[2] - area[0]).max(0) as usize;
        let h = (area[3] - area[1]).max(0) as usize;
        let (width, height) = (w.div_ceil(n), h.div_ceil(n));
        let pixels = width * height;
        Canvas {
            area,
            n,
            width,
            height,
            rgb: if n == 1 {
                vec![0; pixels * 3]
            } else {
                Vec::new()
            },
            sums: if n > 1 {
                vec![[0.0; 3]; pixels]
            } else {
                Vec::new()
            },
            counts: if n > 1 { vec![0; pixels] } else { Vec::new() },
        }
    }

    /// Image width and height in pixels.
    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// Draws the part of a region that lies in the area. Painting the regions in the same order
    /// always gives the same bytes.
    pub fn paint(&mut self, region: &RegionColumns, tops: &[Top]) {
        let colours = region_colours(region, tops);
        let [ax0, az0, ax1, az1] = self.area;
        let (ox, oz) = (
            region.region.x * REGION_BLOCKS as i32,
            region.region.z * REGION_BLOCKS as i32,
        );
        let side = REGION_BLOCKS as i32;
        let (x_from, x_to) = (ax0.max(ox), ax1.min(ox + side));
        let (z_from, z_to) = (az0.max(oz), az1.min(oz + side));
        for z in z_from..z_to {
            for x in x_from..x_to {
                let (lx, lz) = ((x - ox) as usize, (z - oz) as usize);
                let px = (x - ax0) as usize / self.n;
                let pz = (z - az0) as usize / self.n;
                let p = pz * self.width + px;
                if self.n == 1 {
                    self.rgb[p * 3..p * 3 + 3].copy_from_slice(&colours[lz * REGION_BLOCKS + lx]);
                } else if !region.is_missing(lx, lz) {
                    let c = colours[lz * REGION_BLOCKS + lx];
                    for (s, v) in self.sums[p].iter_mut().zip(c) {
                        *s += to_linear(v);
                    }
                    self.counts[p] += 1;
                }
            }
        }
    }

    /// The image bytes, `width * height * 3`; a pixel with no chunk under it is black.
    pub fn finish(self) -> Vec<u8> {
        if self.n == 1 {
            return self.rgb;
        }
        let mut out = Vec::with_capacity(self.sums.len() * 3);
        for (s, &c) in self.sums.iter().zip(&self.counts) {
            if c == 0 {
                out.extend_from_slice(&[0, 0, 0]);
            } else {
                out.extend(s.iter().map(|v| from_linear(v / f32::from(c))));
            }
        }
        out
    }
}
