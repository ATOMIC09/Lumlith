//! The tiles drawn under the ceiling: what the view shows of a height until the tiles of that cut
//! are there.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::TextureId;
use map::{MapLevel, TileKey};

use crate::iso_worker::Drawn;

/// How long the scale counts as in use after it was.
pub const IN_USE: f64 = 60.0;

/// A tile under the ceiling.
struct Tile {
    /// The height it was drawn for.
    y: i32,
    /// Its image and texture; `None` where no land is.
    image: Option<(Arc<gpu::SharedImage>, TextureId)>,
}

/// What shows under the ceiling.
#[derive(Default)]
pub struct Cover {
    /// A height is being chosen, or the tiles of the cut are not all there.
    pub on: bool,
    tiles: HashMap<TileKey, Tile>,
    freed: Vec<TextureId>,
    /// When the scale was last in use.
    used: Option<f64>,
    /// The height all of the view showed last.
    shown: Option<i32>,
}

impl Cover {
    /// Notes that the scale is in use at the time `now`.
    pub fn used(&mut self, now: f64) {
        self.used = Some(now);
    }

    /// Whether the scale was in use a short while ago.
    pub fn recent(&self, now: f64) -> bool {
        self.used.is_some_and(|at| now - at < IN_USE)
    }

    /// Takes the tiles drawn for the height `y`; `register` gives the texture of an image.
    pub fn put(
        &mut self,
        y: i32,
        tiles: Vec<(TileKey, Drawn)>,
        register: impl Fn(&gpu::SharedImage) -> TextureId,
    ) {
        for (key, drawn) in tiles {
            // Only whole pictures: nothing with holes is shown.
            let Drawn::Finished(image) = drawn else {
                continue;
            };
            let image = image.map(|image| {
                let texture = register(&image);
                (image, texture)
            });
            let old = self.tiles.insert(key, Tile { y, image });
            self.freed
                .extend(old.and_then(|t| t.image).map(|image| image.1));
        }
    }

    /// The texture for `key`: `Some(None)` where no land is, `None` when there is no tile.
    pub fn tile(&self, key: TileKey) -> Option<Option<TextureId>> {
        let tile = self.tiles.get(&key)?;
        Some(tile.image.as_ref().map(|image| image.1))
    }

    /// The tiles of other zoom levels than `level`, which stand in until those of `wanted` are
    /// all there, each with how far its level is.
    pub fn of_other_levels(
        &mut self,
        level: MapLevel,
        wanted: &[TileKey],
    ) -> Vec<(usize, TileKey, Option<TextureId>)> {
        if wanted.iter().all(|k| self.tiles.contains_key(k)) {
            self.keep(|key| wanted.contains(key));
        }
        let index = |level| MapLevel::ALL.iter().position(|&l| l == level).unwrap_or(0);
        self.tiles
            .iter()
            .filter(|(key, _)| key.level != level)
            .map(|(&key, tile)| {
                let far = index(key.level).abs_diff(index(level));
                (far, key, tile.image.as_ref().map(|image| image.1))
            })
            .collect()
    }

    /// True once for each new height that all of `wanted` show.
    pub fn shows(&mut self, wanted: &[TileKey]) -> bool {
        let heights: Option<Vec<i32>> = wanted
            .iter()
            .map(|k| self.tiles.get(k).map(|t| t.y))
            .collect();
        let one = heights.and_then(|all| {
            all.first()
                .copied()
                .filter(|y| all.iter().all(|other| other == y))
        });
        let new = one.is_some() && one != self.shown;
        if new {
            self.shown = one;
        }
        new
    }

    fn keep(&mut self, keep: impl Fn(&TileKey) -> bool) {
        let gone: Vec<TileKey> = self.tiles.keys().filter(|k| !keep(k)).copied().collect();
        for key in gone {
            let image = self.tiles.remove(&key).and_then(|t| t.image);
            self.freed.extend(image.map(|image| image.1));
        }
    }

    /// Drops every tile.
    pub fn clear(&mut self) {
        self.keep(|_| false);
        self.shown = None;
    }

    /// The textures no longer held, for the caller to free.
    pub fn take_freed(&mut self) -> Vec<TextureId> {
        std::mem::take(&mut self.freed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_height_counts_once_when_all_of_the_view_shows_it() {
        let key = |x| TileKey {
            level: MapLevel::new(1, 1).unwrap(),
            x,
            z: 0,
        };
        let mut cover = Cover::default();
        let empty = |keys: &[i32]| {
            let tiles = keys.iter().map(|&x| (key(x), Drawn::Finished(None)));
            tiles.collect::<Vec<_>>()
        };
        let no_texture = |_: &gpu::SharedImage| unreachable!();
        let view = [key(0), key(1)];
        cover.put(70, empty(&[0]), no_texture);
        assert!(!cover.shows(&view));
        cover.put(70, empty(&[1]), no_texture);
        assert!(cover.shows(&view));
        assert!(!cover.shows(&view));
        cover.put(69, empty(&[1]), no_texture);
        assert!(!cover.shows(&view), "two heights at once");
        assert_eq!(cover.tile(key(1)), Some(None));
        cover.clear();
        assert_eq!(cover.tile(key(1)), None);
    }
}
