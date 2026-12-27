//! The regions of the isometric view on the graphics card, kept within its budget.

use std::collections::HashMap;

use world::RegionPos;

use crate::IsoPrepared;

/// How urgent a region is, the smallest first: the phase and place of the most urgent tile that
/// needs it, and its distance to the nearest wanted tile.
pub(crate) type Rank = (u8, usize, u64);

/// The phase of a region that no wanted tile needs.
pub(crate) const NOT_NEEDED: u8 = u8::MAX;

/// What is known of a region that was loaded once, whether or not it is still held.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Known {
    /// Bytes of its stored bricks and of its other words.
    pub bricks: u64,
    pub words: u64,
    /// The block y just above its highest block that a ray can see.
    pub top: i32,
    /// Bytes of its light levels, 0 when they were never on the card.
    pub levels: u64,
}

/// A region on the card.
#[derive(Clone, Copy, Debug)]
struct Held {
    size: Known,
    /// The directions it holds.
    sides: u8,
    /// Bytes of its light levels on the card, 0 without them.
    levels: u64,
}

/// The most the regions may take.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// For stored bricks, and for the other words.
    pub bricks: u64,
    pub words: u64,
    /// For the light levels, which only the game's own light loads.
    pub levels: u64,
    /// For the tiles' images and sums; sums are not started beyond it.
    pub tiles: u64,
}

/// The least of a budget left to the tile images and sums.
const TILE_SHARE: u64 = 64 << 20;
/// Room of the word buffer above the words of the regions, for the models and tables all regions
/// share. Such a table moves to a free block of its own when it grows.
const SHARED_WORDS: u64 = 24 << 20;
/// The bytes of the light levels of a region that was never loaded.
const LEVELS_GUESS: u64 = 16 << 20;

impl Limits {
    /// The shares of a budget: a fifth for the words of the regions, [`SHARED_WORDS`] on top, a
    /// tenth (at least [`TILE_SHARE`]) for the tile images and sums, and the rest for bricks. Light
    /// levels may take half; all of it together stays below the budget.
    pub fn of(budget: u64) -> Limits {
        let words = budget / 5;
        let tiles = (budget / 10).max(TILE_SHARE);
        Limits {
            bricks: budget.saturating_sub(words + SHARED_WORDS + tiles),
            words,
            levels: budget / 2,
            tiles,
        }
    }
}

/// Room for the model images and for what the buffers hold beyond their regions.
const OTHER: u64 = 32 << 20;
/// [`SHARED_WORDS`] of a picture that is saved in the game's own light, and of one of the Nether.
const SHARED_LEVEL_WORDS: u64 = 64 << 20;
const SAVING_NETHER_WORDS: u64 = 96 << 20;

/// The scene with its account of what it holds.
pub(crate) struct IsoScene {
    pub scene: gpu::RegionScene,
    pub limits: Limits,
    /// The most the word buffer may take. Told to the scene when the first region comes, as the
    /// scene's limit can be lowered only.
    word_room: u64,
    /// The regions held.
    held: HashMap<RegionPos, Held>,
    /// The direction the view looks in, as a bit of [`iso::Direction::bit`].
    pub side: u8,
    /// True while path samples are drawn: their rays leave the view's way, so only regions
    /// with all sides serve.
    pub complete: bool,
    pub known: HashMap<RegionPos, Known>,
    bricks: u64,
    words: u64,
    levels: u64,
    pub added: u64,
    pub removed: u64,
}

impl IsoScene {
    pub fn new(
        gpu: &gpu::Gpu,
        (min_y, max_y): (i32, i32),
        budget: u64,
        side: u8,
    ) -> Result<Self, String> {
        let limits = Limits::of(budget);
        let mut scene = gpu::RegionScene::new(gpu, min_y, max_y, limits.bricks.max(1 << 20))?;
        scene.limit_levels(limits.levels);
        Ok(IsoScene {
            scene,
            limits,
            word_room: limits.words + SHARED_WORDS,
            held: HashMap::new(),
            side,
            complete: false,
            known: HashMap::new(),
            bricks: 0,
            words: 0,
            levels: 0,
            added: 0,
            removed: 0,
        })
    }

    /// The shares of `budget` for a picture that is saved. All that was loaded stays on the card
    /// until something else needs the room, so the regions get less of the word buffer, which
    /// leaves room for the tables all of them share. With `levels` the buffers, which do not
    /// shrink, stay within the budget together also when all fill to their limits: a region's
    /// words are few, and its levels a little less than its bricks. In the `nether` a region has
    /// many times as many words as bricks, so they and the tables get more room.
    pub fn shares_for_saving(&mut self, budget: u64, levels: bool, nether: bool) {
        let shared = if nether {
            self.limits.words = budget / 6;
            SAVING_NETHER_WORDS
        } else if levels {
            self.limits.words = budget / 10;
            SHARED_LEVEL_WORDS
        } else {
            // The tables move as they grow and can cut the word buffer up, so it gets more room
            // above the regions, taken from the bricks.
            let more = SHARED_LEVEL_WORDS - SHARED_WORDS;
            self.word_room += more;
            self.limits.bricks = self.limits.bricks.saturating_sub(more);
            self.limits.words -= self.limits.words * 3 / 8;
            return;
        };
        let words = self.limits.words + shared;
        self.word_room = words;
        let rest = budget.saturating_sub(words + OTHER + self.limits.tiles / 2);
        if levels {
            (self.limits.bricks, self.limits.levels) = (rest / 9 * 5, rest / 9 * 4);
            self.scene.limit_levels(self.limits.levels);
        } else {
            self.limits.bricks = rest;
        }
    }

    /// True when the region on the card serves what is drawn now: it holds what the view's side
    /// sees, and all sides when `complete` asks for them.
    pub fn holds(&self, pos: RegionPos) -> bool {
        self.held.get(&pos).is_some_and(|h| {
            h.sides & self.side != 0 && (!self.complete || h.sides == iso::ALL_SIDES)
        })
    }

    /// True when the region on the card holds all sides.
    pub fn complete_at(&self, pos: RegionPos) -> bool {
        self.held
            .get(&pos)
            .is_some_and(|h| h.sides == iso::ALL_SIDES)
    }

    /// True when the region's light levels are on the card.
    pub fn lit(&self, pos: RegionPos) -> bool {
        self.held.get(&pos).is_some_and(|h| h.levels > 0)
    }

    /// The regions on the card that hold all sides.
    pub fn complete_regions(&self) -> impl Iterator<Item = RegionPos> + '_ {
        let all = self.held.iter().filter(|h| h.1.sides == iso::ALL_SIDES);
        all.map(|(&pos, _)| pos)
    }

    /// The bytes on the card: pool pages, word buffer, atlas and light levels.
    pub fn card_bytes(&self) -> u64 {
        let s = self.scene.stats();
        s.page_bytes
            + s.word_buffer_bytes
            + u64::from(s.atlas[0]) * u64::from(s.atlas[1]) * 4
            + self.scene.levels_buffer_bytes()
    }

    /// The mean bytes of a region, for one that was never loaded.
    pub fn mean_size(&self) -> (u64, u64) {
        let n = self.known.len() as u64;
        if n == 0 {
            return (7 << 20, 3 << 19);
        }
        let sum = self.known.values();
        let sum = sum.fold((0, 0), |s, k| (s.0 + k.bricks, s.1 + k.words));
        (sum.0 / n, sum.1 / n)
    }

    /// The mean bytes of the light levels of a region.
    pub fn mean_levels(&self) -> u64 {
        let known = self.known.values().map(|k| k.levels).filter(|&l| l > 0);
        let (sum, n) = known.fold((0, 0), |s, l| (s.0 + l, s.1 + 1));
        sum.checked_div(n).unwrap_or(LEVELS_GUESS)
    }

    /// Adds the models of `prepared`, and the region if it can be given room: regions less urgent
    /// than it are removed, the least urgent first. `total` is what bricks and words may take
    /// together now. False when the region stays out.
    pub fn add(
        &mut self,
        prepared: &IsoPrepared,
        total: u64,
        rank: &dyn Fn(RegionPos) -> Rank,
    ) -> Result<bool, String> {
        self.scene.limit_words(self.word_room);
        // The shared tables get their room first, from the least urgent regions if need be. It
        // ends: each pass removes a region, and with none left adding the models tells why.
        while !self.scene.reserve(&prepared.models, prepared.flags.len())? {
            let held = self.held.keys().map(|&p| (rank(p), p.x, p.z));
            let Some((_, x, z)) = held.max() else {
                break;
            };
            self.remove(RegionPos { x, z });
        }
        // Models come in the order they were made, so they are added in any case.
        if !prepared.images.is_empty() || !prepared.models.models.is_empty() {
            self.scene.add_models(&prepared.models, &prepared.images)?;
        }
        if !prepared.flags.is_empty() {
            self.scene.add_model_flags(&prepared.flags)?;
        }
        let region = &prepared.region;
        let [x, z] = region.pos();
        let pos = RegionPos { x, z };
        let new = Known {
            bricks: region.brick_bytes(),
            words: region.word_bytes(),
            top: region.top(),
            levels: self.known.get(&pos).map_or(0, |k| k.levels),
        };
        // The levels of a region that is replaced stay on the card.
        let mut levels = 0;
        if let Some(&old) = self.held.get(&pos) {
            // A region with more sides takes the place of one with fewer; what was drawn
            // stays right. It does not push out a region that serves the view as it is.
            let more = prepared.sides & !old.sides != 0
                && (prepared.sides & self.side != 0 || old.sides & self.side == 0);
            let bricks = self.bricks - old.size.bricks + new.bricks;
            let words = self.words - old.size.words + new.words;
            let fits = bricks <= self.limits.bricks
                && words <= self.limits.words
                && bricks + words + self.levels <= total;
            if !more || (self.holds(pos) && !fits) {
                return Ok(true);
            }
            levels = old.levels;
            self.held.remove(&pos);
            self.scene.remove([pos.x, pos.z]);
            self.bricks -= old.size.bricks;
            self.words -= old.size.words;
        } else {
            self.added += 1;
        }
        self.known.insert(pos, new);
        let own = rank(pos);
        loop {
            let (bricks, words) = (self.bricks + new.bricks, self.words + new.words);
            let fits = bricks <= self.limits.bricks
                && words <= self.limits.words
                && bricks + words + self.levels <= total;
            // The scene may still refuse: its buffers can be cut up.
            if fits && self.scene.add(region).is_ok() {
                // Now, so that the next picture does not pay for the upload.
                self.scene.wait()?;
                (self.bricks, self.words) = (bricks, words);
                let sides = prepared.sides;
                let held = Held {
                    size: new,
                    sides,
                    levels,
                };
                self.held.insert(pos, held);
                return Ok(true);
            }
            let held = self.held.keys().map(|&p| (rank(p), p.x, p.z));
            match held.max() {
                Some((victim, x, z)) if victim > own => self.remove(RegionPos { x, z }),
                _ => {
                    // It did not get onto the card after all.
                    self.added -= 1;
                    if levels > 0 {
                        self.scene.remove_levels([x, z]);
                        self.levels -= levels;
                    }
                    return Ok(false);
                }
            }
        }
    }

    /// Adds the light levels of a region that is held, making room as [`IsoScene::add`] does;
    /// false when they cannot be given room. Those of a region that is gone are dropped.
    pub fn add_levels(
        &mut self,
        prepared: &gpu::PreparedLevels,
        total: u64,
        rank: &dyn Fn(RegionPos) -> Rank,
    ) -> Result<bool, String> {
        let [x, z] = prepared.pos();
        let pos = RegionPos { x, z };
        if !self.held.get(&pos).is_some_and(|h| h.levels == 0) {
            return Ok(true);
        }
        let size = prepared.bytes();
        if let Some(known) = self.known.get_mut(&pos) {
            known.levels = size;
        }
        let own = rank(pos);
        loop {
            let levels = self.levels + size;
            // The buffer may still refuse: it can be cut up.
            if levels <= self.limits.levels
                && self.bricks + self.words + levels <= total
                && self.scene.add_levels(prepared).is_ok()
            {
                self.scene.wait()?;
                self.levels = levels;
                if let Some(held) = self.held.get_mut(&pos) {
                    held.levels = size;
                }
                return Ok(true);
            }
            let held = self.held.keys().map(|&p| (rank(p), p.x, p.z));
            match held.max() {
                Some((victim, x, z)) if victim > own => self.remove(RegionPos { x, z }),
                _ => return Ok(false),
            }
        }
    }

    pub fn remove(&mut self, pos: RegionPos) {
        if let Some(held) = self.held.remove(&pos) {
            self.scene.remove([pos.x, pos.z]);
            self.scene.remove_levels([pos.x, pos.z]);
            self.bricks -= held.size.bricks;
            self.words -= held.size.words;
            self.levels -= held.levels;
            self.removed += 1;
        }
    }
}

#[cfg(test)]
mod tests;
