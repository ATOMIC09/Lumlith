//! A Bedrock world folder as a `WorldSource`.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

use rayon::prelude::*;
use world::{Biomes, Bounds, Chunk, ChunkPos, Dimension, WorldError, WorldSource};

use crate::db::table::{Kind, Table};
use crate::db::{Db, DbStats, Entry, Location};
use crate::key::{
    ACTOR_PREFIX, ChunkKey, TAG_BLOCK_ENTITIES, TAG_DATA_2D, TAG_DATA_3D, TAG_ENTITIES,
    TAG_SUBCHUNK, TAG_VERSION, parse_chunk_key, parse_entity_list_key,
};
use crate::level::LevelDat;
use crate::maps;
use crate::nbt::Tag;
use crate::player::{LOCAL_PLAYER, player_of};
use crate::snapshot::Hold;
use crate::subchunk::decode_subchunk;

/// The dimensions in listing order.
const DIMENSIONS: [Dimension; 3] = [Dimension::Overworld, Dimension::Nether, Dimension::End];

/// Where the records of one chunk are in the database.
#[derive(Clone, Debug, Default)]
pub struct ChunkRecords {
    /// The chunk version record.
    pub version: Option<Entry>,
    /// The 3D data record (heights and biomes).
    pub data_3d: Option<Entry>,
    /// The old 2D data record (heights and one biome id per column).
    pub data_2d: Option<Entry>,
    /// Sub-chunk records, sorted by index.
    pub subchunks: Vec<(i8, Entry)>,
    /// The block entity record.
    pub block_entities: Option<Entry>,
    /// The entity record of older worlds.
    pub entities: Option<Entry>,
    /// Count of other chunk-tag records.
    pub other: u32,
}

/// Counts for one dimension.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DimStats {
    /// Chunks listed.
    pub chunks: usize,
    /// Chunks with a version record.
    pub with_version: usize,
    /// Chunks with at least one sub-chunk record.
    pub with_subchunks: usize,
    /// All sub-chunk records.
    pub subchunk_records: usize,
}

/// Counts from `BedrockWorld::for_each_subchunk`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanSummary {
    /// Sub-chunk records passed to the callback.
    pub visited: u64,
    /// Table data blocks that were skipped because they are damaged.
    pub bad_blocks: u64,
}

/// What is known about one dimension.
#[derive(Default)]
struct DimData {
    chunks: BTreeMap<ChunkPos, ChunkRecords>,
    /// Lowest and highest sub-chunk index over all chunks.
    index_range: Option<(i8, i8)>,
}

/// An opened Bedrock world folder.
pub struct BedrockWorld {
    level_name: Option<String>,
    version_name: Option<String>,
    db: Arc<Db>,
    db_stats: DbStats,
    dims: [DimData; 3],
    /// The records that list the entities of a chunk.
    entity_lists: HashMap<(Dimension, ChunkPos), Entry>,
    /// The records of single entities, by id.
    actors: HashMap<[u8; 8], Entry>,
    /// The records of the maps, by id.
    maps: Arc<maps::Records>,
    /// `db/CURRENT` and the names and lengths of the other files of `db/`, read once at open.
    stamp: Option<Vec<u8>>,
    spawn: Option<[i32; 2]>,
    player: Option<(Dimension, [i32; 3])>,
}

/// x and z of the spawn point in the root of `level.dat`, if both are int tags.
fn spawn_of(root: &Tag) -> Option<[i32; 2]> {
    match (root.get("SpawnX"), root.get("SpawnZ")) {
        (Some(&Tag::Int(x)), Some(&Tag::Int(z))) => Some([x, z]),
        _ => None,
    }
}

/// The map id of the key of a map record.
fn map_id(key: &[u8]) -> Option<i64> {
    std::str::from_utf8(key.strip_prefix(b"map_")?)
        .ok()?
        .parse()
        .ok()
}

/// Position of a dimension in `DIMENSIONS`.
fn dim_slot(dim: Dimension) -> usize {
    match dim {
        Dimension::Overworld => 0,
        Dimension::Nether => 1,
        Dimension::End => 2,
    }
}

/// Default y range (min, max exclusive) when a dimension has no sub-chunks.
fn default_y(dim: Dimension) -> (i32, i32) {
    match dim {
        Dimension::Overworld => (-64, 320),
        Dimension::Nether => (0, 128),
        Dimension::End => (0, 256),
    }
}

/// The contents of `db/CURRENT`, then the name and length of every other file of `db/` except
/// `LOCK`, sorted by name; `None` when `CURRENT` is unreadable.
fn read_stamp(db_dir: &Path) -> Option<Vec<u8>> {
    let mut bytes = std::fs::read(db_dir.join("CURRENT")).ok()?;
    let mut files: Vec<(String, u64)> = Vec::new();
    for entry in std::fs::read_dir(db_dir).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "LOCK" {
            continue;
        }
        files.push((name, entry.metadata().ok()?.len()));
    }
    files.sort();
    for (name, len) in files {
        bytes.extend_from_slice(name.as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&len.to_le_bytes());
    }
    Some(bytes)
}

impl BedrockWorld {
    /// Opens `world_dir` (with `level.dat` and `db/`), read-only, and lists its chunks.
    pub fn open(world_dir: &Path) -> Result<BedrockWorld, WorldError> {
        BedrockWorld::open_with(world_dir, None)
    }

    /// [`BedrockWorld::open`] of a snapshot copy, which is deleted once nothing reads it.
    pub fn open_snapshot(copy: &Path, hold: Hold) -> Result<BedrockWorld, WorldError> {
        BedrockWorld::open_with(copy, Some(hold))
    }

    fn open_with(world_dir: &Path, hold: Option<Hold>) -> Result<BedrockWorld, WorldError> {
        let level = LevelDat::read(&world_dir.join("level.dat"))?;
        let mut db = Db::open(&world_dir.join("db"))?;
        // The database is what is read later, by the world and by its map records.
        if let Some(hold) = hold {
            db.keep(hold);
        }
        let (index, db_stats) = db.index()?;
        let mut dims: [DimData; 3] = Default::default();
        let mut entity_lists = HashMap::new();
        let mut actors = HashMap::new();
        let mut maps = HashMap::new();
        let mut player = None;
        for (key, entry) in index.iter() {
            // Before the chunk keys: a map's key can have the length and last byte of one.
            if let Some(id) = map_id(key) {
                maps.insert(id, *entry);
                continue;
            }
            if key == LOCAL_PLAYER {
                player = db.value(key, entry).ok().and_then(|v| player_of(&v));
                continue;
            }
            let Some(k) = parse_chunk_key(key) else {
                if let Some(at) = parse_entity_list_key(key) {
                    entity_lists.insert(at, *entry);
                } else if let Some(id) = key.strip_prefix(ACTOR_PREFIX)
                    && let Ok(id) = <[u8; 8]>::try_from(id)
                {
                    actors.insert(id, *entry);
                }
                continue;
            };
            let data = &mut dims[dim_slot(k.dim)];
            let rec = data.chunks.entry(k.pos).or_default();
            match (k.tag, k.subchunk) {
                (TAG_VERSION, _) => rec.version = Some(*entry),
                (TAG_DATA_3D, _) => rec.data_3d = Some(*entry),
                (TAG_DATA_2D, _) => rec.data_2d = Some(*entry),
                (TAG_BLOCK_ENTITIES, _) => rec.block_entities = Some(*entry),
                (TAG_ENTITIES, _) => rec.entities = Some(*entry),
                (TAG_SUBCHUNK, Some(i)) => {
                    rec.subchunks.push((i, *entry));
                    data.index_range = Some(match data.index_range {
                        Some((lo, hi)) => (lo.min(i), hi.max(i)),
                        None => (i, i),
                    });
                }
                _ => rec.other += 1,
            }
        }
        for data in &mut dims {
            for rec in data.chunks.values_mut() {
                rec.subchunks.sort_by_key(|(i, _)| *i);
            }
        }
        let stamp = read_stamp(&world_dir.join("db"));
        let db = Arc::new(db);
        Ok(BedrockWorld {
            maps: maps::Records::open(Arc::clone(&db), maps),
            spawn: spawn_of(&level.root),
            player,
            version_name: level.last_opened_version(),
            level_name: level.level_name,
            db,
            db_stats,
            dims,
            entity_lists,
            actors,
            stamp,
        })
    }

    /// The level name from `level.dat`, if any.
    pub fn level_name(&self) -> Option<&str> {
        self.level_name.as_deref()
    }

    /// The game version that opened the world last, from `level.dat`, if it says.
    pub fn version_name(&self) -> Option<&str> {
        self.version_name.as_deref()
    }

    /// x and z of the spawn point from `level.dat`, if both are there.
    pub fn spawn(&self) -> Option<[i32; 2]> {
        self.spawn
    }

    /// The dimension and block where the player of this world was last, if the world says.
    pub fn player(&self) -> Option<(Dimension, [i32; 3])> {
        self.player
    }

    /// Statistics from reading the database.
    pub fn db_stats(&self) -> &DbStats {
        &self.db_stats
    }

    /// Counts for one dimension.
    pub fn dim_stats(&self, dim: Dimension) -> DimStats {
        let data = &self.dims[dim_slot(dim)];
        let mut stats = DimStats {
            chunks: data.chunks.len(),
            ..DimStats::default()
        };
        for rec in data.chunks.values() {
            if rec.version.is_some() {
                stats.with_version += 1;
            }
            if !rec.subchunks.is_empty() {
                stats.with_subchunks += 1;
            }
            stats.subchunk_records += rec.subchunks.len();
        }
        stats
    }

    /// The records of one chunk, if it is listed.
    pub fn chunk_records(&self, dim: Dimension, pos: ChunkPos) -> Option<&ChunkRecords> {
        self.dims[dim_slot(dim)].chunks.get(&pos)
    }

    /// The listed chunks of a dimension with their records.
    pub(crate) fn records_of(
        &self,
        dim: Dimension,
    ) -> impl Iterator<Item = (&ChunkPos, &ChunkRecords)> {
        self.dims[dim_slot(dim)].chunks.iter()
    }

    /// Every record that lists the entities of a chunk.
    pub(crate) fn entity_lists(&self) -> impl Iterator<Item = ((Dimension, ChunkPos), Entry)> + '_ {
        self.entity_lists.iter().map(|(at, e)| (*at, *e))
    }

    /// The record that lists the entities of a chunk.
    pub(crate) fn entity_list(&self, dim: Dimension, pos: ChunkPos) -> Option<Entry> {
        self.entity_lists.get(&(dim, pos)).copied()
    }

    /// The record of one entity.
    pub(crate) fn actor(&self, id: &[u8; 8]) -> Option<Entry> {
        self.actors.get(id).copied()
    }

    /// The bytes of the record of map `id`, if the world has one that can be read.
    pub(crate) fn map_record(&self, id: i64) -> Option<Vec<u8>> {
        self.maps.record(id)
    }

    /// The underlying database.
    pub fn db(&self) -> &Db {
        &self.db
    }

    /// Reads and decodes one chunk, keeping the sections that decode.
    ///
    /// Returns `None` when the chunk is not listed. Sections that cannot be
    /// read or decoded are left out and come back in the list with their
    /// index. Sections are sorted by y. Biomes are a placeholder for now.
    #[allow(clippy::type_complexity)]
    pub fn read_chunk_checked(
        &self,
        dim: Dimension,
        pos: ChunkPos,
    ) -> Result<Option<(Chunk, Vec<(i8, WorldError)>)>, WorldError> {
        let Some(rec) = self.chunk_records(dim, pos) else {
            return Ok(None);
        };
        let mut sections = Vec::with_capacity(rec.subchunks.len());
        let mut errors = Vec::new();
        for (index, entry) in &rec.subchunks {
            let key = ChunkKey {
                dim,
                pos,
                tag: TAG_SUBCHUNK,
                subchunk: Some(*index),
            }
            .to_bytes();
            let decoded = self
                .db
                .with_value(&key, entry, |bytes| decode_subchunk(bytes, *index))
                .flatten();
            match decoded {
                Ok(section) => sections.push(section),
                Err(e) => errors.push((*index, e)),
            }
        }
        sections.sort_by_key(|s| s.y);
        let chunk = Chunk {
            pos,
            dimension: dim,
            sections,
            biomes: Biomes {
                palette: vec!["unknown".to_string()],
                columns: vec![0; 256],
            },
        };
        Ok(Some((chunk, errors)))
    }

    /// Calls `f(dimension, chunk, section index, value)` once for every live
    /// sub-chunk record of the given dimensions.
    ///
    /// Tables are scanned in parallel, so `f` runs on several threads in no
    /// particular order. A record is live when it is the one the listing
    /// holds for its key; older versions of the same key are skipped.
    pub fn for_each_subchunk<F>(&self, dims: &[Dimension], f: F) -> Result<ScanSummary, WorldError>
    where
        F: Fn(Dimension, ChunkPos, i8, &[u8]) + Sync + Send,
    {
        // The callback argument if the record is a live sub-chunk of a requested dimension.
        let live = |user_key: &[u8], sequence: u64, kind: Kind, loc: Location| {
            if kind != Kind::Put {
                return None;
            }
            let k = parse_chunk_key(user_key)?;
            let index = k.subchunk?;
            if k.tag != TAG_SUBCHUNK || !dims.contains(&k.dim) {
                return None;
            }
            let rec = self.chunk_records(k.dim, k.pos)?;
            let at = rec
                .subchunks
                .binary_search_by_key(&index, |(i, _)| *i)
                .ok()?;
            let entry = &rec.subchunks[at].1;
            // The location is checked too, so records that share a sequence
            // number are still visited once.
            (entry.sequence == sequence && entry.loc == loc).then_some((k.dim, k.pos, index))
        };

        let per_table: Vec<(u64, u64)> = self
            .db
            .table_paths()
            .par_iter()
            .enumerate()
            .map(|(file, path)| {
                let table = Table::open(path)?;
                let mut visited = 0u64;
                let stats = table.scan(|r| {
                    let loc = Location::Table {
                        file: file as u32,
                        block: r.block,
                        entry: r.entry,
                    };
                    if let Some((dim, pos, index)) = live(r.user_key, r.sequence, r.kind, loc) {
                        visited += 1;
                        f(dim, pos, index, r.value);
                    }
                })?;
                Ok((visited, stats.bad_blocks))
            })
            .collect::<Result<_, WorldError>>()?;

        let mut summary = ScanSummary::default();
        for (visited, bad_blocks) in per_table {
            summary.visited += visited;
            summary.bad_blocks += bad_blocks;
        }
        self.db
            .for_each_log_op(|loc, sequence, kind, user_key, value| {
                if let Some((dim, pos, index)) = live(user_key, sequence, kind, loc) {
                    summary.visited += 1;
                    f(dim, pos, index, value);
                }
            });
        Ok(summary)
    }
}

impl WorldSource for BedrockWorld {
    fn stamp(&self) -> Option<Vec<u8>> {
        self.stamp.clone()
    }

    fn dimensions(&self) -> Vec<Dimension> {
        DIMENSIONS
            .into_iter()
            .filter(|d| !self.dims[dim_slot(*d)].chunks.is_empty())
            .collect()
    }

    fn chunks(&self, dim: Dimension) -> Result<Vec<ChunkPos>, WorldError> {
        // BTreeMap order on ChunkPos is (x, z).
        Ok(self.dims[dim_slot(dim)].chunks.keys().copied().collect())
    }

    fn read_chunk(&self, dim: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError> {
        // A bad section is skipped, never fatal.
        Ok(self.read_chunk_checked(dim, pos)?.map(|(chunk, _)| chunk))
    }

    fn bounds(&self, dim: Dimension) -> Result<Option<Bounds>, WorldError> {
        let data = &self.dims[dim_slot(dim)];
        let (Some(first), Some(last)) = (data.chunks.keys().next(), data.chunks.keys().next_back())
        else {
            return Ok(None);
        };
        let (mut min_x, mut max_x) = (first.x, last.x);
        let (mut min_z, mut max_z) = (first.z, first.z);
        for pos in data.chunks.keys() {
            min_x = min_x.min(pos.x);
            max_x = max_x.max(pos.x);
            min_z = min_z.min(pos.z);
            max_z = max_z.max(pos.z);
        }
        let (min_y, max_y) = match data.index_range {
            Some((lo, hi)) => (16 * i32::from(lo), 16 * (i32::from(hi) + 1)),
            None => default_y(dim),
        };
        Ok(Some(Bounds {
            min: ChunkPos { x: min_x, z: min_z },
            max: ChunkPos { x: max_x, z: max_z },
            min_y,
            max_y,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_needs_both_int_tags() {
        let root = |tags: &[(&str, Tag)]| {
            Tag::Compound(
                tags.iter()
                    .map(|(k, v)| (k.to_string(), v.clone()))
                    .collect(),
            )
        };
        let x = ("SpawnX", Tag::Int(-17));
        let z = ("SpawnZ", Tag::Int(68));
        let y = ("SpawnY", Tag::Int(32767));
        assert_eq!(
            spawn_of(&root(&[x.clone(), y.clone(), z.clone()])),
            Some([-17, 68])
        );
        assert_eq!(spawn_of(&root(&[x.clone(), y.clone()])), None);
        assert_eq!(spawn_of(&root(&[y, z.clone()])), None);
        assert_eq!(spawn_of(&root(&[x, ("SpawnZ", Tag::Short(68))])), None);
        assert_eq!(spawn_of(&root(&[("SpawnX", Tag::Long(1)), z])), None);
    }
}
