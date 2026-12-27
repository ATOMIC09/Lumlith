//! The isometric view as one picture: drawn tile row by tile row from the top with the view's
//! own tiles, so that a part of the file equals the screen, and written as it goes.

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use iso::{IsoCache, Region, RegionBrick};
use map::{BiomeSource, MapLevel, TILE_PIXELS, TileKey};
use rayon::prelude::*;
use scene::BRICK;
use trace::Watch;
use world::{ChunkPos, Dimension, RegionPos, WorldSource};

use crate::iso_levels::LevelCache;
use crate::iso_loader::{LoadJob, whole_region};
use crate::iso_plane::IsoPlane;
use crate::{
    Error, IsoPace, IsoSettings, IsoTile, IsoTiles, JobState, MAX_PIXELS, OpenWorld, Packs, Stage,
    Tints, other, with_iso_tiles_unless,
};

/// The graphics memory a saving plans for beside the view; what the buffers hold beyond it keeps
/// the whole near 1 GB.
pub const ISO_SAVE_BUDGET: u64 = 960 << 20;
/// What is told when even the nearest tiles do not fit.
const TOO_DENSE: &str = "A part of it is too dense for this size.";
/// The most tiles asked for at once, so that the regions of one stay while it is drawn.
const AT_ONCE: usize = 8;
/// The most regions read at once to find the edges of the land.
const SCANS: usize = 4;

/// The isometric view to be saved as one picture.
#[derive(Clone, Debug)]
pub struct IsoJob {
    /// The look, light, side, cut and dimension, and where region files are kept.
    pub settings: IsoSettings,
    /// The scale.
    pub level: MapLevel,
    /// The area `[u0, v0, u1, v1]` of the picture's plane in pixels of the level, max
    /// exclusive; `None` for all the land of the dimension.
    pub area: Option<[i64; 4]>,
    /// How long one step draws.
    pub step: Duration,
    /// How long the card is left to others after each step.
    pub rest: Duration,
}

/// What a saved picture holds and what it took.
#[derive(Clone, Copy, Debug)]
pub struct IsoSaved {
    /// Width and height.
    pub size: [u32; 2],
    /// The area of the plane in pixels of the level.
    pub area: [i64; 4],
    /// The tiles of the picture.
    pub tiles: u64,
    /// The time to find the edges of the land, and to draw and write.
    pub bounds: Duration,
    pub draw: Duration,
    /// The most graphics memory taken.
    pub card_bytes: u64,
}

/// The chunks along one side of a cell of [`IsoGround`].
const CELL: i32 = 4;

/// Where a dimension has chunks, in cells of [`CELL`] x [`CELL`] of them: coarse enough to plan
/// a picture of a large world between two frames.
#[derive(Clone, Debug, Default)]
pub struct IsoGround(Vec<[i32; 2]>);

impl IsoGround {
    /// Of these chunks.
    pub fn new(chunks: &[ChunkPos]) -> IsoGround {
        let cells = chunks
            .iter()
            .map(|c| [c.x, c.z].map(|v| v.div_euclid(CELL)));
        let cells: std::collections::HashSet<[i32; 2]> = cells.collect();
        IsoGround(cells.into_iter().collect())
    }
}

/// What a picture would hold, told from the chunks alone.
#[derive(Clone, Debug, PartialEq)]
pub struct IsoPlanned {
    /// The area of the plane in pixels of the level; the land's edges are within it.
    pub area: [i64; 4],
    /// The tiles that are drawn for it.
    pub tiles: u64,
    /// The regions that show in it.
    pub regions: Vec<RegionPos>,
}

/// The least rectangle `[u0, v0, u1, v1]` of the plane, in blocks, that holds what it was given.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect([f64; 4]);

impl Rect {
    const NONE: Rect = Rect([
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ]);

    /// Of the box from `min` to `max` of the world.
    fn of_box(plane: IsoPlane, min: [i32; 3], max: [i32; 3]) -> Rect {
        (0..8).fold(Rect::NONE, |rect, corner| {
            let p = std::array::from_fn(|a| {
                f64::from(if corner & (1 << a) == 0 {
                    min[a]
                } else {
                    max[a]
                })
            });
            let [u, v] = plane.to_plane(p);
            rect.with(Rect([u, v, u, v]))
        })
    }

    fn with(self, o: Rect) -> Rect {
        let (a, b) = (self.0, o.0);
        Rect([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ])
    }

    fn holds(self, o: Rect) -> bool {
        self.with(o) == self
    }

    /// The pixels it touches at `level`, max exclusive.
    fn pixels(self, level: MapLevel) -> [i64; 4] {
        let scale = level.pixels_per_block() as f64 / level.blocks_per_pixel() as f64;
        let [u0, v0, u1, v1] = self.0.map(|c| c * scale);
        // A hair's room for corners that fall on a pixel's edge.
        [
            (u0 + 1e-6).floor() as i64,
            (v0 + 1e-6).floor() as i64,
            (u1 - 1e-6).ceil() as i64,
            (v1 - 1e-6).ceil() as i64,
        ]
    }
}

/// Width and height of the picture of `area`.
pub fn iso_picture_pixels(area: [i64; 4]) -> [u64; 2] {
    [0, 1].map(|k| (area[k + 2] - area[k]).max(0) as u64)
}

/// The tiles of `level` that `area` (pixels of the level) touches, as `[x0, z0, x1, z1]`, max
/// exclusive.
fn tile_range(area: [i64; 4]) -> [i64; 4] {
    let side = TILE_PIXELS as i64;
    let [u0, v0, u1, v1] = area;
    [
        u0.div_euclid(side),
        v0.div_euclid(side),
        (u1 - 1).div_euclid(side) + 1,
        (v1 - 1).div_euclid(side) + 1,
    ]
}

/// What a picture of the side `yaw` at `level` would hold, told from the ground with blocks
/// from height `low` to `high`: all of it, or what of it lies in `within`. `None` when there is
/// nothing.
pub fn iso_planned(
    yaw: f64,
    level: MapLevel,
    (low, high): (i32, i32),
    ground: &IsoGround,
    within: Option<[i64; 4]>,
) -> Option<IsoPlanned> {
    let plane = IsoPlane::new(yaw);
    // Far tiles are drawn from the tiles of a nearer level.
    let drawn = level.blocks_per_pixel().min(crate::iso_far::FAR / 2);
    let shrink = (level.blocks_per_pixel() / drawn) as i64;
    let mut all = Rect::NONE;
    let mut tiles = std::collections::HashSet::new();
    let mut regions = std::collections::BTreeSet::new();
    let side = CELL * 16;
    for &[cx, cz] in &ground.0 {
        let (x, z) = (cx * side, cz * side);
        let rect = Rect::of_box(plane, [x, low, z], [x + side, high, z + side]);
        let [u0, v0, u1, v1] = rect.pixels(level);
        let (u0, v0, u1, v1) = match within {
            Some(w) => (u0.max(w[0]), v0.max(w[1]), u1.min(w[2]), v1.min(w[3])),
            None => (u0, v0, u1, v1),
        };
        if u1 <= u0 || v1 <= v0 {
            continue;
        }
        all = all.with(rect);
        regions.insert(
            ChunkPos {
                x: cx * CELL,
                z: cz * CELL,
            }
            .region(),
        );
        let [x0, z0, x1, z1] = tile_range([u0, v0, u1, v1].map(|p| p * shrink));
        for tz in z0..z1 {
            tiles.extend((x0..x1).map(|tx| (tx, tz)));
        }
    }
    if tiles.is_empty() {
        return None;
    }
    Some(IsoPlanned {
        area: within.unwrap_or_else(|| all.pixels(level)),
        tiles: tiles.len() as u64,
        regions: regions.into_iter().collect(),
    })
}

/// How many of `regions` have their file, and their file of light levels, in the folder `dir`.
pub fn iso_regions_kept(
    dir: &Path,
    dim: Dimension,
    cut: Option<i32>,
    regions: &[RegionPos],
) -> [u64; 2] {
    // The stamp is not part of the names.
    let cache = IsoCache::new(dir, Vec::new(), cut, iso::MARGIN);
    let levels = LevelCache::new(cache.clone(), Vec::new(), cut);
    let kept = regions.iter().filter(|&&r| cache.path(dim, r).is_file());
    let lit = regions.iter().filter(|&&r| levels.has(dim, r));
    [kept.count() as u64, lit.count() as u64]
}

/// About how long saving `planned` takes, from what was measured: `kept` as
/// [`iso_regions_kept`] tells it, `fancy` when light levels are needed. `None` when something
/// that is needed was never measured.
pub fn iso_seconds(
    pace: IsoPace,
    planned: &IsoPlanned,
    [kept, lit]: [u64; 2],
    fancy: bool,
) -> Option<f64> {
    let regions = planned.regions.len() as u64;
    let part = |n: u64, each: Option<f64>| match n {
        0 => Some(0.0),
        n => each.map(|s| s * n as f64),
    };
    let unlit = if fancy { regions - lit } else { 0 };
    // Every region is read for the edges and again for its tiles, or scanned and then read.
    let reads = (regions + kept) as f64 * pace.read.unwrap_or(0.0);
    let tiles = planned.tiles as f64 * pace.tile?;
    Some(tiles + reads + part(regions - kept, pace.scan)? + part(unlit, pace.lit)?)
}

/// Grows `land` to hold the blocks of `region`.
fn add_land(plane: IsoPlane, region: &Region, land: &mut Rect) {
    let [gx, gy, gz] = region.grid();
    let low = region.bbox().min;
    let side = BRICK as i32;
    for by in 0..gy {
        for bz in 0..gz {
            for bx in 0..gx {
                let brick = region.brick(bx, by, bz);
                if matches!(brick, RegionBrick::Empty) {
                    continue;
                }
                let at = [bx, by, bz].map(|b| b as i32 * side);
                let min: [i32; 3] = std::array::from_fn(|a| low[a] + at[a]);
                let whole = Rect::of_box(plane, min, min.map(|m| m + side));
                // Most bricks lie within what is there already.
                if land.holds(whole) {
                    continue;
                }
                match brick {
                    RegionBrick::Uniform(0) => {}
                    RegionBrick::Stored(cells) => {
                        // The cells are x fastest, then z, then y; one box per column.
                        for column in 0..BRICK * BRICK {
                            let filled = |y: &usize| cells[y * BRICK * BRICK + column] != 0;
                            let Some(first) = (0..BRICK).find(filled) else {
                                continue;
                            };
                            let last = (0..BRICK).rev().find(filled).unwrap_or(first);
                            let (x, z) = ((column % BRICK) as i32, (column / BRICK) as i32);
                            let from = [min[0] + x, min[1] + first as i32, min[2] + z];
                            let to = [from[0] + 1, min[1] + last as i32 + 1, from[2] + 1];
                            *land = land.with(Rect::of_box(plane, from, to));
                        }
                    }
                    _ => *land = land.with(whole),
                }
            }
        }
    }
}

impl IsoJob {
    /// Saves the picture to `path`; `None` when cancelled, and then, as after an error, no
    /// part of the file is left. Region files made on the way are kept.
    pub fn save(
        &self,
        opened: &OpenWorld,
        packs: &Packs,
        biome_tints: &Tints,
        gpu: &gpu::Gpu,
        path: &Path,
        state: &JobState,
    ) -> Result<Option<IsoSaved>, Error> {
        let started = Instant::now();
        let area = match self.area {
            Some(area) => area,
            None => match self.land(opened, packs, biome_tints, state)? {
                Some(land) => land,
                None => return Ok(None),
            },
        };
        let bounds = started.elapsed();
        let [width, height] = iso_picture_pixels(area);
        let pixels = width.saturating_mul(height);
        if pixels == 0 {
            return Err(Error::Other("there is nothing to draw".to_string()));
        }
        if pixels > MAX_PIXELS {
            return Err(Error::ImageTooLarge {
                pixels,
                limit: MAX_PIXELS,
            });
        }
        state.set_stage(Stage::Drawing);
        let size = [width as u32, height as u32];
        let drawing = Instant::now();
        let stop = || state.cancelled();
        let done = with_iso_tiles_unless(
            opened,
            packs,
            biome_tints,
            gpu,
            &self.settings,
            &stop,
            |tiles| {
                tiles.keep_whole();
                let mut peak = 0;
                let written = trace::write_png_rows(path, size, &mut |out| {
                    let written = self.rows(tiles, area, state, out);
                    peak = tiles.stats().peak_bytes;
                    written
                });
                written.map(|whole| whole.then_some(peak))
            },
        )?;
        let Some(peak) = done.transpose().map_err(Error::Other)?.flatten() else {
            return Ok(None);
        };
        let [x0, z0, x1, z1] = tile_range(area);
        Ok(Some(IsoSaved {
            size,
            area,
            tiles: ((x1 - x0) * (z1 - z0)) as u64,
            bounds,
            draw: drawing.elapsed(),
            card_bytes: peak,
        }))
    }

    /// The pixels of the plane that hold all land of the dimension; `None` when cancelled.
    /// Regions without a file are scanned and stored on the way.
    fn land(
        &self,
        opened: &OpenWorld,
        packs: &Packs,
        biome_tints: &Tints,
        state: &JobState,
    ) -> Result<Option<[i64; 4]>, Error> {
        state.set_stage(Stage::Regions);
        let s = &self.settings;
        let view = opened.view_source(packs);
        let source: &dyn WorldSource = &*view;
        let cache = match (&s.cache_dir, packs.cache_stamp(source)) {
            (Some(dir), Some(stamp)) => Some(IsoCache::new(dir, stamp, s.cut, iso::MARGIN)),
            _ => None,
        };
        let chunks = source.chunks(s.dim).map_err(other)?;
        let mut regions: Vec<RegionPos> = chunks.iter().map(|c| c.region()).collect();
        regions.sort_unstable();
        regions.dedup();
        let biomes = opened.biomes();
        let job = LoadJob {
            source,
            packs,
            biome_tints,
            biomes: biomes.as_ref().map(|b| b as &dyn BiomeSource),
            dim: s.dim,
            cut: s.cut,
            cache: cache.as_ref(),
            levels: None,
            threads: s.threads,
        };
        let plane = IsoPlane::new(s.yaw);
        let go = || !state.cancelled();
        let total = regions.len() as u64;
        let count = Mutex::new(0);
        let land = map::with_threads(s.threads, || {
            let one = |&pos: &RegionPos| -> Result<Rect, String> {
                let mut land = Rect::NONE;
                if go() {
                    add_land(plane, &whole_region(&job, pos, &go)?, &mut land);
                }
                let mut count = count.lock().map_err(|e| e.to_string())?;
                *count += 1;
                Watch::progress(state, *count, total);
                Ok(land)
            };
            // A few at a time: each holds a whole region, and a scan uses the threads itself.
            regions.chunks(SCANS).try_fold(Rect::NONE, |all, some| {
                let found: Result<Vec<Rect>, String> = some.par_iter().map(one).collect();
                found.map(|found| found.into_iter().fold(all, Rect::with))
            })
        })
        .map_err(Error::Other)?;
        // A scan that gave up is no error.
        if state.cancelled() {
            return Ok(None);
        }
        let land = land.map_err(Error::Other)?;
        if land == Rect::NONE {
            return Err(Error::Other("there is nothing to draw".to_string()));
        }
        Ok(Some(land.pixels(self.level)))
    }

    /// Draws the rows of tiles from the top and writes their pixels; `false` when cancelled.
    fn rows(
        &self,
        tiles: &mut IsoTiles,
        area: [i64; 4],
        state: &JobState,
        out: &mut dyn std::io::Write,
    ) -> Result<bool, String> {
        let side = TILE_PIXELS as i64;
        let [x0, z0, x1, z1] = tile_range(area);
        let [width, _] = iso_picture_pixels(area);
        let size = [width as usize, TILE_PIXELS];
        let sky = tiles.sky();
        let total = ((x1 - x0) * (z1 - z0)) as u64;
        let at_once = if self.level.blocks_per_pixel() < crate::iso_far::FAR {
            AT_ONCE
        } else {
            1
        };
        let mut done = 0;
        let mut band = Vec::new();
        Watch::progress(state, 0, total);
        for tz in z0..z1 {
            let top = tz * side;
            let rows = area[1].max(top)..area[3].min(top + side);
            let high = (rows.end - rows.start) as usize;
            band.clear();
            band.extend(sky.iter().cycle().take(size[0] * high * 3));
            let mut waiting: Vec<TileKey> = (x0..x1)
                .map(|tx| TileKey {
                    level: self.level,
                    x: tx as i32,
                    z: tz as i32,
                })
                .collect();
            // Those that do not fit are drawn once the others are done.
            let mut big = Vec::new();
            while !waiting.is_empty() {
                if state.cancelled() {
                    return Ok(false);
                }
                let asked = &waiting[..waiting.len().min(at_once)];
                tiles.step(asked, self.step).map_err(|e| e.to_string())?;
                let mut failed = None;
                waiting.retain(|&key| match tiles.tile(key) {
                    IsoTile::Finished(_) => {
                        match tiles.read_tile(key) {
                            Ok(Some(rgba)) => {
                                let at = [i64::from(key.x) * side - area[0], top - rows.start];
                                paste(&mut band, [size[0], high], at, &rgba);
                            }
                            Ok(None) => {}
                            Err(e) => failed = Some(e.to_string()),
                        }
                        tiles.take(key);
                        done += 1;
                        false
                    }
                    IsoTile::TooLarge => {
                        big.push(key);
                        false
                    }
                    _ => true,
                });
                if let Some(e) = failed {
                    return Err(e);
                }
                Watch::progress(state, done, total);
                if !self.rest.is_zero() {
                    std::thread::sleep(self.rest);
                }
            }
            for key in big {
                let Some(rgba) = self.in_quarters(tiles, key, state)? else {
                    return Ok(false);
                };
                let at = [i64::from(key.x) * side - area[0], top - rows.start];
                paste(&mut band, [size[0], high], at, &rgba);
                done += 1;
                Watch::progress(state, done, total);
            }
            out.write_all(&band).map_err(|e| e.to_string())?;
        }
        Ok(!state.cancelled())
    }

    /// The pixels of a tile whose regions do not fit together: its four tiles of the next
    /// nearer level, each of which needs fewer, scaled down as far tiles are. `None` when
    /// cancelled.
    fn in_quarters(
        &self,
        tiles: &mut IsoTiles,
        key: TileKey,
        state: &JobState,
    ) -> Result<Option<Vec<u8>>, String> {
        let level = crate::iso_far::nearer(key.level).ok_or(TOO_DENSE)?;
        // A far tile is made of its four anyway; another one is not to look smoother than
        // those beside it.
        let was = crate::iso_far::children(key)
            .is_none()
            .then(|| tiles.quarter_samples());
        let mut into = vec![0; TILE_PIXELS * TILE_PIXELS * 4];
        let mut whole = true;
        for (at, part) in crate::iso_far::quarters(key, level).into_iter().enumerate() {
            match self.one_tile(tiles, part, state)? {
                Some(Some(rgba)) => crate::iso_far::shrink_into(&mut into, at, &rgba),
                Some(None) => crate::iso_far::fill_quarter(&mut into, at, tiles.sky()),
                None => {
                    whole = false;
                    break;
                }
            }
        }
        if let Some(was) = was {
            tiles.restore_samples(was);
        }
        Ok(whole.then_some(into))
    }

    /// Draws one tile to its end, in quarters if it does not fit; `None` when cancelled, and
    /// `Some(None)` when nothing shows in it.
    #[allow(clippy::type_complexity)]
    fn one_tile(
        &self,
        tiles: &mut IsoTiles,
        key: TileKey,
        state: &JobState,
    ) -> Result<Option<Option<Vec<u8>>>, String> {
        loop {
            if state.cancelled() {
                return Ok(None);
            }
            tiles.step(&[key], self.step).map_err(|e| e.to_string())?;
            if !self.rest.is_zero() {
                std::thread::sleep(self.rest);
            }
            match tiles.tile(key) {
                IsoTile::Finished(_) => {
                    let rgba = tiles.read_tile(key).map_err(|e| e.to_string())?;
                    tiles.take(key);
                    return Ok(Some(rgba));
                }
                IsoTile::TooLarge => {
                    return Ok(self.in_quarters(tiles, key, state)?.map(Some));
                }
                _ => {}
            }
        }
    }
}

/// Puts the drawn pixels of a tile's RGBA bytes into the RGB rows of `size`, its left top
/// corner at `at`.
fn paste(rows: &mut [u8], size: [usize; 2], [left, top]: [i64; 2], rgba: &[u8]) {
    let side = TILE_PIXELS as i64;
    let width = size[0] as i64;
    for y in top.max(0)..(top + side).min(size[1] as i64) {
        for x in left.max(0)..(left + side).min(width) {
            let from = (((y - top) * side + (x - left)) * 4) as usize;
            let to = ((y * width + x) * 3) as usize;
            if rgba[from + 3] != 0 {
                rows[to..to + 3].copy_from_slice(&rgba[from..from + 3]);
            }
        }
    }
}

#[cfg(test)]
mod tests;
