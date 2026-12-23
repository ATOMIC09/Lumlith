//! A region kept in memory so that its columns can be found again for any height cut without
//! reading the world: as the chunk tables of the scan ([`CutStore`]) or as runs of equal cells
//! ([`CutRuns`]).

use std::collections::HashMap;

use rayon::prelude::*;
use scene::CellRules;
use world::{Dimension, RegionPos, WorldError, WorldSource};

use crate::scan::{
    BiomeGrid, Layer, MapModels, NO_BIOME, PaletteEntry, RegionColumns, ScanStart, ScanStats, View,
    cmp_entry, kept_columns, read_biomes, resolve,
};
use crate::store::{REGION_CHUNKS, Store};
use crate::table::{Class, ClassTable, KeyBuild, ModelInfo, unpack};
use crate::{MAX_LAYERS, REGION_BLOCKS};

/// The chunk tables and biomes of a region, as the scan reads them.
pub struct CutStore {
    store: Store,
    grids: Vec<Option<Box<dyn BiomeGrid>>>,
    region: (i32, i32),
}

impl CutStore {
    /// Reads region (`rx`, `rz`); `classes` must be the table used for its columns later.
    pub fn read(
        source: &dyn WorldSource,
        dim: Dimension,
        (rx, rz): (i32, i32),
        models: &dyn MapModels,
        classes: &mut ClassTable,
    ) -> Result<CutStore, WorldError> {
        let store = Store::read(source, dim, rx, rz, classes, models.rules())?;
        let grids = read_biomes(models.biome_source(), dim, rx, rz)?;
        Ok(CutStore {
            store,
            grids,
            region: (rx, rz),
        })
    }

    /// The bytes of the chunk tables; the biomes are not counted.
    pub fn bytes(&self) -> usize {
        self.store.bytes()
    }

    /// The columns cut at block y `cut`, as [`crate::scan_region`] gives them (without
    /// statistics); `None` when a cell key is not in `classes` yet ([`CutRuns::build`] resolves
    /// all of a region).
    pub fn columns(
        &self,
        cut: i32,
        rules: &dyn CellRules,
        classes: &ClassTable,
    ) -> Result<Option<RegionColumns>, WorldError> {
        kept_columns(
            &self.store,
            &self.grids,
            ScanStart::Cut(cut),
            self.region,
            rules,
            classes,
        )
    }
}

/// The drop cell of a cell without layer 1.
const NO_DROP: u16 = u16::MAX;

/// Equal cells on top of each other.
#[derive(Debug, Clone, Copy)]
struct Run {
    /// The index in `cells`.
    cell: u16,
    top: i16,
    length: u16,
}

impl Run {
    fn bottom(self) -> i32 {
        i32::from(self.top) - i32::from(self.length) + 1
    }
}

/// What the scan asks of a cell: its palette entry, and the entry it has without layer 1.
#[derive(Debug, Clone, Copy)]
struct CellRef {
    full: u16,
    drop: u16,
}

/// What the column rules need of a palette entry.
#[derive(Debug, Clone, Copy)]
struct Rule {
    model: u32,
    info: ModelInfo,
}

/// From block y `top` downward, until the next entry, the biome is `id`.
#[derive(Debug, Clone, Copy)]
struct Biome {
    top: i16,
    id: u16,
}

/// The cell keys of a cell and of the same cell without layer 1 (0 for none).
type Keys = (u128, u128);

/// The runs of one row of columns, with cells numbered within the row.
#[derive(Default)]
struct Row {
    keys: Vec<Keys>,
    runs: Vec<(u32, i16, u16)>,
    /// Per column: the number of runs and of biome entries.
    counts: Vec<(u32, u32)>,
    biomes: Vec<Biome>,
    missing: Vec<bool>,
}

/// The columns of a region as runs of equal cells from the top down, air left out. Thinned runs
/// hold only one column of each square of `step` x `step`, the one near its middle.
pub struct CutRuns {
    region: RegionPos,
    step: usize,
    /// All cell keys of the region, in the order of a scanned palette.
    palette: Vec<PaletteEntry>,
    rules: Vec<Rule>,
    cells: Vec<CellRef>,
    runs: Vec<Run>,
    /// Per column and one past the last: the first run.
    starts: Vec<u32>,
    biomes: Vec<Biome>,
    biome_starts: Vec<u32>,
    missing: Vec<bool>,
}

/// Columns cut at a height, in rows: what a region's columns are made of.
#[derive(Default)]
pub(crate) struct Cut {
    pub(crate) palette: Vec<PaletteEntry>,
    pub(crate) counts: Vec<u8>,
    pub(crate) missing: Vec<bool>,
    pub(crate) layers: Vec<Layer>,
    pub(crate) biomes: Vec<u16>,
}

/// The cells of the row of columns `z` of a region, every `step`th column of it.
fn read_row(kept: &CutStore, view: &View<'_>, z: usize, step: usize) -> Result<Row, WorldError> {
    let store = &kept.store;
    let side = REGION_BLOCKS as i32;
    let (ox, wz) = (kept.region.0 * side, kept.region.1 * side + z as i32);
    let mut row = Row::default();
    let mut index: HashMap<Keys, u32> = HashMap::new();
    for lx in (step / 2..REGION_BLOCKS).step_by(step) {
        let x = ox + lx as i32;
        let (first_run, first_biome) = (row.runs.len(), row.biomes.len());
        row.missing.push(!store.has_chunk(x, wz));
        let grid = &kept.grids[(z / 16) * REGION_CHUNKS as usize + lx / 16];
        if let Some((top, bottom)) = store.span(x, wz) {
            let mut y = top;
            // The keys of the run being made.
            let mut last: Option<Keys> = None;
            while y >= bottom {
                let key = view.key(x, y, wz, false);
                if key == 0 {
                    last = None;
                    y = store.next_y(x, y, wz);
                    continue;
                }
                let drop = if unpack(key).1 == 0 {
                    0
                } else {
                    view.key(x, y, wz, true)
                };
                if last == Some((key, drop)) {
                    row.runs.last_mut().expect("a run is being made").2 += 1;
                } else {
                    let next = row.keys.len() as u32;
                    let cell = *index.entry((key, drop)).or_insert(next);
                    if cell == next {
                        row.keys.push((key, drop));
                    }
                    row.runs.push((cell, y as i16, 1));
                    last = Some((key, drop));
                }
                let id = match grid.as_ref().and_then(|g| g.id_at(lx % 16, y, z % 16)) {
                    None => NO_BIOME,
                    Some(id) => u16::try_from(id)
                        .ok()
                        .filter(|&b| b != NO_BIOME)
                        .ok_or_else(|| {
                            WorldError::Corrupt(format!("biome id {id} does not fit"))
                        })?,
                };
                if row.biomes.len() == first_biome || row.biomes[row.biomes.len() - 1].id != id {
                    row.biomes.push(Biome { top: y as i16, id });
                }
                y -= 1;
            }
        }
        row.counts.push((
            (row.runs.len() - first_run) as u32,
            (row.biomes.len() - first_biome) as u32,
        ));
    }
    Ok(row)
}

/// The number of an entry, when it fits.
fn small(i: usize) -> Result<u16, WorldError> {
    u16::try_from(i)
        .ok()
        .filter(|&i| i != NO_DROP)
        .ok_or_else(|| {
            WorldError::Unsupported("a region has more than 65535 kinds of cell".to_string())
        })
}

impl CutRuns {
    /// Makes the runs of a kept region, resolving every cell key it has (also the keys no scan
    /// from the top meets).
    pub fn build(
        kept: &CutStore,
        models: &mut dyn MapModels,
        classes: &mut ClassTable,
    ) -> Result<CutRuns, WorldError> {
        CutRuns::build_thinned(kept, models, classes, 1)
    }

    /// Like [`CutRuns::build`], for one column of each square of `step` x `step` only (`step` a
    /// power of two): about 1 / `step` squared of the memory, and no other column is walked.
    pub fn build_thinned(
        kept: &CutStore,
        models: &mut dyn MapModels,
        classes: &mut ClassTable,
        step: usize,
    ) -> Result<CutRuns, WorldError> {
        assert!(step.is_power_of_two() && step <= REGION_BLOCKS);
        let side = REGION_BLOCKS / step;
        let rows: Vec<Row> = {
            let view = View::new(&kept.store, classes, models.rules());
            (0..side)
                .into_par_iter()
                .map(|z| read_row(kept, &view, step / 2 + z * step, step))
                .collect::<Result<_, _>>()?
        };

        let mut keys: Vec<u128> = rows
            .iter()
            .flat_map(|r| r.keys.iter().flat_map(|&(a, b)| [a, b]))
            .filter(|&k| k != 0)
            .collect();
        keys.sort_unstable();
        keys.dedup();
        let new: Vec<u128> = keys
            .iter()
            .copied()
            .filter(|k| !classes.entries.contains_key(k))
            .collect();
        resolve(&new, models, classes, &mut ScanStats::default());

        let mut entries: Vec<(PaletteEntry, u128)> = keys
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
        let mut of_key: HashMap<u128, u16, KeyBuild> = HashMap::default();
        let mut rules = Vec::with_capacity(entries.len());
        for (i, (_, key)) in entries.iter().enumerate() {
            of_key.insert(*key, small(i)?);
            let e = classes.entries[key];
            rules.push(Rule {
                model: e.model.0,
                info: e.info,
            });
        }

        let mut cells: Vec<CellRef> = Vec::new();
        let mut of_cell: HashMap<Keys, u16> = HashMap::new();
        let total: usize = rows.iter().map(|r| r.runs.len()).sum();
        let mut runs = Vec::with_capacity(total);
        let mut starts = Vec::with_capacity(side * side + 1);
        let mut biomes = Vec::new();
        let mut biome_starts = Vec::with_capacity(side * side + 1);
        let mut missing = Vec::with_capacity(side * side);
        let (mut run_at, mut biome_at) = (0u32, 0u32);
        for row in rows {
            let mut local = Vec::with_capacity(row.keys.len());
            for k in &row.keys {
                let cell = match of_cell.get(k) {
                    Some(&c) => c,
                    None => {
                        let c = small(cells.len())?;
                        cells.push(CellRef {
                            full: of_key[&k.0],
                            drop: if k.1 == 0 { NO_DROP } else { of_key[&k.1] },
                        });
                        of_cell.insert(*k, c);
                        c
                    }
                };
                local.push(cell);
            }
            for &(cell, top, length) in &row.runs {
                runs.push(Run {
                    cell: local[cell as usize],
                    top,
                    length,
                });
            }
            for &(r, b) in &row.counts {
                starts.push(run_at);
                biome_starts.push(biome_at);
                run_at += r;
                biome_at += b;
            }
            biomes.extend(row.biomes);
            missing.extend(row.missing);
        }
        starts.push(run_at);
        biome_starts.push(biome_at);
        biomes.shrink_to_fit();
        Ok(CutRuns {
            region: RegionPos {
                x: kept.region.0,
                z: kept.region.1,
            },
            step,
            palette: entries.into_iter().map(|e| e.0).collect(),
            rules,
            cells,
            runs,
            starts,
            biomes,
            biome_starts,
            missing,
        })
    }

    /// The bytes of memory the region takes, about.
    pub fn bytes(&self) -> usize {
        let names: usize = self
            .palette
            .iter()
            .map(|e| e.layer0.name.len() + e.layer1.as_ref().map_or(0, |s| s.name.len()))
            .sum();
        self.runs.len() * size_of::<Run>()
            + (self.starts.len() + self.biome_starts.len()) * 4
            + self.biomes.len() * size_of::<Biome>()
            + self.missing.len()
            + self.cells.len() * size_of::<CellRef>()
            + self.palette.len() * (size_of::<PaletteEntry>() + size_of::<Rule>())
            + names
    }

    /// The number of runs and of palette entries.
    pub fn sizes(&self) -> (usize, usize) {
        (self.runs.len(), self.palette.len())
    }

    /// The layers of column `i` cut at `cut`, as (palette entry, y), pushed to `out`: the rules
    /// of the column scan, on runs in place of cells. Returns the y of its highest cell.
    fn column(&self, i: usize, cut: i32, out: &mut Vec<Layer>) -> Option<i32> {
        let runs = &self.runs[self.starts[i] as usize..self.starts[i + 1] as usize];
        let first = runs.partition_point(|r| r.bottom() > cut);
        let top = i32::from(runs.get(first)?.top).min(cut);
        let start = out.len();
        // The model and media of the cell directly above, `None` for air.
        let mut above: Option<(u32, u8)> = None;
        // The lowest y of the run before.
        let mut before = None;
        for (j, run) in runs.iter().enumerate().skip(first) {
            if before != Some(i32::from(run.top) + 1) {
                above = None;
            }
            before = Some(run.bottom());
            let cell = self.cells[usize::from(run.cell)];
            let full = self.rules[usize::from(cell.full)];
            let info = full.info;
            // True when a cell of this run under another of it is skipped.
            let skips_own = info.all & info.media != 0 || info.media == 0;
            let mut y = i32::from(run.top).min(cut);
            while y >= run.bottom() {
                if let Some((model, media)) = above
                    && (info.all & media != 0 || (full.model == model && info.media == 0))
                {
                    above = Some((full.model, info.media));
                    // The rest of the run is under this same model and media.
                    if skips_own {
                        break;
                    }
                    y -= 1;
                    continue;
                }
                let dropped = above.is_some_and(|a| info.media & a.1 != 0) && cell.drop != NO_DROP;
                let used = if dropped { cell.drop } else { cell.full };
                let class = self.rules[usize::from(used)].info.class;
                let held = out.len() - start >= MAX_LAYERS - 1;
                let layer = Layer {
                    palette: u32::from(used),
                    y,
                };
                match class {
                    Class::Empty => {}
                    Class::Tilted | Class::Partial if held => {}
                    Class::Tilted => {
                        let below = if y > run.bottom() {
                            Some(cell.full)
                        } else {
                            runs.get(j + 1)
                                .filter(|n| i32::from(n.top) == y - 1)
                                .map(|n| self.cells[usize::from(n.cell)].full)
                        };
                        if below
                            .is_some_and(|b| self.rules[usize::from(b)].info.class == Class::Floor)
                        {
                            out.push(layer);
                        }
                    }
                    Class::Partial => out.push(layer),
                    Class::Floor => {
                        out.push(layer);
                        return Some(top);
                    }
                }
                above = Some((full.model, info.media));
                // Nothing more can come of the run: its other cells are skipped, or add nothing.
                let full_up = out.len() - start >= MAX_LAYERS - 1;
                if skips_own || (run.length > 1 && full_up && class != Class::Floor) {
                    break;
                }
                y -= 1;
            }
        }
        Some(top)
    }

    /// The columns cut at block y `cut`, as [`crate::scan_region`] gives them (without
    /// statistics). Not for thinned runs.
    pub fn columns(&self, cut: i32) -> RegionColumns {
        assert_eq!(self.step, 1, "thinned runs have not every column");
        let cut = self.cut(cut, REGION_BLOCKS, |x, z| z * REGION_BLOCKS + x);
        RegionColumns::from_parts(
            self.region,
            cut.palette,
            cut.counts,
            cut.missing,
            cut.layers,
            cut.biomes,
            ScanStats::default(),
        )
        .expect("the parts fit")
    }

    /// The column near the middle of each square of `n` x `n` columns, cut at block y `cut`:
    /// 512 / `n` rows of as many. `n` must be the step of thinned runs.
    pub(crate) fn thinned(&self, n: usize, cut: i32) -> Cut {
        assert!(self.step == 1 || self.step == n);
        let side = REGION_BLOCKS / n;
        if self.step == n {
            self.cut(cut, side, |x, z| z * side + x)
        } else {
            self.cut(cut, side, |x, z| {
                (n / 2 + z * n) * REGION_BLOCKS + n / 2 + x * n
            })
        }
    }

    /// Cuts `side` rows of `side` columns; `index` gives the column held for each.
    fn cut(&self, cut: i32, side: usize, index: impl Fn(usize, usize) -> usize + Sync) -> Cut {
        let rows: Vec<Cut> = (0..side)
            .into_par_iter()
            .map(|z| {
                let mut found = Cut::default();
                for x in 0..side {
                    let i = index(x, z);
                    let before = found.layers.len();
                    let top = self.column(i, cut, &mut found.layers);
                    found.counts.push((found.layers.len() - before) as u8);
                    found.missing.push(self.missing[i]);
                    let biomes = &self.biomes
                        [self.biome_starts[i] as usize..self.biome_starts[i + 1] as usize];
                    let id = top.and_then(|y| {
                        let n = biomes.partition_point(|b| i32::from(b.top) >= y);
                        biomes[..n].last().map(|b| b.id)
                    });
                    found.biomes.push(id.unwrap_or(NO_BIOME));
                }
                found
            })
            .collect();

        // The palette of the result holds the entries in use, in the same order.
        let mut used = vec![false; self.palette.len()];
        for l in rows.iter().flat_map(|r| &r.layers) {
            used[l.palette as usize] = true;
        }
        let mut new = vec![0u32; self.palette.len()];
        let mut out = Cut::default();
        for (i, entry) in self.palette.iter().enumerate() {
            if used[i] {
                new[i] = out.palette.len() as u32;
                out.palette.push(entry.clone());
            }
        }
        out.layers
            .reserve_exact(rows.iter().map(|r| r.layers.len()).sum());
        out.counts.reserve_exact(side * side);
        out.missing.reserve_exact(side * side);
        out.biomes.reserve_exact(side * side);
        for row in rows {
            out.counts.extend(row.counts);
            out.missing.extend(row.missing);
            out.biomes.extend(row.biomes);
            out.layers.extend(row.layers.into_iter().map(|l| Layer {
                palette: new[l.palette as usize],
                y: l.y,
            }));
        }
        out
    }
}
