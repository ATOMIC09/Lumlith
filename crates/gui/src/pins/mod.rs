//! The places shown as pins on the map and the isometric view: the user's own, "World spawn"
//! and "Your last position".

use std::path::PathBuf;

use eframe::egui::{Pos2, Rect};
use project::{OpenWorld, PlaceStore, SavedPlace};
use world::{ChunkPos, Dimension, Section};

mod draw;
mod naming;

pub use draw::icon;
use naming::Naming;

use crate::find::GROUND;

/// What a pin stands for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// A saved place, by its number among the world's places.
    Saved(usize),
    Spawn,
    Last,
}

/// A named place of the dimension on screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    pub kind: Kind,
    pub name: String,
    /// East.
    pub x: i32,
    /// Up, if known.
    pub y: Option<i32>,
    /// South.
    pub z: i32,
}

impl Pin {
    /// The block of the pin, at the usual ground where the height is not known.
    pub fn block(&self) -> [i32; 3] {
        [self.x, self.y.unwrap_or(GROUND), self.z]
    }

    /// The point the tip stands on: the top of the block, but the player's feet as they are.
    fn tip(&self) -> [f64; 3] {
        let [x, y, z] = self.block().map(f64::from);
        let up = if self.kind == Kind::Last { 0.0 } else { 1.0 };
        [x + 0.5, y + up, z + 0.5]
    }
}

/// What became of a change to the saved places.
#[derive(Debug, PartialEq)]
pub enum News {
    /// The file did not take it; the words say so.
    Failed(&'static str),
    /// This place has another name now, or is gone.
    Changed(SavedPlace, Option<String>),
}

const NOT_SAVED: &str = "The place could not be saved";
const NOT_CHANGED: &str = "The place could not be changed";

/// The places of one open world.
pub struct Pins {
    store: PlaceStore,
    /// The text the program names the world by.
    world: String,
    /// The height of the spawn point, once it was looked for.
    spawn_y: Option<Option<i32>>,
    /// Where the pins and their names were drawn last.
    shown: Vec<(Kind, Rect, Option<Rect>)>,
    /// The block of the place just saved, which shows while "Places" is off.
    fresh: Option<(Dimension, [i32; 3])>,
    /// The name being typed.
    naming: Option<Naming>,
    /// What the screen has not yet heard of.
    news: Option<News>,
}

impl Pins {
    /// The places of the world named `world`, kept in `file`.
    pub fn new(file: Option<PathBuf>, world: &str) -> Pins {
        Pins {
            store: PlaceStore::load(file),
            world: world.to_string(),
            spawn_y: None,
            shown: Vec::new(),
            fresh: None,
            naming: None,
            news: None,
        }
    }

    /// What became of the last change, told once.
    pub fn take_news(&mut self) -> Option<News> {
        self.news.take()
    }

    /// Whether places can be saved.
    pub fn readable(&self) -> bool {
        self.store.readable()
    }

    /// The places of a dimension: the saved ones, then the two the world gives.
    pub fn of(&mut self, dim: Dimension, world: &OpenWorld) -> Vec<Pin> {
        let saved = self.store.of(&self.world).iter().enumerate();
        let mut pins: Vec<Pin> = saved
            .filter(|(_, p)| p.dimension == dim)
            .map(|(n, p)| Pin {
                kind: Kind::Saved(n),
                name: p.name.clone(),
                x: p.x,
                y: Some(p.y),
                z: p.z,
            })
            .collect();
        let spawn = world.spawn().filter(|_| dim == Dimension::Overworld);
        if let Some([x, z]) = spawn {
            let y = *self.spawn_y.get_or_insert_with(|| {
                let chunk = ChunkPos {
                    x: x.div_euclid(16),
                    z: z.div_euclid(16),
                };
                let read = world.source().read_chunk(dim, chunk).ok().flatten();
                read.and_then(|c| top_of(&c.sections, x, z))
            });
            let name = "World spawn".to_string();
            let kind = Kind::Spawn;
            pins.push(Pin {
                kind,
                name,
                x,
                y,
                z,
            });
        }
        if let Some((_, [x, y, z])) = world.player().filter(|p| p.0 == dim) {
            pins.push(Pin {
                kind: Kind::Last,
                name: "Your last position".to_string(),
                x,
                y: Some(y),
                z,
            });
        }
        pins
    }

    /// Of `pins` those that show: all while "Places" is `on`, and else only the one `chosen` in
    /// "Find" and the one just saved.
    pub fn visible(
        &mut self,
        mut pins: Vec<Pin>,
        dim: Dimension,
        on: bool,
        chosen: Option<&Pin>,
    ) -> Vec<Pin> {
        if on {
            self.fresh = None;
            return pins;
        }
        pins.retain(|p| {
            let found =
                chosen.is_some_and(|c| p.name == c.name && (p.x, p.y, p.z) == (c.x, c.y, c.z));
            let saved = matches!(p.kind, Kind::Saved(_))
                && self.fresh.is_some_and(|f| f == (dim, p.block()));
            found || saved
        });
        pins
    }

    /// The picture was pressed at `at`: unless a pin is there, the one just saved goes.
    pub fn pressed(&mut self, at: Pos2) {
        if self.hit(at).is_none() {
            self.fresh = None;
        }
    }

    /// The saved place of this number.
    fn saved(&self, n: usize) -> Option<SavedPlace> {
        self.store.of(&self.world).get(n).cloned()
    }

    /// Removes a saved place.
    pub fn remove(&mut self, n: usize) {
        if let Some(place) = self.saved(n) {
            self.news = Some(match self.store.remove(&self.world, &place) {
                Ok(()) => News::Changed(place, None),
                Err(_) => News::Failed(NOT_CHANGED),
            });
        }
    }

    /// The pin at `at`, the one drawn on top first.
    pub fn hit(&self, at: Pos2) -> Option<Kind> {
        let on = |(_, pin, name): &&(Kind, Rect, Option<Rect>)| {
            pin.contains(at) || name.is_some_and(|n| n.contains(at))
        };
        self.shown.iter().rev().find(on).map(|s| s.0)
    }

    /// Takes the pins off the screen; a name being typed is not kept.
    pub fn leave(&mut self) {
        self.shown.clear();
        self.fresh = None;
        self.naming = None;
    }
}

/// The height of the highest block of these sections in the column of x and z.
fn top_of(sections: &[Section], x: i32, z: i32) -> Option<i32> {
    let column = (z.rem_euclid(16) * 16 + x.rem_euclid(16)) as usize;
    let tops = sections.iter().filter_map(|section| {
        let layer = section.layers.first()?;
        let filled = (0..16).rev().find(|up| {
            let entry = layer.indices.get(up * 256 + column).copied().unwrap_or(0);
            let state = layer.palette.get(usize::from(entry));
            state.is_some_and(|s| !crate::find::is_air(&s.name))
        })?;
        Some(i32::from(section.y) * 16 + filled as i32)
    });
    tops.max()
}

#[cfg(test)]
mod tests {
    use world::{BlockState, SectionLayer};

    use super::*;

    #[test]
    fn places_that_are_off_show_only_the_chosen_and_the_just_saved() {
        let dim = Dimension::Overworld;
        let pin = |kind, name: &str, x| Pin {
            kind,
            name: name.to_string(),
            x,
            y: Some(2),
            z: 3,
        };
        let all = vec![
            pin(Kind::Saved(0), "Mill", 1),
            pin(Kind::Saved(1), "Barn", 4),
            pin(Kind::Spawn, "World spawn", 9),
        ];
        let mut pins = Pins::new(None, "w");
        assert!(pins.visible(all.clone(), dim, false, None).is_empty());
        let chosen = pins.visible(all.clone(), dim, false, Some(&all[2]));
        assert_eq!(chosen, all[2..]);
        pins.fresh = Some((dim, [4, 2, 3]));
        assert_eq!(pins.visible(all.clone(), dim, false, None), all[1..2]);
        pins.pressed(Pos2::ZERO);
        assert!(pins.visible(all.clone(), dim, false, None).is_empty());
        assert_eq!(pins.visible(all.clone(), dim, true, None), all);
    }

    #[test]
    fn the_top_is_the_highest_block_that_is_not_air() {
        let mut indices = vec![0; 4096];
        indices[3 * 256 + 2 * 16 + 1] = 1;
        let section = |y| Section {
            y,
            layers: vec![SectionLayer {
                palette: vec![
                    BlockState::new(world::AIR, Vec::new()),
                    BlockState::new("minecraft:stone", Vec::new()),
                ],
                indices: indices.clone(),
            }],
        };
        let sections = [section(2), section(-1)];
        assert_eq!(top_of(&sections, 1, -14), Some(35));
        assert_eq!(top_of(&sections, 2, -14), None);
    }
}
