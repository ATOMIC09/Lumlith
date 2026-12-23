//! Drawing the columns as a flat colour image.

use std::sync::Arc;

use blocks::surface::ColumnTint;
use rayon::prelude::*;
use trace::SKY;
use world::WorldError;

use crate::scan::{Layer, MapModels, PaletteEntry, RegionColumns, ScanStats, resolve};
use crate::shade::{HeightGrid, ShadeOptions, water_texel};
use crate::table::{ClassTable, Look, pack};
use crate::{REGION_BLOCKS, REGION_COLUMNS};

/// What a column with no layers, or no chunk, is drawn as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Empty {
    /// A column with a chunk but no layers shows the sky colour; a missing chunk is black.
    Sky,
    /// Black (0, 0, 0).
    #[default]
    Black,
    /// Dark grey (64, 64, 64).
    Grey,
    /// Black with alpha 0 in the PNG.
    Transparent,
}

impl Empty {
    /// The RGB bytes of an empty pixel.
    pub fn colour(self) -> [u8; 3] {
        match self {
            Empty::Grey => [64; 3],
            _ => [0; 3],
        }
    }
}

/// True when the column (x, z) has no chunk or no layers.
pub fn column_is_empty(region: &RegionColumns, x: usize, z: usize) -> bool {
    region.is_missing(x, z) || region.column(x, z).is_empty()
}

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

/// Fills the texels of the column (x, z) inside a region.
type ColumnTexels<'a> = dyn Fn(usize, usize, &mut [[u8; 3]]) + Sync + 'a;

/// The `p * p` texels of the column (x, z), row by row from the north-west corner: the layers'
/// level-`p` texels composited top down, then over the sky. A column without a chunk is black.
/// `out` has `p * p` places; `p` is 1, 2, 4, 8 or 16. With `tints` (one per column of the
/// region, x fastest) the icons take the column's tint.
pub fn column_texels(
    region: &RegionColumns,
    looks: &[Arc<Look>],
    (x, z, p): (usize, usize, usize),
    tints: Option<&[ColumnTint]>,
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
    let tint = tints.map(|t| &t[z * REGION_BLOCKS + x]);
    for (t, px) in out[..p * p].iter_mut().enumerate() {
        let mut acc = [0f32; 3];
        let mut left = 1f32;
        for look in &layers {
            let (c, l_left) = look.texel(p, t, tint);
            for (a, v) in acc.iter_mut().zip(c) {
                *a += left * v;
            }
            left *= l_left;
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

/// The layers of a column composited at texel `t` of level `p`, over the sky, not rounded. A water
/// layer is darker and more opaque the deeper it is (the y distance to the next layer, at most 8),
/// by the strength `water_depth` from 0 (not at all) to 1.
fn composite_texel(
    layers: &[Layer],
    looks: &[Arc<Look>],
    p: usize,
    t: usize,
    water_depth: f32,
    tint: Option<&ColumnTint>,
) -> [f32; 3] {
    let mut acc = [0f32; 3];
    let mut left = 1f32;
    for (i, l) in layers.iter().enumerate() {
        let look = &looks[l.palette as usize];
        let (mut c, mut l_left) = look.texel(p, t, tint);
        if water_depth > 0.0 && look.water {
            let d = layers.get(i + 1).map_or(8, |n| (l.y - n.y).clamp(1, 8));
            let (deep, deep_left) = water_texel(c, l_left, d as u32);
            if water_depth < 1.0 {
                for (v, deep) in c.iter_mut().zip(deep) {
                    *v += (deep - *v) * water_depth;
                }
                l_left += (deep_left - l_left) * water_depth;
            } else {
                (c, l_left) = (deep, deep_left);
            }
        }
        for (a, v) in acc.iter_mut().zip(c) {
            *a += left * v;
        }
        left *= l_left;
    }
    for (a, s) in acc.iter_mut().zip(SKY) {
        *a += left * f32::from(s);
    }
    acc
}

/// `colour` rounded to bytes and, when `factor` is not 1, multiplied by it in linear light.
fn lit(colour: [f32; 3], factor: f32) -> [u8; 3] {
    let bytes = colour.map(|c| c.round().clamp(0.0, 255.0) as u8);
    if factor == 1.0 {
        return bytes;
    }
    bytes.map(|b| from_linear(to_linear(b) * factor))
}

/// Like [`column_texels`], shaded: the water layers by depth (if asked) and every texel by the
/// light factor at the texel's centre.
pub fn column_texels_shaded(
    region: &RegionColumns,
    looks: &[Arc<Look>],
    (x, z, p): (usize, usize, usize),
    tints: Option<&[ColumnTint]>,
    (grid, shade): (&HeightGrid, &ShadeOptions),
    out: &mut [[u8; 3]],
) {
    if region.is_missing(x, z) {
        out[..p * p].fill([0, 0, 0]);
        return;
    }
    let layers = region.column(x, z);
    let side = REGION_BLOCKS as i32;
    let (wx, wz) = (
        region.region.x * side + x as i32,
        region.region.z * side + z as i32,
    );
    let tint = tints.map(|t| &t[z * REGION_BLOCKS + x]);
    for (t, px) in out[..p * p].iter_mut().enumerate() {
        let c = composite_texel(layers, looks, p, t, shade.water_depth, tint);
        let (i, j) = ((t % p) as f64, (t / p) as f64);
        let step = p as f64;
        let f = grid.factor(
            shade.sun,
            f64::from(wx) + (i + 0.5) / step,
            f64::from(wz) + (j + 0.5) / step,
        );
        *px = lit(c, f);
    }
}

/// The shaded colours of all columns of a region, x fastest, each sampled at its centre.
pub fn region_shaded_colours(
    region: &RegionColumns,
    looks: &[Arc<Look>],
    tints: Option<&[ColumnTint]>,
    grid: &HeightGrid,
    shade: &ShadeOptions,
) -> Vec<[u8; 3]> {
    let mut out = vec![[0u8; 3]; REGION_COLUMNS];
    out.par_chunks_mut(REGION_BLOCKS)
        .enumerate()
        .for_each(|(z, row)| {
            for (x, px) in row.iter_mut().enumerate() {
                column_texels_shaded(
                    region,
                    looks,
                    (x, z, 1),
                    tints,
                    (grid, shade),
                    std::slice::from_mut(px),
                );
            }
        });
    out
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

/// The colours of all columns of a region with each column's own tint, x fastest.
pub fn region_tinted_colours(
    region: &RegionColumns,
    looks: &[Arc<Look>],
    tints: &[ColumnTint],
) -> Vec<[u8; 3]> {
    let mut out = vec![[0u8; 3]; REGION_COLUMNS];
    out.par_chunks_mut(REGION_BLOCKS)
        .enumerate()
        .for_each(|(z, row)| {
            for (x, px) in row.iter_mut().enumerate() {
                column_texels(
                    region,
                    looks,
                    (x, z, 1),
                    Some(tints),
                    std::slice::from_mut(px),
                );
            }
        });
    out
}

/// The linear-light value of the sRGB byte `c`.
pub fn to_linear(c: u8) -> f32 {
    let v = f32::from(c) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// The sRGB byte of the linear-light value `v`.
pub fn from_linear(v: f32) -> u8 {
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
    /// What empty columns are drawn as.
    empty: Empty,
    /// With `n` 1: whether the pixel got a non-empty column (to give empty pixels alpha 0).
    filled: Vec<bool>,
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
            empty: Empty::Sky,
            filled: if n == 1 {
                vec![false; pixels]
            } else {
                Vec::new()
            },
        }
    }

    /// Sets what empty columns are drawn as; call it before painting.
    pub fn with_empty(mut self, empty: Empty) -> Canvas {
        self.empty = empty;
        if !self.rgb.is_empty() {
            let c = empty.colour();
            for px in self.rgb.as_chunks_mut::<3>().0 {
                *px = c;
            }
        }
        self
    }

    /// Whether `region`'s column (lx, lz) is left out of the drawing: with `Sky` only a missing
    /// chunk is, otherwise every empty column.
    fn skips(&self, region: &RegionColumns, lx: usize, lz: usize) -> bool {
        if self.empty == Empty::Sky {
            region.is_missing(lx, lz)
        } else {
            column_is_empty(region, lx, lz)
        }
    }
    /// A black canvas for the block area, `p` pixels per block along a side (above 1). Above 16
    /// each texel of the 16-pixel picture fills a square of pixels.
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
            empty: Empty::Sky,
            filled: vec![false; w * h],
        }
    }

    /// Texels of a block along a side: block textures have no more than 16.
    fn texels(&self) -> usize {
        self.ppb.min(16)
    }

    /// Draws the part of a region that lies in the area from the icon levels of its texel size.
    pub fn paint_textured(
        &mut self,
        region: &RegionColumns,
        looks: &[Arc<Look>],
        tints: Option<&[ColumnTint]>,
    ) {
        let t = self.texels();
        self.paint_texels(region, &|x, z, out| {
            column_texels(region, looks, (x, z, t), tints, out)
        });
    }

    /// Like [`Canvas::paint_textured`], shaded.
    pub fn paint_textured_shaded(
        &mut self,
        region: &RegionColumns,
        looks: &[Arc<Look>],
        tints: Option<&[ColumnTint]>,
        (grid, shade): (&HeightGrid, &ShadeOptions),
    ) {
        let t = self.texels();
        self.paint_texels(region, &|x, z, out| {
            column_texels_shaded(region, looks, (x, z, t), tints, (grid, shade), out);
        });
    }

    /// Draws the part of a region in the area; `texels` fills the `t * t` texels of the column
    /// (x, z) inside the region, `t` being [`Canvas::texels`].
    fn paint_texels(&mut self, region: &RegionColumns, texels_of: &ColumnTexels<'_>) {
        let (p, t) = (self.ppb, self.texels());
        // Pixels along a side of the square each texel fills.
        let each = p / t;
        let [ax0, az0, ax1, az1] = self.area;
        let side = REGION_BLOCKS as i32;
        let (ox, oz) = (region.region.x * side, region.region.z * side);
        let (x_from, x_to) = (ax0.max(ox), ax1.min(ox + side));
        let (z_from, z_to) = (az0.max(oz), az1.min(oz + side));
        if x_from >= x_to || z_from >= z_to {
            return;
        }
        let width = self.width;
        let mode = self.empty;
        // One chunk of rows is the `p` pixel rows of one block row.
        self.rgb
            .par_chunks_mut(width * p * 3)
            .zip(self.filled.par_chunks_mut(width * p))
            .enumerate()
            .for_each(|(row, (chunk, filled))| {
                let z = az0 + row as i32;
                if z < z_from || z >= z_to {
                    return;
                }
                let mut texels = [[0u8; 3]; 256];
                for x in x_from..x_to {
                    let (lx, lz) = ((x - ox) as usize, (z - oz) as usize);
                    let empty = if mode == Empty::Sky {
                        false
                    } else {
                        column_is_empty(region, lx, lz)
                    };
                    if empty {
                        texels[..t * t].fill(mode.colour());
                    } else {
                        texels_of(lx, lz, &mut texels);
                    }
                    let px0 = (x - ax0) as usize * p;
                    for j in 0..p {
                        for i in 0..p {
                            let at = (j * width + px0 + i) * 3;
                            let texel = &texels[j / each * t + i / each];
                            chunk[at..at + 3].copy_from_slice(texel);
                            filled[j * width + px0 + i] = !empty && !region.is_missing(lx, lz);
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
        self.paint_colours(region, &colours);
    }

    /// Like [`Canvas::paint`], with each column's own tint.
    pub fn paint_tinted(
        &mut self,
        region: &RegionColumns,
        looks: &[Arc<Look>],
        tints: &[ColumnTint],
    ) {
        let colours = region_tinted_colours(region, looks, tints);
        self.paint_colours(region, &colours);
    }

    /// Like [`Canvas::paint`], shaded; the image has one column per pixel or more.
    pub fn paint_shaded(
        &mut self,
        region: &RegionColumns,
        looks: &[Arc<Look>],
        tints: Option<&[ColumnTint]>,
        (grid, shade): (&HeightGrid, &ShadeOptions),
    ) {
        let colours = region_shaded_colours(region, looks, tints, grid, shade);
        self.paint_colours(region, &colours);
    }

    /// Draws the part of a region that lies in the area from its column colours.
    fn paint_colours(&mut self, region: &RegionColumns, colours: &[[u8; 3]]) {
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
                    let empty = self.empty != Empty::Sky && column_is_empty(region, lx, lz);
                    let c = if empty {
                        self.empty.colour()
                    } else {
                        colours[lz * REGION_BLOCKS + lx]
                    };
                    self.rgb[p * 3..p * 3 + 3].copy_from_slice(&c);
                    self.filled[p] = !empty && !region.is_missing(lx, lz);
                } else if !self.skips(region, lx, lz) {
                    let c = colours[lz * REGION_BLOCKS + lx];
                    for (s, v) in self.sums[p].iter_mut().zip(c) {
                        *s += to_linear(v);
                    }
                    self.counts[p] += 1;
                }
            }
        }
    }

    /// The image bytes, `width * height * 3`; a pixel with no column under it is empty.
    pub fn finish(self) -> Vec<u8> {
        self.finish_alpha().0
    }

    /// The image bytes and, with [`Empty::Transparent`], one alpha byte per pixel (0 where the
    /// pixel is empty, else 255); the alpha is empty for the other modes.
    pub fn finish_alpha(self) -> (Vec<u8>, Vec<u8>) {
        let transparent = self.empty == Empty::Transparent;
        if self.n == 1 {
            let alpha = if transparent {
                self.filled
                    .iter()
                    .map(|&f| if f { 255 } else { 0 })
                    .collect()
            } else {
                Vec::new()
            };
            return (self.rgb, alpha);
        }
        let mut out = Vec::with_capacity(self.sums.len() * 3);
        let mut alpha = Vec::new();
        for (s, &c) in self.sums.iter().zip(&self.counts) {
            if c == 0 {
                out.extend_from_slice(&self.empty.colour());
            } else {
                out.extend(s.iter().map(|v| from_linear(v / f32::from(c))));
            }
            if transparent {
                alpha.push(if c == 0 { 0 } else { 255 });
            }
        }
        (out, alpha)
    }
}
