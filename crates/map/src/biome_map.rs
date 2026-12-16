//! The biome map: every column in one flat colour per numeric biome id.

use std::collections::BTreeMap;

use crate::scan::{NO_BIOME, RegionColumns};
use crate::{REGION_BLOCKS, REGION_COLUMNS};

/// The colour of a biome id: a hue from a hash of the id; black for [`NO_BIOME`].
pub fn biome_colour(id: u16) -> [u8; 3] {
    if id == NO_BIOME {
        return [0, 0, 0];
    }
    let h = u32::from(id).wrapping_mul(2_654_435_761) >> 8;
    let hue = f32::from((h % 360) as u16);
    // Three lightness steps keep ids whose hues fall close apart.
    let value = [0.95, 0.75, 0.55][(h / 360 % 3) as usize];
    let (s, v) = (0.7f32, value);
    let (c, sector) = (v * s, hue / 60.0);
    let x = c * (1.0 - (sector % 2.0 - 1.0).abs());
    let (r, g, b) = match sector as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r, g, b].map(|t| ((t + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// The most common id of `ids`, the lowest of equals; `None` for no ids.
fn most_common(ids: impl Iterator<Item = u16>) -> Option<u16> {
    let mut seen: Vec<(u16, u32)> = Vec::new();
    for id in ids {
        match seen.iter_mut().find(|e| e.0 == id) {
            Some(e) => e.1 += 1,
            None => seen.push((id, 1)),
        }
    }
    seen.into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
        .map(|e| e.0)
}

/// The image of an area in biome colours, filled region by region.
pub struct BiomeCanvas {
    area: [i32; 4],
    n: usize,
    width: usize,
    height: usize,
    rgb: Vec<u8>,
    /// Pixels that lie in several regions: id counts so far, by pixel index.
    split: BTreeMap<usize, BTreeMap<u16, u32>>,
    /// Columns of the area with a chunk, per id.
    counts: BTreeMap<u16, u64>,
}

impl BiomeCanvas {
    /// A black canvas for the block area `[x0, z0, x1, z1]` (max exclusive), `n` blocks per pixel.
    pub fn new(area: [i32; 4], n: usize) -> BiomeCanvas {
        let w = (area[2] - area[0]).max(0) as usize;
        let h = (area[3] - area[1]).max(0) as usize;
        let (width, height) = (w.div_ceil(n), h.div_ceil(n));
        BiomeCanvas {
            area,
            n,
            width,
            height,
            rgb: vec![0; width * height * 3],
            split: BTreeMap::new(),
            counts: BTreeMap::new(),
        }
    }

    /// Image width and height in pixels.
    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// Draws the part of a region that lies in the area and counts its columns.
    pub fn paint(&mut self, region: &RegionColumns) {
        let [ax0, az0, ax1, az1] = self.area;
        let side = REGION_BLOCKS as i32;
        let (ox, oz) = (region.region.x * side, region.region.z * side);
        let (x_from, x_to) = (ax0.max(ox), ax1.min(ox + side));
        let (z_from, z_to) = (az0.max(oz), az1.min(oz + side));
        if x_from >= x_to || z_from >= z_to {
            return;
        }
        let id_of = |x: i32, z: i32| -> Option<u16> {
            let (lx, lz) = ((x - ox) as usize, (z - oz) as usize);
            (!region.is_missing(lx, lz)).then(|| region.biomes[lz * REGION_BLOCKS + lx])
        };
        for z in z_from..z_to {
            for x in x_from..x_to {
                if let Some(id) = id_of(x, z) {
                    *self.counts.entry(id).or_default() += 1;
                }
            }
        }
        let n = self.n as i32;
        let (px_from, px_to) = ((x_from - ax0) / n, (x_to - 1 - ax0) / n);
        let (pz_from, pz_to) = ((z_from - az0) / n, (z_to - 1 - az0) / n);
        for pz in pz_from..=pz_to {
            for px in px_from..=px_to {
                // The blocks of the pixel, cut to the area.
                let (bx0, bx1) = (ax0 + px * n, (ax0 + (px + 1) * n).min(ax1));
                let (bz0, bz1) = (az0 + pz * n, (az0 + (pz + 1) * n).min(az1));
                let at = pz as usize * self.width + px as usize;
                let inside = bx0 >= ox && bx1 <= ox + side && bz0 >= oz && bz1 <= oz + side;
                let ids = (bz0.max(z_from)..bz1.min(z_to))
                    .flat_map(|z| (bx0.max(x_from)..bx1.min(x_to)).map(move |x| (x, z)))
                    .filter_map(|(x, z)| id_of(x, z));
                if inside {
                    if let Some(id) = most_common(ids) {
                        self.rgb[at * 3..at * 3 + 3].copy_from_slice(&biome_colour(id));
                    }
                } else {
                    let hist = self.split.entry(at).or_default();
                    for id in ids {
                        *hist.entry(id).or_default() += 1;
                    }
                }
            }
        }
    }

    /// The image bytes, `width * height * 3`, and the columns per id, most columns first.
    pub fn finish(mut self) -> (Vec<u8>, Vec<(u16, u64)>) {
        for (at, hist) in std::mem::take(&mut self.split) {
            let best = hist
                .into_iter()
                .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)));
            if let Some((id, _)) = best {
                self.rgb[at * 3..at * 3 + 3].copy_from_slice(&biome_colour(id));
            }
        }
        let mut counts: Vec<(u16, u64)> = self.counts.into_iter().collect();
        counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        (self.rgb, counts)
    }
}

const _: () = assert!(REGION_COLUMNS == REGION_BLOCKS * REGION_BLOCKS);
