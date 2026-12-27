//! The field "Find" on the map and in the isometric view: what is typed, what was chosen and
//! the reading of the world behind it.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{self, Context, Event, Id, Key, Pos2, Rect};
use project::{BiomeHeld, Holdings, MOST_SPOTS, SavedPlace, SignHeld, Sought, Spots, TypedPlace};
use world::{ChunkPos, Dimension};

mod aim;
mod card;
mod draw;
mod job;
mod marks;
mod rows;
mod walk;

use job::Job;
pub use marks::GROUND;
use marks::{Dot, Marks};
use rows::Pick;
use walk::Walk;

use crate::opening::World;
use crate::pins::{Kind, Pin};
use crate::view_keys;

/// The farthest a typed place is taken from the middle of a world.
const FARTHEST: i32 = 30_000_000;

/// The id of the text field.
pub fn field_id() -> Id {
    Id::unique("find field")
}

/// What the field asks of the screen it lies on.
#[derive(Debug, PartialEq)]
pub enum Ask {
    /// Put this place in the middle: x, the height if known, z.
    GoTo(i32, Option<i32>, i32),
    /// Do what "Hide above this block" does at this height.
    HideAbove(i32),
}

/// What the screen tells the field about itself.
pub struct Env<'a> {
    pub world: &'a Arc<World>,
    pub dim: Dimension,
    /// The column in the middle of the view.
    pub near: [i32; 2],
    pub cut: Option<i32>,
    /// The highest height of the dimension.
    pub highest: i32,
    /// The picture the field lies on.
    pub area: Rect,
    /// The places of the dimension.
    pub places: &'a [Pin],
    /// False when the saved places could not be read.
    pub readable: bool,
}

/// A hit that was chosen.
enum Chosen {
    Block {
        /// The id that is sought.
        id: String,
        spots: Job<Arc<Spots>>,
        walk: Walk,
        moved: bool,
    },
    Biome {
        id: String,
        moved: bool,
    },
    Sign(SignHeld),
    Place(TypedPlace),
    /// One of the places with a pin.
    Pin(Pin),
}

/// A key the field takes while it has the focus.
#[derive(Clone, Copy, PartialEq)]
enum Press {
    Up,
    Down,
    /// Up and Down with Shift.
    BlockUp,
    BlockDown,
    Enter,
}

/// The places of a biome, as asked from `near`.
struct Biome {
    near: [i32; 2],
    spots: Job<Spots>,
}

/// The field "Find" of one open world.
#[derive(Default)]
pub struct Finder {
    text: String,
    /// The list shows.
    open: bool,
    /// The text field has the keyboard.
    focused: bool,
    /// Ctrl+F was pressed.
    wanted: bool,
    /// The row Enter chooses.
    row: usize,
    chosen: Option<Chosen>,
    presses: Vec<Press>,
    /// What each dimension holds, read at the first focus.
    holdings: HashMap<Dimension, Job<Holdings>>,
    biomes: HashMap<(Dimension, String), Biome>,
    /// Whether a higher block lies over the place last asked about.
    covered: Option<([i32; 3], bool)>,
    /// Where the field and what hangs under it were drawn last.
    rect: Option<Rect>,
    /// The picture of a point on the map.
    dot: Dot,
    /// The list has said that the places could not be read.
    telling: bool,
    told: bool,
}

impl Finder {
    /// Whether the text field has the keyboard, so that no letter acts on the view.
    pub fn typing(&self) -> bool {
        self.focused
    }

    /// Whether the field or its list lies at `p`.
    pub fn covers(&self, p: Pos2) -> bool {
        self.rect.is_some_and(|r| r.contains(p))
    }

    /// The place chosen, while its card is open.
    pub fn chosen_pin(&self) -> Option<&Pin> {
        match &self.chosen {
            Some(Chosen::Pin(pin)) => Some(pin),
            _ => None,
        }
    }

    /// Takes the field off the screen, as on the tab 3D; the search stays.
    pub fn leave(&mut self) {
        self.focused = false;
        self.wanted = false;
        self.presses.clear();
        self.rect = None;
    }

    /// Another dimension: the text stays, the places go.
    pub fn switched(&mut self) {
        self.chosen = None;
        self.row = 0;
        self.open = !self.text.is_empty();
    }

    fn clear(&mut self) {
        self.text.clear();
        self.chosen = None;
        self.row = 0;
    }

    /// Follows the saved place `old` to its new name, or lets it go if it was removed.
    pub fn place_changed(&mut self, old: &SavedPlace, name: Option<&str>) {
        let Some(Chosen::Pin(pin)) = &mut self.chosen else {
            return;
        };
        let same = matches!(pin.kind, Kind::Saved(_))
            && pin.name == old.name
            && (pin.x, pin.y, pin.z) == (old.x, Some(old.y), old.z);
        if !same {
            return;
        }
        match name {
            Some(name) => {
                pin.name = name.to_string();
                self.text = name.to_string();
            }
            None => {
                self.clear();
                self.open = false;
            }
        }
    }

    /// Takes the field's keys out of a frame's input: Ctrl+F, Escape and, with the focus, Up,
    /// Down and Enter.
    pub fn filter(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        let held = ctx.memory(|m| m.focused());
        self.focused = held == Some(field_id());
        raw.events.retain(|event| {
            let Event::Key {
                key,
                physical_key,
                pressed: true,
                modifiers,
                ..
            } = event
            else {
                return true;
            };
            if modifiers.ctrl || modifiers.command {
                if !modifiers.alt && view_keys::place(*key, *physical_key) == Key::F {
                    self.wanted = true;
                    return false;
                }
                return true;
            }
            match key {
                Key::Escape => {
                    let ours = self.focused || held.is_none();
                    if ours && (!self.text.is_empty() || self.chosen.is_some()) {
                        self.clear();
                        false
                    } else if self.focused {
                        ctx.memory_mut(|m| m.surrender_focus(field_id()));
                        self.focused = false;
                        self.open = false;
                        false
                    } else {
                        true
                    }
                }
                Key::ArrowUp | Key::ArrowDown | Key::Enter if self.focused => {
                    self.presses.push(match key {
                        Key::ArrowUp if modifiers.shift => Press::BlockUp,
                        Key::ArrowDown if modifiers.shift => Press::BlockDown,
                        Key::ArrowUp => Press::Up,
                        Key::ArrowDown => Press::Down,
                        _ => Press::Enter,
                    });
                    false
                }
                _ => true,
            }
        });
    }

    /// Takes over what the threads have read; true while one is still at work.
    fn poll(&mut self, ctx: &Context) -> bool {
        let mut busy = false;
        for job in self.holdings.values_mut() {
            busy |= job.poll(ctx);
        }
        for biome in self.biomes.values_mut() {
            busy |= biome.spots.poll(ctx);
        }
        if let Some(Chosen::Block { spots, walk, .. }) = &mut self.chosen {
            busy |= spots.poll(ctx);
            if let Some(blocks) = &mut walk.blocks {
                busy |= blocks.poll(ctx);
            }
        }
        busy
    }

    fn read(&mut self, ctx: &Context, env: &Env<'_>) {
        let (world, dim) = (Arc::clone(env.world), env.dim);
        self.holdings.entry(dim).or_insert_with(|| {
            Job::start(ctx, move |state| Holdings::read(&world.open, dim, state))
        });
    }

    fn biome_job(ctx: &Context, env: &Env<'_>, id: String) -> Biome {
        let (world, dim, near) = (Arc::clone(env.world), env.dim, env.near);
        let spots = Job::start(ctx, move |state| {
            world.open.spots(dim, Sought::Biome(&id), near, state)
        });
        Biome { near, spots }
    }

    /// How far the nearest column of a biome is, if its places are known.
    fn biome_distance(&self, dim: Dimension, id: &str, near: [i32; 2]) -> Option<u64> {
        let biome = self.biomes.get(&(dim, id.to_string()))?;
        let spots = biome.spots.get()?.as_ref().ok()?;
        if biome.near == near {
            let [x, _, z] = *spots.nearest.first()?;
            return Some(rows::distance([x, z], near));
        }
        // Since the view has moved: to the nearest chunk, good to a chunk's size.
        let to_chunk = |c: &(ChunkPos, u32)| {
            let axis = |chunk: i32, at: i32| at.clamp(chunk * 16, chunk * 16 + 15);
            rows::distance([axis(c.0.x, near[0]), axis(c.0.z, near[1])], near)
        };
        spots.chunks.iter().map(to_chunk).min()
    }

    /// Looks up the places of the biomes in the list, one after another, for their distances.
    fn measure(&mut self, ctx: &Context, env: &Env<'_>, shown: &[BiomeHeld]) {
        if self.biomes.values().any(|b| b.spots.get().is_none()) {
            return;
        }
        let next = shown
            .iter()
            .find(|b| !self.biomes.contains_key(&(env.dim, b.id.clone())));
        if let Some(next) = next {
            let job = Self::biome_job(ctx, env, next.id.clone());
            self.biomes.insert((env.dim, next.id.clone()), job);
        }
    }

    /// Takes the hit of a row.
    fn choose(&mut self, ctx: &Context, env: &Env<'_>, pick: Pick, asks: &mut Vec<Ask>) {
        // What only measures distances gives way.
        self.biomes.retain(|_, b| b.spots.get().is_some());
        self.row = 0;
        self.open = false;
        self.chosen = Some(match pick {
            Pick::Block(held) => {
                self.text.clone_from(&held.name);
                let (world, dim, near) = (Arc::clone(env.world), env.dim, env.near);
                let id = held.ids.first().cloned().unwrap_or_default();
                let what = id.clone();
                let spots = Job::start(ctx, move |state| {
                    let spots = world.open.spots(dim, Sought::Block(&what), near, state);
                    spots.map(|s| s.map(Arc::new))
                });
                Chosen::Block {
                    id,
                    spots,
                    walk: Walk::default(),
                    moved: false,
                }
            }
            Pick::Biome(held) => {
                self.text.clone_from(&held.name);
                let key = (env.dim, held.id.clone());
                // The nearest place is the one nearest to the middle as it is now.
                if self.biomes.get(&key).is_none_or(|b| b.near != env.near) {
                    let job = Self::biome_job(ctx, env, held.id.clone());
                    self.biomes.insert(key, job);
                }
                Chosen::Biome {
                    id: held.id,
                    moved: false,
                }
            }
            Pick::Sign(sign) => {
                self.text.clone_from(&sign.text);
                let [x, y, z] = sign.pos;
                asks.push(Ask::GoTo(x, Some(y), z));
                Chosen::Sign(sign)
            }
            Pick::Pin(pin) => {
                self.text.clone_from(&pin.name);
                asks.push(Ask::GoTo(pin.x, pin.y, pin.z));
                Chosen::Pin(pin)
            }
            Pick::Place(place) => {
                let held = |v: i32| v.clamp(-FARTHEST, FARTHEST);
                let place = TypedPlace {
                    x: held(place.x),
                    y: place.y,
                    z: held(place.z),
                };
                asks.push(Ask::GoTo(place.x, place.y, place.z));
                Chosen::Place(place)
            }
        });
        // A sign's text is read from its beginning; a name is left with the caret after it.
        let sign = matches!(self.chosen, Some(Chosen::Sign(_)));
        let caret = if sign { 0 } else { self.text.chars().count() };
        let mut state = TextEditState::load(ctx, field_id()).unwrap_or_default();
        let at = CCursorRange::one(CCursor::new(caret));
        state.cursor.set_char_range(Some(at));
        state.store(ctx, field_id());
    }

    /// Moves to the nearest place once it is found.
    fn arrive(&mut self, dim: Dimension, asks: &mut Vec<Ask>) {
        let (spots, moved) = match &mut self.chosen {
            Some(Chosen::Block { spots, moved, .. }) => {
                let spots = spots.get().map(|r| r.as_deref());
                (spots, moved)
            }
            Some(Chosen::Biome { id, moved }) => {
                let biome = self.biomes.get(&(dim, id.clone()));
                let spots = biome.and_then(|b| b.spots.get());
                (spots.map(Result::as_ref), moved)
            }
            _ => return,
        };
        if let Some(Ok(spots)) = spots
            && !*moved
        {
            *moved = true;
            if let Some(&[x, y, z]) = spots.nearest.first() {
                asks.push(Ask::GoTo(x, Some(y), z));
            }
        }
    }

    /// Draws the ring of the chosen hit, which goes over the pins.
    pub fn paint_ring(
        &self,
        dim: Dimension,
        painter: &egui::Painter,
        place: impl Fn([f64; 3]) -> Pos2,
    ) {
        self.marks(dim).paint_ring(painter, place);
    }

    /// Draws what the chosen hit tints and dots on the picture; `place` gives where a point of the
    /// world is on the screen.
    pub fn paint(
        &mut self,
        dim: Dimension,
        painter: &egui::Painter,
        clip: Rect,
        place: impl Fn([f64; 3]) -> Pos2,
    ) {
        // Apart, as the marks borrow the rest.
        let mut dot = std::mem::take(&mut self.dot);
        self.marks(dim).paint(painter, clip, &mut dot, place);
        self.dot = dot;
    }

    fn marks(&self, dim: Dimension) -> Marks<'_> {
        let mut marks = Marks::default();
        match &self.chosen {
            Some(Chosen::Block { spots, walk, .. }) => {
                if let Some(Ok(spots)) = spots.get() {
                    // Too many for points: the chunks, and over them the group looked at.
                    if spots.total > MOST_SPOTS as u64 {
                        marks.chunks = &spots.chunks;
                        marks.points = walk.held();
                    } else {
                        marks.points = &spots.nearest;
                    }
                    marks.ring = walk.block(spots);
                }
            }
            Some(Chosen::Biome { id, .. }) => {
                let biome = self.biomes.get(&(dim, id.clone()));
                if let Some(Ok(spots)) = biome.and_then(|b| b.spots.get()) {
                    marks.chunks = &spots.chunks;
                }
            }
            Some(Chosen::Sign(sign)) => marks.ring = Some(sign.pos),
            Some(Chosen::Place(p)) => marks.ring = Some([p.x, p.y.unwrap_or(GROUND), p.z]),
            // Its pin marks it.
            Some(Chosen::Pin(_)) | None => {}
        }
        marks
    }
}

/// Whether a block of this name is air.
pub fn is_air(name: &str) -> bool {
    matches!(
        name,
        "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air" | world::AIR
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Modifiers, RawInput};

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    /// What is left of one key's frame.
    fn filtered(finder: &mut Finder, ctx: &Context, event: Event) -> usize {
        let mut raw = RawInput {
            events: vec![event],
            ..RawInput::default()
        };
        finder.filter(ctx, &mut raw);
        raw.events.len()
    }

    #[test]
    fn the_card_of_a_place_follows_its_name_and_its_removal() {
        let place = |name: &str| SavedPlace {
            name: name.to_string(),
            dimension: Dimension::Overworld,
            x: 1,
            y: 2,
            z: 3,
        };
        let pin = Pin {
            kind: Kind::Saved(0),
            name: "Mill".to_string(),
            x: 1,
            y: Some(2),
            z: 3,
        };
        let mut finder = Finder {
            text: "Mill".to_string(),
            chosen: Some(Chosen::Pin(pin)),
            ..Finder::default()
        };
        // Another place's change leaves it.
        finder.place_changed(&place("Barn"), None);
        assert_eq!(finder.text, "Mill");
        finder.place_changed(&place("Mill"), Some("Farm"));
        assert_eq!(finder.text, "Farm");
        assert!(matches!(&finder.chosen, Some(Chosen::Pin(p)) if p.name == "Farm"));
        finder.place_changed(&place("Farm"), None);
        assert!(finder.text.is_empty() && finder.chosen.is_none());
    }

    #[test]
    fn escape_empties_the_field_and_then_takes_the_focus() {
        let ctx = Context::default();
        let none = Modifiers::NONE;
        let mut finder = Finder {
            text: "bell".to_string(),
            ..Finder::default()
        };
        ctx.memory_mut(|m| m.request_focus(field_id()));
        assert_eq!(filtered(&mut finder, &ctx, key(Key::ArrowDown, none)), 0);
        assert!(finder.presses == [Press::Down] && finder.typing());
        assert_eq!(filtered(&mut finder, &ctx, key(Key::Escape, none)), 0);
        assert!(finder.text.is_empty() && finder.typing());
        assert_eq!(filtered(&mut finder, &ctx, key(Key::Escape, none)), 0);
        assert!(!finder.typing());
        assert_eq!(ctx.memory(|m| m.focused()), None);
        // The next one goes back a screen, as ever.
        assert_eq!(filtered(&mut finder, &ctx, key(Key::Escape, none)), 1);
        assert_eq!(filtered(&mut finder, &ctx, key(Key::Enter, none)), 1);
        assert_eq!(filtered(&mut finder, &ctx, key(Key::F, Modifiers::CTRL)), 0);
        assert!(finder.wanted);
    }
}
