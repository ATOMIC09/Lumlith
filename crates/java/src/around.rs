//! The entities around a chunk: they may belong to a chunk beside it and still show in it.

use std::path::PathBuf;
use std::sync::Arc;

use world::{ChunkPos, Dimension};

use crate::cache::{Cache, Key};
use crate::entities::{Thing, things};
use crate::nbt::{Tag, read_root};
use crate::region::{self, Files};

/// From this data version on (1.17) entities lie in files of their own.
const ENTITY_FILES_FROM: i32 = 2681;
/// Chunks whose things are kept.
const KEPT: usize = 4096;

/// Where the entities of a world are, and those read last.
pub(crate) struct Around {
    /// The `region` and `entities` folders of each dimension.
    folders: [(PathBuf, PathBuf); 3],
    /// The chunks the entity files and the region files listed at opening, sorted.
    filed: [Vec<ChunkPos>; 3],
    chunks: [Vec<ChunkPos>; 3],
    /// Whether the world keeps entities in the chunks themselves.
    in_chunks: bool,
    kept: Cache<Arc<Vec<Thing>>>,
}

/// The things among the entities a chunk's own data holds.
pub(crate) fn in_data(level: &Tag, version: i32) -> Vec<Thing> {
    level
        .get("Entities")
        .and_then(Tag::as_list)
        .map_or_else(Vec::new, |list| things(list, version))
}

fn version_of(root: &Tag) -> i32 {
    root.get("DataVersion").and_then(Tag::as_int).unwrap_or(0)
}

impl Around {
    pub(crate) fn new(
        folders: [(PathBuf, PathBuf); 3],
        filed: [Vec<ChunkPos>; 3],
        chunks: [Vec<ChunkPos>; 3],
        data_version: i32,
    ) -> Around {
        Around {
            folders,
            filed,
            chunks,
            in_chunks: data_version < ENTITY_FILES_FROM,
            kept: Cache::new(KEPT),
        }
    }

    /// Keeps what a chunk's data holds, for the chunks beside it.
    pub(crate) fn remember(&self, slot: usize, key: Key, found: &[Thing]) {
        if self.in_chunks && self.filed[slot].binary_search(&key.1).is_err() {
            self.kept.keep(key, Arc::new(found.to_vec()));
        }
    }

    /// The things of a chunk from its entity file, else from its data in an old world.
    fn of(&self, files: &Files, slot: usize, key: Key) -> Option<Arc<Vec<Thing>>> {
        let pos = key.1;
        let filed = self.filed[slot].binary_search(&pos).is_ok();
        if !filed && (!self.in_chunks || self.chunks[slot].binary_search(&pos).is_err()) {
            return None;
        }
        if let Some(found) = self.kept.kept(key) {
            return Some(found);
        }
        let (region_folder, entity_folder) = &self.folders[slot];
        let folder = if filed { entity_folder } else { region_folder };
        let path = region::file_of(folder, pos.region());
        // A chunk that cannot be read now is passed over and tried again next time.
        let read = files
            .read_with(&path, pos, |bytes| Ok(read_root(&bytes)?.1))
            .ok()?;
        let found = Arc::new(match &read {
            Some((_, root)) if filed => in_data(root, version_of(root)),
            // Chunks the game does not show have no entities to show.
            Some((_, root)) => crate::chunk::finished(root)
                .map_or_else(Vec::new, |level| in_data(level, version_of(root))),
            None => Vec::new(),
        });
        self.kept.keep(key, found.clone());
        Some(found)
    }

    /// The things of a chunk and the 8 around it; `own` are those of the chunk's data, used
    /// when no entity file lists it.
    pub(crate) fn near(
        &self,
        files: &Files,
        slot: usize,
        dim: Dimension,
        pos: ChunkPos,
        own: Vec<Thing>,
    ) -> Vec<Arc<Vec<Thing>>> {
        let mut own = self.filed[slot].binary_search(&pos).is_err().then_some(own);
        let mut found = Vec::new();
        for dz in -1..=1 {
            for dx in -1..=1 {
                let beside = ChunkPos {
                    x: pos.x.saturating_add(dx),
                    z: pos.z.saturating_add(dz),
                };
                let part = if (dx, dz) == (0, 0) && own.is_some() {
                    own.take().map(Arc::new)
                } else {
                    self.of(files, slot, (dim, beside))
                };
                found.extend(part.filter(|p| !p.is_empty()));
            }
        }
        found
    }
}
