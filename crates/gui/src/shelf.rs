//! The map tiles and heights the window holds. The textures are handed out by the caller, so
//! the bookkeeping needs no GPU.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use map::TileKey;
use world::RegionPos;

use crate::map_worker::MapOf;

/// The most tiles held, unless the view needs more.
const TILES: usize = 256;
/// The most regions whose heights are held.
const TOPS: usize = 256;

/// A tile of one map.
pub type Place = (MapOf, TileKey);

struct Held<S, T> {
    /// The tile and its texture; `None` where no region exists.
    tile: Option<(Arc<S>, T)>,
    finished: bool,
    used: u64,
}

/// The tiles held, `S` as made and `T` as drawn.
pub struct Shelf<S, T> {
    tiles: HashMap<Place, Held<S, T>>,
    clock: u64,
    freed: Vec<T>,
    of: Option<MapOf>,
    previous: Option<MapOf>,
}

impl<S, T: Copy> Shelf<S, T> {
    /// An empty shelf.
    pub fn new() -> Shelf<S, T> {
        Shelf {
            tiles: HashMap::new(),
            clock: 0,
            freed: Vec::new(),
            of: None,
            previous: None,
        }
    }

    /// Says which map is on screen.
    pub fn show(&mut self, of: MapOf) {
        if self.of != Some(of) {
            self.previous = self.of;
            self.of = Some(of);
        }
    }

    /// The map that was on screen before this one.
    pub fn previous(&self) -> Option<MapOf> {
        self.previous
    }

    /// Takes a tile; `register` is called only for one not held yet.
    pub fn put(
        &mut self,
        place: Place,
        tile: Option<&Arc<S>>,
        finished: bool,
        register: impl FnOnce(&S) -> T,
    ) {
        self.clock += 1;
        let held = self.tiles.entry(place).or_insert(Held {
            tile: None,
            finished: false,
            used: self.clock,
        });
        // A late draft must not undo a finished tile.
        if held.finished && !finished {
            return;
        }
        held.finished = finished;
        let same = match (&held.tile, tile) {
            (Some((old, _)), Some(new)) => Arc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        if !same {
            let new = tile.map(|t| (Arc::clone(t), register(t)));
            if let Some((_, texture)) = std::mem::replace(&mut held.tile, new) {
                self.freed.push(texture);
            }
        }
    }

    /// True when the tile needs no more work.
    pub fn finished(&self, place: Place) -> bool {
        self.tiles.get(&place).is_some_and(|h| h.finished)
    }

    /// The texture of a held tile.
    pub fn texture(&self, place: Place) -> Option<T> {
        self.tiles.get(&place)?.tile.as_ref().map(|t| t.1)
    }

    /// The places of the tiles that have a texture.
    pub fn places(&self) -> impl Iterator<Item = Place> + '_ {
        let drawable = self.tiles.iter().filter(|(_, h)| h.tile.is_some());
        drawable.map(|(&place, _)| place)
    }

    /// The places of the finished tiles, with a texture or without.
    pub fn finished_places(&self) -> impl Iterator<Item = Place> + '_ {
        let finished = self.tiles.iter().filter(|(_, h)| h.finished);
        finished.map(|(&place, _)| place)
    }

    /// Notes that a tile has been drawn.
    pub fn drawn(&mut self, place: Place) {
        self.clock += 1;
        if let Some(held) = self.tiles.get_mut(&place) {
            held.used = self.clock;
        }
    }

    /// Drops tiles down to the limit, those drawn longest ago first and none of `keep`.
    pub fn trim(&mut self, keep: &[Place]) {
        let excess = self.tiles.len().saturating_sub(TILES);
        if excess == 0 {
            return;
        }
        let keep: HashSet<&Place> = keep.iter().collect();
        let mut old: Vec<(u64, Place)> = self
            .tiles
            .iter()
            .filter(|(place, _)| !keep.contains(place))
            .map(|(&place, h)| (h.used, place))
            .collect();
        old.sort_unstable_by_key(|o| o.0);
        for (_, place) in old.into_iter().take(excess) {
            if let Some((_, texture)) = self.tiles.remove(&place).and_then(|h| h.tile) {
                self.freed.push(texture);
            }
        }
    }

    /// Drops every tile.
    pub fn clear(&mut self) {
        let textures = self.tiles.drain().filter_map(|(_, h)| h.tile);
        self.freed.extend(textures.map(|t| t.1));
    }

    /// The textures no longer held, for the caller to free.
    pub fn take_freed(&mut self) -> Vec<T> {
        std::mem::take(&mut self.freed)
    }
}

/// A region of one map.
type RegionOf = (MapOf, RegionPos);

/// The heights of a painted region, as [`project::MapTiles`] gives them.
#[derive(Clone, Debug)]
pub struct RegionHeights {
    /// The top block of each column.
    pub tops: Arc<[i16]>,
    /// The lowest floor of each cell of 8 x 8 columns.
    pub floors: Arc<[i16]>,
}

/// The heights of painted regions, the one used longest ago first.
#[derive(Default)]
pub struct Tops {
    held: Vec<(RegionOf, RegionHeights)>,
    /// How often heights have been put.
    version: u64,
}

impl Tops {
    /// Takes the heights of a region.
    pub fn put(&mut self, of: MapOf, region: RegionPos, heights: RegionHeights) {
        self.held.retain(|(key, _)| *key != (of, region));
        if self.held.len() == TOPS {
            self.held.remove(0);
        }
        self.held.push(((of, region), heights));
        self.version += 1;
    }

    /// Changes whenever heights arrive.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// The heights of a region, if held.
    pub fn get(&mut self, of: MapOf, region: RegionPos) -> Option<RegionHeights> {
        let at = self.held.iter().position(|(key, _)| *key == (of, region))?;
        let entry = self.held.remove(at);
        let heights = entry.1.clone();
        self.held.push(entry);
        Some(heights)
    }
}

#[cfg(test)]
mod tests {
    use map::MapLevel;
    use world::Dimension;

    use super::*;

    fn of(cut: Option<i32>) -> MapOf {
        MapOf {
            dim: Dimension::Overworld,
            cut,
        }
    }

    fn place(x: i32) -> Place {
        let level = MapLevel::ALL[4];
        (of(None), TileKey { level, x, z: 0 })
    }

    /// Puts a new finished tile whose texture is `id`.
    fn put(shelf: &mut Shelf<(), u32>, x: i32, id: u32) {
        shelf.put(place(x), Some(&Arc::new(())), true, |_| id);
    }

    #[test]
    fn a_tile_is_registered_once_and_stays_finished() {
        let mut shelf = Shelf::<(), u32>::new();
        let tile = Arc::new(());
        shelf.put(place(0), Some(&tile), false, |_| 1);
        assert!(!shelf.finished(place(0)));
        shelf.put(place(0), Some(&tile), true, |_| panic!("registered again"));
        assert!(shelf.finished(place(0)));
        shelf.put(place(0), Some(&Arc::new(())), false, |_| {
            panic!("a late draft")
        });
        assert_eq!(shelf.texture(place(0)), Some(1));
        assert!(shelf.take_freed().is_empty());
        put(&mut shelf, 0, 2);
        assert_eq!(shelf.take_freed(), [1]);
        // Finished without a tile: nothing to draw.
        shelf.put(place(1), None, true, |_| 3);
        assert!(shelf.finished(place(1)) && shelf.texture(place(1)).is_none());
        assert_eq!(shelf.places().collect::<Vec<_>>(), [place(0)]);
        let mut finished: Vec<Place> = shelf.finished_places().collect();
        finished.sort_unstable_by_key(|p| p.1);
        assert_eq!(finished, [place(0), place(1)]);
    }

    #[test]
    fn the_one_drawn_longest_ago_leaves_first_and_never_one_of_the_view() {
        let mut shelf = Shelf::new();
        for x in 0..TILES as i32 {
            put(&mut shelf, x, x as u32);
        }
        shelf.trim(&[]);
        assert!(shelf.take_freed().is_empty());
        shelf.drawn(place(0));
        put(&mut shelf, 1000, 1000);
        put(&mut shelf, 1001, 1001);
        shelf.trim(&[place(1)]);
        let mut freed = shelf.take_freed();
        freed.sort_unstable();
        assert_eq!(freed, [2, 3]);
        shelf.clear();
        assert_eq!(shelf.take_freed().len(), TILES);
        assert_eq!(shelf.places().count(), 0);
    }

    #[test]
    fn remembers_the_map_before() {
        let mut shelf = Shelf::<(), u32>::new();
        shelf.show(of(None));
        assert_eq!(shelf.previous(), None);
        shelf.show(of(Some(5)));
        shelf.show(of(Some(5)));
        assert_eq!(shelf.previous(), Some(of(None)));
    }

    #[test]
    fn heights_are_limited() {
        let mut tops = Tops::default();
        let region = |x| RegionPos { x, z: 0 };
        let heights = || RegionHeights {
            tops: Arc::from([0_i16]),
            floors: Arc::from([0_i16]),
        };
        for x in 0..TOPS as i32 {
            tops.put(of(None), region(x), heights());
        }
        assert!(tops.get(of(None), region(0)).is_some());
        tops.put(of(None), region(-1), heights());
        assert!(tops.get(of(None), region(0)).is_some());
        assert!(tops.get(of(None), region(1)).is_none());
    }
}
