//! A Java Edition world folder, read only.

use std::path::{Path, PathBuf};

use rayon::prelude::*;
use world::{Bounds, Chunk, ChunkPos, Dimension, WorldError, WorldSource};

use crate::around::Around;
use crate::attach;
use crate::biomes::ChunkBiomes;
use crate::cache::{Cache, Key};
use crate::chunk::convert;
use crate::entities::Thing;
use crate::level::Level;
use crate::nbt::{Tag, read_root};
use crate::region::{self, Table};

/// From this data version on (1.18) the overworld reaches from -64 to 320.
const TALL_FROM: i32 = 2844;

const DIMENSIONS: [Dimension; 3] = [Dimension::Overworld, Dimension::Nether, Dimension::End];
const REGION: &str = "region";
const ENTITIES: &str = "entities";
/// Chunks whose biomes are kept, and chunks read for their biomes that wait for their blocks.
const BIOMES_KEPT: usize = 4096;
const CHUNKS_KEPT: usize = 64;

/// The folder of each dimension, in the order of `DIMENSIONS`: the layout of 26.1 on when its
/// overworld is there, else the old one.
pub(crate) fn dimension_folders(world: &Path) -> [PathBuf; 3] {
    let new = world.join("dimensions").join("minecraft");
    if new.join("overworld").join(REGION).is_dir() {
        ["overworld", "the_nether", "the_end"].map(|d| new.join(d))
    } else {
        [world.to_owned(), world.join("DIM-1"), world.join("DIM1")]
    }
}

fn slot(dim: Dimension) -> usize {
    match dim {
        Dimension::Overworld => 0,
        Dimension::Nether => 1,
        Dimension::End => 2,
    }
}

/// A converted chunk that still lacks what shows in its cells, and the things its own data
/// gives for that.
#[derive(Clone)]
struct Bare {
    chunk: Chunk,
    reaching: Vec<Thing>,
    entities: Vec<Thing>,
}

/// A chunk as read: its table entry, and the chunk and biomes if it is finished.
type Loaded = (region::Entry, Option<Bare>, Option<ChunkBiomes>);

/// An opened Java Edition world.
pub struct JavaWorld {
    folders: [PathBuf; 3],
    level: Level,
    /// The chunks the region tables listed at opening, sorted.
    chunks: [Vec<ChunkPos>; 3],
    stamp: u64,
    /// `None` is kept for unfinished chunks.
    biomes: Cache<Option<ChunkBiomes>>,
    /// Chunks that were converted for their biomes and not asked for yet.
    waiting: Cache<Option<Bare>>,
    around: Around,
}

fn fnv(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01B3)
    })
}

impl JavaWorld {
    /// Opens a world folder: reads `level.dat` and the tables of all region files.
    pub fn open(folder: &Path) -> Result<JavaWorld, WorldError> {
        let level = Level::read(&folder.join("level.dat"))?;
        let folders = dimension_folders(folder);
        // In the order of dimension, kind and region, which the stamp relies on.
        let mut files = Vec::new();
        for (dim, dir) in folders.iter().enumerate() {
            for (kind, name) in [REGION, ENTITIES].into_iter().enumerate() {
                for (at, path) in region::find(&dir.join(name))? {
                    files.push((dim, kind, at, path));
                }
            }
        }
        let tables: Vec<Option<Table>> = files
            .par_iter()
            .map(|(.., path)| Table::read(path))
            .collect::<Result<_, _>>()?;

        let mut chunks: [Vec<ChunkPos>; 3] = Default::default();
        let mut filed: [Vec<ChunkPos>; 3] = Default::default();
        let mut stamp = 0xCBF2_9CE4_8422_2325;
        for ((dim, kind, at, _), table) in files.iter().zip(&tables) {
            let Some(table) = table else {
                continue;
            };
            stamp = fnv(stamp, &[*dim as u8, *kind as u8]);
            stamp = fnv(stamp, &at.x.to_le_bytes());
            stamp = fnv(stamp, &at.z.to_le_bytes());
            stamp = fnv(stamp, table.bytes());
            let listed = if *kind == 0 {
                &mut chunks[*dim]
            } else {
                &mut filed[*dim]
            };
            listed.extend(table.chunks(*at));
        }
        chunks.iter_mut().for_each(|c| c.sort_unstable());
        filed.iter_mut().for_each(|c| c.sort_unstable());
        let around = Around::new(
            folders
                .each_ref()
                .map(|d| (d.join(REGION), d.join(ENTITIES))),
            filed,
            chunks.clone(),
            level.data_version,
        );
        Ok(JavaWorld {
            folders,
            level,
            chunks,
            stamp,
            biomes: Cache::new(BIOMES_KEPT),
            waiting: Cache::new(CHUNKS_KEPT),
            around,
        })
    }

    /// The world's name without colour codes, if it has one.
    pub fn name(&self) -> Option<&str> {
        self.level.name.as_deref()
    }

    /// The game version that saved the world, as text.
    pub fn version_name(&self) -> Option<&str> {
        self.level.version_name.as_deref()
    }

    /// The data version of the game that saved the world.
    pub fn data_version(&self) -> i32 {
        self.level.data_version
    }

    /// x and z of the spawn point, if it is in the overworld.
    pub fn spawn(&self) -> Option<[i32; 2]> {
        self.level.spawn
    }

    fn file(&self, dim: Dimension, kind: &str, pos: ChunkPos) -> PathBuf {
        region::file_of(&self.folders[slot(dim)].join(kind), pos.region())
    }

    fn nbt(&self, dim: Dimension, kind: &str, pos: ChunkPos) -> Result<Option<Tag>, WorldError> {
        let path = self.file(dim, kind, pos);
        let read = region::read_with(&path, pos, |bytes| Ok(read_root(&bytes)?.1))?;
        Ok(read.map(|(_, tag)| tag))
    }

    /// The whole stored data of a chunk, finished or not.
    pub fn chunk_nbt(&self, dim: Dimension, pos: ChunkPos) -> Result<Option<Tag>, WorldError> {
        self.nbt(dim, REGION, pos)
    }

    /// The entities of a chunk, as the `entities` files hold them; worlds up to 1.16 keep them
    /// in the chunk, and they are given in the same form.
    pub fn entities_nbt(&self, dim: Dimension, pos: ChunkPos) -> Result<Option<Tag>, WorldError> {
        if let Some(tag) = self.nbt(dim, ENTITIES, pos)? {
            return Ok(Some(tag));
        }
        let Some(root) = self.chunk_nbt(dim, pos)? else {
            return Ok(None);
        };
        let list = root
            .get("Level")
            .and_then(|l| l.get("Entities"))
            .and_then(Tag::as_list)
            .filter(|l| !l.is_empty());
        Ok(list.map(|list| {
            let version = root.get("DataVersion").and_then(Tag::as_int).unwrap_or(0);
            Tag::Compound(vec![
                ("DataVersion".to_owned(), Tag::Int(version)),
                ("Position".to_owned(), Tag::IntArray(vec![pos.x, pos.z])),
                ("Entities".to_owned(), Tag::List(list.to_vec())),
            ])
        }))
    }

    /// Reads and converts a chunk, and keeps its biomes.
    fn load(&self, path: &Path, key: Key) -> Result<Option<Loaded>, WorldError> {
        let (dim, pos) = key;
        let read = region::read_with(path, pos, |bytes| {
            Ok(convert(&read_root(&bytes)?.1, dim, pos))
        })?;
        Ok(read.map(|(entry, converted)| {
            let (bare, biomes) = converted
                .map(|c| {
                    self.around.remember(slot(dim), key, &c.entities);
                    let bare = Bare {
                        chunk: c.chunk,
                        reaching: c.reaching,
                        entities: c.entities,
                    };
                    (bare, c.biomes)
                })
                .unzip();
            self.biomes.put(key, entry, biomes.clone());
            (entry, bare, biomes)
        }))
    }

    /// The heights between which the game can hold blocks: from, and to without it.
    fn heights(&self, dim: Dimension) -> (i32, i32) {
        match dim {
            Dimension::Overworld if self.level.data_version >= TALL_FROM => (-64, 320),
            _ => (0, 256),
        }
    }

    /// Adds to a converted chunk what shows in its cells.
    fn complete(&self, dim: Dimension, bare: Bare) -> Chunk {
        let Bare {
            mut chunk,
            reaching,
            entities,
        } = bare;
        let near = self.around.near(slot(dim), dim, chunk.pos, entities);
        let things = near.iter().flat_map(|part| part.iter()).chain(&reaching);
        attach::shown(&mut chunk.sections, chunk.pos, self.heights(dim), things);
        chunk
    }

    /// The biomes of a finished chunk.
    pub fn chunk_biomes(
        &self,
        dim: Dimension,
        pos: ChunkPos,
    ) -> Result<Option<ChunkBiomes>, WorldError> {
        let key = (dim, pos);
        let path = self.file(dim, REGION, pos);
        let Some(now) = region::entry(&path, pos)? else {
            return Ok(None);
        };
        if let Some(biomes) = self.biomes.get(key, now) {
            return Ok(biomes);
        }
        let Some((entry, bare, biomes)) = self.load(&path, key)? else {
            return Ok(None);
        };
        self.waiting.put(key, entry, bare);
        Ok(biomes)
    }
}

impl WorldSource for JavaWorld {
    fn dimensions(&self) -> Vec<Dimension> {
        DIMENSIONS
            .into_iter()
            .filter(|d| !self.chunks[slot(*d)].is_empty())
            .collect()
    }

    fn chunks(&self, dim: Dimension) -> Result<Vec<ChunkPos>, WorldError> {
        Ok(self.chunks[slot(dim)].clone())
    }

    fn read_chunk(&self, dim: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError> {
        let key = (dim, pos);
        let path = self.file(dim, REGION, pos);
        let Some(now) = region::entry(&path, pos)? else {
            return Ok(None);
        };
        let bare = match self.waiting.take(key, now) {
            Some(bare) => bare,
            None => self.load(&path, key)?.and_then(|(_, bare, _)| bare),
        };
        Ok(bare.map(|bare| self.complete(dim, bare)))
    }

    fn bounds(&self, dim: Dimension) -> Result<Option<Bounds>, WorldError> {
        let chunks = &self.chunks[slot(dim)];
        let Some(&first) = chunks.first() else {
            return Ok(None);
        };
        let (mut min, mut max) = (first, first);
        for c in chunks {
            min = ChunkPos {
                x: min.x.min(c.x),
                z: min.z.min(c.z),
            };
            max = ChunkPos {
                x: max.x.max(c.x),
                z: max.z.max(c.z),
            };
        }
        let (min_y, max_y) = match dim {
            Dimension::Overworld if self.level.data_version >= TALL_FROM => (-64, 320),
            Dimension::Overworld | Dimension::End => (0, 256),
            Dimension::Nether => (0, 128),
        };
        Ok(Some(Bounds {
            min,
            max,
            min_y,
            max_y,
        }))
    }

    fn stamp(&self) -> Option<Vec<u8>> {
        Some(self.stamp.to_le_bytes().to_vec())
    }
}
