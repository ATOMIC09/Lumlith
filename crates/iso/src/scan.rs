//! Reading one region with its margin and keeping what can be seen.

use std::time::{Duration, Instant};

use blocks::surface::TINT_MARGIN;
use blocks::{Context, ModelId};
use map::{BiomeGrid, BiomeSource, NO_BIOME};
use scene::{BRICK, Brick, CellModel, CellModels, CellRules, RenderBox, Scene, Watch};
use world::{BlockState, ChunkPos, RegionPos, WorldSource};

use crate::cache::entry_bytes;
use crate::pass::visited_cells_while;
use crate::region::{BIOME_SIDE, GRID_SIDE, HIDDEN, REGION_SIDE, UNIFORM, heights};
use crate::{ALL_SIDES, Counts, DIRECTIONS, Direction, Entry, Region, bricks_near};

/// Which region to scan, and how.
#[derive(Debug, Clone, Copy)]
pub struct ScanParams {
    /// The dimension.
    pub dim: world::Dimension,
    /// The region.
    pub region: RegionPos,
    /// The highest block that is there; `None` for all of them.
    pub cut: Option<i32>,
    /// Blocks read around the region, a multiple of 8; [`crate::MARGIN`] as a rule.
    pub margin: i32,
}

/// The error of a scan that was told to stop.
const STOPPED: &str = "the scan was stopped";

/// Lets a scene build run while the closure says so.
struct While<'a>(&'a (dyn Fn() -> bool + Sync));

impl Watch for While<'_> {
    fn progress(&self, _done: u64, _total: u64) {}

    fn cancelled(&self) -> bool {
        !(self.0)()
    }
}

/// What the scan needs to know of a cell's model.
#[derive(Debug, Clone, Copy)]
pub struct Seen {
    /// The model, to count the bricks by.
    pub model: ModelId,
    /// True when it stops every ray; see [`crate::is_occluding`].
    pub occluding: bool,
}

/// The times of one scan.
#[derive(Debug, Clone, Copy, Default)]
pub struct ScanTimes {
    /// Reading the chunks and building the cells.
    pub build: Duration,
    /// The part of `build` that reads the chunks.
    pub read: Duration,
    /// Finding the visible bricks.
    pub pass: Duration,
}

/// Gives every distinct cell a model id of its own, so that the built scene names the cells.
struct Recorder<'a> {
    rules: &'a dyn CellRules,
    look: &'a mut dyn FnMut(&BlockState, Option<&BlockState>, Context) -> Seen,
    entries: Vec<Entry>,
    seen: Vec<Seen>,
}

impl CellModels for Recorder<'_> {
    fn rules(&self) -> &dyn CellRules {
        self.rules
    }

    fn model(
        &mut self,
        layer0: &BlockState,
        layer1: Option<&BlockState>,
        ctx: Context,
    ) -> CellModel {
        let id = ModelId(self.entries.len() as u32);
        self.seen.push((self.look)(layer0, layer1, ctx));
        self.entries.push(Entry {
            layer0: layer0.clone(),
            layer1: layer1.cloned(),
            ctx,
        });
        CellModel {
            id,
            fallback: false,
        }
    }
}

/// Reads the region and keeps what the view can see of it.
///
/// `look` is asked once for every distinct cell. Several regions can be scanned at once, each
/// call with a `look` of its own.
pub fn scan_region(
    source: &dyn WorldSource,
    rules: &dyn CellRules,
    look: &mut dyn FnMut(&BlockState, Option<&BlockState>, Context) -> Seen,
    biomes: Option<&dyn BiomeSource>,
    params: ScanParams,
) -> Result<(Region, ScanTimes), String> {
    scan_region_while(source, rules, look, biomes, params, &DIRECTIONS, &|| true)
}

/// [`scan_region`] for what `directions` can see, which gives up with an error soon after `go`
/// says no.
///
/// With all four directions the region is complete. With fewer, its hidden bricks of air stay
/// empty, so that the light of the pictures meets no cover where there is none.
pub fn scan_region_while(
    source: &dyn WorldSource,
    rules: &dyn CellRules,
    look: &mut dyn FnMut(&BlockState, Option<&BlockState>, Context) -> Seen,
    biomes: Option<&dyn BiomeSource>,
    params: ScanParams,
    directions: &[Direction],
    go: &(dyn Fn() -> bool + Sync),
) -> Result<(Region, ScanTimes), String> {
    let ScanParams {
        dim,
        region,
        cut,
        margin: m,
    } = params;
    if m < 0 || m % BRICK as i32 != 0 {
        return Err(format!("the margin must be a multiple of {BRICK}"));
    }
    let (min_y, max_y) = heights(dim, cut)?;
    let (x, z) = (region.x * REGION_SIDE, region.z * REGION_SIDE);
    let bbox = RenderBox::new(
        dim,
        [x - m, min_y, z - m],
        [x + REGION_SIDE + m, max_y, z + REGION_SIDE + m],
    )
    .map_err(|e| e.to_string())?;

    let started = Instant::now();
    let mut recorder = Recorder {
        rules,
        look,
        entries: Vec::new(),
        seen: Vec::new(),
    };
    let sides = directions.iter().fold(0, |s, d| s | d.bit());
    if sides == 0 {
        return Err("no direction to scan for".to_string());
    }
    let partial = sides != ALL_SIDES;
    let (scene, stats) = scene::build_watched(source, bbox, &mut recorder, &While(go))
        .map_err(|e| e.to_string())?
        .ok_or(STOPPED)?;
    let build = started.elapsed();
    let Recorder { entries, seen, .. } = recorder;
    // Per scene id (0 is air): the cell it names, and what is known of it.
    let cell_of: Vec<usize> = scene.models().iter().map(|id| id.0 as usize).collect();

    let started = Instant::now();
    let occluding: Vec<bool> = std::iter::once(false)
        .chain(cell_of.iter().map(|&k| seen[k].occluding))
        .collect();
    let keep = visited_cells_while(&scene, &occluding, directions, go)
        .map(|cells| bricks_near(&cells))
        .ok_or(STOPPED)?;
    let pass = started.elapsed();

    let models: Vec<Option<ModelId>> = std::iter::once(None)
        .chain(cell_of.iter().map(|&k| Some(seen[k].model)))
        .collect();
    let first = m as usize / BRICK;
    let grid_y = scene.grid()[1];
    let at = |bx, by, bz| scene.brick(first + bx, by, first + bz);
    let mut counts = Counts {
        chunks: chunks_in(source, dim, region)?,
        ..Counts::default()
    };
    // Which scene ids the kept bricks use.
    let mut used = vec![false; models.len()];
    for by in 0..grid_y {
        for bz in 0..GRID_SIDE {
            for bx in 0..GRID_SIDE {
                let brick = at(bx, by, bz);
                let kept = keep.get(first + bx, by, first + bz);
                let mixed = match brick {
                    Brick::Stored(ids) => ids
                        .iter()
                        .any(|&i| models[usize::from(i)] != models[usize::from(ids[0])]),
                    _ => false,
                };
                counts.stored += u64::from(mixed);
                if !kept {
                    counts.hidden += 1;
                    continue;
                }
                match brick {
                    Brick::Empty => {}
                    Brick::Uniform(id) => {
                        counts.uniform += 1;
                        used[usize::from(id)] = true;
                    }
                    Brick::Stored(ids) => {
                        if mixed {
                            counts.kept += 1;
                        } else {
                            counts.uniform += u64::from(models[usize::from(ids[0])].is_some());
                        }
                        for &i in ids {
                            used[usize::from(i)] = true;
                        }
                    }
                }
            }
        }
    }

    // The palette in the order of its content, whatever order the scan met the cells in.
    let mut order: Vec<(Vec<u8>, usize)> = (1..used.len())
        .filter(|&id| used[id])
        .map(|id| (entry_bytes(&entries[cell_of[id - 1]]), id))
        .collect();
    order.sort_unstable();
    let mut lut = vec![0u16; used.len()];
    let mut palette = Vec::with_capacity(order.len());
    for (_, id) in order {
        palette.push(entries[cell_of[id - 1]].clone());
        lut[id] = palette.len() as u16;
    }

    let mut bricks = Vec::with_capacity(GRID_SIDE * GRID_SIDE * grid_y);
    let mut pool = Vec::new();
    for by in 0..grid_y {
        for bz in 0..GRID_SIDE {
            for bx in 0..GRID_SIDE {
                bricks.push(if !keep.get(first + bx, by, first + bz) {
                    if partial && at(bx, by, bz) == Brick::Empty {
                        0
                    } else {
                        HIDDEN
                    }
                } else {
                    match at(bx, by, bz) {
                        Brick::Empty => 0,
                        Brick::Uniform(id) => UNIFORM | u32::from(lut[usize::from(id)]),
                        Brick::Stored(ids) => {
                            pool.extend(ids.iter().map(|&i| lut[usize::from(i)]));
                            (pool.len() / scene::BRICK_CELLS) as u32
                        }
                    }
                });
            }
        }
    }

    let found = Region {
        dim,
        pos: region,
        cut,
        margin: m,
        sides,
        counts,
        palette,
        bricks,
        pool,
        biomes: column_biomes(&scene, biomes, region)?,
    };
    let read = stats.read_time;
    Ok((found, ScanTimes { build, read, pass }))
}

fn chunks_in(
    source: &dyn WorldSource,
    dim: world::Dimension,
    region: RegionPos,
) -> Result<u64, String> {
    let chunks = source.chunks(dim).map_err(|e| e.to_string())?;
    Ok(chunks.iter().filter(|c| c.region() == region).count() as u64)
}

/// The y of the highest non-air cell of the column at (rx, rz) from the scene's corner.
fn top_cell(scene: &Scene, rx: usize, rz: usize) -> Option<i32> {
    let bbox = scene.bbox();
    for by in (0..scene.grid()[1]).rev() {
        let brick = scene.brick(rx / BRICK, by, rz / BRICK);
        if brick == Brick::Empty {
            continue;
        }
        for ly in (0..BRICK).rev() {
            let y = bbox.min[1] + (by * BRICK + ly) as i32;
            let cell = (ly << 6) | ((rz % BRICK) << 3) | (rx % BRICK);
            let filled = match brick {
                Brick::Stored(ids) => ids[cell] != 0,
                _ => true,
            };
            if y < bbox.max[1] && filled {
                return Some(y);
            }
        }
    }
    None
}

/// The biome id of every column of the region and the tint margin around it, at the column's
/// highest non-air cell.
fn column_biomes(
    scene: &Scene,
    source: Option<&dyn BiomeSource>,
    region: RegionPos,
) -> Result<Vec<u16>, String> {
    let mut out = vec![NO_BIOME; BIOME_SIDE * BIOME_SIDE];
    let Some(source) = source else {
        return Ok(out);
    };
    let bbox = scene.bbox();
    let m = TINT_MARGIN as i32;
    let x0 = region.x * REGION_SIDE - m;
    let z0 = region.z * REGION_SIDE - m;
    let end = BIOME_SIDE as i32;
    for cz in z0 >> 4..=(z0 + end - 1) >> 4 {
        for cx in x0 >> 4..=(x0 + end - 1) >> 4 {
            let pos = ChunkPos { x: cx, z: cz };
            let mut grid: Option<Option<Box<dyn BiomeGrid>>> = None;
            for z in (cz * 16).max(z0)..(cz * 16 + 16).min(z0 + end) {
                for x in (cx * 16).max(x0)..(cx * 16 + 16).min(x0 + end) {
                    // A column outside the scene (with a margin below the tint's) has no cell.
                    if !bbox.contains(x, bbox.min[1], z) {
                        continue;
                    }
                    let (rx, rz) = ((x - bbox.min[0]) as usize, (z - bbox.min[2]) as usize);
                    let Some(y) = top_cell(scene, rx, rz) else {
                        continue;
                    };
                    // Read only for a chunk with blocks.
                    if grid.is_none() {
                        grid = Some(
                            source
                                .chunk_biomes(bbox.dim, pos)
                                .map_err(|e| e.to_string())?,
                        );
                    }
                    let id = grid.as_ref().and_then(Option::as_ref).and_then(|g| {
                        g.id_at(x.rem_euclid(16) as usize, y, z.rem_euclid(16) as usize)
                    });
                    if let Some(id) = id.and_then(|i| u16::try_from(i).ok()) {
                        out[(z - z0) as usize * BIOME_SIDE + (x - x0) as usize] = id;
                    }
                }
            }
        }
    }
    Ok(out)
}
