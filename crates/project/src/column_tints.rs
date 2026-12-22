//! The tint colours of each block column of a render box, from the world's own biomes.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

use bedrock::BedrockWorld;
use bedrock::biome_names::biome_name;
use bedrock::biomes::read_chunk_biomes;
use bedrock::tints::BiomeTints;
use blocks::surface::{ColumnTints, TINT_MARGIN, TintColours, blend_columns};
use rayon::prelude::*;
use scene::{BRICK, Brick, RenderBox, Scene, Unwatched, Watch};
use world::{Chunk, ChunkPos, WorldError, WorldSource};

/// Rows of columns blended between two cancel checks.
const BLEND_ROWS: usize = 32;

/// The tints of the columns of the scene's box and how many distinct biome ids they hold.
///
/// The biome of a column is the id at its highest non-air cell within the box's y range, also for
/// the margin outside the box (read from the world). A column with no cell, no biome record or an
/// unnamed id has no biome and takes the blend's rule for that. `scene` must be built from
/// `world`.
pub fn column_tints(
    world: &BedrockWorld,
    scene: &Scene,
    biome_tints: &BiomeTints,
    default: &TintColours,
) -> Result<(ColumnTints, usize), String> {
    let tints = column_tints_watched(world, scene, biome_tints, default, &Unwatched)?;
    Ok(tints.expect("nothing cancels unwatched column tints"))
}

/// The columns of one chunk that lie in the widened box: the index of each in the grid of biome
/// ids, its id, and whether it lies inside the box itself.
type ChunkIds = Vec<(usize, i32, bool)>;

/// [`column_tints`] that reports its progress to `watch`; `None` when the watch cancelled it.
pub(crate) fn column_tints_watched(
    world: &BedrockWorld,
    scene: &Scene,
    biome_tints: &BiomeTints,
    default: &TintColours,
    watch: &dyn Watch,
) -> Result<Option<(ColumnTints, usize)>, String> {
    let bbox = *scene.bbox();
    let m = TINT_MARGIN as i32;
    let wide = RenderBox::new(
        bbox.dim,
        [bbox.min[0] - m, bbox.min[1], bbox.min[2] - m],
        [bbox.max[0] + m, bbox.max[1], bbox.max[2] + m],
    )
    .map_err(|e| e.to_string())?;
    let [width, _, depth] = bbox.size();
    let stride = width + 2 * TINT_MARGIN;
    let wide_depth = depth + 2 * TINT_MARGIN;

    let chunks: Vec<ChunkPos> = (wide.min[2] >> 4..=(wide.max[2] - 1) >> 4)
        .flat_map(|z| (wide.min[0] >> 4..=(wide.max[0] - 1) >> 4).map(move |x| ChunkPos { x, z }))
        .collect();
    let strips = depth.div_ceil(BLEND_ROWS);
    let total = (chunks.len() + strips) as u64;
    let done = AtomicU64::new(0);
    let step = || watch.progress(done.fetch_add(1, Ordering::Relaxed) + 1, total);
    watch.progress(0, total);

    // The top cell and the biome of every column, chunk by chunk.
    let found: Result<Vec<Option<ChunkIds>>, WorldError> = chunks
        .par_iter()
        .map(|&pos| {
            if watch.cancelled() {
                return Ok(None);
            }
            let ids = chunk_ids(world, scene, &wide, pos)?;
            step();
            Ok(Some(ids))
        })
        .collect();
    let found = found.map_err(|e| e.to_string())?;
    if watch.cancelled() {
        return Ok(None);
    }

    let mut ids: Vec<Option<i32>> = vec![None; stride * wide_depth];
    let mut seen = HashSet::new();
    for (index, id, inside) in found.into_iter().flatten().flatten() {
        ids[index] = Some(id);
        if inside {
            seen.insert(id);
        }
    }
    let mut colours: HashMap<i32, Option<TintColours>> = HashMap::new();
    let grid: Vec<Option<TintColours>> = ids
        .into_iter()
        .map(|id| {
            id.and_then(|id| {
                *colours.entry(id).or_insert_with(|| {
                    biome_name(id).and_then(|name| biome_tints.colours(name).ok())
                })
            })
        })
        .collect();

    // Blended in strips of rows, so that a cancel does not wait for a large box.
    let parts: Vec<Option<ColumnTints>> = (0..strips)
        .into_par_iter()
        .map(|strip| {
            if watch.cancelled() {
                return None;
            }
            let z = strip * BLEND_ROWS;
            let rows = BLEND_ROWS.min(depth - z);
            let part = &grid[z * stride..(z + rows + 2 * TINT_MARGIN) * stride];
            let origin_z = bbox.min[2] + z as i32;
            let tints = blend_columns(bbox.min[0], origin_z, width, rows, part, default);
            step();
            Some(tints)
        })
        .collect();
    let mut tints = ColumnTints {
        origin_x: bbox.min[0],
        origin_z: bbox.min[2],
        width,
        depth,
        columns: Vec::with_capacity(width * depth),
    };
    for part in parts {
        let Some(part) = part else {
            return Ok(None);
        };
        tints.columns.extend(part.columns);
    }
    Ok(Some((tints, seen.len())))
}

/// The biome ids of the columns of chunk `pos` that lie in `wide`, those without one left out.
fn chunk_ids(
    world: &BedrockWorld,
    scene: &Scene,
    wide: &RenderBox,
    pos: ChunkPos,
) -> Result<ChunkIds, WorldError> {
    let bbox = scene.bbox();
    let stride = bbox.size()[0] + 2 * TINT_MARGIN;
    let columns = |a: usize, first: i32| wide.min[a].max(first)..wide.max[a].min(first + 16);
    let (xs, zs) = (columns(0, pos.x * 16), columns(2, pos.z * 16));
    let inside = |x: i32, z: i32| {
        (bbox.min[0]..bbox.max[0]).contains(&x) && (bbox.min[2]..bbox.max[2]).contains(&z)
    };
    // Only a chunk with columns of the margin is read: the scene holds the others.
    let has_margin = xs.start < bbox.min[0]
        || xs.end > bbox.max[0]
        || zs.start < bbox.min[2]
        || zs.end > bbox.max[2];
    let ring = if has_margin {
        world.read_chunk(bbox.dim, pos)?.map(Solid::new)
    } else {
        None
    };

    let mut tops = Vec::new();
    for z in zs {
        for x in xs.clone() {
            let own = inside(x, z);
            let y = if own {
                top_cell(scene, x, z)
            } else {
                let local = (x.rem_euclid(16) as usize, z.rem_euclid(16) as usize);
                ring.as_ref()
                    .and_then(|r| r.top(local, bbox.min[1], bbox.max[1]))
            };
            if let Some(y) = y {
                tops.push((x, y, z, own));
            }
        }
    }
    if tops.is_empty() {
        return Ok(Vec::new());
    }
    let Some(biomes) = read_chunk_biomes(world, bbox.dim, pos)? else {
        return Ok(Vec::new());
    };
    let index = |x: i32, z: i32| (z - wide.min[2]) as usize * stride + (x - wide.min[0]) as usize;
    Ok(tops
        .into_iter()
        .filter_map(|(x, y, z, own)| {
            let id = biomes.id_at(x.rem_euclid(16) as usize, y, z.rem_euclid(16) as usize)?;
            Some((index(x, z), id, own))
        })
        .collect())
}

/// One layer of a section: its indices and which palette entries are not air.
type SolidLayer = (Vec<u16>, Vec<bool>);

/// The non-air cells of a chunk that was read for its margin columns.
struct Solid {
    /// Sections from the top down, each with its section index.
    sections: Vec<(i32, Vec<SolidLayer>)>,
}

impl Solid {
    fn new(chunk: Chunk) -> Solid {
        let mut sections: Vec<_> = chunk
            .sections
            .into_iter()
            .map(|s| {
                // As in a scene: two layers count, and a cell is air when both are.
                let layers = s
                    .layers
                    .into_iter()
                    .take(2)
                    .map(|l| {
                        let solid: Vec<bool> = l.palette.iter().map(|b| !b.is_air()).collect();
                        (l.indices, solid)
                    })
                    .filter(|(_, solid)| solid.contains(&true))
                    .collect();
                (i32::from(s.y), layers)
            })
            .collect();
        sections.sort_by_key(|s| std::cmp::Reverse(s.0));
        Solid { sections }
    }

    /// The y of the highest non-air cell of the column at in-chunk (x, z) within `min..max`.
    fn top(&self, (x, z): (usize, usize), min: i32, max: i32) -> Option<i32> {
        for (section, layers) in &self.sections {
            let base = section * 16;
            if layers.is_empty() || base >= max || base + 16 <= min {
                continue;
            }
            for y in (min.max(base)..max.min(base + 16)).rev() {
                let i = ((y - base) as usize) << 8 | z << 4 | x;
                let filled = layers.iter().any(|(indices, solid)| {
                    let entry = indices.get(i).map_or(0, |&e| usize::from(e));
                    solid.get(entry) == Some(&true)
                });
                if filled {
                    return Some(y);
                }
            }
        }
        None
    }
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
