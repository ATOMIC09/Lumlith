//! The Nether's fog colour by biome: a coarse grid of the box, read smoothly around the camera.

use bedrock::BedrockWorld;
use bedrock::biomes::read_chunk_biomes;
use bedrock::fogs::fog_colours;
use bedrock::packs::PackStack;
use rayon::prelude::*;
use scene::{RenderBox, Watch};
use trace::{PathSettings, Place, to_linear, to_srgb};
use world::{ChunkPos, WorldError};

use crate::{Lens, SceneFile};

/// The Nether's biomes: the id, the identifier of the fog settings and the colour without them.
const BIOMES: [(i32, &str, [u8; 3]); 5] = [
    (8, "minecraft:fog_hell", [0x33, 0x08, 0x08]),
    (178, "minecraft:fog_soulsand_valley", [0x1B, 0x47, 0x45]),
    (179, "minecraft:fog_crimson_forest", [0x33, 0x03, 0x03]),
    (180, "minecraft:fog_warped_forest", [0x1A, 0x05, 0x1A]),
    (181, "minecraft:fog_basalt_deltas", [0x68, 0x5F, 0x70]),
];

/// The side of a cell of the grid in blocks.
const CELL: usize = 4;

/// The height the biome of a cell is taken at.
const BIOME_Y: i32 = 64;

/// How far from the camera (level, in blocks) a cell still counts; its weight falls to 0 there.
const REACH: f64 = 16.0;

/// One fog colour (linear light) per 4 x 4 columns of a box; `None` without a known biome.
#[derive(Debug, Clone)]
pub(crate) struct FogGrid {
    /// The box's least x and z, and the one past its greatest.
    min: [i32; 2],
    max: [i32; 2],
    width: usize,
    cells: Vec<Option<[f32; 3]>>,
}

impl FogGrid {
    /// Reads the grid of `bbox`; `None` when `watch` cancelled it.
    pub(crate) fn load(
        world: &BedrockWorld,
        stack: &PackStack,
        bbox: &RenderBox,
        watch: &dyn Watch,
    ) -> Result<Option<FogGrid>, WorldError> {
        let identifiers = BIOMES.map(|b| b.1);
        let read = fog_colours(stack, &identifiers);
        let colours: Vec<(i32, [f32; 3])> = BIOMES
            .iter()
            .zip(read)
            .map(|(&(id, _, fallback), c)| (id, c.unwrap_or(fallback).map(to_linear)))
            .collect();
        let [width, _, depth] = bbox.size();
        let (columns, rows) = (width.div_ceil(CELL), depth.div_ceil(CELL));
        // The column a cell takes its biome from: its middle, or the box's last.
        let column =
            |a: usize, i: usize| (bbox.min[a] + (i * CELL + CELL / 2) as i32).min(bbox.max[a] - 1);
        let mut chunks: Vec<ChunkPos> = (0..rows)
            .flat_map(|j| (0..columns).map(move |i| (i, j)))
            .map(|(i, j)| ChunkPos {
                x: column(0, i) >> 4,
                z: column(2, j) >> 4,
            })
            .collect();
        chunks.sort_by_key(|c| (c.z, c.x));
        chunks.dedup();
        let biomes: Result<Vec<_>, WorldError> = chunks
            .par_iter()
            .map(|&pos| {
                if watch.cancelled() {
                    return Ok(None);
                }
                read_chunk_biomes(world, bbox.dim, pos)
            })
            .collect();
        let biomes = biomes?;
        if watch.cancelled() {
            return Ok(None);
        }
        let colour_at = |x: i32, z: i32| {
            let at = chunks.binary_search_by_key(&(z >> 4, x >> 4), |c| (c.z, c.x));
            let chunk = biomes[at.ok()?].as_ref()?;
            let id = chunk.id_at((x & 15) as usize, BIOME_Y, (z & 15) as usize)?;
            colours.iter().find(|c| c.0 == id).map(|c| c.1)
        };
        let cells = (0..rows)
            .flat_map(|j| (0..columns).map(move |i| (i, j)))
            .map(|(i, j)| colour_at(column(0, i), column(2, j)))
            .collect();
        Ok(Some(FogGrid {
            min: [bbox.min[0], bbox.min[2]],
            max: [bbox.max[0], bbox.max[2]],
            width: columns,
            cells,
        }))
    }

    /// The mean colour of the cells around (x, z), which is held inside the box; `None` when none
    /// of them has one.
    fn around(&self, x: f64, z: f64) -> Option<[f32; 3]> {
        let at: [f64; 2] = std::array::from_fn(|a| {
            [x, z][a].clamp(f64::from(self.min[a]), f64::from(self.max[a]))
        });
        let rows = self.cells.len() / self.width;
        let near = |a: usize, count: usize| {
            let from = (at[a] - f64::from(self.min[a]) - REACH) / CELL as f64;
            let to = (at[a] - f64::from(self.min[a]) + REACH) / CELL as f64;
            (from.floor().max(0.0) as usize)..(to.ceil().max(0.0) as usize).min(count)
        };
        let middle = |a: usize, i: usize| f64::from(self.min[a]) + ((i * CELL) + CELL / 2) as f64;
        let (mut sum, mut weights) = ([0.0; 3], 0.0);
        for j in near(1, rows) {
            for i in near(0, self.width) {
                let Some(colour) = self.cells[j * self.width + i] else {
                    continue;
                };
                let (dx, dz) = (middle(0, i) - at[0], middle(1, j) - at[1]);
                let w = (1.0 - (dx * dx + dz * dz) / (REACH * REACH))
                    .max(0.0)
                    .powi(2);
                for (s, c) in sum.iter_mut().zip(colour) {
                    *s += w * f64::from(c);
                }
                weights += w;
            }
        }
        (weights > 0.0).then(|| sum.map(|s| (s / weights) as f32))
    }
}

/// The path settings of `scene`, in the Nether with the fog colour of `grid` around its camera. A
/// view with parallel rays, whose eye says nothing about a place, keeps the plain fog.
pub(crate) fn path_settings(scene: &SceneFile, grid: Option<&FogGrid>) -> PathSettings {
    let mut path = scene.path_settings();
    let perspective = matches!(scene.camera.lens, Lens::Perspective { .. });
    let [x, _, z] = scene.camera.eye;
    if let Some(colour) = grid.filter(|_| perspective).and_then(|g| g.around(x, z)) {
        path.place = Place::Nether {
            fog: colour.map(to_srgb),
        };
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fog_glides_across_a_border() {
        let colour = |i: usize| Some(BIOMES[i].2.map(to_linear));
        let (hell, valley) = (colour(0), colour(1));
        // Hell west of x = 0, a soul sand valley east of it.
        let grid = FogGrid {
            min: [-64, -64],
            max: [64, 64],
            width: 32,
            cells: (0..32 * 32)
                .map(|k| if k % 32 < 16 { hell } else { valley })
                .collect(),
        };
        let close = |a: [f32; 3], b: Option<[f32; 3]>| {
            a.iter().zip(b.unwrap()).all(|(a, b)| (a - b).abs() < 1e-6)
        };
        assert!(close(grid.around(-40.0, 0.0).unwrap(), hell));
        assert!(close(grid.around(40.0, 0.0).unwrap(), valley));
        // A camera outside the box sees what one at its side does.
        assert_eq!(grid.around(500.0, 0.0), grid.around(64.0, 0.0));
        let mut last = grid.around(-40.0, 1.3).unwrap();
        for step in -39..=40 {
            let next = grid.around(f64::from(step), 1.3).unwrap();
            for (a, b) in last.iter().zip(next) {
                assert!((a - b).abs() <= 2.0 / 255.0, "step at {step}: {a} {b}");
            }
            last = next;
        }
        // No known biome anywhere near: no colour.
        let empty = FogGrid {
            cells: vec![None; 32 * 32],
            ..grid
        };
        assert_eq!(empty.around(0.0, 0.0), None);
    }
}
