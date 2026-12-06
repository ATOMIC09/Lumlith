use crate::{BlockState, ChunkPos, Dimension};

/// One layer of a section: a palette and optional per-block indices.
#[derive(Clone, Debug, PartialEq)]
pub struct SectionLayer {
    /// The distinct states used by this layer.
    pub palette: Vec<BlockState>,
    /// Empty (every block is `palette[0]`) or 4096 entries, index `(y << 8) | (z << 4) | x`.
    pub indices: Vec<u16>,
}

impl SectionLayer {
    /// The state at local coordinates 0..16.
    pub fn get(&self, x: usize, y: usize, z: usize) -> &BlockState {
        if self.indices.is_empty() {
            &self.palette[0]
        } else {
            &self.palette[self.indices[(y << 8) | (z << 4) | x] as usize]
        }
    }
}

/// A 16 x 16 x 16 part of a chunk.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// Section index; the section starts at block y = 16 * y.
    pub y: i8,
    /// One or two layers (layer 1 holds e.g. water inside a waterlogged block).
    pub layers: Vec<SectionLayer>,
}

/// Biome of each column of a chunk.
#[derive(Clone, Debug, PartialEq)]
pub struct Biomes {
    /// Biome names.
    pub palette: Vec<String>,
    /// 256 indices into `palette`, index `(z << 4) | x`.
    pub columns: Vec<u16>,
}

impl Biomes {
    /// The biome name at local column (x, z).
    pub fn get(&self, x: usize, z: usize) -> &str {
        &self.palette[self.columns[(z << 4) | x] as usize]
    }
}

/// A 16 x 16 column of sections.
#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    pub pos: ChunkPos,
    pub dimension: Dimension,
    /// Sections that hold something; missing sections are air.
    pub sections: Vec<Section>,
    pub biomes: Biomes,
}

impl Chunk {
    /// The block at local x, z and world y in a layer; `None` means air.
    pub fn block(&self, layer: usize, x: usize, y: i32, z: usize) -> Option<&BlockState> {
        let section_y = y.div_euclid(16);
        let section = self.sections.iter().find(|s| i32::from(s.y) == section_y)?;
        let layer = section.layers.get(layer)?;
        let state = layer.get(x, y.rem_euclid(16) as usize, z);
        if state.is_air() { None } else { Some(state) }
    }
}

/// The extent of a dimension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    /// Lowest chunk, inclusive.
    pub min: ChunkPos,
    /// Highest chunk, inclusive.
    pub max: ChunkPos,
    /// Lowest block y.
    pub min_y: i32,
    /// Block y just above the highest block (exclusive).
    pub max_y: i32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(name: &str) -> BlockState {
        BlockState::new(name, vec![])
    }

    #[test]
    fn layer_get_and_chunk_block() {
        let mut indices = vec![0u16; 4096];
        indices[(5 << 8) | (3 << 4) | 2] = 1;
        let layer = SectionLayer {
            palette: vec![state("minecraft:air"), state("minecraft:stone")],
            indices,
        };
        assert_eq!(layer.get(2, 5, 3).name, "minecraft:stone");
        assert!(layer.get(0, 0, 0).is_air());

        let chunk = Chunk {
            pos: ChunkPos { x: 0, z: 0 },
            dimension: Dimension::Overworld,
            sections: vec![Section {
                y: -1,
                layers: vec![layer],
            }],
            biomes: Biomes {
                palette: vec!["minecraft:plains".into()],
                columns: vec![0; 256],
            },
        };
        // Section -1 starts at block y = -16, so local y 5 is world y -11.
        assert_eq!(chunk.block(0, 2, -11, 3).unwrap().name, "minecraft:stone");
        assert!(chunk.block(0, 0, -11, 0).is_none());
        assert!(chunk.block(1, 2, -11, 3).is_none());
        assert!(chunk.block(0, 2, 5, 3).is_none());
        assert_eq!(chunk.biomes.get(4, 4), "minecraft:plains");
    }
}
