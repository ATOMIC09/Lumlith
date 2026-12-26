//! Scanning a region into column layers, in rounds.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use blocks::surface::TintColours;
use blocks::{Context, ModelId, Registry};
use rayon::prelude::*;
use scene::{Cell, CellModels, CellRules};
use trace::{Icon, SplitIcon};
use world::{BlockState, ChunkPos, Dimension, PropValue, RegionPos, WorldError, WorldSource};

use crate::store::{REGION_CHUNKS, Store};
use crate::table::{Class, ClassTable, Entry, KeyBuild, ModelInfo, pack, unpack};
use crate::{MAX_LAYERS, REGION_BLOCKS, REGION_COLUMNS};

/// The edition's cell models, and the icons of their models.
pub trait MapModels: CellModels {
    /// The registry the models are in.
    fn registry(&self) -> &Registry;

    /// The icons of `models`, in the same order; called serially, with the models resolved since
    /// the last call.
    fn icons(&mut self, models: &[ModelId]) -> Vec<Icon>;

    /// Like [`MapModels::icons`], each split by tint (see [`SplitIcon`]); a model with water has
    /// one per water coverage the edition's biomes have. The default has no varying tint.
    fn split_icons(&mut self, models: &[ModelId]) -> Vec<Vec<SplitIcon>> {
        self.icons(models)
            .into_iter()
            .map(|i| vec![SplitIcon::plain(i)])
            .collect()
    }

    /// The tint colours of the biome with numeric id `id`; `None` when the edition has none.
    fn biome_colours(&self, _id: u16) -> Option<TintColours> {
        None
    }

    /// The colours of a column that has no biome.
    fn default_colours(&self) -> TintColours {
        TintColours::default()
    }

    /// Starts writing what was made and is kept for another run, without waiting for it.
    fn save_aside(&mut self) {}

    /// Writes what was made and is kept for another run, and waits until it is written.
    fn save(&mut self) -> std::io::Result<()> {
        Ok(())
    }

    /// Where the numeric biome ids come from; `None` when the edition gives none.
    fn biome_source(&self) -> Option<&dyn BiomeSource> {
        None
    }
}

/// The numeric biome ids of one chunk.
pub trait BiomeGrid: Send + Sync {
    /// The id at the local column (`x`, `z`) in 0..16 and block height `y`; `None` when the chunk
    /// has none there.
    fn id_at(&self, x: usize, y: i32, z: usize) -> Option<i32>;
}

/// The biomes of a world's chunks; called in parallel, one chunk at a time.
pub trait BiomeSource: Sync {
    /// The biomes of a chunk; `Ok(None)` when it has none.
    fn chunk_biomes(
        &self,
        dim: Dimension,
        pos: ChunkPos,
    ) -> Result<Option<Box<dyn BiomeGrid>>, WorldError>;
}

/// Where a column scan starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScanStart {
    /// At the top of the column.
    Top,
    /// Under a roof: at the first air cell that lies below a non-air cell; a column with no such
    /// cell is empty.
    UnderRoof,
    /// At block y (included): the cells above it are skipped as air, but the neighbours of the
    /// cells still see the real world.
    Cut(i32),
}

/// The y a column starts at, `None` for a column that starts nowhere (it is empty).
fn start_y(store: &Store, x: i32, z: i32, span: (i32, i32), start: ScanStart) -> Option<i32> {
    let (top, bottom) = span;
    match start {
        ScanStart::Top => Some(top),
        ScanStart::Cut(y) => Some(top.min(y)),
        ScanStart::UnderRoof => {
            let mut y = top;
            let mut solid = false;
            while y >= bottom {
                let [a, b] = store.ids(x, y, z);
                if a == 0 && b == 0 {
                    if solid {
                        return Some(y);
                    }
                    y = store.next_y(x, y, z);
                } else {
                    solid = true;
                    y -= 1;
                }
            }
            None
        }
    }
}

/// The value of a column's biome when it has none (no non-air cell, or no biome record).
pub const NO_BIOME: u16 = u16::MAX;

/// One layer of a column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layer {
    /// The index in the palette of the region.
    pub palette: u32,
    /// The block y of the cell.
    pub y: i32,
}

/// A cell key of a region, in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteEntry {
    /// The state of layer 0.
    pub layer0: BlockState,
    /// The state of layer 1, `None` for air.
    pub layer1: Option<BlockState>,
    /// The neighbour context.
    pub ctx: Context,
    /// The class of the cell's model.
    pub class: Class,
}

/// Counts and times of one scan (or the sum of several).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanStats {
    /// Chunks of the region the world has.
    pub chunks: u64,
    /// Columns of those chunks.
    pub columns: u64,
    /// Columns with 0 to 9 layers.
    pub layer_counts: [u64; MAX_LAYERS + 1],
    /// Columns that skipped partial or tilted cells because 8 were held.
    pub capped: u64,
    /// Columns that reached the bottom without a floor.
    pub bottomless: u64,
    /// Tilted cells kept (a floor directly below).
    pub tilted_kept: u64,
    /// Tilted cells dropped.
    pub tilted_dropped: u64,
    /// Parallel passes over the columns.
    pub rounds: u64,
    /// Time to read the chunks.
    pub read: Duration,
    /// Time of the parallel passes.
    pub scan: Duration,
    /// Time of the serial model resolution.
    pub resolve: Duration,
    /// Time to make icons.
    pub icons: Duration,
}

impl ScanStats {
    /// Adds the counts and times of `other`.
    pub fn add(&mut self, other: &ScanStats) {
        self.chunks += other.chunks;
        self.columns += other.columns;
        for (a, b) in self.layer_counts.iter_mut().zip(other.layer_counts) {
            *a += b;
        }
        self.capped += other.capped;
        self.bottomless += other.bottomless;
        self.tilted_kept += other.tilted_kept;
        self.tilted_dropped += other.tilted_dropped;
        self.rounds += other.rounds;
        self.read += other.read;
        self.scan += other.scan;
        self.resolve += other.resolve;
        self.icons += other.icons;
    }
}

/// The columns of one region.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionColumns {
    /// The region.
    pub region: RegionPos,
    /// The cell keys the layers use, in a stable order.
    pub palette: Vec<PaletteEntry>,
    /// Per column (x fastest, then z; 512 x 512): the number of layers.
    pub counts: Vec<u8>,
    /// Per column: true when the world has no chunk there.
    pub missing: Vec<bool>,
    /// The layers of all columns in column order, top layer first.
    pub layers: Vec<Layer>,
    /// Per column: the numeric biome id at its highest non-air cell, [`NO_BIOME`] for none.
    pub biomes: Vec<u16>,
    starts: Vec<u32>,
    /// What the scan counted.
    pub stats: ScanStats,
}

impl RegionColumns {
    /// Builds a region from its parts; `counts` and `missing` have one entry per column and
    /// `layers` holds the layers of all columns in order. `None` when they do not fit together.
    pub fn from_parts(
        region: RegionPos,
        palette: Vec<PaletteEntry>,
        counts: Vec<u8>,
        missing: Vec<bool>,
        layers: Vec<Layer>,
        biomes: Vec<u16>,
        stats: ScanStats,
    ) -> Option<RegionColumns> {
        if counts.len() != REGION_COLUMNS
            || missing.len() != REGION_COLUMNS
            || biomes.len() != REGION_COLUMNS
        {
            return None;
        }
        let mut starts = Vec::with_capacity(REGION_COLUMNS + 1);
        let mut total = 0u32;
        for &c in &counts {
            if usize::from(c) > MAX_LAYERS {
                return None;
            }
            starts.push(total);
            total += u32::from(c);
        }
        starts.push(total);
        if total as usize != layers.len()
            || layers.iter().any(|l| l.palette as usize >= palette.len())
        {
            return None;
        }
        Some(RegionColumns {
            region,
            palette,
            counts,
            missing,
            layers,
            biomes,
            starts,
            stats,
        })
    }

    /// The biome id of the column at (x, z) inside the region; `None` when it has none.
    pub fn biome(&self, x: usize, z: usize) -> Option<u16> {
        let b = self.biomes[z * REGION_BLOCKS + x];
        (b != NO_BIOME).then_some(b)
    }

    /// The layers of the column at (x, z) inside the region, top first.
    pub fn column(&self, x: usize, z: usize) -> &[Layer] {
        let i = z * REGION_BLOCKS + x;
        &self.layers[self.starts[i] as usize..self.starts[i + 1] as usize]
    }

    /// True when the world has no chunk at the column (x, z) inside the region.
    pub fn is_missing(&self, x: usize, z: usize) -> bool {
        self.missing[z * REGION_BLOCKS + x]
    }

    /// A 64-bit FNV-1a hash of the region's data (not of the statistics).
    pub fn checksum(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        h = fnv(h, &self.region.x.to_le_bytes());
        h = fnv(h, &self.region.z.to_le_bytes());
        h = fnv(h, &(self.palette.len() as u32).to_le_bytes());
        for e in &self.palette {
            h = hash_state(h, &e.layer0);
            match &e.layer1 {
                Some(s) => {
                    h = fnv(h, &[1]);
                    h = hash_state(h, s);
                }
                None => h = fnv(h, &[0]),
            }
            h = fnv(h, &e.ctx.layer0.to_le_bytes());
            h = fnv(h, &e.ctx.layer1.to_le_bytes());
        }
        h = fnv(h, &self.counts);
        let missing: Vec<u8> = self.missing.iter().map(|&m| u8::from(m)).collect();
        h = fnv(h, &missing);
        for l in &self.layers {
            h = fnv(h, &l.palette.to_le_bytes());
            h = fnv(h, &l.y.to_le_bytes());
        }
        for b in &self.biomes {
            h = fnv(h, &b.to_le_bytes());
        }
        h
    }
}

/// FNV-1a 64 over `bytes`, continuing from `h`.
fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn hash_state(mut h: u64, s: &BlockState) -> u64 {
    h = fnv(h, s.name.as_bytes());
    h = fnv(h, &[0]);
    for (name, value) in &s.properties {
        h = fnv(h, name.as_bytes());
        h = fnv(h, &[0]);
        match value {
            PropValue::Bool(b) => h = fnv(h, &[0, u8::from(*b)]),
            PropValue::Int(i) => {
                h = fnv(h, &[1]);
                h = fnv(h, &i.to_le_bytes());
            }
            PropValue::Str(t) => {
                h = fnv(h, &[2]);
                h = fnv(h, t.as_bytes());
                h = fnv(h, &[0]);
            }
        }
    }
    fnv(h, &[0xff])
}

fn cmp_prop(a: &PropValue, b: &PropValue) -> Ordering {
    match (a, b) {
        (PropValue::Bool(a), PropValue::Bool(b)) => a.cmp(b),
        (PropValue::Int(a), PropValue::Int(b)) => a.cmp(b),
        (PropValue::Str(a), PropValue::Str(b)) => a.cmp(b),
        _ => {
            let rank = |p: &PropValue| match p {
                PropValue::Bool(_) => 0,
                PropValue::Int(_) => 1,
                PropValue::Str(_) => 2,
            };
            rank(a).cmp(&rank(b))
        }
    }
}

/// Order of block states: name, then properties (already sorted by name).
fn cmp_state(a: &BlockState, b: &BlockState) -> Ordering {
    a.name.cmp(&b.name).then_with(|| {
        for (x, y) in a.properties.iter().zip(&b.properties) {
            let o = x.0.cmp(&y.0).then_with(|| cmp_prop(&x.1, &y.1));
            if o != Ordering::Equal {
                return o;
            }
        }
        a.properties.len().cmp(&b.properties.len())
    })
}

/// The stable order of palette entries: states and properties, then context.
pub(crate) fn cmp_entry(a: &PaletteEntry, b: &PaletteEntry) -> Ordering {
    cmp_state(&a.layer0, &b.layer0)
        .then_with(|| match (&a.layer1, &b.layer1) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(x), Some(y)) => cmp_state(x, y),
        })
        .then_with(|| a.ctx.layer0.cmp(&b.ctx.layer0))
        .then_with(|| a.ctx.layer1.cmp(&b.ctx.layer1))
}

/// Where a column stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Running,
    /// Stopped at a floor.
    Floor,
    /// Reached the bottom without a floor.
    Bottomless,
    /// The world has no chunk here.
    Missing,
}

/// A column mid-scan.
struct Col {
    x: i32,
    z: i32,
    /// The next y to look at.
    y: i32,
    bottom: i32,
    state: State,
    /// The model directly above (`u32::MAX` for air) and its media.
    above_model: u32,
    above_media: u8,
    layers: [(u128, i32); MAX_LAYERS],
    n: u8,
    kept: u8,
    /// True when a partial or tilted cell was skipped for the cap.
    capped: bool,
    dropped: u16,
    /// The key the column waits for; 0 when it waits for none.
    need: u128,
    /// The y of the first non-air cell met, the one the biome is read at.
    top: Option<i32>,
}

/// What a pass over the columns reads.
pub(crate) struct View<'a> {
    store: &'a Store,
    states: &'a [BlockState],
    needs: &'a [bool],
    rules: &'a dyn CellRules,
    entries: &'a HashMap<u128, Entry, KeyBuild>,
}

impl<'a> View<'a> {
    /// The view of `store` with what `classes` holds.
    pub(crate) fn new(store: &'a Store, classes: &'a ClassTable, rules: &'a dyn CellRules) -> Self {
        View {
            store,
            states: &classes.states,
            needs: &classes.needs,
            rules,
            entries: &classes.entries,
        }
    }

    /// The key of the cell at (x, y, z), 0 for air. With `drop1`, layer 1 is left out.
    pub(crate) fn key(&self, x: i32, y: i32, z: i32, drop1: bool) -> u128 {
        let [a0, a1] = self.store.ids(x, y, z);
        if a0 == 0 && a1 == 0 {
            return 0;
        }
        // Layer 1 alone is drawn as layer 0.
        let (l0, mut l1) = if a0 == 0 { (a1, 0) } else { (a0, a1) };
        if drop1 {
            l1 = 0;
        }
        let (mut c0, mut c1) = (0, 0);
        if self.needs[l0 as usize] || self.needs[l1 as usize] {
            let lookup = |dx: i32, dy: i32, dz: i32| -> Cell<'_> {
                let [b0, b1] = self.store.ids(x + dx, y + dy, z + dz);
                [self.state(b0), self.state(b1)]
            };
            let ctx = self.rules.context(
                [x, y, z],
                &self.states[l0 as usize],
                self.state(l1),
                &lookup,
            );
            c0 = ctx.layer0;
            c1 = if l1 == 0 { 0 } else { ctx.layer1 };
        }
        pack(l0, l1, c0, c1)
    }

    fn state(&self, id: u32) -> Option<&BlockState> {
        (id != 0).then(|| &self.states[id as usize])
    }
}

/// Every column of the region (rx, rz) at its first y.
fn start_columns(store: &Store, start: ScanStart, rx: i32, rz: i32) -> Vec<Col> {
    let (ox, oz) = (rx * REGION_BLOCKS as i32, rz * REGION_BLOCKS as i32);
    (0..REGION_COLUMNS)
        .into_par_iter()
        .map(|i| {
            let (x, z) = (
                ox + (i % REGION_BLOCKS) as i32,
                oz + (i / REGION_BLOCKS) as i32,
            );
            let span = store.span(x, z);
            let bottom = span.map_or(0, |s| s.1);
            // Below the bottom, the column ends at once with no layer.
            let y = span
                .and_then(|s| start_y(store, x, z, s, start))
                .unwrap_or(bottom - 1);
            Col {
                x,
                z,
                y,
                bottom,
                state: if store.has_chunk(x, z) {
                    State::Running
                } else {
                    State::Missing
                },
                above_model: u32::MAX,
                above_media: 0,
                layers: [(0, 0); MAX_LAYERS],
                n: 0,
                kept: 0,
                capped: false,
                dropped: 0,
                need: 0,
                top: None,
            }
        })
        .collect()
}

/// Goes on with every running column.
fn pass(cols: &mut [Col], view: &View<'_>) {
    cols.par_iter_mut()
        .filter(|c| c.state == State::Running)
        .for_each(|c| run(c, view));
}

/// The columns of a kept region from `start`, when every cell key it meets is in `classes`;
/// `None` when one is not.
pub(crate) fn kept_columns(
    store: &Store,
    grids: &[Option<Box<dyn BiomeGrid>>],
    start: ScanStart,
    (rx, rz): (i32, i32),
    rules: &dyn CellRules,
    classes: &ClassTable,
) -> Result<Option<RegionColumns>, WorldError> {
    let mut cols = start_columns(store, start, rx, rz);
    pass(&mut cols, &View::new(store, classes, rules));
    if cols.iter().any(|c| c.state == State::Running) {
        return Ok(None);
    }
    assemble(rx, rz, &cols, grids, classes, ScanStats::default()).map(Some)
}

/// Goes on with a column until it finishes or meets a key that is not in the table.
fn run(col: &mut Col, view: &View<'_>) {
    col.need = 0;
    loop {
        if col.y < col.bottom {
            col.state = State::Bottomless;
            return;
        }
        let (x, y, z) = (col.x, col.y, col.z);
        let key = view.key(x, y, z, false);
        if key == 0 {
            col.above_model = u32::MAX;
            col.above_media = 0;
            col.y = view.store.next_y(x, y, z);
            continue;
        }
        col.top.get_or_insert(y);
        let Some(&entry) = view.entries.get(&key) else {
            col.need = key;
            return;
        };
        let info = entry.info;
        let has_above = col.above_model != u32::MAX;
        // Rule c: the same medium, or the same model without one, as the cell above.
        if has_above
            && (info.all & col.above_media != 0
                || (entry.model.0 == col.above_model && info.media == 0))
        {
            col.above_model = entry.model.0;
            col.above_media = info.media;
            col.y -= 1;
            continue;
        }
        let (mut used_key, mut used) = (key, info);
        if has_above && info.media & col.above_media != 0 && unpack(key).1 != 0 {
            // Only some parts are in the medium above: the cell again without layer 1.
            let dropped = view.key(x, y, z, true);
            let Some(e2) = view.entries.get(&dropped) else {
                col.need = dropped;
                return;
            };
            (used_key, used) = (dropped, e2.info);
        }
        // Partial and tilted cells past the cap are skipped; the floor is still looked for.
        let full = usize::from(col.n) >= MAX_LAYERS - 1;
        match used.class {
            Class::Empty => {}
            Class::Tilted | Class::Partial if full => col.capped = true,
            Class::Tilted => {
                let below = view.key(x, y - 1, z, false);
                let floor_below = if below == 0 {
                    false
                } else {
                    match view.entries.get(&below) {
                        Some(b) => b.info.class == Class::Floor,
                        None => {
                            col.need = below;
                            return;
                        }
                    }
                };
                if floor_below {
                    col.layers[col.n as usize] = (used_key, y);
                    col.n += 1;
                    col.kept += 1;
                } else {
                    col.dropped += 1;
                }
            }
            Class::Partial => {
                col.layers[col.n as usize] = (used_key, y);
                col.n += 1;
            }
            Class::Floor => {
                col.layers[col.n as usize] = (used_key, y);
                col.n += 1;
                col.state = State::Floor;
                return;
            }
        }
        col.above_model = entry.model.0;
        col.above_media = info.media;
        col.y -= 1;
    }
}

/// The class of an icon.
fn class_of(icon: &Icon) -> Class {
    // Seen from above by the fine rays only: kept without a floor below, and never ground.
    if icon.fine {
        Class::Partial
    } else if icon.floor {
        Class::Floor
    } else if icon.empty {
        Class::Empty
    } else if icon.tilted {
        Class::Tilted
    } else {
        Class::Partial
    }
}

/// The regions that hold at least one chunk of `dim`, sorted.
pub fn regions_of(source: &dyn WorldSource, dim: Dimension) -> Result<Vec<RegionPos>, WorldError> {
    let set: std::collections::BTreeSet<RegionPos> = source
        .chunks(dim)?
        .into_iter()
        .map(|c| c.region())
        .collect();
    Ok(set.into_iter().collect())
}

/// Runs `f` on a pool of `threads` threads (all cores for `None`).
pub fn with_threads<T: Send>(
    threads: Option<usize>,
    f: impl FnOnce() -> T + Send,
) -> Result<T, String> {
    let Some(n) = threads else {
        return Ok(f());
    };
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(n)
        .build()
        .map_err(|e| e.to_string())?;
    Ok(pool.install(f))
}

/// Scans region (`rx`, `rz`) of `dim`, each column from `start`.
///
/// The chunks of the region and a one-chunk ring around it are read in parallel and dropped when
/// the scan is done. The result does not depend on the number of threads. `classes` keeps what
/// was resolved, so give the same table for all regions of a run.
pub fn scan_region(
    source: &dyn WorldSource,
    dim: Dimension,
    start: ScanStart,
    rx: i32,
    rz: i32,
    models: &mut dyn MapModels,
    classes: &mut ClassTable,
) -> Result<RegionColumns, WorldError> {
    let mut stats = ScanStats::default();
    let started = Instant::now();
    let store = Store::read(source, dim, rx, rz, classes, models.rules())?;
    stats.read = started.elapsed();

    let mut cols = start_columns(&store, start, rx, rz);

    loop {
        stats.rounds += 1;
        let started = Instant::now();
        pass(&mut cols, &View::new(&store, classes, models.rules()));
        stats.scan += started.elapsed();

        let mut wanted: Vec<u128> = cols
            .iter()
            .filter(|c| c.state == State::Running)
            .map(|c| c.need)
            .collect();
        if wanted.is_empty() {
            break;
        }
        wanted.sort_unstable();
        wanted.dedup();
        resolve(&wanted, models, classes, &mut stats);
    }
    drop(store);

    let grids = read_biomes(models.biome_source(), dim, rx, rz)?;
    assemble(rx, rz, &cols, &grids, classes, stats)
}

/// The biomes of the chunks of region (rx, rz), z-major; all `None` without a source.
pub(crate) fn read_biomes(
    source: Option<&dyn BiomeSource>,
    dim: Dimension,
    rx: i32,
    rz: i32,
) -> Result<Vec<Option<Box<dyn BiomeGrid>>>, WorldError> {
    let side = REGION_CHUNKS;
    (0..side * side)
        .into_par_iter()
        .map(|i| match source {
            Some(s) => s.chunk_biomes(
                dim,
                ChunkPos {
                    x: rx * side + i % side,
                    z: rz * side + i / side,
                },
            ),
            None => Ok(None),
        })
        .collect()
}

/// Resolves `keys` serially, then the icons of the models that are new.
pub(crate) fn resolve(
    keys: &[u128],
    models: &mut dyn MapModels,
    classes: &mut ClassTable,
    stats: &mut ScanStats,
) {
    let started = Instant::now();
    let mut resolved: Vec<(u128, ModelId)> = Vec::with_capacity(keys.len());
    let mut fresh: Vec<ModelId> = Vec::new();
    let mut seen: HashSet<ModelId> = HashSet::new();
    for &key in keys {
        let (l0, l1, ctx) = unpack(key);
        let layer0 = &classes.states[l0 as usize];
        let layer1 = (l1 != 0).then(|| &classes.states[l1 as usize]);
        let id = models.model(layer0, layer1, ctx).id;
        if !classes.models.contains_key(&id) && seen.insert(id) {
            fresh.push(id);
        }
        resolved.push((key, id));
    }
    stats.resolve += started.elapsed();

    if !fresh.is_empty() {
        let started = Instant::now();
        // With a split, the first variant's plain part serves for the flags and the classes.
        let (icons, mut splits): (Vec<Icon>, Vec<Vec<SplitIcon>>) = if classes.split {
            let s = models.split_icons(&fresh);
            (s.iter().map(|v| v[0].icon.clone()).collect(), s)
        } else {
            let icons = models.icons(&fresh);
            let n = icons.len();
            (icons, vec![Vec::new(); n])
        };
        stats.icons += started.elapsed();
        assert_eq!(icons.len(), fresh.len(), "one icon per model");
        let registry = models.registry();
        for ((id, icon), split) in fresh.iter().zip(&icons).zip(splits.iter_mut()) {
            // A model with no varying kind needs no split.
            if split.len() == 1 && split[0].terms.is_empty() {
                split.clear();
            }
            let media = registry
                .get(*id)
                .parts
                .iter()
                .map(|p| p.material.medium)
                .collect::<Vec<_>>();
            let info = ModelInfo::new(class_of(icon), media.into_iter());
            classes.models.insert(*id, info);
            // The 1 x 1 level is the whole icon in one texel.
            let top = icon.levels.last().expect("an icon has levels");
            classes.tops.insert(*id, (top.acc[0], top.left[0]));
            classes.looks.insert(
                *id,
                std::sync::Arc::new(crate::table::Look {
                    levels: icon.levels.clone(),
                    fallback: icon.fallback,
                    tilted: icon.tilted,
                    top: icon.top,
                    cover: icon.cover,
                    water: info.is_water(),
                    split: std::mem::take(split),
                }),
            );
        }
    }
    for (key, model) in resolved {
        let info = classes.models[&model];
        classes.entries.insert(key, Entry { model, info });
    }
}

/// Builds the region's palette and layers from the finished columns.
fn assemble(
    rx: i32,
    rz: i32,
    cols: &[Col],
    grids: &[Option<Box<dyn BiomeGrid>>],
    classes: &ClassTable,
    mut stats: ScanStats,
) -> Result<RegionColumns, WorldError> {
    let mut used: Vec<u128> = cols
        .iter()
        .flat_map(|c| c.layers[..usize::from(c.n)].iter().map(|l| l.0))
        .collect();
    used.sort_unstable();
    used.dedup();
    let mut entries: Vec<(PaletteEntry, u128)> = used
        .iter()
        .map(|&key| {
            let (l0, l1, ctx) = unpack(key);
            let entry = PaletteEntry {
                layer0: classes.states[l0 as usize].clone(),
                layer1: (l1 != 0).then(|| classes.states[l1 as usize].clone()),
                ctx,
                class: classes.entries[&key].info.class,
            };
            (entry, key)
        })
        .collect();
    entries.sort_by(|a, b| cmp_entry(&a.0, &b.0));
    let index: HashMap<u128, u32, KeyBuild> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| (e.1, i as u32))
        .collect();

    let mut counts = Vec::with_capacity(cols.len());
    let mut missing = Vec::with_capacity(cols.len());
    let mut layers = Vec::new();
    let mut biomes = Vec::with_capacity(cols.len());
    let mut starts = Vec::with_capacity(cols.len() + 1);
    for (i, c) in cols.iter().enumerate() {
        starts.push(layers.len() as u32);
        let id = match c.top {
            Some(y) => {
                let (lx, lz) = (i % REGION_BLOCKS, i / REGION_BLOCKS);
                let grid = &grids[(lz / 16) * REGION_CHUNKS as usize + lx / 16];
                grid.as_ref().and_then(|g| g.id_at(lx % 16, y, lz % 16))
            }
            None => None,
        };
        biomes.push(match id {
            None => NO_BIOME,
            Some(id) => u16::try_from(id)
                .ok()
                .filter(|&b| b != NO_BIOME)
                .ok_or_else(|| WorldError::Corrupt(format!("biome id {id} does not fit")))?,
        });
        counts.push(c.n);
        missing.push(c.state == State::Missing);
        for &(key, y) in &c.layers[..usize::from(c.n)] {
            layers.push(Layer {
                palette: index[&key],
                y,
            });
        }
        if c.state != State::Missing {
            stats.columns += 1;
            stats.layer_counts[usize::from(c.n)] += 1;
            stats.capped += u64::from(c.capped);
            stats.bottomless += u64::from(c.state == State::Bottomless);
            stats.tilted_kept += u64::from(c.kept);
            stats.tilted_dropped += u64::from(c.dropped);
        }
    }
    starts.push(layers.len() as u32);
    stats.chunks = (stats.columns / 256).min(u64::from((REGION_CHUNKS * REGION_CHUNKS) as u32));
    Ok(RegionColumns {
        region: RegionPos { x: rx, z: rz },
        palette: entries.into_iter().map(|e| e.0).collect(),
        counts,
        missing,
        layers,
        biomes,
        starts,
        stats,
    })
}
