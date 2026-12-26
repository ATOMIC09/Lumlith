//! The Bedrock rules for building a scene: which cells depend on their neighbours, and which
//! model a cell gets.

use blocks::{Context, Registry};
use scene::{Cell, CellModel, CellModels, CellRules};
use world::BlockState;

use crate::models::{build_model_in, cell_context, needs_neighbours};
use crate::packs::PackStack;
use crate::view_data;

/// The neighbour rules of Bedrock blocks (stairs, fences, panes, liquids).
#[derive(Clone, Copy, Debug, Default)]
pub struct BedrockRules;

impl CellRules for BedrockRules {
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
        // An air cell that only shows parts of a block beside it is air to its neighbours.
        cell_context(layer0, layer1, &|x, y, z| {
            lookup(x, y, z).map(|s| s.filter(|s| s.name != view_data::AIR))
        })
    }
}

/// Bedrock cell models: the registry and the pack stack that builds a model on first use.
pub struct BedrockCells<'a> {
    rules: BedrockRules,
    stack: &'a PackStack,
    registry: &'a mut Registry,
}

impl<'a> BedrockCells<'a> {
    /// Cells that add their models to `registry`, built from `stack`.
    pub fn new(stack: &'a PackStack, registry: &'a mut Registry) -> BedrockCells<'a> {
        BedrockCells {
            rules: BedrockRules,
            stack,
            registry,
        }
    }

    /// The registry the models are in.
    pub fn registry(&self) -> &Registry {
        self.registry
    }
}

impl CellModels for BedrockCells<'_> {
    fn rules(&self) -> &dyn CellRules {
        &self.rules
    }

    fn model(
        &mut self,
        layer0: &BlockState,
        layer1: Option<&BlockState>,
        ctx: Context,
    ) -> CellModel {
        let stack = self.stack;
        let id = self
            .registry
            .cell_in(layer0, layer1, ctx, |s, c| build_model_in(stack, s, c));
        CellModel {
            id,
            fallback: self.registry.get(id).fallback,
        }
    }
}
