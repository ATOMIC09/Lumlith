//! The class table: block states, cell keys and what each key resolved to, kept for a whole run.

use std::collections::HashMap;
use std::sync::Arc;

use blocks::surface::ColumnTint;
use std::hash::{BuildHasherDefault, Hasher};
use trace::{IconLevel, SplitIcon};

use blocks::{Context, Medium, ModelId};
use scene::CellRules;
use world::{BlockState, WorldError};

/// What a model looks like from straight above, from its icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// Nothing is seen from above.
    Empty,
    /// Every texel is fully covered.
    Floor,
    /// Part of the cell is seen through.
    Partial,
    /// Nothing is seen from straight above; a slanted look sees it (a plant).
    Tilted,
}

/// What the drawing keeps of a model's icon.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// The icon levels, 16 x 16 first, 1 x 1 last.
    pub levels: Vec<IconLevel>,
    /// Some texel's first hit is a fallback face.
    pub fallback: bool,
    /// The usual rays straight down saw nothing: the icon was made with the fine or the tilted
    /// rays.
    pub tilted: bool,
    /// The icon's highest straight-down hit, in cell units above the cell floor.
    pub top: f32,
    /// The mean coverage of the icon's level 0.
    pub cover: f32,
    /// Every part of the model holds water.
    pub water: bool,
    /// The icon split by tint, one per water coverage for a model with water; empty when the
    /// drawing uses one tint for the whole map (then `levels` is the whole icon).
    pub split: Vec<SplitIcon>,
}

impl Look {
    /// The colour and the uncovered share of texel `t` of the level of `size` texels a side, in
    /// a column with `tint`. Without a tint, or without a split, it is the icon's own texel.
    pub fn texel(&self, size: usize, t: usize, tint: Option<&ColumnTint>) -> ([f32; 3], f32) {
        let index = self
            .levels
            .iter()
            .position(|l| l.size == size)
            .expect("an icon has the level");
        let (Some(tint), false) = (tint, self.split.is_empty()) else {
            let l = &self.levels[index];
            return (l.acc[t], l.left[t]);
        };
        // The variant made for the column's water coverage (the only one for most models).
        let variant = match self.split.as_slice() {
            [one] => one,
            many => many
                .iter()
                .min_by(|a, b| {
                    let d = |s: &SplitIcon| (s.coverage.unwrap_or(0.0) - tint.water_coverage).abs();
                    d(a).total_cmp(&d(b))
                })
                .expect("a split has a variant"),
        };
        variant.texel(index, t, tint)
    }

    /// The level of `size` texels a side, if the icon has one.
    pub fn level(&self, size: usize) -> Option<&IconLevel> {
        self.levels.iter().find(|l| l.size == size)
    }
}

/// The largest number of distinct block states (ids are packed in 24 bits).
const MAX_STATES: usize = (1 << 24) - 1;

/// A fast hasher for the packed cell keys.
#[derive(Default)]
pub(crate) struct KeyHasher(u64);

impl Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }

    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    fn write_u128(&mut self, v: u128) {
        self.write_u64(v as u64);
        self.write_u64((v >> 64) as u64);
    }
}

pub(crate) type KeyBuild = BuildHasherDefault<KeyHasher>;

/// A cell key: layer-0 id (24 bits), layer-1 id (24 bits), layer-0 context (32 bits), layer-1
/// context (32 bits). Air is key 0.
pub(crate) fn pack(l0: u32, l1: u32, c0: u32, c1: u32) -> u128 {
    (u128::from(l0) << 88) | (u128::from(l1) << 64) | (u128::from(c0) << 32) | u128::from(c1)
}

/// The parts of a key.
pub(crate) fn unpack(key: u128) -> (u32, u32, Context) {
    (
        (key >> 88) as u32,
        ((key >> 64) & 0xff_ffff) as u32,
        Context {
            layer0: (key >> 32) as u32,
            layer1: key as u32,
        },
    )
}

/// Bit of a medium in a medium mask; 0 for none.
fn medium_bit(m: Medium) -> u8 {
    match m {
        Medium::None => 0,
        Medium::Water => 1,
        Medium::Lava => 2,
    }
}

/// What the scan needs to know of a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ModelInfo {
    pub class: Class,
    /// Media that some part holds.
    pub media: u8,
    /// Media that every part holds (0 for a model without parts).
    pub all: u8,
}

impl ModelInfo {
    /// True when every part of the model holds water.
    pub fn is_water(&self) -> bool {
        self.all == medium_bit(Medium::Water)
    }

    /// The info of a model made of parts with these media, with its class.
    pub fn new(class: Class, media: impl Iterator<Item = Medium>) -> ModelInfo {
        let (mut some, mut all, mut any) = (0u8, 3u8, false);
        for m in media {
            let bit = medium_bit(m);
            some |= bit;
            all &= bit;
            any = true;
        }
        ModelInfo {
            class,
            media: some,
            all: if any { all } else { 0 },
        }
    }
}

/// What a cell key resolved to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Entry {
    pub model: ModelId,
    pub info: ModelInfo,
}

/// Block states, cell keys and their resolved models and classes; it stays the same from region
/// to region so that a key is resolved once per run.
#[derive(Debug, Default)]
pub struct ClassTable {
    /// Global block states; id 0 is air, and every air state maps to it.
    pub(crate) states: Vec<BlockState>,
    ids: HashMap<BlockState, u32>,
    /// Per state id: its model depends on the neighbours.
    pub(crate) needs: Vec<bool>,
    pub(crate) entries: HashMap<u128, Entry, KeyBuild>,
    pub(crate) models: HashMap<ModelId, ModelInfo>,
    /// Per model: the 1 x 1 icon level, the colour it adds and what it leaves uncovered.
    pub(crate) tops: HashMap<ModelId, ([f32; 3], f32)>,
    /// Per model: all icon levels and the icon's flags.
    pub(crate) looks: HashMap<ModelId, Arc<Look>>,
    /// Make the icons split by tint.
    pub(crate) split: bool,
}

impl ClassTable {
    /// An empty table.
    pub fn new() -> ClassTable {
        ClassTable {
            states: vec![BlockState::new("minecraft:air", vec![])],
            needs: vec![false],
            ..ClassTable::default()
        }
    }

    /// An empty table whose icons are split by tint when `split`.
    pub fn with_split(split: bool) -> ClassTable {
        ClassTable {
            split,
            ..ClassTable::new()
        }
    }

    /// The number of distinct cell keys resolved so far.
    pub fn keys(&self) -> usize {
        self.entries.len()
    }

    /// The number of distinct models met so far.
    pub fn models(&self) -> usize {
        self.models.len()
    }

    /// The id of `state`, adding it when new; air is 0.
    pub(crate) fn intern(
        &mut self,
        state: BlockState,
        rules: &dyn CellRules,
    ) -> Result<u32, WorldError> {
        if state.is_air() {
            return Ok(0);
        }
        if let Some(&id) = self.ids.get(&state) {
            return Ok(id);
        }
        if self.states.len() >= MAX_STATES {
            return Err(WorldError::Unsupported(
                "too many distinct block states".to_string(),
            ));
        }
        let id = self.states.len() as u32;
        self.needs.push(rules.needs_context(&state));
        self.states.push(state.clone());
        self.ids.insert(state, id);
        Ok(id)
    }
}
