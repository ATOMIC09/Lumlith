//! The tint of each column of a region, blended from the biomes around it.

use std::collections::{BTreeMap, HashMap};

use blocks::surface::{ColumnTint, TINT_MARGIN, TintColours, blend_columns};
use rayon::prelude::*;
use world::RegionPos;

use crate::REGION_BLOCKS;
use crate::scan::{MapModels, NO_BIOME};

/// Rows blended by one task.
const BAND: usize = 32;

/// How far the biomes of the neighbouring regions reach into a region's tints, in blocks.
pub const TINT_HALO: usize = TINT_MARGIN;

/// The blended tint of every column of `region`, x fastest.
///
/// `biomes` holds the biome ids of the regions in and around it (a region it lacks has none);
/// `known` remembers the colours of the ids met, across regions.
pub fn region_tints(
    models: &dyn MapModels,
    region: RegionPos,
    biomes: &BTreeMap<RegionPos, Vec<u16>>,
    known: &mut HashMap<u16, Option<TintColours>>,
) -> Vec<ColumnTint> {
    let side = REGION_BLOCKS as i32;
    let m = TINT_MARGIN as i32;
    let stride = REGION_BLOCKS + 2 * TINT_MARGIN;
    let (ox, oz) = (region.x * side, region.z * side);
    let mut grid: Vec<Option<TintColours>> = Vec::with_capacity(stride * stride);
    for z in oz - m..oz + side + m {
        for x in ox - m..ox + side + m {
            let at = RegionPos {
                x: x.div_euclid(side),
                z: z.div_euclid(side),
            };
            let id = biomes.get(&at).map(|b| {
                b[z.rem_euclid(side) as usize * REGION_BLOCKS + x.rem_euclid(side) as usize]
            });
            grid.push(match id {
                Some(id) if id != NO_BIOME => {
                    *known.entry(id).or_insert_with(|| models.biome_colours(id))
                }
                _ => None,
            });
        }
    }
    let default = models.default_colours();
    // Bands of rows: a band needs its rows and two more on each side of the grid.
    let bands: Vec<Vec<ColumnTint>> = (0..REGION_BLOCKS / BAND)
        .into_par_iter()
        .map(|b| {
            let z0 = b * BAND;
            let rows = &grid[z0 * stride..(z0 + BAND + 2 * TINT_MARGIN) * stride];
            blend_columns(ox, oz + z0 as i32, REGION_BLOCKS, BAND, rows, &default).columns
        })
        .collect();
    bands.into_iter().flatten().collect()
}

/// Columns along one side of the biome ids [`region_biome_ids`] returns: a region and
/// [`TINT_HALO`] columns on each side.
pub const TINT_SIDE: usize = REGION_BLOCKS + 2 * TINT_MARGIN;

/// The biome id of every column of `region` and the [`TINT_HALO`] columns around it, x fastest,
/// as `region_tints` reads them: [`NO_BIOME`] for a column in a region `biomes` lacks.
pub fn region_biome_ids(region: RegionPos, biomes: &BTreeMap<RegionPos, Vec<u16>>) -> Vec<u16> {
    let side = REGION_BLOCKS as i32;
    let m = TINT_MARGIN as i32;
    let (ox, oz) = (region.x * side, region.z * side);
    // The columns of one row in the west, middle and east region.
    let parts = [
        (REGION_BLOCKS - TINT_MARGIN, TINT_MARGIN),
        (0, REGION_BLOCKS),
        (0, TINT_MARGIN),
    ];
    let mut out = Vec::with_capacity(TINT_SIDE * TINT_SIDE);
    for z in oz - m..oz + side + m {
        let lz = z.rem_euclid(side) as usize;
        for (dx, &(from, len)) in (-1..=1).zip(&parts) {
            let at = RegionPos {
                x: ox.div_euclid(side) + dx,
                z: z.div_euclid(side),
            };
            match biomes.get(&at) {
                Some(b) => out.extend_from_slice(&b[lz * REGION_BLOCKS + from..][..len]),
                None => out.resize(out.len() + len, NO_BIOME),
            }
        }
    }
    out
}
