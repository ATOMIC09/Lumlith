//! Which model each cell of a Java world gets: the state's, in one of its looks, and for water
//! and lava the shape their neighbours give them.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::RwLock;
use std::sync::atomic::{AtomicU64, Ordering};

use blocks::{Context, Family, Model, Registry};
use scene::{Cell, CellModel, CellModels, CellRules};
use world::{AIR, BlockState};

use crate::GameFiles;
use crate::blockstates::{Looks, definition};
use crate::build::{self, is_full_cube};
use crate::cell_table::{self, Known};
use crate::liquid;
use crate::nudge;
use crate::shown;
use crate::state::short_name;
use crate::things::{DATA, SHOWS};

/// The block alone: the state without what a sign or an entity adds to it, which the rules do
/// not look at.
fn block_alone(state: &BlockState) -> Cow<'_, BlockState> {
    let added = |k: &str| k == DATA || k == SHOWS;
    if !state.properties.iter().any(|(k, _)| added(k)) {
        return Cow::Borrowed(state);
    }
    let mut state = state.clone();
    state.properties.retain(|(k, _)| !added(k));
    Cow::Owned(state)
}

/// The models of plants in the middle of their block, by state and look: each is built once
/// from the files and shifted for every place it moves to.
type Unmoved = HashMap<(BlockState, u32), (Family, Model)>;

/// The model of one layer's state with this context: the block, or water or lava, with all
/// that shows in the cell. An air cell has only what shows.
fn layer_model(
    files: &GameFiles,
    unmoved: &mut Unmoved,
    state: &BlockState,
    context: u32,
) -> (Family, Model) {
    // Water and lava use the whole context for their shape; they never move.
    let moved = match liquid::kind(state) {
        Some(_) => 0,
        None => context >> nudge::SHIFT,
    };
    shown::joined(files, state, moved, || {
        if let Some(liquid) = liquid::model(state, context) {
            return liquid;
        }
        if moved == 0 {
            return build::own_model(files, state, context);
        }
        let look = context & nudge::LOOK;
        let (family, mut model) = unmoved
            .entry((state.clone(), look))
            .or_insert_with(|| build::own_model(files, state, look))
            .clone();
        // A stand-in for an unknown block stays where it is.
        if !model.fallback {
            nudge::apply(&mut model, short_name(state), moved);
        }
        (family, model)
    })
}

/// The rules of Java cells: a state with several looks takes one by the cell's place, and a
/// plant stands beside the middle by it.
pub struct JavaRules<'a> {
    files: &'a GameFiles,
    /// False: every plant stands in the middle.
    moving: bool,
    /// Tells these rules apart from all others in the threads' tables.
    number: u64,
    /// Per state asked about: true when it is a whole opaque cube. The threads share it so that
    /// each model is built once; a thread asks once per state.
    cubes: RwLock<HashMap<BlockState, bool>>,
}

impl<'a> JavaRules<'a> {
    /// Rules that read the block state files of `files`.
    pub fn new(files: &'a GameFiles) -> JavaRules<'a> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        JavaRules {
            files,
            moving: true,
            number: NEXT.fetch_add(1, Ordering::Relaxed),
            cubes: RwLock::new(HashMap::new()),
        }
    }

    fn moves(&self, known: &Known, state: &BlockState) -> bool {
        self.moving
            && *known
                .moves
                .get_or_init(|| nudge::range(short_name(state)).is_some())
    }

    fn is_cube(&self, state: &BlockState) -> bool {
        self.cube_of(&cell_table::known(self.number, state), state)
    }

    fn cube_of(&self, known: &Known, state: &BlockState) -> bool {
        *known.cube.get_or_init(|| self.shared_cube(state))
    }

    fn shared_cube(&self, state: &BlockState) -> bool {
        // By the block alone: one answer for all the signs and frames it may carry.
        let state = block_alone(state);
        let cubes = self.cubes.read().expect("no panic holds it");
        if let Some(&known) = cubes.get(state.as_ref()) {
            return known;
        }
        drop(cubes);
        // An air cell that only shows parts of something beside it is no cube.
        let cube = state.name != AIR && {
            let model =
                liquid::model(&state, 0).unwrap_or_else(|| build::own_model(self.files, &state, 0));
            is_full_cube(&model.1)
        };
        let mut cubes = self.cubes.write().expect("no panic holds it");
        cubes.insert(state.into_owned(), cube);
        cube
    }

    /// True when all six neighbours hide the cell, so that no look of it can be seen.
    fn is_buried<'b>(
        &self,
        state: &BlockState,
        known: &Known,
        lookup: &dyn Fn(i32, i32, i32) -> Cell<'b>,
    ) -> bool {
        const SIDES: [[i32; 3]; 6] = [
            [0, 1, 0],
            [0, -1, 0],
            [0, 0, -1],
            [0, 0, 1],
            [1, 0, 0],
            [-1, 0, 0],
        ];
        // Most neighbours of a buried cell are of its own kind, and mostly the very same state.
        SIDES.iter().all(|&[dx, dy, dz]| {
            lookup(dx, dy, dz)[0].is_some_and(|other| {
                if std::ptr::eq(other, state) || other == state {
                    self.cube_of(known, state)
                } else {
                    self.is_cube(other)
                }
            })
        })
    }
}

/// A well mixed number for a place.
fn place_hash([x, y, z]: [i32; 3]) -> u64 {
    let mix = |v: u64| {
        let v = v.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let v = (v ^ (v >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let v = (v ^ (v >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        v ^ (v >> 31)
    };
    let flat = u64::from(x as u32) | (u64::from(z as u32) << 32);
    mix(mix(flat) ^ u64::from(y as u32))
}

impl JavaRules<'_> {
    /// The number of the move at this place, above [`nudge::SHIFT`]; 0 for a block that stays.
    fn moved(&self, [x, _, z]: [i32; 3], known: &Known, state: &BlockState) -> u32 {
        if !self.moves(known, state) {
            return 0;
        }
        // The high bits, as the looks use the low ones of the same kind of number.
        let number = (place_hash([x, 0, z]) >> 32) as u32 % nudge::MOVES + 1;
        number << nudge::SHIFT
    }

    /// Which of its looks the state takes at this place.
    fn look<'a>(
        &self,
        pos: [i32; 3],
        known: &Known,
        state: &BlockState,
        lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>,
    ) -> u32 {
        let looks = known.looks.get_or_init(|| {
            let state = block_alone(state);
            definition(self.files, &state).map_or(Looks::One, |d| d.looks(&state))
        });
        if matches!(looks, Looks::One) || self.is_buried(state, known, lookup) {
            0
        } else {
            looks.number(place_hash(pos))
        }
    }
}

impl CellRules for JavaRules<'_> {
    fn needs_context(&self, state: &BlockState) -> bool {
        if state.name == AIR {
            return false;
        }
        liquid::kind(state).is_some()
            || (self.moving && nudge::range(short_name(state)).is_some())
            || build::choices(self.files, &block_alone(state)) > 1
    }

    fn context<'a>(
        &self,
        pos: [i32; 3],
        layer0: &BlockState,
        layer1: Option<&BlockState>,
        lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>,
    ) -> Context {
        // An air cell that only shows parts of something beside it is air to its neighbours.
        let seen = |x, y, z| lookup(x, y, z).map(|s| s.filter(|s| s.name != AIR));
        let number = if liquid::kind(layer0).is_some() {
            liquid::context(layer0, &seen)
        } else if layer0.name == AIR {
            0
        } else {
            // One look in the thread's table for both: this is asked for every cell of grass.
            let known = cell_table::known(self.number, layer0);
            self.look(pos, &known, layer0, &seen) | self.moved(pos, &known, layer0)
        };
        Context {
            layer0: number,
            // Only water stands in layer 1.
            layer1: layer1.map_or(0, |s| liquid::context(s, &seen)),
        }
    }
}

/// Java cell models: the registry and the game's files that build a model on first use.
pub struct JavaCells<'a> {
    rules: JavaRules<'a>,
    registry: &'a mut Registry,
    unmoved: Unmoved,
}

impl<'a> JavaCells<'a> {
    /// Cells that add their models to `registry`, built from `files`.
    pub fn new(files: &'a GameFiles, registry: &'a mut Registry) -> JavaCells<'a> {
        JavaCells {
            rules: JavaRules::new(files),
            registry,
            unmoved: Unmoved::new(),
        }
    }

    /// Cells like [`JavaCells::new`]'s but with every plant in the middle of its block, for
    /// pictures seen from straight above.
    pub fn centred(files: &'a GameFiles, registry: &'a mut Registry) -> JavaCells<'a> {
        let mut cells = JavaCells::new(files, registry);
        cells.rules.moving = false;
        cells
    }

    /// The registry the models are in.
    pub fn registry(&self) -> &Registry {
        self.registry
    }
}

impl CellModels for JavaCells<'_> {
    fn rules(&self) -> &dyn CellRules {
        &self.rules
    }

    fn model(
        &mut self,
        layer0: &BlockState,
        layer1: Option<&BlockState>,
        ctx: Context,
    ) -> CellModel {
        let files = self.rules.files;
        let unmoved = &mut self.unmoved;
        let id = self.registry.cell_in(layer0, layer1, ctx, |s, c| {
            layer_model(files, unmoved, s, c)
        });
        CellModel {
            id,
            fallback: self.registry.get(id).fallback,
        }
    }
}

#[cfg(test)]
#[path = "cells_tests.rs"]
mod tests;
