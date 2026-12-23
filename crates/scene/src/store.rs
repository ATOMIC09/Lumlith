//! The chunks around a render box, kept as compact tables of global state ids.

use std::collections::HashMap;

use rayon::prelude::*;
use world::{BlockState, Chunk, ChunkPos, WorldError, WorldSource};

use crate::watch::{Progress, drop_aside, whole};
use crate::{RenderBox, SceneError};

/// The largest number of distinct block states (ids are packed in 24 bits).
pub(crate) const MAX_STATES: usize = (1 << 24) - 1;

/// The progress units of one chunk read, and of taking it into the store. A unit is about
/// 3 microseconds of the whole build (measured on a town).
pub(crate) const READ_UNITS: u64 = 80;
pub(crate) const INTERN_UNITS: u64 = 4;

/// Per-block palette indices of one layer of a section.
enum Indices {
    /// Every block is palette entry 0.
    Uniform,
    /// 4096 indices, palette of at most 256 entries.
    Bytes(Vec<u8>),
    /// 4096 indices.
    Words(Vec<u16>),
}

/// One layer of a section, with global state ids in its palette.
struct Layer {
    palette: Vec<u32>,
    indices: Indices,
}

impl Layer {
    fn get(&self, i: usize) -> u32 {
        match &self.indices {
            Indices::Uniform => self.palette[0],
            Indices::Bytes(b) => self.palette[usize::from(b[i])],
            Indices::Words(w) => self.palette[usize::from(w[i])],
        }
    }
}

/// A 16 x 16 x 16 section; a missing layer is all air.
pub(crate) struct Section {
    layers: [Option<Layer>; 2],
}

impl Section {
    /// The global ids of both layers at block index `(y << 8) | (z << 4) | x`.
    pub fn ids_at(&self, i: usize) -> [u32; 2] {
        let get = |layer: &Option<Layer>| layer.as_ref().map_or(0, |l| l.get(i));
        [get(&self.layers[0]), get(&self.layers[1])]
    }

    /// The palette and indices of layer 0, when the section has no layer 1 and its indices are
    /// bytes.
    pub fn plain(&self) -> Option<(&[u32], &[u8])> {
        match &self.layers {
            [Some(layer), None] => match &layer.indices {
                Indices::Bytes(b) => Some((&layer.palette, b)),
                _ => None,
            },
            _ => None,
        }
    }
}

/// The sections of one chunk that matter, indexed from the store's first section.
pub(crate) struct ChunkData {
    sections: Vec<Option<Section>>,
}

/// One layer as read: its block states and indices.
type LocalLayer = (Vec<BlockState>, Indices);

/// A chunk as read, with block states instead of global ids; sections with their slot index.
struct LocalChunk {
    pos: ChunkPos,
    sections: Vec<(usize, [Option<LocalLayer>; 2])>,
}

/// What reading the chunks found.
pub(crate) struct ReadCounts {
    pub read: usize,
    pub missing: usize,
}

/// The first and last chunk, x then z, of the blocks min - 1 ..= max: the box and a margin.
fn chunk_range(bbox: &RenderBox) -> [[i32; 2]; 2] {
    [
        [(bbox.min[0] - 1) >> 4, (bbox.min[2] - 1) >> 4],
        [bbox.max[0] >> 4, bbox.max[2] >> 4],
    ]
}

/// The chunks of the source that a box needs.
pub(crate) fn wanted_chunks(
    source: &dyn WorldSource,
    bbox: &RenderBox,
) -> Result<Vec<ChunkPos>, WorldError> {
    let [[cx0, cz0], [cx1, cz1]] = chunk_range(bbox);
    // Sorted order fixes the global state ids, whatever the order of the listing.
    let mut wanted: Vec<ChunkPos> = source
        .chunks(bbox.dim)?
        .into_iter()
        .filter(|p| (cx0..=cx1).contains(&p.x) && (cz0..=cz1).contains(&p.z))
        .collect();
    wanted.sort();
    wanted.dedup();
    Ok(wanted)
}

/// Every block of the chunks that cover a box and a one-block margin around it.
pub(crate) struct Store {
    /// Global block states; id 0 is air, and every air state maps to it.
    states: Vec<BlockState>,
    /// Chunk x and z of slot (0, 0).
    chunk_min: [i32; 2],
    /// Chunk slots along x and z.
    chunk_count: [usize; 2],
    /// Chunk slots, z-major.
    chunks: Vec<Option<ChunkData>>,
    /// Section index (block y / 16) of section slot 0.
    first_section: i32,
}

impl Store {
    /// Reads and interns the `wanted` chunks around `bbox`, in parallel, deterministically.
    /// `None` when cancelled.
    pub fn read(
        source: &dyn WorldSource,
        bbox: &RenderBox,
        wanted: &[ChunkPos],
        progress: &Progress<'_>,
    ) -> Result<Option<(Store, ReadCounts)>, SceneError> {
        let [[cx0, cz0], [cx1, cz1]] = chunk_range(bbox);
        let first_section = (bbox.min[1] - 1) >> 4;
        let last_section = bbox.max[1] >> 4;
        let chunk_count = [(cx1 - cx0 + 1) as usize, (cz1 - cz0 + 1) as usize];
        let section_count = (last_section - first_section + 1) as usize;

        // The outer option is `None` for a chunk left unread because of a cancel.
        let locals: Vec<Option<Option<LocalChunk>>> = wanted
            .par_iter()
            .map(|&pos| {
                if progress.go().is_none() {
                    return Ok(None);
                }
                let local = match source.read_chunk(bbox.dim, pos)? {
                    Some(chunk) => Some(localise(chunk, first_section, section_count)?),
                    None => None,
                };
                progress.add(READ_UNITS);
                Ok(Some(local))
            })
            .collect::<Result<_, WorldError>>()?;
        let Some(locals) = whole(locals) else {
            return Ok(None);
        };

        let mut store = Store {
            states: vec![BlockState::new("minecraft:air", vec![])],
            chunk_min: [cx0, cz0],
            chunk_count,
            chunks: (0..chunk_count[0] * chunk_count[1]).map(|_| None).collect(),
            first_section,
        };
        let mut ids: HashMap<BlockState, u32> = HashMap::new();
        let mut read = 0;
        let mut locals = locals.into_iter();
        while let Some(local) = locals.next() {
            if progress.go().is_none() {
                drop_aside((locals, store, ids));
                return Ok(None);
            }
            progress.add(INTERN_UNITS);
            let Some(local) = local else {
                continue;
            };
            read += 1;
            let slot = (local.pos.z - cz0) as usize * chunk_count[0] + (local.pos.x - cx0) as usize;
            let mut sections: Vec<Option<Section>> = (0..section_count).map(|_| None).collect();
            for (index, local_layers) in local.sections {
                let mut layers = [None, None];
                for (slot_layer, layer) in local_layers.into_iter().enumerate() {
                    let Some((palette, indices)) = layer else {
                        continue;
                    };
                    let mut global = Vec::with_capacity(palette.len());
                    for state in palette {
                        global.push(store.intern(&mut ids, state)?);
                    }
                    layers[slot_layer] = Some(Layer {
                        palette: global,
                        indices,
                    });
                }
                sections[index] = Some(Section { layers });
            }
            store.chunks[slot] = Some(ChunkData { sections });
        }
        let missing = chunk_count[0] * chunk_count[1] - read;
        Ok(Some((store, ReadCounts { read, missing })))
    }

    /// The global id of a state; every air state is id 0.
    fn intern(
        &mut self,
        ids: &mut HashMap<BlockState, u32>,
        state: BlockState,
    ) -> Result<u32, SceneError> {
        if state.is_air() {
            return Ok(0);
        }
        if let Some(&id) = ids.get(&state) {
            return Ok(id);
        }
        if self.states.len() >= MAX_STATES {
            return Err(SceneError::TooManyStates);
        }
        let id = self.states.len() as u32;
        self.states.push(state.clone());
        ids.insert(state, id);
        Ok(id)
    }

    /// The global states; index 0 is air.
    pub fn states(&self) -> &[BlockState] {
        &self.states
    }

    /// The state with global id `id`, `None` for air.
    pub fn state(&self, id: u32) -> Option<&BlockState> {
        if id == 0 {
            None
        } else {
            self.states.get(id as usize)
        }
    }

    /// The global ids of layers 0 and 1 at a block; 0 (air) outside the stored chunks and
    /// sections.
    pub fn ids(&self, x: i32, y: i32, z: i32) -> [u32; 2] {
        match self.chunk_at(x, z) {
            Some(chunk) => self.ids_in(chunk, y, ((z & 15) << 4 | (x & 15)) as usize),
            None => [0, 0],
        }
    }

    /// The chunk holding block column (x, z), if it was read.
    pub fn chunk_at(&self, x: i32, z: i32) -> Option<&ChunkData> {
        let ix = usize::try_from((x >> 4) - self.chunk_min[0]).ok()?;
        let iz = usize::try_from((z >> 4) - self.chunk_min[1]).ok()?;
        if ix >= self.chunk_count[0] || iz >= self.chunk_count[1] {
            return None;
        }
        self.chunks[iz * self.chunk_count[0] + ix].as_ref()
    }

    /// The global ids at height `y` of the column with in-chunk index `column` ((z << 4) | x).
    pub fn ids_in(&self, chunk: &ChunkData, y: i32, column: usize) -> [u32; 2] {
        let i = (((y & 15) as usize) << 8) | column;
        self.section(chunk, y).map_or([0, 0], |s| s.ids_at(i))
    }

    /// The section of `chunk` that holds height `y`; `None` when it is all air.
    pub fn section<'a>(&self, chunk: &'a ChunkData, y: i32) -> Option<&'a Section> {
        let si = usize::try_from((y >> 4) - self.first_section).ok()?;
        chunk.sections.get(si)?.as_ref()
    }
}

/// Turns a chunk into compact layers over the sections `first..first + count`.
fn localise(mut chunk: Chunk, first: i32, count: usize) -> Result<LocalChunk, WorldError> {
    let mut sections = Vec::new();
    for section in &mut chunk.sections {
        let Ok(index) = usize::try_from(i32::from(section.y) - first) else {
            continue;
        };
        if index >= count {
            continue;
        }
        let mut layers: [Option<LocalLayer>; 2] = [None, None];
        for (slot, layer) in section.layers.iter_mut().take(2).enumerate() {
            if layer.palette.is_empty() {
                return Err(WorldError::Corrupt("a layer has an empty palette".into()));
            }
            if layer.palette.iter().all(BlockState::is_air) {
                continue;
            }
            let palette = std::mem::take(&mut layer.palette);
            let indices = std::mem::take(&mut layer.indices);
            let indices = compact(indices, palette.len())?;
            layers[slot] = Some((palette, indices));
        }
        if layers.iter().any(Option::is_some) {
            sections.push((index, layers));
        }
    }
    Ok(LocalChunk {
        pos: chunk.pos,
        sections,
    })
}

/// Checks the indices against the palette size and stores them in the smallest form.
fn compact(indices: Vec<u16>, palette_len: usize) -> Result<Indices, WorldError> {
    if indices.is_empty() {
        return Ok(Indices::Uniform);
    }
    if indices.len() != 4096 {
        return Err(WorldError::Corrupt(format!(
            "a layer has {} indices, not 4096",
            indices.len()
        )));
    }
    if indices.iter().any(|&i| usize::from(i) >= palette_len) {
        return Err(WorldError::Corrupt(
            "a palette index is out of range".into(),
        ));
    }
    if palette_len <= 256 {
        Ok(Indices::Bytes(
            indices.into_iter().map(|i| i as u8).collect(),
        ))
    } else {
        Ok(Indices::Words(indices))
    }
}
