//! The tint colours of each block column of a render box, from the world's own biomes.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use bedrock::BedrockWorld;
use bedrock::biome_names::biome_name;
use bedrock::biomes::{ChunkBiomes, read_chunk_biomes};
use bedrock::packs::PackStack;
use bedrock::scene_cells::BedrockCells;
use bedrock::tints::BiomeTints;
use blocks::Registry;
use blocks::surface::{ColumnTints, TINT_MARGIN, TintColours, blend_columns};
use scene::{BRICK, Brick, RenderBox, Scene, Unwatched, Watch, drop_aside};
use world::ChunkPos;

/// The progress of the column tints runs from 0 to this; the first half is the scene of the
/// widened box, the second its columns (the two take about as long).
const UNITS: u64 = 1000;

/// Rows of columns blended between two cancel checks.
const BLEND_ROWS: usize = 32;

/// The watch of that scene: its build fills the first half.
struct FirstHalf<'a>(&'a dyn Watch);

impl Watch for FirstHalf<'_> {
    fn progress(&self, done: u64, total: u64) {
        self.0.progress(done * (UNITS / 2) / total.max(1), UNITS);
    }

    fn cancelled(&self) -> bool {
        self.0.cancelled()
    }
}

/// The tints of the columns of `bbox` and how many distinct biome ids they hold.
///
/// The biome of a column is the id at its highest non-air cell within the box's y range, also for
/// the margin outside the box (read from a scene of the widened box). A column with no cell, no
/// biome record or an unnamed id has no biome and takes the blend's rule for that.
pub fn column_tints(
    world: &BedrockWorld,
    bbox: &RenderBox,
    stack: &PackStack,
    biome_tints: &BiomeTints,
    default: &TintColours,
) -> Result<(ColumnTints, usize), String> {
    let tints = column_tints_watched(world, bbox, stack, biome_tints, default, &Unwatched)?;
    Ok(tints.expect("nothing cancels unwatched column tints"))
}

/// [`column_tints`] that reports its progress to `watch`; `None` when the watch cancelled it.
pub(crate) fn column_tints_watched(
    world: &BedrockWorld,
    bbox: &RenderBox,
    stack: &PackStack,
    biome_tints: &BiomeTints,
    default: &TintColours,
    watch: &dyn Watch,
) -> Result<Option<(ColumnTints, usize)>, String> {
    let m = TINT_MARGIN as i32;
    let wide = RenderBox::new(
        bbox.dim,
        [bbox.min[0] - m, bbox.min[1], bbox.min[2] - m],
        [bbox.max[0] + m, bbox.max[1], bbox.max[2] + m],
    )
    .map_err(|e| e.to_string())?;
    // A registry of its own: the render's registry (and so its atlas) stays as it is.
    let mut registry = Registry::new();
    let mut cells = BedrockCells::new(stack, &mut registry);
    let built = scene::build_watched(world, wide, &mut cells, &FirstHalf(watch));
    let Some((scene, _)) = built.map_err(|e| e.to_string())? else {
        return Ok(None);
    };

    let [width, _, depth] = bbox.size();
    let stride = width + 2 * TINT_MARGIN;
    let mut chunks: HashMap<(i32, i32), Option<ChunkBiomes>> = HashMap::new();
    let mut colours: HashMap<i32, Option<TintColours>> = HashMap::new();
    let mut seen = HashSet::new();
    let mut grid = Vec::with_capacity(stride * (depth + 2 * TINT_MARGIN));
    let rows = (depth + 2 * TINT_MARGIN) as u64;
    for (row, z) in (wide.min[2]..wide.max[2]).enumerate() {
        if watch.cancelled() {
            drop_aside((scene, grid));
            return Ok(None);
        }
        for x in wide.min[0]..wide.max[0] {
            let id = match top_cell(&scene, x, z) {
                None => None,
                Some(y) => {
                    let key = (x.div_euclid(16), z.div_euclid(16));
                    if let Entry::Vacant(slot) = chunks.entry(key) {
                        let pos = ChunkPos { x: key.0, z: key.1 };
                        let read =
                            read_chunk_biomes(world, bbox.dim, pos).map_err(|e| e.to_string())?;
                        slot.insert(read);
                    }
                    chunks[&key].as_ref().and_then(|c| {
                        c.id_at(x.rem_euclid(16) as usize, y, z.rem_euclid(16) as usize)
                    })
                }
            };
            let inside =
                (bbox.min[0]..bbox.max[0]).contains(&x) && (bbox.min[2]..bbox.max[2]).contains(&z);
            if let (Some(id), true) = (id, inside) {
                seen.insert(id);
            }
            grid.push(id.and_then(|id| {
                *colours.entry(id).or_insert_with(|| {
                    biome_name(id).and_then(|name| biome_tints.colours(name).ok())
                })
            }));
        }
        watch.progress(UNITS / 2 + (row as u64 + 1) * (UNITS / 2) / rows, UNITS);
    }
    // Blended in strips of rows, so that a cancel does not wait for a large box.
    let mut tints = ColumnTints {
        origin_x: bbox.min[0],
        origin_z: bbox.min[2],
        width,
        depth,
        columns: Vec::with_capacity(width * depth),
    };
    for z in (0..depth).step_by(BLEND_ROWS) {
        if watch.cancelled() {
            drop_aside((scene, grid));
            return Ok(None);
        }
        let rows = BLEND_ROWS.min(depth - z);
        let part = &grid[z * stride..(z + rows + 2 * TINT_MARGIN) * stride];
        let origin_z = bbox.min[2] + z as i32;
        let strip = blend_columns(bbox.min[0], origin_z, width, rows, part, default);
        tints.columns.extend(strip.columns);
    }
    // The large scene must not be freed here after a cancel.
    if watch.cancelled() {
        drop_aside((scene, grid));
        return Ok(None);
    }
    Ok(Some((tints, seen.len())))
}

/// The y of the highest non-air cell of the column (x, z) in the scene.
fn top_cell(scene: &Scene, x: i32, z: i32) -> Option<i32> {
    let bbox = scene.bbox();
    let rel = |v: i32, a: usize| (i64::from(v) - i64::from(bbox.min[a])) as usize;
    let (rx, rz) = (rel(x, 0), rel(z, 2));
    let grid_y = scene.grid()[1];
    for by in (0..grid_y).rev() {
        if scene.brick(rx / BRICK, by, rz / BRICK) == Brick::Empty {
            continue;
        }
        for ry in (by * BRICK..(by + 1) * BRICK).rev() {
            let y = bbox.min[1] + ry as i32;
            if y < bbox.max[1] && scene.cell(x, y, z) != 0 {
                return Some(y);
            }
        }
    }
    None
}
