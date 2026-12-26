//! Which model each cell of a Java world gets: the state's, in one of its looks.

use std::collections::HashMap;
use std::sync::RwLock;

use blocks::{Context, Registry};
use scene::{Cell, CellModel, CellModels, CellRules};
use world::BlockState;

use crate::GameFiles;
use crate::blockstates::definition;
use crate::build::{self, is_full_cube};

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
        let cube = is_full_cube(&build::model(self.files, state, 0).1);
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

impl CellRules for JavaRules<'_> {
    fn needs_context(&self, state: &BlockState) -> bool {
        build::choices(self.files, state) > 1
    }

    fn context<'a>(
        &self,
        pos: [i32; 3],
        layer0: &BlockState,
        _: Option<&BlockState>,
        lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>,
    ) -> Context {
        let number = definition(self.files, layer0).map_or(0, |d| {
            if d.count(layer0) < 2 || self.is_buried(layer0, lookup) {
                0
            } else {
                d.number_for(layer0, place_hash(pos))
            }
        });
        Context {
            layer0: number,
            layer1: 0,
        }
    }
}

/// Java cell models: the registry and the game's files that build a model on first use.
pub struct JavaCells<'a> {
    rules: JavaRules<'a>,
    registry: Registry,
}

impl<'a> JavaCells<'a> {
    /// Cells with an empty registry, their models built from `files`.
    pub fn new(files: &'a GameFiles) -> JavaCells<'a> {
        JavaCells {
            rules: JavaRules::new(files),
            registry: Registry::new(),
        }
    }

    /// The registry the models are in.
    pub fn registry(&self) -> &Registry {
        &self.registry
    }
}

impl CellModels for JavaCells<'_> {
    fn rules(&self) -> &dyn CellRules {
        &self.rules
    }

    fn model(&mut self, layer0: &BlockState, _: Option<&BlockState>, ctx: Context) -> CellModel {
        // Layer 1 (water) is not drawn yet.
        let files = self.rules.files;
        let id = self
            .registry
            .model_in(layer0, ctx.layer0, |s, n| build::model(files, s, n));
        CellModel {
            id,
            fallback: self.registry.get(id).fallback,
        }
    }
}

#[cfg(test)]
#[path = "cells_tests.rs"]
mod tests;
