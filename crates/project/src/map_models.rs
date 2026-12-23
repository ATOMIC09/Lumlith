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
use map::{BiomeGrid, BiomeSource, Cached, IconCache, IconKind, MapModels, icon_key};
use rayon::prelude::*;
use scene::{CellModel, CellModels, CellRules};
use std::collections::HashMap;
use std::path::PathBuf;
use world::{BlockState, ChunkPos, Dimension, WorldError};

use crate::OpenWorld;

/// Bedrock cell models that also make icons.
pub struct BedrockMap<'a> {
    cells: BedrockCells<'a>,
    stack: &'a PackStack,
    tints: TintColours,
    biomes: Option<&'a dyn BiomeSource>,
    biome_tints: Option<&'a BiomeTints>,
    icon_cache: Option<IconCache>,
    image_hashes: HashMap<String, u64>,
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
            icon_cache: None,
            image_hashes: HashMap::new(),
        }
    }

    /// Lets the map tint each column by its biome, with the colours of `biome_tints`.
    pub fn with_biome_tints(mut self, biome_tints: &'a BiomeTints) -> BedrockMap<'a> {
        self.biome_tints = Some(biome_tints);
        self
    }

    /// Keeps the icons in the file `path`: icons found there are not made again.
    pub fn with_icon_cache(mut self, path: PathBuf) -> BedrockMap<'a> {
        self.icon_cache = Some(IconCache::open(path));
        self
    }

    /// How many icons came from the cache and how many were made (both 0 without a cache).
    pub fn icon_counts(&self) -> (usize, usize) {
        self.icon_cache
            .as_ref()
            .map_or((0, 0), |c| (c.cached, c.made))
    }

    /// Writes the icon cache file when icons were made; does nothing without a cache.
    pub fn save_icons(&mut self) -> std::io::Result<()> {
        match self.icon_cache.as_mut() {
            Some(c) => c.save().map(|_| ()),
            None => Ok(()),
        }
    }
}

/// The biomes of a Bedrock world.
pub struct WorldBiomes<'a>(pub &'a BedrockWorld);

impl OpenWorld {
    /// The biomes of the world, if it has any.
    pub fn biomes(&self) -> Option<WorldBiomes<'_>> {
        self.bedrock().map(WorldBiomes)
    }
}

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
        let Some(cache) = self.icon_cache.as_mut() else {
            // An atlas of only the images these models use.
            let keys = atlas::models_image_keys(registry, models);
            let packed = atlas::build_atlas(self.stack, &keys);
            let tints = &self.tints;
            return models
                .par_iter()
                .map(|&m| trace::make_icon(registry, &packed.atlas, tints, m))
                .collect();
        };
        let (stack, hashes) = (self.stack, &mut self.image_hashes);
        let keys: Vec<u64> = models
            .iter()
            .map(|&m| {
                icon_key(registry, m, &self.tints, IconKind::Plain, &mut |k| {
                    image_hash(stack, hashes, k)
                })
            })
            .collect();
        let mut icons: Vec<Option<trace::Icon>> = keys.iter().map(|&k| cache.plain(k)).collect();
        let missing: Vec<ModelId> = models
            .iter()
            .zip(&icons)
            .filter(|(_, i)| i.is_none())
            .map(|(&m, _)| m)
            .collect();
        if !missing.is_empty() {
            // An atlas of only the images the models to make use.
            let packed = atlas::build_atlas(stack, &atlas::models_image_keys(registry, &missing));
            // Made on all threads, then stored in the order of the models, so that the cache file
            // does not depend on the threads.
            let made: Vec<trace::Icon> = missing
                .par_iter()
                .map(|&m| trace::make_icon(registry, &packed.atlas, &self.tints, m))
                .collect();
            let mut made = made.into_iter();
            for (&k, slot) in keys.iter().zip(&mut icons) {
                if slot.is_none() {
                    let icon = made.next().expect("one per missing model");
                    cache.put(k, Cached::Plain(icon.clone()));
                    *slot = Some(icon);
                }
            }
        }
        icons
            .into_iter()
            .map(|i| i.expect("made or found"))
            .collect()
    }

    fn split_icons(&mut self, models: &[ModelId]) -> Vec<Vec<trace::SplitIcon>> {
        let registry = self.cells.registry();
        // The water coverages the biomes have (three in the game), smallest first.
        let mut coverages: Vec<f32> = self
            .biome_tints
            .map(|b| b.iter().map(|t| t.transparency).collect())
            .unwrap_or_default();
        coverages.sort_by(f32::total_cmp);
        coverages.dedup();
        let Some(cache) = self.icon_cache.as_mut() else {
            let keys = atlas::models_image_keys(registry, models);
            let packed = atlas::build_atlas(self.stack, &keys);
            let tints = &self.tints;
            return models
                .par_iter()
                .map(|&m| trace::make_split_icons(registry, &packed.atlas, tints, m, &coverages))
                .collect();
        };
        let (stack, hashes) = (self.stack, &mut self.image_hashes);
        let keys: Vec<u64> = models
            .iter()
            .map(|&m| {
                icon_key(
                    registry,
                    m,
                    &self.tints,
                    IconKind::Split(&coverages),
                    &mut |k| image_hash(stack, hashes, k),
                )
            })
            .collect();
        let mut icons: Vec<Option<Vec<trace::SplitIcon>>> =
            keys.iter().map(|&k| cache.split(k)).collect();
        let missing: Vec<ModelId> = models
            .iter()
            .zip(&icons)
            .filter(|(_, i)| i.is_none())
            .map(|(&m, _)| m)
            .collect();
        if !missing.is_empty() {
            let packed = atlas::build_atlas(stack, &atlas::models_image_keys(registry, &missing));
            let tints = &self.tints;
            let made: Vec<Vec<trace::SplitIcon>> = missing
                .par_iter()
                .map(|&m| trace::make_split_icons(registry, &packed.atlas, tints, m, &coverages))
                .collect();
            let mut made = made.into_iter();
            for (&k, slot) in keys.iter().zip(&mut icons) {
                if slot.is_none() {
                    let icon = made.next().expect("one per missing model");
                    cache.put(k, Cached::Split(icon.clone()));
                    *slot = Some(icon);
                }
            }
        }
        icons
            .into_iter()
            .map(|i| i.expect("made or found"))
            .collect()
    }

    fn biome_colours(&self, id: u16) -> Option<TintColours> {
        let name = biome_name(i32::from(id))?;
        self.biome_tints?.colours(name).ok()
    }

    fn default_colours(&self) -> TintColours {
        self.tints
    }

    fn save_aside(&mut self) {
        if let Some(cache) = &mut self.icon_cache {
            cache.save_aside();
        }
    }

    fn save(&mut self) -> std::io::Result<()> {
        self.save_icons()
    }
}

/// The hash of the pixels (and size) of the image `key` as the atlas would take it; a fixed value
/// for an image that cannot be read. Kept per key.
fn image_hash(stack: &PackStack, hashes: &mut HashMap<String, u64>, key: &str) -> u64 {
    if let Some(&h) = hashes.get(key) {
        return h;
    }
    let mut h = map::Hasher::new();
    match atlas::load_texture(stack, key) {
        Ok(img) => {
            h.bytes(&img.width.to_le_bytes());
            h.bytes(&img.height.to_le_bytes());
            h.bytes(&img.pixels);
        }
        Err(_) => h.bytes(b"missing"),
    }
    let v = h.finish();
    hashes.insert(key.to_string(), v);
    v
}
