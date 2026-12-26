//! The cell models of the map and the icons of the models.

use blocks::atlas::models_image_keys;
use blocks::surface::TintColours;
use blocks::{Context, ModelId, Registry};
use map::{BiomeSource, Cached, IconCache, IconKind, MapModels, icon_key};
use rayon::prelude::*;
use scene::{CellModel, CellModels, CellRules};
use std::collections::HashMap;
use std::path::PathBuf;
use world::BlockState;

use crate::{Cells, Packs, Tints};

/// Cell models that also make icons.
pub struct WorldModels<'a> {
    cells: Cells<'a>,
    packs: &'a Packs,
    tints: TintColours,
    biomes: Option<&'a dyn BiomeSource>,
    biome_tints: Option<&'a Tints>,
    icon_cache: Option<IconCache>,
    image_hashes: HashMap<String, u64>,
}

impl<'a> WorldModels<'a> {
    /// Models built from `packs` into `registry`; icons use the colours `tints`; the columns
    /// get their biome ids from `biomes`.
    pub fn new(
        packs: &'a Packs,
        registry: &'a mut Registry,
        tints: TintColours,
        biomes: Option<&'a dyn BiomeSource>,
    ) -> WorldModels<'a> {
        WorldModels {
            cells: packs.map_cells(registry),
            packs,
            tints,
            biomes,
            biome_tints: None,
            icon_cache: None,
            image_hashes: HashMap::new(),
        }
    }

    /// Lets the map tint each column by its biome, with the colours of `biome_tints`.
    pub fn with_biome_tints(mut self, biome_tints: &'a Tints) -> WorldModels<'a> {
        self.biome_tints = Some(biome_tints);
        self
    }

    /// Keeps the icons in the file `path`: icons found there are not made again.
    pub fn with_icon_cache(mut self, path: PathBuf) -> WorldModels<'a> {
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

impl CellModels for WorldModels<'_> {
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

impl MapModels for WorldModels<'_> {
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
            let keys = models_image_keys(registry, models);
            let packed = self.packs.atlas(&keys);
            let tints = &self.tints;
            return models
                .par_iter()
                .map(|&m| trace::make_icon(registry, &packed.atlas, tints, m))
                .collect();
        };
        let (packs, hashes) = (self.packs, &mut self.image_hashes);
        let keys: Vec<u64> = models
            .iter()
            .map(|&m| {
                icon_key(registry, m, &self.tints, IconKind::Plain, &mut |k| {
                    image_hash(packs, hashes, k)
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
            let packed = packs.atlas(&models_image_keys(registry, &missing));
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
        let coverages: Vec<f32> = self.biome_tints.map(Tints::coverages).unwrap_or_default();
        let Some(cache) = self.icon_cache.as_mut() else {
            let keys = models_image_keys(registry, models);
            let packed = self.packs.atlas(&keys);
            let tints = &self.tints;
            return models
                .par_iter()
                .map(|&m| trace::make_split_icons(registry, &packed.atlas, tints, m, &coverages))
                .collect();
        };
        let (packs, hashes) = (self.packs, &mut self.image_hashes);
        let keys: Vec<u64> = models
            .iter()
            .map(|&m| {
                icon_key(
                    registry,
                    m,
                    &self.tints,
                    IconKind::Split(&coverages),
                    &mut |k| image_hash(packs, hashes, k),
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
            let packed = packs.atlas(&models_image_keys(registry, &missing));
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
        self.biome_tints?.of_id(i32::from(id))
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
fn image_hash(packs: &Packs, hashes: &mut HashMap<String, u64>, key: &str) -> u64 {
    if let Some(&h) = hashes.get(key) {
        return h;
    }
    let mut h = map::Hasher::new();
    match packs.texture(key) {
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
