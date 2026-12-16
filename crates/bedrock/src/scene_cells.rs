//! The Bedrock rules for building a scene: which cells depend on their neighbours, and which
//! model a cell gets.

use blocks::{Context, Registry};
use scene::{Cell, CellModel, CellModels, CellRules};
use world::BlockState;

use crate::models::{WaterRule, build_model_in_with, cell_context_with, needs_neighbours};
use crate::packs::PackStack;

/// The neighbour rules of Bedrock blocks (stairs, fences, panes, liquids).
#[derive(Clone, Copy, Debug, Default)]
pub struct BedrockRules {
    /// How the corners of water are worked out.
    pub water: WaterRule,
}

impl CellRules for BedrockRules {
    fn needs_context(&self, state: &BlockState) -> bool {
        needs_neighbours(state)
    }

    fn context<'a>(
        &self,
        layer0: &BlockState,
        layer1: Option<&BlockState>,
        lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>,
    ) -> Context {
        cell_context_with(self.water, layer0, layer1, lookup)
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
        BedrockCells::with_water_rule(stack, registry, WaterRule::default())
    }

    /// Like [`BedrockCells::new`], with the water corners worked out by `water`.
    pub fn with_water_rule(
        stack: &'a PackStack,
        registry: &'a mut Registry,
        water: WaterRule,
    ) -> BedrockCells<'a> {
        BedrockCells {
            rules: BedrockRules { water },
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
        let water = self.rules.water;
        let id = self.registry.cell_in(layer0, layer1, ctx, |s, c| {
            build_model_in_with(stack, s, c, water)
        });
        CellModel {
            id,
            fallback: self.registry.get(id).fallback,
        }
    }
}
