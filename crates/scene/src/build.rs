//! Building a scene: read the chunks, find the distinct cells, resolve their models, write bricks.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::{BuildHasherDefault, Hasher};
use std::time::{Duration, Instant};

use blocks::{Context, ModelId};
use rayon::prelude::*;
use world::{BlockState, WorldError, WorldSource};

use crate::store::{INTERN_UNITS, READ_UNITS, Store, wanted_chunks};
use crate::watch::{Progress, drop_aside, whole};
use crate::{BRICK, BRICK_CELLS, RenderBox, Scene, UNIFORM_BIT, Unwatched, Watch};

/// The two layers of a cell, `None` for air; see [`CellRules::context`].
pub type Cell<'a> = [Option<&'a BlockState>; 2];

/// Why a scene could not be built.
#[derive(Debug)]
pub enum SceneError {
    /// The box is empty or out of range.
    InvalidBox(String),
    /// A chunk could not be read.
    World(WorldError),
    /// More than 65,535 distinct models in one scene.
    TooManyModels(usize),
    /// More distinct block states than a cell key can hold.
    TooManyStates,
    /// The box has more bricks than the top grid can hold.
    TooLarge,
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SceneError::InvalidBox(m) => write!(f, "invalid render box: {m}"),
            SceneError::World(e) => write!(f, "{e}"),
            SceneError::TooManyModels(n) => {
                write!(f, "{n} distinct models; a scene holds at most 65535")
            }
            SceneError::TooManyStates => write!(f, "too many distinct block states"),
            SceneError::TooLarge => write!(f, "the render box has too many bricks"),
        }
    }
}

impl std::error::Error for SceneError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            SceneError::World(e) => Some(e),
            _ => None,
        }
    }
}

impl From<WorldError> for SceneError {
    fn from(e: WorldError) -> Self {
        SceneError::World(e)
    }
}

/// The edition's rules that can run in parallel.
pub trait CellRules: Sync {
    /// True when the model of a cell with this layer state depends on its neighbours.
    fn needs_context(&self, state: &BlockState) -> bool;

    /// The context of a cell. `layer1` is `None` when layer 1 is air; when layer 0 of the world
    /// cell is air and layer 1 is not, the cell is passed with layer 1 as `layer0`.
    ///
    /// `lookup(dx, dy, dz)` gives the cell at that offset (x east, y up, z south) with its two
    /// layers as the world stores them, `None` for air. Offsets reach one block at most.
    fn context<'a>(
        &self,
        layer0: &BlockState,
        layer1: Option<&BlockState>,
        lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>,
    ) -> Context;
}

/// The model the caller gives a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellModel {
    /// The registry model.
    pub id: ModelId,
    /// True when the model is a stand-in for a shape that is not built yet.
    pub fallback: bool,
}

/// The edition's rules and its model registry.
pub trait CellModels {
    /// The rules that may run in parallel.
    fn rules(&self) -> &dyn CellRules;

    /// The model of a cell, called serially in a fixed order. `layer1` is `None` for air.
    fn model(
        &mut self,
        layer0: &BlockState,
        layer1: Option<&BlockState>,
        ctx: Context,
    ) -> CellModel;
}

/// Counts and timings of one build.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuildStats {
    /// Chunks read from the source.
    pub chunks_read: usize,
    /// Chunks of the covered area (box plus margin) the source does not have.
    pub chunks_missing: usize,
    /// Cells of the box that are not air.
    pub non_air_cells: u64,
    /// Bricks in the grid.
    pub bricks: usize,
    /// Empty bricks.
    pub bricks_empty: usize,
    /// Uniform bricks.
    pub bricks_uniform: usize,
    /// Bricks with 512 stored ids.
    pub bricks_stored: usize,
    /// Distinct cell keys: layer states and context.
    pub distinct_keys: usize,
    /// Scene models (distinct registry models used).
    pub scene_models: usize,
    /// Cells whose model is a fallback.
    pub fallback_cells: u64,
    /// Bytes of the top grid, the pool and the model table.
    pub bytes: usize,
    /// Time to read and intern the chunks.
    pub read_time: Duration,
    /// Time to build the bricks from the chunks.
    pub build_time: Duration,
}

/// A fast hasher for the packed cell keys.
#[derive(Default)]
struct KeyHasher(u64);

impl Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }

    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    // A key is 128 bits: mix its two halves one after the other.
    fn write_u128(&mut self, v: u128) {
        self.write_u64(v as u64);
        self.write_u64((v >> 64) as u64);
    }
}

type KeyBuild = BuildHasherDefault<KeyHasher>;

/// A cell key: layer-0 id (24 bits), layer-1 id (24 bits), layer-0 context (32 bits), layer-1
/// context (32 bits). Air is key 0.
fn pack(l0: u32, l1: u32, c0: u32, c1: u32) -> u128 {
    (u128::from(l0) << 88) | (u128::from(l1) << 64) | (u128::from(c0) << 32) | u128::from(c1)
}

/// The parts of a key.
fn unpack(key: u128) -> (u32, u32, Context) {
    (
        (key >> 88) as u32,
        ((key >> 64) & 0xff_ffff) as u32,
        Context {
            layer0: (key >> 32) as u32,
            layer1: key as u32,
        },
    )
}

/// What the key passes need to read cells.
struct Cells<'a> {
    store: &'a Store,
    rules: &'a dyn CellRules,
    /// Per global state id: its model depends on the neighbours.
    needs: &'a [bool],
    bbox: RenderBox,
    grid: [usize; 3],
}

impl Cells<'_> {
    /// The key of every cell of a brick (0 for air and for cells outside the box); false when
    /// the brick has no cell but air.
    fn brick_keys(&self, b: [usize; 3], keys: &mut [u128; BRICK_CELLS]) -> bool {
        keys.fill(0);
        let mut any = false;
        let base: [i32; 3] = std::array::from_fn(|a| self.bbox.min[a] + (b[a] * BRICK) as i32);
        for lz in 0..BRICK {
            let z = base[2] + lz as i32;
            if z >= self.bbox.max[2] {
                break;
            }
            for lx in 0..BRICK {
                let x = base[0] + lx as i32;
                if x >= self.bbox.max[0] {
                    break;
                }
                let Some(chunk) = self.store.chunk_at(x, z) else {
                    continue;
                };
                let column = (((z & 15) << 4) | (x & 15)) as usize;
                for ly in 0..BRICK {
                    let y = base[1] + ly as i32;
                    if y >= self.bbox.max[1] {
                        break;
                    }
                    let [a0, a1] = self.store.ids_in(chunk, y, column);
                    if a0 == 0 && a1 == 0 {
                        continue;
                    }
                    // Layer 1 alone is drawn as layer 0.
                    let (l0, l1) = if a0 == 0 { (a1, 0) } else { (a0, a1) };
                    let (mut c0, mut c1) = (0, 0);
                    if self.needs[l0 as usize] || self.needs[l1 as usize] {
                        let ctx = self.context(x, y, z, l0, l1);
                        c0 = ctx.layer0;
                        c1 = if l1 == 0 { 0 } else { ctx.layer1 };
                    }
                    keys[(ly << 6) | (lz << 3) | lx] = pack(l0, l1, c0, c1);
                    any = true;
                }
            }
        }
        any
    }

    /// The context of the cell at (x, y, z) with these layer ids.
    fn context(&self, x: i32, y: i32, z: i32, l0: u32, l1: u32) -> Context {
        let store = self.store;
        let lookup = |dx: i32, dy: i32, dz: i32| -> Cell<'_> {
            let [a0, a1] = store.ids(x + dx, y + dy, z + dz);
            [store.state(a0), store.state(a1)]
        };
        let layer0 = &store.states()[l0 as usize];
        self.rules.context(layer0, store.state(l1), &lookup)
    }

    /// The distinct non-air keys of a brick column, sorted.
    fn column_keys(&self, bx: usize, bz: usize) -> Vec<u128> {
        let mut keys = [0u128; BRICK_CELLS];
        let mut set: HashSet<u128, KeyBuild> = HashSet::default();
        let mut last = 0;
        for by in 0..self.grid[1] {
            if !self.brick_keys([bx, by, bz], &mut keys) {
                continue;
            }
            for &k in keys.iter() {
                if k != 0 && k != last {
                    set.insert(k);
                    last = k;
                }
            }
        }
        let mut out: Vec<u128> = set.into_iter().collect();
        out.sort_unstable();
        out
    }
}

/// The bricks of one brick column, before they are placed in the grid.
struct Column {
    /// One entry per brick from the bottom: 0 empty, `UNIFORM_BIT | id`, or index + 1 into
    /// this column's `pool`.
    tops: Vec<u32>,
    pool: Vec<u16>,
    non_air: u64,
    fallback: u64,
}

/// The progress units of one brick column in pass A, in pass C, in the assembly and when its
/// bricks are freed.
const KEY_UNITS: u64 = 3;
const BRICK_UNITS: u64 = 3;
const ASSEMBLE_UNITS: u64 = 3;
const FREE_UNITS: u64 = 2;
/// Columns freed between two progress reports.
const FREE_STEP: usize = 1024;

/// Builds the scene of `bbox` from `source`.
///
/// Cells outside the world, in missing chunks or outside the world's height are air. The result
/// does not depend on the number of threads.
pub fn build(
    source: &dyn WorldSource,
    bbox: RenderBox,
    cells: &mut dyn CellModels,
) -> Result<(Scene, BuildStats), SceneError> {
    let built = build_watched(source, bbox, cells, &Unwatched)?;
    Ok(built.expect("nothing cancels an unwatched build"))
}

/// [`build`] that reports its progress to `watch`; `None` when the watch cancelled it.
pub fn build_watched(
    source: &dyn WorldSource,
    bbox: RenderBox,
    cells: &mut dyn CellModels,
    watch: &dyn Watch,
) -> Result<Option<(Scene, BuildStats)>, SceneError> {
    bbox.validate()?;
    let size = bbox.size();
    let grid: [usize; 3] = std::array::from_fn(|a| size[a].div_ceil(BRICK));
    let total = grid[0]
        .checked_mul(grid[1])
        .and_then(|n| n.checked_mul(grid[2]))
        .filter(|&n| n < (1 << 30))
        .ok_or(SceneError::TooLarge)?;

    let started = Instant::now();
    let wanted = wanted_chunks(source, &bbox)?;
    let columns = grid[0] * grid[2];
    let layer_units = (columns as u64 * ASSEMBLE_UNITS).div_ceil(grid[1] as u64);
    let units = wanted.len() as u64 * (READ_UNITS + INTERN_UNITS)
        + columns as u64 * (KEY_UNITS + BRICK_UNITS + FREE_UNITS)
        + grid[1] as u64 * layer_units;
    let progress = Progress::new(watch, units);
    let Some((store, counts)) = Store::read(source, &bbox, &wanted, &progress)? else {
        return Ok(None);
    };
    let read_time = started.elapsed();

    let started = Instant::now();
    let needs: Vec<bool> = {
        let rules = cells.rules();
        store
            .states()
            .iter()
            .enumerate()
            .map(|(i, s)| i != 0 && rules.needs_context(s))
            .collect()
    };

    // Pass A: the distinct keys, in parallel over brick columns.
    let per_column: Vec<Option<Vec<u128>>> = {
        let view = Cells {
            store: &store,
            rules: cells.rules(),
            needs: &needs,
            bbox,
            grid,
        };
        (0..columns)
            .into_par_iter()
            .map(|c| {
                progress.go()?;
                let keys = view.column_keys(c % grid[0], c / grid[0]);
                progress.add(KEY_UNITS);
                Some(keys)
            })
            .collect()
    };
    let Some(per_column) = whole(per_column) else {
        drop_aside(store);
        return Ok(None);
    };
    let mut keys: Vec<u128> = per_column.into_iter().flatten().collect();
    keys.par_sort_unstable();
    keys.dedup();

    // Pass B: the models, serially, in key order. Scene ids follow the first key of each model.
    let mut key_ids: HashMap<u128, u16, KeyBuild> = HashMap::default();
    let mut by_model: HashMap<ModelId, u16> = HashMap::new();
    let mut models: Vec<ModelId> = Vec::new();
    let mut fallback_of: Vec<bool> = vec![false];
    for &key in &keys {
        if progress.go().is_none() {
            drop_aside(store);
            return Ok(None);
        }
        let (l0, l1, ctx) = unpack(key);
        let model = cells.model(&store.states()[l0 as usize], store.state(l1), ctx);
        let id = match by_model.get(&model.id) {
            Some(&id) => id,
            None => {
                if models.len() >= usize::from(u16::MAX) {
                    return Err(SceneError::TooManyModels(models.len() + 1));
                }
                models.push(model.id);
                fallback_of.push(model.fallback);
                let id = models.len() as u16;
                by_model.insert(model.id, id);
                id
            }
        };
        key_ids.insert(key, id);
    }

    // Pass C: the bricks, in parallel over brick columns.
    let built: Vec<Option<Column>> = {
        let view = Cells {
            store: &store,
            rules: cells.rules(),
            needs: &needs,
            bbox,
            grid,
        };
        (0..columns)
            .into_par_iter()
            .map(|c| {
                progress.go()?;
                let column = column_bricks(&view, c % grid[0], c / grid[0], &key_ids, &fallback_of);
                progress.add(BRICK_UNITS);
                Some(column)
            })
            .collect()
    };
    let Some(mut built) = whole(built) else {
        drop_aside(store);
        return Ok(None);
    };

    // Assemble in grid order: x fastest, then z, then y.
    let mut top = Vec::with_capacity(total);
    let mut pool: Vec<u16> = Vec::new();
    let mut stats = BuildStats {
        chunks_read: counts.read,
        chunks_missing: counts.missing,
        bricks: total,
        distinct_keys: keys.len(),
        scene_models: models.len(),
        ..BuildStats::default()
    };
    for by in 0..grid[1] {
        if progress.go().is_none() {
            drop_aside((store, built, pool));
            return Ok(None);
        }
        for bz in 0..grid[2] {
            for bx in 0..grid[0] {
                let column = &built[bz * grid[0] + bx];
                let entry = column.tops[by];
                if entry == 0 {
                    stats.bricks_empty += 1;
                    top.push(0);
                } else if entry & UNIFORM_BIT != 0 {
                    stats.bricks_uniform += 1;
                    top.push(entry);
                } else {
                    stats.bricks_stored += 1;
                    let start = (entry as usize - 1) * BRICK_CELLS;
                    pool.extend_from_slice(&column.pool[start..start + BRICK_CELLS]);
                    top.push((pool.len() / BRICK_CELLS) as u32);
                }
            }
        }
        progress.add(layer_units);
    }
    for column in &built {
        stats.non_air_cells += column.non_air;
        stats.fallback_cells += column.fallback;
    }
    // Freeing the columns of a large box takes a while, so it is done in steps.
    while !built.is_empty() {
        if progress.go().is_none() {
            drop_aside((store, built, pool));
            return Ok(None);
        }
        let step = built.len().min(FREE_STEP);
        // Freed here: all threads at once are not faster.
        built.truncate(built.len() - step);
        progress.add(step as u64 * FREE_UNITS);
    }

    let scene = Scene {
        bbox,
        grid,
        top,
        pool,
        models,
    };
    stats.bytes = scene.bytes();
    stats.read_time = read_time;
    stats.build_time = started.elapsed();
    if progress.go().is_none() {
        drop_aside((store, scene));
        return Ok(None);
    }
    Ok(Some((scene, stats)))
}

/// Pass C for one brick column: scene ids for every brick, classified.
fn column_bricks(
    view: &Cells<'_>,
    bx: usize,
    bz: usize,
    key_ids: &HashMap<u128, u16, KeyBuild>,
    fallback_of: &[bool],
) -> Column {
    let mut column = Column {
        tops: Vec::with_capacity(view.grid[1]),
        pool: Vec::new(),
        non_air: 0,
        fallback: 0,
    };
    let mut keys = [0u128; BRICK_CELLS];
    let mut ids = [0u16; BRICK_CELLS];
    for by in 0..view.grid[1] {
        if !view.brick_keys([bx, by, bz], &mut keys) {
            column.tops.push(0);
            continue;
        }
        let (mut last_key, mut last_id) = (0u128, 0u16);
        let mut uniform = true;
        for i in 0..BRICK_CELLS {
            let key = keys[i];
            if key != last_key {
                last_key = key;
                last_id = if key == 0 { 0 } else { key_ids[&key] };
            }
            ids[i] = last_id;
            uniform &= last_id == ids[0];
            if last_id != 0 {
                column.non_air += 1;
                column.fallback += u64::from(fallback_of[usize::from(last_id)]);
            }
        }
        if uniform {
            column.tops.push(if ids[0] == 0 {
                0
            } else {
                UNIFORM_BIT | u32::from(ids[0])
            });
        } else {
            column.pool.extend_from_slice(&ids);
            column.tops.push((column.pool.len() / BRICK_CELLS) as u32);
        }
    }
    column
}
