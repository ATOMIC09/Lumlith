//! The Bedrock side of the map: cell models and the icons of the models.

use bedrock::BedrockWorld;
use bedrock::atlas;
use bedrock::biome_names::biome_name;
use bedrock::biomes::{ChunkBiomes, read_chunk_biomes};
use bedrock::packs::PackStack;
use bedrock::scene_cells::BedrockCells;
use bedrock::tints::BiomeTints;
use blocks::surface::TintColours;
use blocks::{Context, ModelId, Registry};
use map::{BiomeGrid, BiomeSource, MapModels};
use scene::{CellModel, CellModels, CellRules};
use world::{BlockState, ChunkPos, Dimension, WorldError};

/// Bedrock cell models that also make icons.
pub struct BedrockMap<'a> {
    cells: BedrockCells<'a>,
    stack: &'a PackStack,
    tints: TintColours,
    biomes: Option<&'a dyn BiomeSource>,
    biome_tints: Option<&'a BiomeTints>,
}

impl<'a> BedrockMap<'a> {
    /// Models built from `stack` into `registry`; icons use the colours `tints`; the columns
    /// get their biome ids from `biomes`.
    pub fn new(
        stack: &'a PackStack,
        registry: &'a mut Registry,
        tints: TintColours,
        biomes: Option<&'a dyn BiomeSource>,
    ) -> BedrockMap<'a> {
        BedrockMap {
            cells: BedrockCells::new(stack, registry),
            stack,
            tints,
            biomes,
            biome_tints: None,
        }
    }

    /// Lets the map tint each column by its biome, with the colours of `biome_tints`.
    pub fn with_biome_tints(mut self, biome_tints: &'a BiomeTints) -> BedrockMap<'a> {
        self.biome_tints = Some(biome_tints);
        self
    }
}

/// The biomes of a Bedrock world.
pub struct WorldBiomes<'a>(pub &'a BedrockWorld);

/// The biome ids of one Bedrock chunk.
struct Grid(ChunkBiomes);

impl BiomeGrid for Grid {
    fn id_at(&self, x: usize, y: i32, z: usize) -> Option<i32> {
        self.0.id_at(x, y, z)
    }
}

impl BiomeSource for WorldBiomes<'_> {
    fn chunk_biomes(
        &self,
        dim: Dimension,
        pos: ChunkPos,
    ) -> Result<Option<Box<dyn BiomeGrid>>, WorldError> {
        Ok(read_chunk_biomes(self.0, dim, pos)?.map(|b| Box::new(Grid(b)) as Box<dyn BiomeGrid>))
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

    fn biome_source(&self) -> Option<&dyn BiomeSource> {
        self.biomes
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

    fn split_icons(&mut self, models: &[ModelId]) -> Vec<Vec<trace::SplitIcon>> {
        let registry = self.cells.registry();
        let keys = atlas::models_image_keys(registry, models);
        let packed = atlas::build_atlas(self.stack, &keys);
        // The water coverages the biomes have (three in the game), smallest first.
        let mut coverages: Vec<f32> = self
            .biome_tints
            .map(|b| b.iter().map(|t| t.transparency).collect())
            .unwrap_or_default();
        coverages.sort_by(f32::total_cmp);
        coverages.dedup();
        models
            .iter()
            .map(|&m| trace::make_split_icons(registry, &packed.atlas, &self.tints, m, &coverages))
            .collect()
    }

    fn biome_colours(&self, id: u16) -> Option<TintColours> {
        let name = biome_name(i32::from(id))?;
        self.biome_tints?.colours(name).ok()
    }

    fn default_colours(&self) -> TintColours {
        self.tints
    }
}
