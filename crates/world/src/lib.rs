//! Edition-neutral world types and the `WorldSource` trait.

mod block;
mod chunk;
mod error;
mod pos;
mod source;
mod synthetic;

pub use block::{AIR, BlockState, PropValue};
pub use chunk::{Biomes, Bounds, Chunk, Section, SectionLayer};
pub use error::WorldError;
pub use pos::{ChunkPos, Dimension, RegionPos};
pub use source::WorldSource;
pub use synthetic::SyntheticWorld;
