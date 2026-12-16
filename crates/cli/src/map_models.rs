//! The Bedrock side of the map: cell models and the icons of the models.

use bedrock::atlas;
use bedrock::packs::PackStack;
use bedrock::scene_cells::BedrockCells;
use blocks::surface::TintColours;
use blocks::{Context, ModelId, Registry};
use map::MapModels;
use scene::{CellModel, CellModels, CellRules};
use world::BlockState;

/// Bedrock cell models that also make icons.
pub struct BedrockMap<'a> {
    cells: BedrockCells<'a>,
    stack: &'a PackStack,
    tints: TintColours,
}

impl<'a> BedrockMap<'a> {
    /// Models built from `stack` into `registry`; icons use the colours `tints`.
    pub fn new(
        stack: &'a PackStack,
        registry: &'a mut Registry,
        tints: TintColours,
    ) -> BedrockMap<'a> {
        BedrockMap {
            cells: BedrockCells::new(stack, registry),
            stack,
            tints,
        }
    }
}

impl CellModels for BedrockMap<'_> {
    fn rules(&self) -> &dyn CellRules {
        self.cells.rules()
    }

    fn model(
        &mut self,
        layer0: &BlockState,
        layer1: Option<&BlockState>,
        ctx: Context,
    ) -> CellModel {
        self.cells.model(layer0, layer1, ctx)
    }
}

impl MapModels for BedrockMap<'_> {
    fn registry(&self) -> &Registry {
        self.cells.registry()
    }

    fn icons(&mut self, models: &[ModelId]) -> Vec<trace::Icon> {
        let registry = self.cells.registry();
        // An atlas of only the images these models use.
        let keys = atlas::models_image_keys(registry, models);
        let packed = atlas::build_atlas(self.stack, &keys);
        models
            .iter()
            .map(|&m| trace::make_icon(registry, &packed.atlas, &self.tints, m))
            .collect()
    }
}
