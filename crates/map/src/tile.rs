//! The square tiles the map is shown as. The grid lines up with the regions: a tile covers whole
//! regions or lies inside one, so no pixel mixes two regions.

use world::RegionPos;

use crate::REGION_BLOCKS;

/// Pixels along each side of a tile.
pub const TILE_PIXELS: usize = 512;

/// The number of levels.
const LEVELS: u8 = 13;

/// Where in [`MapLevel::ALL`] the level of one block per pixel and one pixel per block is.
const UNIT: u8 = 8;

/// Texels along each side of a block texture: closer levels show each as a square of pixels.
const TEXELS: usize = 16;

/// A zoom level of the map: a power of two of blocks per pixel (up to 16) or of pixels per block
/// (up to 256).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MapLevel(u8);

impl MapLevel {
    /// The level of one pixel per block.
    pub const ONE: MapLevel = MapLevel(UNIT);

    /// All levels, from 256 pixels per block to 16 blocks per pixel.
    pub const ALL: [MapLevel; LEVELS as usize] = {
        let mut all = [MapLevel(0); LEVELS as usize];
        let mut i = 0;
        while i < LEVELS {
            all[i as usize] = MapLevel(i);
            i += 1;
        }
        all
    };

    /// The level of these numbers: 1, 2, 4, 8 or 16 blocks per pixel, 1 to 256 pixels per block,
    /// and not both above 1.
    pub fn new(blocks_per_pixel: usize, pixels_per_block: usize) -> Result<MapLevel, String> {
        MapLevel::ALL
            .into_iter()
            .find(|l| {
                l.blocks_per_pixel() == blocks_per_pixel && l.pixels_per_block() == pixels_per_block
            })
            .ok_or_else(|| {
                "blocks per pixel must be 1, 2, 4, 8 or 16, pixels per block 1, 2, 4, 8, 16, \
                 32, 64, 128 or 256, and not both above 1"
                    .to_string()
            })
    }

    /// Blocks along each side of a pixel.
    pub fn blocks_per_pixel(self) -> usize {
        1 << self.0.saturating_sub(UNIT)
    }

    /// Pixels along each side of a block.
    pub fn pixels_per_block(self) -> usize {
        1 << UNIT.saturating_sub(self.0)
    }

    /// Texels of a block's picture along each side that are drawn at this level.
    pub fn texels(self) -> usize {
        self.pixels_per_block().min(TEXELS)
    }

    /// Blocks along each side of a tile.
    pub fn tile_blocks(self) -> i32 {
        (TILE_PIXELS * self.blocks_per_pixel() / self.pixels_per_block()) as i32
    }
}

/// One tile: tile (0, 0) starts at block (0, 0), negative tiles lie north and west of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TileKey {
    /// The zoom level.
    pub level: MapLevel,
    /// Tiles east of block 0.
    pub x: i32,
    /// Tiles south of block 0.
    pub z: i32,
}

impl TileKey {
    /// The block area `[x0, z0, x1, z1]` of the tile, max exclusive.
    pub fn area(self) -> [i32; 4] {
        let side = self.level.tile_blocks();
        let (x, z) = (self.x * side, self.z * side);
        [x, z, x + side, z + side]
    }

    /// The regions the tile covers (or the one it lies in), row by row.
    pub fn regions(self) -> Vec<RegionPos> {
        let [x0, z0, x1, z1] = self.area();
        let side = REGION_BLOCKS as i32;
        let across = |a: i32, b: i32| a.div_euclid(side)..=(b - 1).div_euclid(side);
        across(z0, z1)
            .flat_map(|z| across(x0, x1).map(move |x| RegionPos { x, z }))
            .collect()
    }

    /// The tiles of `level` that touch the block area `[x0, z0, x1, z1]` (max exclusive), row by
    /// row; none for an empty area.
    pub fn touching(level: MapLevel, area: [i32; 4]) -> Vec<TileKey> {
        let [x0, z0, x1, z1] = area;
        if x1 <= x0 || z1 <= z0 {
            return Vec::new();
        }
        let side = level.tile_blocks();
        let across = |a: i32, b: i32| a.div_euclid(side)..=(b - 1).div_euclid(side);
        across(z0, z1)
            .flat_map(|z| across(x0, x1).map(move |x| TileKey { level, x, z }))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (blocks per pixel, pixels per block, blocks per tile, regions per tile side).
    const EXPECTED: [(usize, usize, i32, i32); 13] = [
        (1, 256, 2, 1),
        (1, 128, 4, 1),
        (1, 64, 8, 1),
        (1, 32, 16, 1),
        (1, 16, 32, 1),
        (1, 8, 64, 1),
        (1, 4, 128, 1),
        (1, 2, 256, 1),
        (1, 1, 512, 1),
        (2, 1, 1024, 2),
        (4, 1, 2048, 4),
        (8, 1, 4096, 8),
        (16, 1, 8192, 16),
    ];

    #[test]
    fn levels_are_in_zoom_order() {
        for (level, &(n, p, blocks, _)) in MapLevel::ALL.iter().zip(&EXPECTED) {
            assert_eq!(level.blocks_per_pixel(), n);
            assert_eq!(level.pixels_per_block(), p);
            assert_eq!(level.tile_blocks(), blocks);
            assert_eq!(MapLevel::new(n, p), Ok(*level));
        }
        assert!(MapLevel::ALL.is_sorted());
        assert_eq!(MapLevel::new(1, 1), Ok(MapLevel::ONE));
        let texels = MapLevel::ALL.map(MapLevel::texels);
        assert_eq!(texels, [16, 16, 16, 16, 16, 8, 4, 2, 1, 1, 1, 1, 1]);
        for (n, p) in [(2, 2), (2, 256), (3, 1), (1, 512), (32, 1), (0, 1), (1, 0)] {
            assert!(MapLevel::new(n, p).is_err(), "{n} {p}");
        }
    }

    #[test]
    fn areas_and_regions_at_all_levels() {
        for (level, &(_, _, side, regions)) in MapLevel::ALL.iter().zip(&EXPECTED) {
            let level = *level;
            let key = |x, z| TileKey { level, x, z };
            assert_eq!(key(0, 0).area(), [0, 0, side, side]);
            assert_eq!(key(-1, -2).area(), [-side, -2 * side, 0, -side]);
            let at = key(0, 0).regions();
            assert_eq!(at.len(), (regions * regions) as usize);
            assert_eq!(at[0], RegionPos { x: 0, z: 0 });
            assert_eq!(
                at[at.len() - 1],
                RegionPos {
                    x: regions - 1,
                    z: regions - 1
                }
            );
            let west = key(-1, 0).regions();
            // A tile inside a region lies in the region west of 0; a wider one spans several.
            assert_eq!(west[0], RegionPos { x: -regions, z: 0 });
            assert_eq!(west.len(), at.len());
        }
        // Row by row.
        let two = TileKey {
            level: MapLevel::new(2, 1).unwrap(),
            x: -1,
            z: -1,
        };
        let expected = [(-2, -2), (-1, -2), (-2, -1), (-1, -1)];
        assert_eq!(two.regions(), expected.map(|(x, z)| RegionPos { x, z }));
    }

    #[test]
    fn the_closest_levels_at_a_far_block() {
        for p in [128, 256] {
            let level = MapLevel::new(1, p).unwrap();
            for x in [30_000_000, -30_000_000] {
                let tiles = TileKey::touching(level, [x, x, x + 1, x + 1]);
                assert_eq!(tiles.len(), 1);
                let [x0, z0, x1, z1] = tiles[0].area();
                assert!(x0 <= x && x < x1 && z0 <= x && x < z1);
                assert_eq!(x1 - x0, level.tile_blocks());
                let region = x.div_euclid(REGION_BLOCKS as i32);
                assert_eq!(
                    tiles[0].regions(),
                    [RegionPos {
                        x: region,
                        z: region
                    }]
                );
            }
        }
    }

    #[test]
    fn touching_tiles_at_all_levels() {
        for level in MapLevel::ALL {
            let side = level.tile_blocks();
            let key = |x, z| TileKey { level, x, z };
            let around = TileKey::touching(level, [-1, -1, 1, 1]);
            assert_eq!(around, [key(-1, -1), key(0, -1), key(-1, 0), key(0, 0)]);
            assert_eq!(TileKey::touching(level, [0, 0, side, side]), [key(0, 0)]);
            assert_eq!(
                TileKey::touching(level, [-side, -side, 0, 0]),
                [key(-1, -1)]
            );
            assert_eq!(
                TileKey::touching(level, [-side - 1, 0, -side + 1, 1]),
                [key(-2, 0), key(-1, 0)]
            );
            assert!(TileKey::touching(level, [5, 5, 5, 9]).is_empty());
        }
    }
}
