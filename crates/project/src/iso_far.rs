//! The two farthest zooms: a tile is made from the four tiles of the level before, scaled down.

use map::{MapLevel, TILE_PIXELS, TileKey};

/// The fewest blocks per pixel of a tile made from others.
pub(crate) const FAR: usize = 8;

/// The four tiles a far tile is made of, row by row; `None` for a tile that is drawn itself.
pub(crate) fn children(key: TileKey) -> Option<[TileKey; 4]> {
    let n = key.level.blocks_per_pixel();
    if n < FAR {
        return None;
    }
    let level = MapLevel::new(n / 2, 1).ok()?;
    Some(quarters(key, level))
}

/// The level whose four tiles make up one of `level`: twice as near. `None` for the nearest.
pub(crate) fn nearer(level: MapLevel) -> Option<MapLevel> {
    let (n, p) = (level.blocks_per_pixel(), level.pixels_per_block());
    let (n, p) = if n > 1 { (n / 2, 1) } else { (1, p * 2) };
    MapLevel::new(n, p).ok()
}

/// The four tiles of `level` that cover the tile `key` of the level one farther, row by row.
pub(crate) fn quarters(key: TileKey, level: MapLevel) -> [TileKey; 4] {
    [0, 1, 2, 3].map(|i| TileKey {
        level,
        x: key.x * 2 + i % 2,
        z: key.z * 2 + i / 2,
    })
}

/// The linear light of a byte of a picture.
fn linear(byte: u8) -> f32 {
    let v = f32::from(byte) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// The byte of a linear light.
fn byte(light: f32) -> u8 {
    let v = if light <= 0.003_130_8 {
        light * 12.92
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    };
    (v * 255.0).round() as u8
}

/// Scales the tile `child` (RGBA) down to half its size into the quarter `at` (0 to 3, row by row)
/// of the tile `into`, averaging linear light.
pub(crate) fn shrink_into(into: &mut [u8], at: usize, child: &[u8]) {
    let side = TILE_PIXELS;
    let half = side / 2;
    let table: [f32; 256] = std::array::from_fn(|i| linear(i as u8));
    let (left, top) = (at % 2 * half, at / 2 * half);
    for y in 0..half {
        for x in 0..half {
            let from =
                [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| ((y * 2 + j) * side + x * 2 + i) * 4);
            let to = ((top + y) * side + left + x) * 4;
            for c in 0..3 {
                let sum: f32 = from.iter().map(|&f| table[usize::from(child[f + c])]).sum();
                into[to + c] = byte(sum / 4.0);
            }
            let alpha: u32 = from.iter().map(|&f| u32::from(child[f + 3])).sum();
            into[to + 3] = (alpha / 4) as u8;
        }
    }
}

/// Fills the quarter `at` (0 to 3, row by row) of the tile `into` (RGBA) with an opaque colour.
pub(crate) fn fill_quarter(into: &mut [u8], at: usize, [r, g, b]: [u8; 3]) {
    let side = TILE_PIXELS;
    let half = side / 2;
    let (left, top) = (at % 2 * half, at / 2 * half);
    for y in top..top + half {
        let row = &mut into[(y * side + left) * 4..][..half * 4];
        for pixel in row.chunks_mut(4) {
            pixel.copy_from_slice(&[r, g, b, 255]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_far_tile_has_four_of_the_level_before() {
        let key = |n, x, z| TileKey {
            level: MapLevel::new(n, 1).unwrap(),
            x,
            z,
        };
        assert_eq!(children(key(4, 0, 0)), None);
        let four = children(key(8, -1, 2)).unwrap();
        assert_eq!(four[0], key(4, -2, 4));
        assert_eq!(four[3], key(4, -1, 5));
        assert_eq!(children(key(16, 0, 0)).unwrap()[1], key(8, 1, 0));
    }

    #[test]
    fn shrinking_averages_light_not_bytes() {
        let side = TILE_PIXELS;
        // Black and white columns in turn.
        let child: Vec<u8> = (0..side * side)
            .flat_map(|i| {
                let v = if i % 2 == 0 { 0 } else { 255 };
                [v, v, v, 255]
            })
            .collect();
        let mut into = vec![0; side * side * 4];
        shrink_into(&mut into, 3, &child);
        let at = (side / 2 * side + side / 2) * 4;
        assert_eq!(into[at..at + 4], [188, 188, 188, 255]);
        assert_eq!(into[..4], [0; 4]);
    }

    #[test]
    fn a_byte_stays_itself() {
        assert!((0..=255).all(|v| byte(linear(v)) == v));
    }
}
