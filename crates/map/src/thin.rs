//! One column per pixel for a map zoomed out: of each square of `n` x `n` columns the one near
//! its middle, put together as regions of columns `n` times as wide as the world's.
//!
//! All lengths shrink alike: heights are divided by `n`, so slopes and shadows keep their angles.
//! The y of the layers stays, for the depth of water.

use std::collections::BTreeMap;
use std::sync::Arc;

use world::RegionPos;

use crate::cuts::{Cut, CutRuns};
use crate::scan::{Layer, NO_BIOME, RegionColumns, ScanStats};
use crate::shade::{HALO, HeightGrid, NO_HEIGHT, has_height, layers_height};
use crate::table::Look;
use crate::tint_grid::{TINT_HALO, TINT_SIDE};
use crate::{REGION_BLOCKS, REGION_COLUMNS};

/// What a store holds for thinned columns.
#[derive(Default)]
pub(crate) struct Thin {
    /// Blocks per pixel; 0 or 1 for none.
    pub(crate) step: usize,
    /// Thinned runs of regions whose whole runs are over the limit.
    pub(crate) runs: BTreeMap<RegionPos, CutRuns>,
    /// The columns of the regions at the height of the store.
    pub(crate) cut: BTreeMap<RegionPos, ThinCut>,
}

/// The thinned columns of one region at one height.
pub(crate) struct ThinCut {
    cut: Cut,
    looks: Vec<Arc<Look>>,
    /// Per column: the first layer, and one past the last column.
    starts: Vec<u32>,
    /// Per column: the height divided by the step.
    heights: Vec<f32>,
}

impl ThinCut {
    pub(crate) fn new(cut: Cut, looks: Vec<Arc<Look>>, n: usize) -> ThinCut {
        let mut starts = Vec::with_capacity(cut.counts.len() + 1);
        let mut at = 0;
        starts.push(at);
        for &c in &cut.counts {
            at += u32::from(c);
            starts.push(at);
        }
        let heights = (0..cut.counts.len())
            .map(|i| {
                if cut.missing[i] {
                    return NO_HEIGHT;
                }
                let layers = &cut.layers[starts[i] as usize..starts[i + 1] as usize];
                let h = layers_height(layers, &cut.palette, &looks);
                if has_height(h) { h / n as f32 } else { h }
            })
            .collect();
        ThinCut {
            cut,
            looks,
            starts,
            heights,
        }
    }
}

/// The columns of one tile at more than one block per pixel, one per pixel: drawn as a region at
/// one block per pixel whose position is the tile's.
pub struct ThinRegion {
    /// The columns, one per pixel.
    pub columns: RegionColumns,
    /// The look of each palette entry.
    pub looks: Vec<Arc<Look>>,
    /// With shading: the heights of the columns and those around them.
    pub grid: Option<HeightGrid>,
    /// With tints: the biome ids of the columns and those around them, as
    /// [`crate::region_biome_ids`] gives them.
    pub biome_ids: Vec<u16>,
    /// The regions of the tile whose columns are in it.
    pub parts: Vec<RegionPos>,
}

/// Calls `column` for the columns `-margin..512 + margin` in both directions of the tile (x, z),
/// row by row, with the region that holds each and its index there; `None` for a region `held`
/// has not.
fn each<'a>(
    (tx, tz): (i32, i32),
    n: usize,
    margin: usize,
    held: &'a BTreeMap<RegionPos, ThinCut>,
    mut column: impl FnMut(usize, usize, Option<(&'a ThinCut, usize)>),
) {
    // Columns along a side of a region.
    let side = (REGION_BLOCKS / n) as i32;
    let m = margin as i32;
    let across = REGION_BLOCKS as i32 + 2 * m;
    let (ox, oz) = (tx * REGION_BLOCKS as i32 - m, tz * REGION_BLOCKS as i32 - m);
    for gz in 0..across {
        let z = oz + gz;
        let mut gx = 0;
        while gx < across {
            let x = ox + gx;
            let region = RegionPos {
                x: x.div_euclid(side),
                z: z.div_euclid(side),
            };
            let found = held.get(&region);
            let row = z.rem_euclid(side) * side;
            let from = x.rem_euclid(side);
            let count = (side - from).min(across - gx);
            for k in 0..count {
                let at = found.map(|f| (f, (row + from + k) as usize));
                column((gx + k) as usize, gz as usize, at);
            }
            gx += count;
        }
    }
}

/// The regions that give a column to the tile or to its margin of shadows.
pub(crate) fn regions_around((tx, tz): (i32, i32), n: usize) -> impl Iterator<Item = RegionPos> {
    let side = (REGION_BLOCKS / n) as i32;
    let across = move |t: i32| {
        let at = t * REGION_BLOCKS as i32;
        (at - HALO as i32).div_euclid(side)
            ..=(at + (REGION_BLOCKS + HALO) as i32 - 1).div_euclid(side)
    };
    across(tz).flat_map(move |z| across(tx).map(move |x| RegionPos { x, z }))
}

/// Puts the columns of the tile (x, z) together from those of the regions `held` has.
pub(crate) fn join(
    tile: (i32, i32),
    n: usize,
    held: &BTreeMap<RegionPos, ThinCut>,
    shaded: bool,
    tinted: bool,
) -> ThinRegion {
    let mut palette = Vec::new();
    let mut looks = Vec::new();
    // The regions met and where their palette entries start in the joined one.
    let mut bases: Vec<(*const ThinCut, u32)> = Vec::new();
    let mut counts = Vec::with_capacity(REGION_COLUMNS);
    let mut missing = Vec::with_capacity(REGION_COLUMNS);
    let mut biomes = Vec::with_capacity(REGION_COLUMNS);
    let mut layers: Vec<Layer> = Vec::new();
    let mut last = (std::ptr::null(), 0);
    each(tile, n, 0, held, |_, _, at| {
        let Some((from, i)) = at else {
            counts.push(0);
            missing.push(true);
            biomes.push(NO_BIOME);
            return;
        };
        let key = std::ptr::from_ref(from);
        if key != last.0 {
            let base = match bases.iter().find(|b| b.0 == key) {
                Some(&(_, base)) => base,
                None => {
                    let base = palette.len() as u32;
                    palette.extend_from_slice(&from.cut.palette);
                    looks.extend_from_slice(&from.looks);
                    bases.push((key, base));
                    base
                }
            };
            last = (key, base);
        }
        counts.push(from.cut.counts[i]);
        missing.push(from.cut.missing[i]);
        biomes.push(from.cut.biomes[i]);
        let own = &from.cut.layers[from.starts[i] as usize..from.starts[i + 1] as usize];
        layers.extend(own.iter().map(|l| Layer {
            palette: last.1 + l.palette,
            y: l.y,
        }));
    });
    let region = RegionPos {
        x: tile.0,
        z: tile.1,
    };
    let columns = RegionColumns::from_parts(
        region,
        palette,
        counts,
        missing,
        layers,
        biomes,
        ScanStats::default(),
    )
    .expect("the parts fit");

    let grid = shaded.then(|| {
        let side = REGION_BLOCKS + 2 * HALO;
        let x0 = tile.0 * REGION_BLOCKS as i32 - HALO as i32;
        let z0 = tile.1 * REGION_BLOCKS as i32 - HALO as i32;
        let mut grid = HeightGrid::new(x0, z0, side, side);
        each(tile, n, HALO, held, |x, z, at| {
            if let Some((from, i)) = at {
                grid.set(x0 + x as i32, z0 + z as i32, from.heights[i]);
            }
        });
        grid
    });
    let mut biome_ids = Vec::new();
    if tinted {
        biome_ids.reserve_exact(TINT_SIDE * TINT_SIDE);
        each(tile, n, TINT_HALO, held, |_, _, at| {
            biome_ids.push(at.map_or(NO_BIOME, |(from, i)| from.cut.biomes[i]));
        });
    }
    let tiles = n as i32;
    let parts = (tile.1 * tiles..(tile.1 + 1) * tiles)
        .flat_map(|z| (tile.0 * tiles..(tile.0 + 1) * tiles).map(move |x| RegionPos { x, z }))
        .filter(|r| held.contains_key(r))
        .collect();
    ThinRegion {
        columns,
        looks,
        grid,
        biome_ids,
        parts,
    }
}
