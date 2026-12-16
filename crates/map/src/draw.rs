//! Drawing the columns as a flat colour image.

use std::sync::Arc;

use rayon::prelude::*;
use trace::SKY;
use world::WorldError;

use crate::scan::{MapModels, PaletteEntry, RegionColumns, ScanStats, resolve};
use crate::table::{ClassTable, Look, pack};
use crate::{REGION_BLOCKS, REGION_COLUMNS};

/// What one palette entry adds to a column: the colour (sRGB byte units, weighted by its
/// coverage) and the share it leaves uncovered.
pub type Top = ([f32; 3], f32);

/// The cell keys of `palette`, resolved (with their icons) when the table does not know them.
fn resolve_palette(
    classes: &mut ClassTable,
    models: &mut dyn MapModels,
    palette: &[PaletteEntry],
    stats: &mut ScanStats,
) -> Result<Vec<u128>, WorldError> {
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
    Ok(keys)
}

/// The colour of each entry of `palette`. Entries the table does not know yet (a region read
/// from the cache) are resolved through `models` the way the scan does, and their icons made.
pub fn palette_tops(
    classes: &mut ClassTable,
    models: &mut dyn MapModels,
    palette: &[PaletteEntry],
    stats: &mut ScanStats,
) -> Result<Vec<Top>, WorldError> {
    let keys = resolve_palette(classes, models, palette, stats)?;
    Ok(keys
        .iter()
        .map(|k| classes.tops[&classes.entries[k].model])
        .collect())
}

/// The look (all icon levels) of each entry of `palette`, resolved as [`palette_tops`] does.
pub fn palette_looks(
    classes: &mut ClassTable,
    models: &mut dyn MapModels,
    palette: &[PaletteEntry],
    stats: &mut ScanStats,
) -> Result<Vec<Arc<Look>>, WorldError> {
    let keys = resolve_palette(classes, models, palette, stats)?;
    Ok(keys
        .iter()
        .map(|k| classes.looks[&classes.entries[k].model].clone())
        .collect())
}

/// The columns of the block `area` that have a layer whose icon has a fallback face, and those
/// that have a tilted layer.
pub fn flag_columns(region: &RegionColumns, looks: &[Arc<Look>], area: [i32; 4]) -> (u64, u64) {
    let side = REGION_BLOCKS as i32;
    let (ox, oz) = (region.region.x * side, region.region.z * side);
    let (mut fallback, mut tilted) = (0, 0);
    for z in area[1].max(oz)..area[3].min(oz + side) {
        for x in area[0].max(ox)..area[2].min(ox + side) {
            let col = region.column((x - ox) as usize, (z - oz) as usize);
            fallback += u64::from(col.iter().any(|l| looks[l.palette as usize].fallback));
            tilted += u64::from(col.iter().any(|l| looks[l.palette as usize].tilted));
        }
    }
    (fallback, tilted)
}

/// The `p * p` texels of the column (x, z), row by row from the north-west corner: the layers'
/// level-`p` texels composited top down, then over the sky. A column without a chunk is black.
/// `out` has `p * p` places; `p` is 1, 2, 4, 8 or 16.
pub fn column_texels(
    region: &RegionColumns,
    looks: &[Arc<Look>],
    x: usize,
    z: usize,
    p: usize,
    out: &mut [[u8; 3]],
) {
    if region.is_missing(x, z) {
        out[..p * p].fill([0, 0, 0]);
        return;
    }
    let layers: Vec<&crate::table::Look> = region
        .column(x, z)
        .iter()
        .map(|l| &*looks[l.palette as usize])
        .collect();
    for (t, px) in out[..p * p].iter_mut().enumerate() {
        let mut acc = [0f32; 3];
        let mut left = 1f32;
        for look in &layers {
            let level = look.level(p).expect("an icon has the level");
            for (a, v) in acc.iter_mut().zip(level.acc[t]) {
                *a += left * v;
            }
            left *= level.left[t];
        }
        for (a, s) in acc.iter_mut().zip(SKY) {
            *a += left * f32::from(s);
        }
        *px = acc.map(|c| c.round().clamp(0.0, 255.0) as u8);
    }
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
    /// Pixels per block along a side when drawing textures (`n` is 1 then).
    ppb: usize,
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
            ppb: 1,
        }
    }

    /// A black canvas for the block area, `p` pixels per block along a side (above 1).
    pub fn textured(area: [i32; 4], p: usize) -> Canvas {
        let w = (area[2] - area[0]).max(0) as usize * p;
        let h = (area[3] - area[1]).max(0) as usize * p;
        Canvas {
            area,
            n: 1,
            width: w,
            height: h,
            rgb: vec![0; w * h * 3],
            sums: Vec::new(),
            counts: Vec::new(),
            ppb: p,
        }
    }

    /// Draws the part of a region that lies in the area from the icon levels of size `ppb`.
    pub fn paint_textured(&mut self, region: &RegionColumns, looks: &[Arc<Look>]) {
        let p = self.ppb;
        let [ax0, az0, ax1, az1] = self.area;
        let side = REGION_BLOCKS as i32;
        let (ox, oz) = (region.region.x * side, region.region.z * side);
        let (x_from, x_to) = (ax0.max(ox), ax1.min(ox + side));
        let (z_from, z_to) = (az0.max(oz), az1.min(oz + side));
        if x_from >= x_to || z_from >= z_to {
            return;
        }
        let width = self.width;
        // One chunk of rows is the `p` pixel rows of one block row.
        self.rgb
            .par_chunks_mut(width * p * 3)
            .enumerate()
            .for_each(|(row, chunk)| {
                let z = az0 + row as i32;
                if z < z_from || z >= z_to {
                    return;
                }
                let mut texels = [[0u8; 3]; 256];
                for x in x_from..x_to {
                    column_texels(
                        region,
                        looks,
                        (x - ox) as usize,
                        (z - oz) as usize,
                        p,
                        &mut texels,
                    );
                    let px0 = (x - ax0) as usize * p;
                    for j in 0..p {
                        for i in 0..p {
                            let at = (j * width + px0 + i) * 3;
                            chunk[at..at + 3].copy_from_slice(&texels[j * p + i]);
                        }
                    }
                }
            });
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
