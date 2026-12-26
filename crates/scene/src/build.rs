//! Building a scene: read the chunks, find the distinct cells, resolve their models, write bricks.

use std::collections::HashMap;
use std::fmt;
use std::hash::{BuildHasherDefault, Hasher};
use std::time::{Duration, Instant};

use blocks::{Context, ModelId};
use rayon::prelude::*;
use world::{BlockState, WorldError, WorldSource};

use crate::missing::missing_names;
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

    /// The context of a cell. `pos` is the block position of the cell in the world; an edition
    /// may turn a block by its place. `layer1` is `None` when layer 1 is air; when layer 0 of the world
    /// cell is air and layer 1 is not, the cell is passed with layer 1 as `layer0`.
    ///
    /// `lookup(dx, dy, dz)` gives the cell at that offset (x east, y up, z south) with its two
    /// layers as the world stores them, `None` for air. Offsets reach one block at most.
    fn context<'a>(
        &self,
        pos: [i32; 3],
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
    /// The identifiers of the blocks without files, each with its cells.
    pub missing_blocks: Vec<(String, u64)>,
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
                    keys[(ly << 6) | (lz << 3) | lx] = self.key(x, y, z, [a0, a1]);
                    any = true;
                }
            }
        }
        any
    }

    /// The key of the cell at (x, y, z), which is not all air.
    fn key(&self, x: i32, y: i32, z: i32, [a0, a1]: [u32; 2]) -> u128 {
        // Layer 1 alone is drawn as layer 0.
        let (l0, l1) = if a0 == 0 { (a1, 0) } else { (a0, a1) };
        let (mut c0, mut c1) = (0, 0);
        if self.needs[l0 as usize] || self.needs[l1 as usize] {
            let ctx = self.context(x, y, z, l0, l1);
            c0 = ctx.layer0;
            c1 = if l1 == 0 { 0 } else { ctx.layer1 };
        }
        pack(l0, l1, c0, c1)
    }

    /// The context of the cell at (x, y, z) with these layer ids.
    fn context(&self, x: i32, y: i32, z: i32, l0: u32, l1: u32) -> Context {
        let store = self.store;
        let lookup = |dx: i32, dy: i32, dz: i32| -> Cell<'_> {
            let [a0, a1] = store.ids(x + dx, y + dy, z + dz);
            [store.state(a0), store.state(a1)]
        };
        let layer0 = &store.states()[l0 as usize];
        self.rules
            .context([x, y, z], layer0, store.state(l1), &lookup)
    }

    /// The bricks of a column, their cells numbered by the column's own list of keys, so that
    /// every cell is read once.
    fn column(&self, bx: usize, bz: usize) -> Result<Column, SceneError> {
        let mut column = Column {
            tops: Vec::with_capacity(self.grid[1]),
            pool: Vec::new(),
            keys: Vec::new(),
            non_air: 0,
            fallback: 0,
            missing: Vec::new(),
        };
        let mut numbers = Numbers {
            keys: HashMap::default(),
            states: vec![0; self.needs.len()],
        };
        let mut keys = [0u128; BRICK_CELLS];
        let mut ids = [0u16; BRICK_CELLS];
        // Air is key and number 0.
        let (mut last_key, mut last_number) = (0u128, 0u16);
        for by in 0..self.grid[1] {
            let b = [bx, by, bz];
            let any = match self.plain_numbers(b, &mut numbers, &mut column.keys, &mut ids)? {
                Some(any) => any,
                None => {
                    let any = self.brick_keys(b, &mut keys);
                    if any {
                        for (id, &key) in ids.iter_mut().zip(&keys) {
                            if key != last_key {
                                last_key = key;
                                last_number = numbers.of(key, &mut column.keys)?;
                            }
                            *id = last_number;
                        }
                    }
                    any
                }
            };
            if !any {
                column.tops.push(0);
            } else if ids.iter().all(|&id| id == ids[0]) {
                column.tops.push(UNIFORM_BIT | u32::from(ids[0]));
            } else {
                column.pool.extend_from_slice(&ids);
                column.tops.push((column.pool.len() / BRICK_CELLS) as u32);
            }
        }
        Ok(column)
    }

    /// The numbers of a brick that lies in one section of one layer, as most do, without
    /// making a key of every cell. `None` when the brick is of another kind; `Some(false)` when
    /// it has no cell but air.
    fn plain_numbers(
        &self,
        b: [usize; 3],
        numbers: &mut Numbers,
        keys: &mut Vec<u128>,
        ids: &mut [u16; BRICK_CELLS],
    ) -> Result<Option<bool>, SceneError> {
        let base: [i32; 3] = std::array::from_fn(|a| self.bbox.min[a] + (b[a] * BRICK) as i32);
        let whole = (0..3).all(|a| base[a] & 15 <= 8 && base[a] + BRICK as i32 <= self.bbox.max[a]);
        if !whole {
            return Ok(None);
        }
        let section = self
            .store
            .chunk_at(base[0], base[2])
            .and_then(|chunk| self.store.section(chunk, base[1]));
        let Some(section) = section else {
            return Ok(Some(false));
        };
        let Some((palette, indices)) = section.plain() else {
            return Ok(None);
        };
        let [ox, oy, oz] = base.map(|v| (v & 15) as usize);
        let mut any = false;
        for (row, out) in ids.as_chunks_mut::<BRICK>().0.iter_mut().enumerate() {
            let (ly, lz) = (row / BRICK, row % BRICK);
            let at = ((oy + ly) << 8) | ((oz + lz) << 4) | ox;
            for (lx, (&index, out)) in indices[at..at + BRICK].iter().zip(out).enumerate() {
                let state = palette[usize::from(index)];
                let mut number = numbers.states[state as usize];
                if number == 0 && state != 0 {
                    let needs = self.needs[state as usize];
                    let key = if needs {
                        let [x, y, z] = [lx, ly, lz].map(|v| v as i32);
                        self.key(base[0] + x, base[1] + y, base[2] + z, [state, 0])
                    } else {
                        pack(state, 0, 0, 0)
                    };
                    number = numbers.of(key, keys)?;
                    // The number of a state whose context matters differs from cell to cell.
                    if !needs {
                        numbers.states[state as usize] = number;
                    }
                }
                any |= number != 0;
                *out = number;
            }
        }
        Ok(Some(any))
    }
}

/// The numbers a brick column has given its keys.
struct Numbers {
    /// Per key.
    keys: HashMap<u128, u16, KeyBuild>,
    /// Per global state id whose key is the state alone: its number, 0 before it has one.
    states: Vec<u16>,
}

impl Numbers {
    /// The number of `key`, 0 for air; a new key is added to `list`.
    fn of(&mut self, key: u128, list: &mut Vec<u128>) -> Result<u16, SceneError> {
        if key == 0 {
            return Ok(0);
        }
        if let Some(&number) = self.keys.get(&key) {
            return Ok(number);
        }
        list.push(key);
        let number = u16::try_from(list.len()).map_err(|_| SceneError::TooManyStates)?;
        self.keys.insert(key, number);
        Ok(number)
    }
}

/// The bricks of one brick column, before they are placed in the grid.
struct Column {
    /// One entry per brick from the bottom: 0 empty, `UNIFORM_BIT | id`, or index + 1 into
    /// this column's `pool`.
    tops: Vec<u32>,
    pool: Vec<u16>,
    /// What the ids stand for until [`number_column`]: id `i + 1` is `keys[i]`.
    keys: Vec<u128>,
    non_air: u64,
    fallback: u64,
    /// The cells of each identifier of the blocks without files; empty while none was met.
    missing: Vec<u64>,
}

/// The progress units of one brick column in pass A, in pass C, in the assembly and when its
/// bricks are freed.
const KEY_UNITS: u64 = 5;
const BRICK_UNITS: u64 = 1;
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

    // Pass A: the bricks and their keys, in parallel over brick columns.
    let built: Vec<Option<Result<Column, SceneError>>> = {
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
                let column = view.column(c % grid[0], c / grid[0]);
                progress.add(KEY_UNITS);
                Some(column)
            })
            .collect()
    };
    let Some(built) = whole(built) else {
        drop_aside(store);
        return Ok(None);
    };
    let mut built = built.into_iter().collect::<Result<Vec<_>, _>>()?;
    let mut keys: Vec<u128> = built.iter().flat_map(|c| c.keys.iter().copied()).collect();
    keys.par_sort_unstable();
    keys.dedup();

    // Pass B: the models, serially, in key order. Scene ids follow the first key of each model.
    let mut key_ids: HashMap<u128, u16, KeyBuild> = HashMap::default();
    let mut by_model: HashMap<ModelId, u16> = HashMap::new();
    let mut models: Vec<ModelId> = Vec::new();
    let mut fallback_of: Vec<bool> = vec![false];
    // The identifiers of the blocks without files, and which of them each such key shows.
    let mut names: Vec<String> = Vec::new();
    let mut missing_of: HashMap<u128, Vec<usize>, KeyBuild> = HashMap::default();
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
        if model.fallback {
            let layer0 = &store.states()[l0 as usize];
            let found = missing_names(cells, layer0, store.state(l1));
            let found = found.into_iter().map(|name| {
                names.iter().position(|n| n == name).unwrap_or_else(|| {
                    names.push(name.to_string());
                    names.len() - 1
                })
            });
            missing_of.insert(key, found.collect());
        }
    }

    // Pass C: the scene ids of the bricks, in parallel over brick columns.
    let numbered: Vec<Option<()>> = built
        .par_iter_mut()
        .map(|column| {
            progress.go()?;
            number_column(column, &key_ids, &fallback_of, &missing_of, names.len());
            progress.add(BRICK_UNITS);
            Some(())
        })
        .collect();
    if whole(numbered).is_none() {
        drop_aside((store, built));
        return Ok(None);
    }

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
    stats.missing_blocks = names
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            let cells = built.iter().filter_map(|c| c.missing.get(i)).sum();
            (name, cells)
        })
        .collect();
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

/// Pass C for one brick column: turns the column's own numbers into scene ids and classifies
/// every brick again, as two keys may have one model.
fn number_column(
    column: &mut Column,
    key_ids: &HashMap<u128, u16, KeyBuild>,
    fallback_of: &[bool],
    missing_of: &HashMap<u128, Vec<usize>, KeyBuild>,
    names: usize,
) {
    // Cells are counted per key only in a column that has a block without files.
    let own: Vec<Option<&Vec<usize>>> = if column.keys.iter().any(|k| missing_of.contains_key(k)) {
        column.missing = vec![0; names];
        std::iter::once(None)
            .chain(column.keys.iter().map(|k| missing_of.get(k)))
            .collect()
    } else {
        Vec::new()
    };
    let missing = &mut column.missing;
    let mut see = |local: u16, cells: u64| {
        if let Some(Some(found)) = own.get(usize::from(local)) {
            for &name in found.iter() {
                missing[name] += cells;
            }
        }
    };
    let lut: Vec<u16> = std::iter::once(0)
        .chain(column.keys.iter().map(|k| key_ids[k]))
        .collect();
    column.keys = Vec::new();
    let mut count = |id: u16, cells: u64| {
        if id != 0 {
            column.non_air += cells;
            column.fallback += cells * u64::from(fallback_of[usize::from(id)]);
        }
    };
    // Where the next stored brick goes; uniform ones leave the pool.
    let mut end = 0;
    for top in &mut column.tops {
        if *top == 0 {
            continue;
        }
        if *top & UNIFORM_BIT != 0 {
            see((*top & !UNIFORM_BIT) as u16, BRICK_CELLS as u64);
            let id = lut[(*top & !UNIFORM_BIT) as usize];
            count(id, BRICK_CELLS as u64);
            *top = if id == 0 {
                0
            } else {
                UNIFORM_BIT | u32::from(id)
            };
            continue;
        }
        let start = (*top as usize - 1) * BRICK_CELLS;
        let ids = &mut column.pool[start..start + BRICK_CELLS];
        let mut uniform = true;
        let first = lut[usize::from(ids[0])];
        for id in ids.iter_mut() {
            see(*id, 1);
            *id = lut[usize::from(*id)];
            count(*id, 1);
            uniform &= *id == first;
        }
        if uniform {
            *top = if first == 0 {
                0
            } else {
                UNIFORM_BIT | u32::from(first)
            };
        } else {
            column.pool.copy_within(start..start + BRICK_CELLS, end);
            end += BRICK_CELLS;
            *top = (end / BRICK_CELLS) as u32;
        }
    }
    column.pool.truncate(end);
}
