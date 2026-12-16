use crate::{Bounds, Chunk, ChunkPos, Dimension, WorldError};

/// A readable world, whatever its edition or storage.
pub trait WorldSource: Send + Sync {
    /// The dimensions this world has.
    fn dimensions(&self) -> Vec<Dimension>;
    /// Chunks present in a dimension, sorted by (x, z).
    fn chunks(&self, dim: Dimension) -> Result<Vec<ChunkPos>, WorldError>;
    /// Ok(None) when the chunk is not present.
    fn read_chunk(&self, dim: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError>;
    /// None when the dimension has no chunks.
    fn bounds(&self, dim: Dimension) -> Result<Option<Bounds>, WorldError>;
    /// Bytes that change when the world's data changes, for caches; `None` when there are none.
    fn stamp(&self) -> Option<Vec<u8>> {
        None
    }
}
