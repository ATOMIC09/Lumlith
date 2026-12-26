//! The data of the 2D map: for every block column of a region, the cells a straight-down ray
//! would see, resolved with the same rules and models as the 3D scene.
//!
//! The crate knows no edition. The caller gives the rules and models through [`MapModels`].

mod biome_map;
mod cache;
mod cuts;
mod draw;
mod flat;
mod icon_cache;
mod missing;
mod region_store;
mod scan;
mod shade;
mod store;
mod table;
mod thin;
mod tile;
mod tint_grid;

pub use biome_map::{BiomeCanvas, biome_colour};
pub use cache::{
    FORMAT_VERSION, Reader, RegionCache, decode, encode, open, put_state, put_varint, seal,
    write_atomic,
};
pub use cuts::{CutRuns, CutStore};
pub use draw::{
    Canvas, Empty, Top, column_colour, column_is_empty, column_texels, column_texels_shaded,
    flag_columns, from_linear, palette_looks, palette_tops, region_shaded_colours,
    region_tinted_colours, to_linear,
};
pub use flat::{
    FlatMap, FlatRequest, LoadedRegion, draw_flat, draw_flat_visit, draw_flat_watched,
    load_flat_regions, load_flat_regions_watched,
};
pub use icon_cache::{Cached, Hasher, ICON_MAKER_VERSION, IconCache, IconKind, icon_key};
pub use missing::{missing_blocks, most_common_first};
pub use region_store::{RegionStore, Round, StoreStats};
pub use scan::{
    BiomeGrid, BiomeSource, Layer, MapModels, NO_BIOME, PaletteEntry, RegionColumns, ScanStart,
    ScanStats, regions_of, scan_region, with_threads,
};
pub use shade::{
    HALO, HeightGrid, NO_HEIGHT, SHADOW, ShadeOptions, ShadowRay, column_height, has_height,
    height_step, region_heights, shadow_ray, slope_factor, water_colour_factor, water_texel,
};
pub use table::{Class, ClassTable, Look};
pub use thin::ThinRegion;
pub use tile::{MapLevel, TILE_PIXELS, TileKey};
pub use tint_grid::{TINT_HALO, TINT_SIDE, region_biome_ids, region_tints};

/// Block columns along one side of a region.
pub const REGION_BLOCKS: usize = 512;
/// Columns in a region.
pub const REGION_COLUMNS: usize = REGION_BLOCKS * REGION_BLOCKS;
/// The most layers kept for one column: 8 partial or tilted ones and the floor.
pub const MAX_LAYERS: usize = 9;

#[cfg(test)]
mod tests;
