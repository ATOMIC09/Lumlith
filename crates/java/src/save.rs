//! A Java Edition world folder, read only.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rayon::prelude::*;
use world::{Bounds, Chunk, ChunkPos, Dimension, Section, WorldError, WorldSource};

use crate::around::Around;
use crate::attach;
use crate::biomes::ChunkBiomes;
use crate::cache::{Cache, Key};
use crate::carried::sign_texts;
use crate::chunk::{convert, finished, stored_parts};
use crate::entities::Thing;
use crate::level::Level;
use crate::nbt::{Tag, read_root};
use crate::reach;
use crate::region::{self, Files, Table};

/// From this data version on (1.18) the overworld reaches from -64 to 320.
const TALL_FROM: i32 = 2844;

const DIMENSIONS: [Dimension; 3] = [Dimension::Overworld, Dimension::Nether, Dimension::End];
const REGION: &str = "region";
const ENTITIES: &str = "entities";
/// Chunks whose biomes are kept, and chunks read for their biomes that wait for their blocks.
const BIOMES_KEPT: usize = 4096;
const CHUNKS_KEPT: usize = 64;
/// Chunks whose blocks that reach across a side are kept, and chunks looked at for them whose
/// data waits for its own turn.
const EDGES_KEPT: usize = 65536;
const DATA_KEPT: usize = 2048;
/// Region and entity files kept open: more than are read at once on any computer.
const FILES_OPEN: usize = 64;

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

/// Those of `spill` whose cell lies outside the chunk at `pos`.
fn across(spill: &[Thing], pos: ChunkPos) -> Vec<Thing> {
    let outside = spill.iter().filter(|t| reach::leaves(t, pos));
    outside.cloned().collect()
}

/// A converted chunk that still lacks what shows in its cells, and the things its own data
/// gives for that.
#[derive(Clone)]
struct Bare {
    chunk: Chunk,
    reaching: Vec<Thing>,
    spill: Vec<Thing>,
    entities: Vec<Thing>,
}

/// A chunk as read: its table entry, and the chunk and biomes if it is finished.
type Loaded = (region::Entry, Option<Bare>, Option<ChunkBiomes>);

/// A chunk as stored, with what its signs say.
pub struct SignedChunk {
    /// The blocks.
    pub sections: Vec<Section>,
    /// The biomes.
    pub biomes: ChunkBiomes,
    /// Each sign's position and its text, front and back in one line.
    pub signs: Vec<([i32; 3], String)>,
}

/// An opened Java Edition world.
pub struct JavaWorld {
    folders: [PathBuf; 3],
    level: Level,
    /// Where the world's own player was last.
    player: Option<crate::player::Position>,
    files: Files,
    /// The chunks the region tables listed at opening, sorted.
    chunks: [Vec<ChunkPos>; 3],
    /// The folder of the map files.
    maps: PathBuf,
    stamp: u64,
    /// `None` is kept for unfinished chunks.
    biomes: Cache<Option<ChunkBiomes>>,
    /// Chunks that were converted for their biomes and not asked for yet.
    waiting: Cache<Option<Bare>>,
    around: Around,
    /// Per chunk, its blocks that reach across a side.
    edges: Cache<Arc<Vec<Thing>>>,
    /// Unpacked chunks that were looked at from beside and not converted yet.
    data: Cache<Arc<Vec<u8>>>,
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
        let data = folder.join("data");
        // The old layout has the world itself as the overworld.
        let maps = if folders[0] == folder {
            data
        } else {
            data.join("minecraft").join("maps")
        };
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
            player: crate::player::find(folder, &level.player),
            level,
            files: Files::new(FILES_OPEN),
            chunks,
            maps,
            stamp,
            biomes: Cache::new(BIOMES_KEPT),
            waiting: Cache::new(CHUNKS_KEPT),
            around,
            edges: Cache::new(EDGES_KEPT),
            data: Cache::new(DATA_KEPT),
        })
    }

    /// The world's name without colour codes, if it has one.
    pub fn name(&self) -> Option<&str> {
        self.level.name.as_deref()
    }

    /// The folder of the world's map files, when there is one.
    pub fn maps_folder(&self) -> Option<PathBuf> {
        self.maps.is_dir().then(|| self.maps.clone())
    }

    /// The game version that saved the world, as text.
    pub fn version_name(&self) -> Option<&str> {
        self.level.version_name.as_deref()
    }

    /// The data version of the game that saved the world.
    pub fn data_version(&self) -> i32 {
        self.level.data_version
    }

    /// Whether a snapshot of the game saved the world.
    pub fn saved_by_snapshot(&self) -> bool {
        self.level.snapshot
    }

    /// The mod loaders that have run the world.
    pub fn mods(&self) -> &[&'static str] {
        &self.level.mods
    }

    /// The blocks and biomes of a finished chunk as stored, without what the map and the views
    /// add to show entities; for counting. Keeps nothing.
    pub fn stored_chunk(
        &self,
        dim: Dimension,
        pos: ChunkPos,
    ) -> Result<Option<(Vec<Section>, ChunkBiomes)>, WorldError> {
        let path = self.file(dim, REGION, pos);
        let read = self
            .files
            .read_with(&path, pos, |bytes| Ok(stored_parts(&read_root(&bytes)?.1)))?;
        Ok(read.and_then(|(_, parts)| parts))
    }

    /// [`JavaWorld::stored_chunk`] with the text and position of each sign; for searching.
    pub fn stored_chunk_signed(
        &self,
        dim: Dimension,
        pos: ChunkPos,
    ) -> Result<Option<SignedChunk>, WorldError> {
        let path = self.file(dim, REGION, pos);
        let read = self.files.read_with(&path, pos, |bytes| {
            let root = read_root(&bytes)?.1;
            let version = root.get("DataVersion").and_then(Tag::as_int).unwrap_or(0);
            Ok(stored_parts(&root).map(|(sections, biomes)| SignedChunk {
                sections,
                biomes,
                signs: finished(&root).map_or_else(Vec::new, |l| sign_texts(l, version)),
            }))
        })?;
        Ok(read.and_then(|(_, parts)| parts))
    }

    /// x and z of the spawn point, if it is in the overworld.
    pub fn spawn(&self) -> Option<[i32; 2]> {
        self.level.spawn
    }

    /// The dimension and block where the player of this world was last, if the world says.
    pub fn player(&self) -> Option<(Dimension, [i32; 3])> {
        self.player
    }

    fn file(&self, dim: Dimension, kind: &str, pos: ChunkPos) -> PathBuf {
        region::file_of(&self.folders[slot(dim)].join(kind), pos.region())
    }

    fn nbt(&self, dim: Dimension, kind: &str, pos: ChunkPos) -> Result<Option<Tag>, WorldError> {
        let path = self.file(dim, kind, pos);
        let read = self
            .files
            .read_with(&path, pos, |bytes| Ok(read_root(&bytes)?.1))?;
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

    /// Reads and converts a chunk, and keeps its biomes. `now` is its table entry.
    fn load(
        &self,
        path: &Path,
        key: Key,
        now: region::Entry,
    ) -> Result<Option<Loaded>, WorldError> {
        let (dim, pos) = key;
        let parse = |bytes: &[u8]| Ok(convert(&read_root(bytes)?.1, dim, pos));
        let read = match self.data.take(key, now) {
            Some(bytes) => Some((now, parse(&bytes)?)),
            None => self.files.read_with(path, pos, |bytes| parse(&bytes))?,
        };
        Ok(read.map(|(entry, converted)| {
            let (bare, biomes) = converted
                .map(|c| {
                    self.around.remember(slot(dim), key, &c.entities);
                    let bare = Bare {
                        chunk: c.chunk,
                        reaching: c.reaching,
                        spill: c.spill,
                        entities: c.entities,
                    };
                    (bare, c.biomes)
                })
                .unzip();
            let spill = bare.as_ref().map_or(&[][..], |b| &b.spill);
            self.edges.keep(key, Arc::new(across(spill, pos)));
            self.biomes.put(key, entry, biomes.clone());
            (entry, bare, biomes)
        }))
    }

    /// The blocks of a chunk that reach across one of its sides, for the chunks beside it.
    fn edge_of(&self, key: Key) -> Option<Arc<Vec<Thing>>> {
        let (dim, pos) = key;
        self.chunks[slot(dim)].binary_search(&pos).ok()?;
        if let Some(found) = self.edges.kept(key) {
            return Some(found);
        }
        let path = self.file(dim, REGION, pos);
        // A chunk that cannot be read now is passed over and tried again next time.
        let (entry, bytes) = self.files.read_with(&path, pos, Ok).ok()??;
        let found = if reach::mentions(&bytes) {
            let converted = convert(&read_root(&bytes).ok()?.1, dim, pos);
            converted.map_or_else(Vec::new, |c| across(&c.spill, pos))
        } else {
            Vec::new()
        };
        let found = Arc::new(found);
        self.edges.keep(key, found.clone());
        // Its own turn need not unpack it again.
        self.data.put(key, entry, Arc::new(bytes));
        Some(found)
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
            mut reaching,
            mut spill,
            entities,
        } = bare;
        let pos = chunk.pos;
        for dz in -1..=1 {
            for dx in -1..=1 {
                let beside = ChunkPos {
                    x: pos.x.saturating_add(dx),
                    z: pos.z.saturating_add(dz),
                };
                if (dx, dz) != (0, 0)
                    && let Some(found) = self.edge_of((dim, beside))
                {
                    spill.extend(found.iter().cloned());
                }
            }
        }
        spill.retain(|t| reach::takes(&chunk.sections, pos, t));
        reaching.append(&mut spill);
        let near = self
            .around
            .near(&self.files, slot(dim), dim, chunk.pos, entities);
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
        let Some(now) = self.files.entry(&path, pos)? else {
            return Ok(None);
        };
        if let Some(biomes) = self.biomes.get(key, now) {
            return Ok(biomes);
        }
        let Some((entry, bare, biomes)) = self.load(&path, key, now)? else {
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
        let Some(now) = self.files.entry(&path, pos)? else {
            return Ok(None);
        };
        let bare = match self.waiting.take(key, now) {
            Some(bare) => bare,
            None => self.load(&path, key, now)?.and_then(|(_, bare, _)| bare),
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
