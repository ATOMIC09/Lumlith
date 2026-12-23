//! The chunks of a region and a one-chunk ring around it, as compact tables of global state ids.

use rayon::prelude::*;
use scene::CellRules;
use world::{BlockState, Chunk, ChunkPos, Dimension, WorldError, WorldSource};

use crate::table::ClassTable;

/// Chunks along one side of a region.
pub(crate) const REGION_CHUNKS: i32 = 32;
/// Chunks along one side of the read area: the region and a ring of one chunk.
const SIDE: i32 = REGION_CHUNKS + 2;

/// Per-block palette indices of one layer of a section.
enum Indices {
    /// Every block is palette entry 0.
    Uniform,
    /// 4096 indices, palette of at most 256 entries.
    Bytes(Vec<u8>),
    /// 4096 indices.
    Words(Vec<u16>),
}

/// One layer of a section.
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
struct Section {
    layers: [Option<Layer>; 2],
}

/// The sections of one chunk, from the lowest that holds a block to the highest.
struct ChunkData {
    /// Section index (block y / 16) of `sections[0]`.
    first: i32,
    sections: Vec<Option<Section>>,
}

/// A layer as read, with block states instead of global ids.
type LocalLayer = (Vec<BlockState>, Indices);
/// A section as read, with its section index.
type LocalSection = (i32, [Option<LocalLayer>; 2]);

/// The sections of `chunk` that hold something but air, with compact indices.
fn localise(chunk: &Chunk) -> Vec<LocalSection> {
    let mut out = Vec::new();
    for section in &chunk.sections {
        let mut layers: [Option<LocalLayer>; 2] = [None, None];
        for (slot, layer) in section.layers.iter().take(2).enumerate() {
            if layer.palette.iter().all(BlockState::is_air) {
                continue;
            }
            let indices = if layer.indices.is_empty() {
                Indices::Uniform
            } else if layer.palette.len() <= 256 {
                Indices::Bytes(layer.indices.iter().map(|&i| i as u8).collect())
            } else {
                Indices::Words(layer.indices.clone())
            };
            layers[slot] = Some((layer.palette.clone(), indices));
        }
        if layers.iter().any(Option::is_some) {
            out.push((i32::from(section.y), layers));
        }
    }
    out.sort_by_key(|s| s.0);
    out
}

/// The chunks of a region and the ring around it.
pub(crate) struct Store {
    /// Chunk x and z of slot (0, 0).
    cx0: i32,
    cz0: i32,
    /// `SIDE * SIDE` slots, z-major; `None` for a chunk the world does not have.
    chunks: Vec<Option<ChunkData>>,
}

impl Store {
    /// Reads the chunks of region (rx, rz) and the ring in parallel, then interns their states in
    /// slot order so that the ids do not depend on the threads.
    pub fn read(
        source: &dyn WorldSource,
        dim: Dimension,
        rx: i32,
        rz: i32,
        table: &mut ClassTable,
        rules: &dyn CellRules,
    ) -> Result<Store, WorldError> {
        let cx0 = rx * REGION_CHUNKS - 1;
        let cz0 = rz * REGION_CHUNKS - 1;
        let slots: Vec<usize> = (0..(SIDE * SIDE) as usize).collect();
        let locals: Vec<Option<Vec<LocalSection>>> = slots
            .par_iter()
            .map(|&s| {
                let pos = ChunkPos {
                    x: cx0 + s as i32 % SIDE,
                    z: cz0 + s as i32 / SIDE,
                };
                Ok(source.read_chunk(dim, pos)?.map(|c| localise(&c)))
            })
            .collect::<Result<_, WorldError>>()?;

        let mut chunks = Vec::with_capacity(locals.len());
        for local in locals {
            let Some(local) = local else {
                chunks.push(None);
                continue;
            };
            let first = local.first().map_or(0, |s| s.0);
            let count = local.last().map_or(0, |s| (s.0 - first + 1) as usize);
            let mut sections: Vec<Option<Section>> = (0..count).map(|_| None).collect();
            for (index, local_layers) in local {
                let mut layers = [None, None];
                for (slot, layer) in local_layers.into_iter().enumerate() {
                    let Some((palette, indices)) = layer else {
                        continue;
                    };
                    let mut global = Vec::with_capacity(palette.len());
                    for state in palette {
                        global.push(table.intern(state, rules)?);
                    }
                    layers[slot] = Some(Layer {
                        palette: global,
                        indices,
                    });
                }
                sections[(index - first) as usize] = Some(Section { layers });
            }
            chunks.push(Some(ChunkData { first, sections }));
        }
        Ok(Store { cx0, cz0, chunks })
    }

    fn chunk(&self, x: i32, z: i32) -> Option<&ChunkData> {
        let (cx, cz) = ((x >> 4) - self.cx0, (z >> 4) - self.cz0);
        if !(0..SIDE).contains(&cx) || !(0..SIDE).contains(&cz) {
            return None;
        }
        self.chunks[(cz * SIDE + cx) as usize].as_ref()
    }

    /// The bytes of memory the chunks take, about.
    pub fn bytes(&self) -> usize {
        let layer = |l: &Layer| {
            l.palette.len() * 4
                + match &l.indices {
                    Indices::Uniform => 0,
                    Indices::Bytes(b) => b.len(),
                    Indices::Words(w) => w.len() * 2,
                }
        };
        let chunk = |c: &ChunkData| {
            c.sections.len() * size_of::<Option<Section>>()
                + c.sections
                    .iter()
                    .flatten()
                    .flat_map(|s| s.layers.iter().flatten())
                    .map(layer)
                    .sum::<usize>()
        };
        self.chunks.len() * size_of::<Option<ChunkData>>()
            + self.chunks.iter().flatten().map(chunk).sum::<usize>()
    }

    /// True when the world has the chunk of block column (x, z).
    pub fn has_chunk(&self, x: i32, z: i32) -> bool {
        self.chunk(x, z).is_some()
    }

    /// The highest and lowest block y that can hold something in the chunk of column (x, z).
    pub fn span(&self, x: i32, z: i32) -> Option<(i32, i32)> {
        let c = self.chunk(x, z)?;
        Some(((c.first + c.sections.len() as i32) * 16 - 1, c.first * 16))
    }

    /// The state ids of both layers at a block; 0 for air and for anything outside the chunks.
    pub fn ids(&self, x: i32, y: i32, z: i32) -> [u32; 2] {
        let Some(chunk) = self.chunk(x, z) else {
            return [0, 0];
        };
        let Some(Some(section)) = usize::try_from((y >> 4) - chunk.first)
            .ok()
            .and_then(|i| chunk.sections.get(i))
        else {
            return [0, 0];
        };
        let i = (((y & 15) << 8) | ((z & 15) << 4) | (x & 15)) as usize;
        let get = |l: &Option<Layer>| l.as_ref().map_or(0, |l| l.get(i));
        [get(&section.layers[0]), get(&section.layers[1])]
    }

    /// The next y to look at below `y` once the block there is air: the whole section below the
    /// one of `y` when this section is empty.
    pub fn next_y(&self, x: i32, y: i32, z: i32) -> i32 {
        if let Some(chunk) = self.chunk(x, z) {
            let inside = usize::try_from((y >> 4) - chunk.first)
                .ok()
                .and_then(|i| chunk.sections.get(i));
            if matches!(inside, Some(Some(_))) {
                return y - 1;
            }
        }
        (y & !15) - 1
    }
}
