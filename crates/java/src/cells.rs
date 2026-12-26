//! Which model each cell of a Java world gets: the state's, in one of its looks, and for water
//! and lava the shape their neighbours give them.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::RwLock;

use blocks::{Context, Family, Model, Registry};
use scene::{Cell, CellModel, CellModels, CellRules};
use world::{AIR, BlockState};

use crate::GameFiles;
use crate::blockstates::definition;
use crate::build::{self, is_full_cube};
use crate::liquid;
use crate::things::{DATA, SHOWS};

/// The state without what a sign or an entity adds to it, which changes no shape yet.
fn bare(state: &BlockState) -> Cow<'_, BlockState> {
    let added = |k: &str| k == DATA || k == SHOWS;
    if !state.properties.iter().any(|(k, _)| added(k)) {
        return Cow::Borrowed(state);
    }
    let mut state = state.clone();
    state.properties.retain(|(k, _)| !added(k));
    Cow::Owned(state)
}

/// The model of one layer's state with this context.
fn layer_model(files: &GameFiles, state: &BlockState, context: u32) -> (Family, Model) {
    // An air cell that only shows parts of something beside it.
    if state.name == AIR {
        return (Family::Air, Model::air());
    }
    let state = bare(state);
    liquid::model(&state, context).unwrap_or_else(|| build::model(files, &state, context))
}

/// The rules of Java cells: a state with several looks takes one by the cell's place.
pub struct JavaRules<'a> {
    files: &'a GameFiles,
    /// Per state asked about: true when it is a whole opaque cube.
    cubes: RwLock<HashMap<BlockState, bool>>,
}

impl<'a> JavaRules<'a> {
    /// Rules that read the block state files of `files`.
    pub fn new(files: &'a GameFiles) -> JavaRules<'a> {
        JavaRules {
            files,
            cubes: RwLock::new(HashMap::new()),
        }
    }

    fn is_cube(&self, state: &BlockState) -> bool {
        if let Some(&known) = self.cubes.read().expect("no panic holds it").get(state) {
            return known;
        }
        let cube = is_full_cube(&layer_model(self.files, state, 0).1);
        let mut cubes = self.cubes.write().expect("no panic holds it");
        cubes.insert(state.clone(), cube);
        cube
    }

    /// True when all six neighbours hide the cell, so that no look of it can be seen.
    fn is_buried<'b>(
        &self,
        state: &BlockState,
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
        // Most neighbours of a buried cell are of its own kind.
        let mut own = None;
        SIDES.iter().all(|&[dx, dy, dz]| {
            lookup(dx, dy, dz)[0].is_some_and(|other| {
                if other == state {
                    *own.get_or_insert_with(|| self.is_cube(state))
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
    /// Which of its looks the state takes at this place.
    fn look<'a>(
        &self,
        pos: [i32; 3],
        state: &BlockState,
        lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>,
    ) -> u32 {
        let state = bare(state);
        definition(self.files, &state).map_or(0, |d| {
            if d.count(&state) < 2 || self.is_buried(&state, lookup) {
                0
            } else {
                d.number_for(&state, place_hash(pos))
            }
        })
    }
}

impl CellRules for JavaRules<'_> {
    fn needs_context(&self, state: &BlockState) -> bool {
        if state.name == AIR {
            return false;
        }
        liquid::kind(state).is_some() || build::choices(self.files, &bare(state)) > 1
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
            self.look(pos, layer0, &seen)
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
}

impl<'a> JavaCells<'a> {
    /// Cells that add their models to `registry`, built from `files`.
    pub fn new(files: &'a GameFiles, registry: &'a mut Registry) -> JavaCells<'a> {
        JavaCells {
            rules: JavaRules::new(files),
            registry,
        }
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
        let id = self
            .registry
            .cell_in(layer0, layer1, ctx, |s, c| layer_model(files, s, c));
        CellModel {
            id,
            fallback: self.registry.get(id).fallback,
        }
    }
}

#[cfg(test)]
#[path = "cells_tests.rs"]
mod tests;
