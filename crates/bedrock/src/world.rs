//! A Bedrock world folder as a `WorldSource`.

use std::collections::BTreeMap;
use std::path::Path;

use world::{Bounds, Chunk, ChunkPos, Dimension, WorldError, WorldSource};

use crate::db::{Db, DbStats, Entry};
use crate::key::{TAG_DATA_3D, TAG_SUBCHUNK, TAG_VERSION, parse_chunk_key};
use crate::level::LevelDat;

/// The dimensions in listing order.
const DIMENSIONS: [Dimension; 3] = [Dimension::Overworld, Dimension::Nether, Dimension::End];

/// Where the records of one chunk are in the database.
#[derive(Clone, Debug, Default)]
pub struct ChunkRecords {
    /// The chunk version record.
    pub version: Option<Entry>,
    /// The 3D data record (heights and biomes).
    pub data_3d: Option<Entry>,
    /// Sub-chunk records, sorted by index.
    pub subchunks: Vec<(i8, Entry)>,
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

/// What is known about one dimension.
#[derive(Default)]
struct DimData {
    chunks: BTreeMap<ChunkPos, ChunkRecords>,
    /// Lowest and highest sub-chunk index over all chunks.
    index_range: Option<(i8, i8)>,
}

/// An opened Bedrock world folder (listing only; blocks are not decoded yet).
pub struct BedrockWorld {
    level_name: Option<String>,
    db: Db,
    db_stats: DbStats,
    dims: [DimData; 3],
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

impl BedrockWorld {
    /// Opens `world_dir` (with `level.dat` and `db/`), read-only, and lists its chunks.
    pub fn open(world_dir: &Path) -> Result<BedrockWorld, WorldError> {
        let level = LevelDat::read(&world_dir.join("level.dat"))?;
        let db = Db::open(&world_dir.join("db"))?;
        let (index, db_stats) = db.index()?;
        let mut dims: [DimData; 3] = Default::default();
        for (key, entry) in index.iter() {
            let Some(k) = parse_chunk_key(key) else {
                continue;
            };
            let data = &mut dims[dim_slot(k.dim)];
            let rec = data.chunks.entry(k.pos).or_default();
            match (k.tag, k.subchunk) {
                (TAG_VERSION, _) => rec.version = Some(*entry),
                (TAG_DATA_3D, _) => rec.data_3d = Some(*entry),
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
        Ok(BedrockWorld {
            level_name: level.level_name,
            db,
            db_stats,
            dims,
        })
    }

    /// The level name from `level.dat`, if any.
    pub fn level_name(&self) -> Option<&str> {
        self.level_name.as_deref()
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

    /// The underlying database.
    pub fn db(&self) -> &Db {
        &self.db
    }
}

impl WorldSource for BedrockWorld {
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
        if self.chunk_records(dim, pos).is_none() {
            return Ok(None);
        }
        Err(WorldError::Unsupported(
            "sub-chunk decoding is not implemented yet".to_string(),
        ))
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
