//! The Bedrock rules for building a scene: which cells depend on their neighbours, and which
//! model a cell gets.

use std::collections::HashMap;

use blocks::{Context, Family, Model, Registry, nudge};
use scene::{Cell, CellModel, CellModels, CellRules};
use world::BlockState;

use crate::models::{build_model_in, context_of, needs_neighbours};
use crate::packs::PackStack;
use crate::plant_moves::{apply, plant};
use crate::view_data;

/// The neighbour rules of Bedrock blocks (stairs, fences, panes, liquids), and the places of
/// plants, which stand a little beside the middle of their block.
#[derive(Clone, Copy, Debug, Default)]
pub struct BedrockRules;

/// The rules of pictures seen from straight above: every plant in the middle of its block.
struct Centred;

/// The rules with plants beside the middle, or all of them in it.
fn rules(moving: bool) -> &'static dyn CellRules {
    if moving { &BedrockRules } else { &Centred }
}

/// The context of a cell: of each layer what its neighbours say, or for a plant the number of
/// its move at `place`.
fn context<'a>(
    place: Option<[i32; 3]>,
    layer0: &BlockState,
    layer1: Option<&BlockState>,
    lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>,
) -> Context {
    // An air cell that only shows parts of a block beside it is air to its neighbours.
    let seen = |x, y, z| lookup(x, y, z).map(|s| s.filter(|s| s.name != view_data::AIR));
    let one = |state: &BlockState| match place {
        // Plants need no neighbours, so the move is all of their context.
        Some([x, _, z]) if plant(state).is_some() => nudge::number(x, z) << nudge::SHIFT,
        _ => context_of(state, &seen),
    };
    Context {
        layer0: one(layer0),
        layer1: layer1.map_or(0, one),
    }
}

impl CellRules for BedrockRules {
    fn needs_context(&self, state: &BlockState) -> bool {
        needs_neighbours(state) || plant(state).is_some()
    }

    fn context<'a>(
        &self,
        pos: [i32; 3],
        layer0: &BlockState,
        layer1: Option<&BlockState>,
        lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>,
    ) -> Context {
        context(Some(pos), layer0, layer1, lookup)
    }
}

impl CellRules for Centred {
    fn needs_context(&self, state: &BlockState) -> bool {
        needs_neighbours(state)
    }

    fn context<'a>(
        &self,
        _: [i32; 3],
        layer0: &BlockState,
        layer1: Option<&BlockState>,
        lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>,
    ) -> Context {
        context(None, layer0, layer1, lookup)
    }
}

/// Bedrock cell models: the registry and the pack stack that builds a model on first use.
pub struct BedrockCells<'a> {
    /// False: every plant stands in the middle.
    moving: bool,
    stack: &'a PackStack,
    registry: &'a mut Registry,
    /// The models of plants in the middle of their block, each built once and shifted for
    /// every place it moves to.
    unmoved: HashMap<(BlockState, u32), (Family, Model)>,
}

impl<'a> BedrockCells<'a> {
    /// Cells that add their models to `registry`, built from `stack`.
    pub fn new(stack: &'a PackStack, registry: &'a mut Registry) -> BedrockCells<'a> {
        BedrockCells {
            moving: true,
            stack,
            registry,
            unmoved: HashMap::new(),
        }
    }

    /// Cells like [`BedrockCells::new`]'s but with every plant in the middle of its block, for
    /// pictures seen from straight above.
    pub fn centred(stack: &'a PackStack, registry: &'a mut Registry) -> BedrockCells<'a> {
        let mut cells = BedrockCells::new(stack, registry);
        cells.moving = false;
        cells
    }

    /// The registry the models are in.
    pub fn registry(&self) -> &Registry {
        self.registry
    }
}

impl CellModels for BedrockCells<'_> {
    fn rules(&self) -> &dyn CellRules {
        rules(self.moving)
    }

    fn model(
        &mut self,
        layer0: &BlockState,
        layer1: Option<&BlockState>,
        ctx: Context,
    ) -> CellModel {
        let stack = self.stack;
        let unmoved = &mut self.unmoved;
        let id = self.registry.cell_in(layer0, layer1, ctx, |s, c| {
            let number = c >> nudge::SHIFT;
            // What a marked state adds stays where it is, so it is not moved as a whole.
            if number == 0 || view_data::marked(s) || plant(s).is_none() {
                return build_model_in(stack, s, c);
            }
            let look = c & nudge::LOOK;
            let (family, mut model) = unmoved
                .entry((s.clone(), look))
                .or_insert_with(|| build_model_in(stack, s, look))
                .clone();
            apply(&mut model, s, number);
            (family, model)
        });
        CellModel {
            id,
            fallback: self.registry.get(id).fallback,
        }
    }
}

#[cfg(test)]
#[path = "scene_cells_tests.rs"]
mod tests;
