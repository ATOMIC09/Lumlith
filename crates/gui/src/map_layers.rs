//! What lies on the map: the shape of the world and the order of the tiles.

use eframe::egui::{self, Color32, TextureOptions};
use map::{MapLevel, TileKey};
use world::ChunkPos;

use crate::map_worker::MapOf;
use crate::shelf::Place;
use crate::theme;
use crate::view::MapView;

/// The most chunks along a side of the shape texture.
const SHAPE_SIDE: i64 = 4096;

/// Which chunks exist, a pixel for each chunk or for a square of them.
#[derive(Debug, PartialEq)]
struct Shape {
    /// Width and height in pixels.
    size: [usize; 2],
    /// The block area the pixels cover.
    blocks: [i32; 4],
    set: Vec<bool>,
}

fn shape(chunks: &[ChunkPos]) -> Option<Shape> {
    let min = [
        chunks.iter().map(|c| c.x).min()?,
        chunks.iter().map(|c| c.z).min()?,
    ];
    let max = [
        chunks.iter().map(|c| c.x).max()?,
        chunks.iter().map(|c| c.z).max()?,
    ];
    let span = [0, 1].map(|i| i64::from(max[i]) - i64::from(min[i]) + 1);
    let mut step = 1;
    while span[0].max(span[1]) > SHAPE_SIDE * step {
        step *= 2;
    }
    let size = span.map(|s| ((s + step - 1) / step) as usize);
    let mut set = vec![false; size[0] * size[1]];
    for c in chunks {
        let x = (i64::from(c.x - min[0]) / step) as usize;
        let z = (i64::from(c.z - min[1]) / step) as usize;
        set[z * size[0] + x] = true;
    }
    let start = min.map(|m| m * 16);
    let end = [0, 1].map(|i| start[i] + (size[i] as i64 * step * 16) as i32);
    Some(Shape {
        size,
        blocks: [start[0], start[1], end[0], end[1]],
        set,
    })
}

/// The shape of the world as a texture, with the block area it covers.
pub fn shape_texture(
    ctx: &egui::Context,
    chunks: &[ChunkPos],
) -> Option<(egui::TextureHandle, [i32; 4])> {
    let shape = shape(chunks)?;
    let pixels = shape
        .set
        .iter()
        .map(|&s| if s { theme::TILE } else { Color32::TRANSPARENT })
        .collect();
    let image = egui::ColorImage::new(shape.size, pixels);
    let texture = ctx.load_texture("world shape", image, TextureOptions::NEAREST);
    Some((texture, shape.blocks))
}

/// One thing to draw of the tiles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Draw<O = MapOf> {
    /// Black (on the map) or sky where a finished tile lies, so that its empty pixels hide
    /// what is below.
    Blank(TileKey),
    /// A held tile's picture.
    Tile(Place<O>),
}

/// What to draw of the held tiles, the bottom first. While the view is unfinished they are led
/// by those of `previous`, a picture of the same ground that may lie underneath; while it is unfinished or gliding, then by those of other
/// levels; each the farthest level first. Then comes the black under each finished tile of the
/// map at the view's level, and last the tiles of that level.
pub fn draw_order<O: Copy + Eq>(
    held: impl Iterator<Item = Place<O>>,
    finished: impl Iterator<Item = Place<O>>,
    of: O,
    previous: Option<O>,
    view: &MapView,
    unfinished: bool,
    now: f64,
) -> Vec<Draw<O>> {
    let index = |level| MapLevel::ALL.iter().position(|&l| l == level).unwrap_or(0);
    let [width, height] = view.size().map(f64::from);
    let previous = previous.filter(|&p| p != of);
    let seen = |key: TileKey| {
        let [l, t, r, b] = view.tile_rect(key, now);
        r > 0.0 && b > 0.0 && l < width && t < height
    };
    let black = finished
        .filter(|&(map, key)| map == of && key.level == view.level() && seen(key))
        .map(|(_, key)| ((2, 0, key), Draw::Blank(key)));
    let tiles = held.filter_map(|place| {
        let (map, key) = place;
        if !seen(key) {
            return None;
        }
        let far = index(key.level).abs_diff(index(view.level()));
        let group = if map == of && far == 0 {
            3
        } else if (unfinished || view.moving(now)) && map == of {
            1
        } else if unfinished && Some(map) == previous {
            0
        } else {
            return None;
        };
        Some(((group, usize::MAX - far, key), Draw::Tile(place)))
    });
    let mut order: Vec<((u8, usize, TileKey), Draw<O>)> = black.chain(tiles).collect();
    order.sort_unstable_by_key(|o| o.0);
    order.into_iter().map(|o| o.1).collect()
}

#[cfg(test)]
mod tests {
    use world::Dimension;

    use super::*;

    #[test]
    fn the_shape_has_a_pixel_for_each_chunk_or_square() {
        let at = |x, z| ChunkPos { x, z };
        let one = shape(&[at(-1, 0), at(1, 1)]).unwrap();
        assert_eq!(one.size, [3, 2]);
        assert_eq!(one.blocks, [-16, 0, 32, 32]);
        assert_eq!(one.set, [true, false, false, false, false, true]);
        let two = shape(&[at(0, 0), at(4096, 1)]).unwrap();
        assert_eq!(two.size, [2049, 1]);
        assert_eq!(two.blocks, [0, 0, 2049 * 32, 32]);
        assert!(two.set[0] && two.set[2048] && !two.set[1]);
        assert_eq!(shape(&[]), None);
    }

    #[test]
    fn draws_the_old_below_the_new() {
        let view = MapView::new(MapLevel::ONE, [0, 0], [100, 100]);
        let of = MapOf {
            dim: Dimension::Overworld,
            cut: None,
            light: Default::default(),
        };
        let before = MapOf { cut: Some(1), ..of };
        let nether = MapOf {
            dim: Dimension::Nether,
            cut: None,
            light: Default::default(),
        };
        let key = |level: usize, x| TileKey {
            level: MapLevel::ALL[level + 4],
            x,
            z: 0,
        };
        let held = [
            (of, key(4, 0)),
            (of, key(5, 0)),
            (of, key(7, 0)),
            (of, key(4, 50)),
            (before, key(4, 0)),
            (nether, key(4, 0)),
        ];
        let tile = |i: usize| Draw::Tile(held[i]);
        let order = |previous, unfinished| {
            let none = std::iter::empty();
            draw_order(held.into_iter(), none, of, previous, &view, unfinished, 0.0)
        };
        assert_eq!(
            order(Some(before), true),
            [tile(4), tile(2), tile(1), tile(0)]
        );
        assert_eq!(order(None, true), [tile(2), tile(1), tile(0)]);
        assert_eq!(order(Some(before), false), [tile(0)]);

        // While a zoom glides, the other levels lie underneath even when all is finished.
        let mut gliding = view.clone();
        gliding.zoom(-1, [50.0, 50.0], 0.0);
        let glide = |now| {
            let none = std::iter::empty();
            draw_order(
                held.into_iter(),
                none,
                of,
                Some(before),
                &gliding,
                false,
                now,
            )
        };
        assert_eq!(glide(0.06), [tile(2), tile(0), tile(1)]);
        assert_eq!(glide(1.0), [tile(1)]);
    }

    #[test]
    fn black_lies_under_the_finished_tiles_of_the_view_level() {
        let view = MapView::new(MapLevel::ONE, [0, 0], [100, 100]);
        let of = MapOf {
            dim: Dimension::Overworld,
            cut: None,
            light: Default::default(),
        };
        let before = MapOf { cut: Some(1), ..of };
        let key = |level: usize, x| TileKey {
            level: MapLevel::ALL[level + 4],
            x,
            z: 0,
        };
        // A finished tile with a picture, an unfinished one and another level.
        let held = [(of, key(4, -1)), (of, key(4, 0)), (of, key(5, 0))];
        // Finished too: one without a picture, one off screen, one of the map before.
        let finished = [
            held[0],
            held[2],
            (of, TileKey { z: -1, ..key(4, 0) }),
            (of, key(4, 50)),
            (before, key(4, 0)),
        ];
        let order = draw_order(
            held.into_iter(),
            finished.into_iter(),
            of,
            None,
            &view,
            true,
            0.0,
        );
        let mut black = [key(4, -1), TileKey { z: -1, ..key(4, 0) }];
        black.sort_unstable();
        assert_eq!(
            order,
            [
                Draw::Tile(held[2]),
                Draw::Blank(black[0]),
                Draw::Blank(black[1]),
                Draw::Tile(held[0]),
                Draw::Tile(held[1]),
            ]
        );
    }
}
