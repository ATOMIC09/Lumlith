//! The map as tiles for a view that moves: regions are loaded and painted in short steps, and
//! the tiles are kept.

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bedrock::tints::BiomeTints;
use blocks::surface::TintColours;
use map::{RegionStore, ScanStart, TileKey};
use world::{Dimension, RegionPos};

use crate::map_job::{Setup, add_region, shade_options, with_models};
use crate::{Error, MapShade, OpenWorld, Packs, other};

/// The tiles kept, over all levels; more only when more are wanted at once.
pub const TILE_CACHE: usize = 256;

/// The uploaded regions kept on the GPU.
const UPLOADED: usize = 4;

/// What map tiles are drawn with; the fields mean what they do in [`crate::MapJob`].
#[derive(Clone, Debug)]
pub struct TileSettings {
    /// The dimension.
    pub dim: Dimension,
    /// Where each column scan starts.
    pub start: ScanStart,
    /// `None` for the plain map.
    pub shade: Option<MapShade>,
    /// What empty columns are drawn as.
    pub empty: map::Empty,
    /// Tint each column from the world's biomes, where it has any.
    pub column_tints: bool,
    /// The tint colours used where no column tint applies.
    pub tint_colours: TintColours,
    /// Where the cache files go; `None` for no cache.
    pub cache_dir: Option<PathBuf>,
    /// The CPU threads; `None` for all cores.
    pub threads: Option<usize>,
}

/// How far one tile is.
#[derive(Clone)]
pub enum Tile {
    /// Nothing is painted, or the tile was never wanted or was dropped.
    Waiting,
    /// Some of its regions are painted.
    Partly(Arc<gpu::MapTile>),
    /// All of its regions are painted; no tile when no region exists there.
    Finished(Option<Arc<gpu::MapTile>>),
}

/// What [`MapTiles`] has done so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TileStats {
    /// Calls of [`MapTiles::step`].
    pub steps: u64,
    /// Region cache files read.
    pub read: u64,
    /// Regions scanned.
    pub scanned: u64,
    /// Regions uploaded to the GPU.
    pub uploaded: u64,
    /// Paints of one region into one tile.
    pub painted: u64,
    /// Time of cache reads.
    pub load: Duration,
    /// Time of the scans.
    pub scan: Duration,
    /// Time to resolve palettes and make their icons.
    pub resolve: Duration,
    /// Time to pack and upload regions.
    pub upload: Duration,
    /// Time of the paints.
    pub paint: Duration,
    /// The longest single paint.
    pub longest_paint: Duration,
}

/// A tile in the cache.
struct Entry {
    /// The existing regions of the tile that are not painted yet.
    remaining: Vec<RegionPos>,
    /// Made at the first paint.
    tile: Option<Arc<gpu::MapTile>>,
}

/// Which values to keep: at most `limit`, dropping the one wanted longest ago.
struct Cache<K, V> {
    limit: usize,
    /// Each value with the time it was last wanted.
    entries: HashMap<K, (u64, V)>,
    clock: u64,
}

impl<K: Copy + Eq + Hash, V> Cache<K, V> {
    fn new(limit: usize) -> Cache<K, V> {
        Cache {
            limit,
            entries: HashMap::new(),
            clock: 0,
        }
    }

    /// Marks `wanted`, most urgent first, as wanted now, making the missing values; then drops
    /// others down to the limit. Nothing of `wanted` is dropped.
    fn want(&mut self, wanted: &[K], mut make: impl FnMut(K) -> V) {
        let before = self.clock;
        // Backwards, so that the least urgent of a call is the oldest of it.
        for &key in wanted.iter().rev() {
            self.clock += 1;
            let entry = self.entries.entry(key).or_insert_with(|| (0, make(key)));
            entry.0 = self.clock;
        }
        while self.entries.len() > self.limit {
            let oldest = self
                .entries
                .iter()
                .filter(|(_, e)| e.0 <= before)
                .min_by_key(|(_, e)| e.0)
                .map(|(&k, _)| k);
            let Some(key) = oldest else {
                break;
            };
            self.entries.remove(&key);
        }
    }

    fn get(&self, key: &K) -> Option<&V> {
        self.entries.get(key).map(|e| &e.1)
    }

    fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.entries.get_mut(key).map(|e| &mut e.1)
    }
}

/// The tiles of one map of one world, made step by step; see [`with_map_tiles`].
pub struct MapTiles<'a> {
    store: RegionStore<'a>,
    painter: gpu::MapPainter,
    tinted: bool,
    tiles: Cache<TileKey, Entry>,
    /// The regions on the GPU by position and pixels per block, the oldest first.
    uploaded: VecDeque<((RegionPos, usize), gpu::MapRegion)>,
    stats: TileStats,
}

/// Sets up the models and caches of a map as a map job does, calls `work` with the tiles on the
/// device `gpu`, and saves the icon cache afterwards.
pub fn with_map_tiles<R: Send>(
    opened: &OpenWorld,
    packs: &Packs,
    biome_tints: &BiomeTints,
    gpu: &gpu::Gpu,
    settings: &TileSettings,
    work: impl FnOnce(&mut MapTiles<'_>) -> R + Send,
) -> Result<R, Error> {
    let tinted = settings.column_tints && opened.biomes().is_some();
    let source = opened.source();
    let setup = Setup {
        start: settings.start,
        column_tints: settings.column_tints,
        tint_colours: settings.tint_colours,
        cache_dir: settings.cache_dir.as_deref(),
        threads: settings.threads,
    };
    let (done, _) = with_models(opened, packs, biome_tints, &setup, |models, cache| {
        let store = RegionStore::new(
            source,
            models,
            cache,
            settings.dim,
            settings.start,
            settings.shade.is_some(),
            tinted,
        )
        .map_err(other)?;
        let shade = settings.shade.map(shade_options);
        let mut tiles = MapTiles {
            store,
            painter: gpu::MapPainter::new(gpu, shade, settings.empty),
            tinted,
            tiles: Cache::new(TILE_CACHE),
            uploaded: VecDeque::new(),
            stats: TileStats::default(),
        };
        Ok(work(&mut tiles))
    })?;
    done
}

impl MapTiles<'_> {
    /// One short round towards the tiles `wanted`, most urgent first; true while one of them is
    /// unfinished. Another list may be given each time: the tiles left out keep what they have.
    pub fn step(&mut self, wanted: &[TileKey]) -> Result<bool, Error> {
        self.stats.steps += 1;
        let store = &self.store;
        self.tiles.want(wanted, |key| Entry {
            remaining: key
                .regions()
                .into_iter()
                .filter(|&r| store.exists(r))
                .collect(),
            tile: None,
        });
        // Regions still on the GPU need no load.
        for region in self.lacked(wanted) {
            self.paint_uploaded(region, wanted)?;
        }
        let lacked = self.lacked(wanted);
        if lacked.is_empty() {
            return Ok(false);
        }
        for region in self.store.advance(&lacked).map_err(other)? {
            self.upload_and_paint(region, wanted)?;
        }
        Ok(!self.lacked(wanted).is_empty())
    }

    /// How far the tile `key` is.
    pub fn tile(&self, key: TileKey) -> Tile {
        match self.tiles.get(&key) {
            None => Tile::Waiting,
            Some(e) if e.remaining.is_empty() => Tile::Finished(e.tile.clone()),
            Some(e) => e.tile.clone().map_or(Tile::Waiting, Tile::Partly),
        }
    }

    /// The RGBA bytes of a tile, row by row; alpha is 0 where nothing is drawn.
    pub fn read_tile(&self, tile: &gpu::MapTile) -> Result<Vec<u8>, Error> {
        self.painter.read_tile(tile).map_err(Error::Other)
    }

    /// The counts and times so far.
    pub fn stats(&self) -> TileStats {
        let store = self.store.stats();
        TileStats {
            read: store.read,
            scanned: store.scanned,
            load: store.load,
            scan: store.scan,
            resolve: store.resolve,
            ..self.stats
        }
    }

    /// The regions the unfinished tiles of `wanted` lack, in their order, each once.
    fn lacked(&self, wanted: &[TileKey]) -> Vec<RegionPos> {
        let mut seen = HashSet::new();
        wanted
            .iter()
            .filter_map(|key| self.tiles.get(key))
            .flat_map(|e| e.remaining.iter().copied())
            .filter(|&r| seen.insert(r))
            .collect()
    }

    /// Paints an uploaded region into the wanted tiles that lack it and have its texel size.
    fn paint_uploaded(&mut self, region: RegionPos, wanted: &[TileKey]) -> Result<(), Error> {
        for ((position, pixels_per_block), uploaded) in &self.uploaded {
            if *position != region {
                continue;
            }
            for &key in wanted {
                if key.level.pixels_per_block() != *pixels_per_block {
                    continue;
                }
                let Some(entry) = self.tiles.get_mut(&key) else {
                    continue;
                };
                if !entry.remaining.contains(&region) {
                    continue;
                }
                let tile = entry
                    .tile
                    .get_or_insert_with(|| Arc::new(self.painter.new_tile()));
                let seconds = self
                    .painter
                    .paint(uploaded, key, tile)
                    .map_err(Error::Other)?;
                let time = Duration::from_secs_f64(seconds);
                self.stats.painted += 1;
                self.stats.paint += time;
                self.stats.longest_paint = self.stats.longest_paint.max(time);
                entry.remaining.retain(|&r| r != region);
            }
        }
        Ok(())
    }

    /// Uploads a ready region at each texel size the wanted tiles lack it at, and paints it.
    fn upload_and_paint(&mut self, region: RegionPos, wanted: &[TileKey]) -> Result<(), Error> {
        // One level of each texel size still lacking.
        while let Some(level) = wanted.iter().find_map(|key| {
            let lacks = self
                .tiles
                .get(key)
                .is_some_and(|e| e.remaining.contains(&region));
            lacks.then_some(key.level)
        }) {
            let started = Instant::now();
            // Room is made first, so that no more regions are on the GPU than are kept.
            if self.uploaded.len() == UPLOADED {
                self.uploaded.pop_front();
            }
            let (painter, tinted) = (&self.painter, self.tinted);
            let mut uploaded = None;
            self.store.visit(region, &mut |loaded, models| {
                let mut scene = gpu::MapScene::new();
                uploaded = Some(
                    add_region(&mut scene, tinted, loaded, models)
                        .and_then(|()| painter.upload(&scene, level)),
                );
            });
            let uploaded = uploaded
                .ok_or_else(|| Error::Other("a ready region cannot be visited".to_string()))?
                .map_err(Error::Other)?;
            self.stats.uploaded += 1;
            self.stats.upload += started.elapsed();
            self.uploaded
                .push_back(((region, level.pixels_per_block()), uploaded));
            self.paint_uploaded(region, wanted)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The keys kept, sorted.
    fn keys(cache: &Cache<u32, u32>) -> Vec<u32> {
        let mut keys: Vec<u32> = cache.entries.keys().copied().collect();
        keys.sort_unstable();
        keys
    }

    #[test]
    fn the_one_wanted_longest_ago_is_dropped() {
        let mut cache = Cache::new(3);
        cache.want(&[1, 2, 3], |k| k);
        assert_eq!(keys(&cache), [1, 2, 3]);
        cache.want(&[1], |k| k);
        // Of 2 and 3, wanted together, the less urgent 3 goes first.
        cache.want(&[4], |k| k);
        assert_eq!(keys(&cache), [1, 2, 4]);
        cache.want(&[5], |k| k);
        assert_eq!(keys(&cache), [1, 4, 5]);
    }

    #[test]
    fn a_value_is_made_once_while_it_stays() {
        let mut cache = Cache::new(2);
        let mut made = Vec::new();
        for wanted in [[1, 2], [2, 1], [1, 1]] {
            cache.want(&wanted, |k| {
                made.push(k);
                k
            });
        }
        made.sort_unstable();
        assert_eq!(made, [1, 2]);
    }

    #[test]
    fn what_is_wanted_is_never_dropped() {
        let mut cache = Cache::new(2);
        cache.want(&[1], |k| k);
        cache.want(&[2, 3, 4, 5], |k| k);
        assert_eq!(keys(&cache), [2, 3, 4, 5]);
        cache.want(&[6], |k| k);
        assert_eq!(keys(&cache), [2, 6]);
    }
}
