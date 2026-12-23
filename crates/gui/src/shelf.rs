//! The map tiles and heights the window holds. The textures are handed out by the caller, so
//! the bookkeeping needs no GPU.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::Arc;

use map::TileKey;
use world::RegionPos;

use crate::map_worker::MapOf;

/// The most map tiles held, unless the view needs more.
pub const TILES: usize = 256;
/// The most regions whose heights are held.
const TOPS: usize = 256;

/// A tile of one kind of picture, `O` saying which: by default the map's.
pub type Place<O = MapOf> = (O, TileKey);

struct Held<S, T> {
    /// The tile and its texture; `None` where no region exists.
    tile: Option<(Arc<S>, T)>,
    finished: bool,
    /// The picture shows every region of the tile, finished or not.
    solid: bool,
    used: u64,
}

/// The tiles held, `S` as made and `T` as drawn.
pub struct Shelf<S, T, O = MapOf> {
    tiles: HashMap<Place<O>, Held<S, T>>,
    /// The most tiles held, unless the view needs more.
    limit: usize,
    clock: u64,
    freed: Vec<T>,
    of: Option<O>,
    previous: Option<O>,
}

impl<S, T: Copy, O: Copy + Eq + Hash> Shelf<S, T, O> {
    /// An empty shelf for `limit` tiles.
    pub fn new(limit: usize) -> Shelf<S, T, O> {
        Shelf {
            limit,
            tiles: HashMap::new(),
            clock: 0,
            freed: Vec::new(),
            of: None,
            previous: None,
        }
    }

    /// The picture held of a place, as made; `None` where there is none.
    pub fn made(&self, place: Place<O>) -> Option<Arc<S>> {
        let held = self.tiles.get(&place)?;
        held.tile.as_ref().map(|(tile, _)| Arc::clone(tile))
    }

    /// Says which map is on screen.
    pub fn show(&mut self, of: O) {
        if self.of != Some(of) {
            self.previous = self.of;
            self.of = Some(of);
        }
    }

    /// Like [`Shelf::show`] while the height is being changed: the tiles of `start` stay as they
    /// are, those of any other map on screen move on to the next.
    pub fn follow(&mut self, of: O, start: O) {
        let Some(current) = self.of.filter(|&c| c != of) else {
            return self.show(of);
        };
        if current != start {
            if of == start {
                self.forget(current);
            } else {
                self.rename(current, of);
            }
        }
        self.show(of);
    }

    /// Drops every tile of one map.
    fn forget(&mut self, of: O) {
        let freed = &mut self.freed;
        self.tiles.retain(|place, held| {
            if place.0 == of
                && let Some((_, texture)) = held.tile.take()
            {
                freed.push(texture);
            }
            place.0 != of
        });
    }

    /// The map that was on screen before this one.
    pub fn previous(&self) -> Option<O> {
        self.previous
    }

    /// Takes a tile; `register` is called only for one not held yet.
    pub fn put(
        &mut self,
        place: Place<O>,
        tile: Option<&Arc<S>>,
        finished: bool,
        register: impl FnOnce(&S) -> T,
    ) {
        self.clock += 1;
        let held = self.tiles.entry(place).or_insert(Held {
            tile: None,
            finished: false,
            solid: false,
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
        held.solid = finished || (same && held.solid);
        if !same {
            let new = tile.map(|t| (Arc::clone(t), register(t)));
            if let Some((_, texture)) = std::mem::replace(&mut held.tile, new) {
                self.freed.push(texture);
            }
        }
    }

    /// True when the tile needs no more work.
    pub fn finished(&self, place: Place<O>) -> bool {
        self.tiles.get(&place).is_some_and(|h| h.finished)
    }

    /// Notes that the held picture shows every region of its tile.
    pub fn solid(&mut self, place: Place<O>) {
        if let Some(held) = self.tiles.get_mut(&place) {
            held.solid = true;
        }
    }

    /// The places of the pictures with no region left out: what lies under their empty pixels
    /// must not show.
    pub fn solid_places(&self) -> impl Iterator<Item = Place<O>> + '_ {
        let solid = self.tiles.iter().filter(|(_, h)| h.finished || h.solid);
        solid.map(|(&place, _)| place)
    }

    /// The texture of a held tile.
    pub fn texture(&self, place: Place<O>) -> Option<T> {
        self.tiles.get(&place)?.tile.as_ref().map(|t| t.1)
    }

    /// The places of the tiles that have a texture.
    pub fn places(&self) -> impl Iterator<Item = Place<O>> + '_ {
        let drawable = self.tiles.iter().filter(|(_, h)| h.tile.is_some());
        drawable.map(|(&place, _)| place)
    }

    /// The places of the finished tiles, with a texture or without.
    pub fn finished_places(&self) -> impl Iterator<Item = Place<O>> + '_ {
        let finished = self.tiles.iter().filter(|(_, h)| h.finished);
        finished.map(|(&place, _)| place)
    }

    /// Notes that a tile has been drawn.
    pub fn drawn(&mut self, place: Place<O>) {
        self.clock += 1;
        if let Some(held) = self.tiles.get_mut(&place) {
            held.used = self.clock;
        }
    }

    /// Gives the tiles of `from` to `to`, unfinished: each shows until its new picture comes.
    pub fn rename(&mut self, from: O, to: O) {
        let keys: Vec<Place<O>> = self.tiles.keys().filter(|p| p.0 == from).copied().collect();
        for key in keys {
            let Some(mut held) = self.tiles.remove(&key) else {
                continue;
            };
            held.finished = false;
            if let Some(Held {
                tile: Some((_, texture)),
                ..
            }) = self.tiles.insert((to, key.1), held)
            {
                self.freed.push(texture);
            }
        }
        for of in [&mut self.of, &mut self.previous] {
            if *of == Some(from) {
                *of = Some(to);
            }
        }
    }

    /// Drops tiles down to the limit, those drawn longest ago first and none of `keep`.
    pub fn trim(&mut self, keep: &[Place<O>]) {
        let excess = self.tiles.len().saturating_sub(self.limit);
        if excess == 0 {
            return;
        }
        let keep: HashSet<&Place<O>> = keep.iter().collect();
        let mut old: Vec<(u64, Place<O>)> = self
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
        let of = of.unlit();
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
        let of = of.unlit();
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
            light: Default::default(),
        }
    }

    fn place(x: i32) -> Place {
        let level = MapLevel::ONE;
        (of(None), TileKey { level, x, z: 0 })
    }

    /// Puts a new finished tile whose texture is `id`.
    fn put(shelf: &mut Shelf<(), u32>, x: i32, id: u32) {
        shelf.put(place(x), Some(&Arc::new(())), true, |_| id);
    }

    #[test]
    fn a_tile_is_registered_once_and_stays_finished() {
        let mut shelf = Shelf::<(), u32>::new(TILES);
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
        let mut shelf = Shelf::new(TILES);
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
        let mut shelf = Shelf::<(), u32>::new(TILES);
        shelf.show(of(None));
        assert_eq!(shelf.previous(), None);
        shelf.show(of(Some(5)));
        shelf.show(of(Some(5)));
        assert_eq!(shelf.previous(), Some(of(None)));
    }

    #[test]
    fn the_pictures_a_drag_began_with_stay_held() {
        let mut shelf = Shelf::<(), u32>::new(TILES);
        let at = |cut, x| {
            let level = MapLevel::ONE;
            (of(cut), TileKey { level, x, z: 0 })
        };
        let start = of(None);
        shelf.show(start);
        put(&mut shelf, 0, 1);
        // The first step: the start stays underneath.
        shelf.follow(of(Some(9)), start);
        assert_eq!(shelf.previous(), Some(start));
        shelf.put(at(Some(9), 0), Some(&Arc::new(())), true, |_| 2);
        // Further steps: the last picture moves along, unfinished.
        shelf.follow(of(Some(8)), start);
        assert_eq!(shelf.texture(at(Some(8), 0)), Some(2));
        // Still a whole picture, so nothing shows through it.
        assert!(shelf.solid_places().any(|p| p == at(Some(8), 0)));
        assert!(!shelf.finished(at(Some(8), 0)));
        assert_eq!(shelf.texture(at(Some(9), 0)), None);
        assert_eq!(shelf.previous(), Some(start));
        assert!(shelf.finished(place(0)) && shelf.texture(place(0)) == Some(1));
        // Back at the start: there at once.
        shelf.follow(start, start);
        assert!(shelf.finished(place(0)) && shelf.texture(place(0)) == Some(1));
        assert_eq!(shelf.take_freed(), [2]);
        // And away again: nothing of the start moves.
        shelf.follow(of(Some(7)), start);
        assert_eq!(shelf.texture(place(0)), Some(1));
        assert_eq!(shelf.previous(), Some(start));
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
