//! The data of the 2D map: for every block column of a region, the cells a straight-down ray
//! would see, resolved with the same rules and models as the 3D scene.
//!
//! The crate knows no edition. The caller gives the rules and models through [`MapModels`].

mod scan;
mod store;
mod table;

pub use scan::{
    Layer, MapModels, PaletteEntry, RegionColumns, ScanStats, regions_of, scan_region, with_threads,
};
pub use table::{Class, ClassTable};

/// Block columns along one side of a region.
pub const REGION_BLOCKS: usize = 512;
/// Columns in a region.
pub const REGION_COLUMNS: usize = REGION_BLOCKS * REGION_BLOCKS;
/// The most layers kept for one column.
pub const MAX_LAYERS: usize = 4;

#[cfg(test)]
mod tests;
