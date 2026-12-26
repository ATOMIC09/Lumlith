//! Drawing a 2D map as a job.

use std::path::{Path, PathBuf};
use std::time::Duration;

use blocks::Registry;
use blocks::surface::TintColours;
use map::{FlatMap, FlatRequest, MapLevel, MapModels, RegionCache, ScanStart};
use trace::{Image, Watch};
use world::{Dimension, WorldSource};

use crate::map_png::write_png_rgba;
use crate::{Device, Error, JobState, OpenWorld, Packs, Stage, Tints, WorldModels, other};

/// The largest image drawn, in pixels.
pub const MAX_PIXELS: u64 = 400_000_000;

/// Where each column scan starts: at `top` when given, else under the roof in the nether and at
/// the top of the column elsewhere.
pub fn scan_start(dim: Dimension, top: Option<i32>) -> ScanStart {
    match (top, dim) {
        (Some(y), _) => ScanStart::Cut(y),
        (None, Dimension::Nether) => ScanStart::UnderRoof,
        (None, _) => ScanStart::Top,
    }
}

/// The sun and water of a shaded map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapShade {
    /// Compass degrees: 0 north, 90 east.
    pub azimuth: f64,
    /// Degrees above the horizon, above 0 and at most 90.
    pub altitude: f64,
    /// How much water is darkened by its depth: 0 not at all, 1 fully.
    pub water_depth: f32,
}

impl Default for MapShade {
    /// The sun from the north-west, with water depth.
    fn default() -> MapShade {
        MapShade {
            azimuth: 315.0,
            altitude: 55.0,
            water_depth: 1.0,
        }
    }
}

/// One map of a world.
#[derive(Clone, Debug)]
pub struct MapJob {
    /// The dimension.
    pub dim: Dimension,
    /// Where each column scan starts.
    pub start: ScanStart,
    /// The block area `[x0, z0, x1, z1]`, max exclusive; `None` for the whole dimension.
    pub area: Option<[i32; 4]>,
    /// Blocks per pixel along each side: 1, 2, 4, 8 or 16.
    pub blocks_per_pixel: usize,
    /// Pixels per block along each side: 1, 2, 4, 8, 16, 32, 64, 128 or 256; above 1 only with
    /// one block per pixel.
    pub pixels_per_block: usize,
    /// `None` for the plain map.
    pub shade: Option<MapShade>,
    /// One flat colour per biome id; not with shading, textures or the GPU.
    pub biome_colours: bool,
    /// What empty columns are drawn as.
    pub empty: map::Empty,
    /// Tint each column from the world's biomes, where it has any; otherwise every column takes
    /// `tint_colours`.
    pub column_tints: bool,
    /// The tint colours used where no column tint applies.
    pub tint_colours: TintColours,
    /// Where the cache files go; `None` for no cache.
    pub cache_dir: Option<PathBuf>,
    /// The CPU threads; `None` for all cores.
    pub threads: Option<usize>,
    /// CPU or GPU.
    pub device: Device,
}

/// What a GPU draw of a map used and took.
#[derive(Clone, Debug, PartialEq)]
pub struct MapGpuStats {
    /// The adapter's name.
    pub adapter: String,
    /// Regions uploaded.
    pub regions: usize,
    /// Distinct looks of the regions.
    pub looks: usize,
    /// Bytes of the look buffer.
    pub look_bytes: u64,
    /// Bytes of tint data per region; `None` without column tints.
    pub tint_bytes_per_region: Option<u64>,
    /// Time to make and fill the GPU buffers.
    pub upload: Duration,
    /// Time to draw and read the image back.
    pub draw: Duration,
}

/// A drawn map and what it took.
#[derive(Clone, Debug)]
pub struct MapDrawing {
    /// Width, height and colours.
    pub image: Image,
    /// One alpha byte per pixel when empty columns are transparent; empty otherwise.
    pub alpha: Vec<u8>,
    /// The block area drawn.
    pub area: [i32; 4],
    /// Regions drawn.
    pub regions: usize,
    /// Of them, scanned.
    pub scanned: usize,
    /// Of them, loaded from the cache.
    pub loaded: usize,
    /// Region cache files read.
    pub reads: u64,
    /// Icons found in the icon cache (0 without a cache).
    pub icons_cached: usize,
    /// Icons made and put in the icon cache (0 without a cache).
    pub icons_made: usize,
    /// Chunks the drawn regions have.
    pub chunks: u64,
    /// Bytes of the cache files of the drawn regions.
    pub cache_bytes: u64,
    /// Non-missing columns of the drawn regions.
    pub columns: u64,
    /// Columns of the area that are empty.
    pub empty_columns: u64,
    /// Columns of the area with a layer whose icon has a fallback face.
    pub fallback_columns: u64,
    /// Columns of the area with a tilted layer.
    pub tilted_columns: u64,
    /// The identifiers of the blocks without files, the one shown by most columns first.
    pub missing_blocks: Vec<(String, u64)>,
    /// The checksums of the regions' columns, folded in region order.
    pub columns_checksum: u64,
    /// With biome colours: the columns of the area per biome id, most first; empty otherwise.
    pub biome_columns: Vec<(u16, u64)>,
    /// Time of the scans.
    pub scan: Duration,
    /// Time of cache reads.
    pub load: Duration,
    /// Time to resolve cached palettes and make their icons.
    pub resolve: Duration,
    /// Time to draw; on the GPU, upload and draw.
    pub draw: Duration,
    /// Time to get the heights for shading.
    pub shade: Duration,
    /// Set for a GPU draw.
    pub gpu: Option<MapGpuStats>,
}

/// Writes a map as a PNG, RGBA when `alpha` is not empty; the file is complete or not written.
pub fn write_map_png(path: &Path, image: &Image, alpha: &[u8]) -> Result<(), Error> {
    if alpha.is_empty() {
        trace::write_png(path, image)
    } else {
        write_png_rgba(path, image, alpha)
    }
    .map_err(Error::Other)
}

/// Writes an opaque map as a PNG row by row, as the `Writing` stage of `state`, which is told the
/// rows done; `false` when it was cancelled. After that, as after an error, no part is left and
/// an older file stays.
pub fn write_map_png_watched(path: &Path, image: &Image, state: &JobState) -> Result<bool, Error> {
    state.set_stage(Stage::Writing);
    trace::write_png_watched(path, image, state).map_err(Error::Other)
}

/// The shading of the map crate for the sun and water of `shade`.
pub(crate) fn shade_options(shade: MapShade) -> map::ShadeOptions {
    map::ShadeOptions {
        sun: trace::sun_at_angles(shade.azimuth, shade.altitude),
        water_depth: shade.water_depth,
    }
}

/// What the models and the region cache of a map are set up from; the fields mean what they do
/// in [`MapJob`].
pub(crate) struct Setup<'a> {
    pub(crate) start: ScanStart,
    pub(crate) column_tints: bool,
    pub(crate) tint_colours: TintColours,
    pub(crate) cache_dir: Option<&'a Path>,
    pub(crate) threads: Option<usize>,
}

/// Runs `work` on the chosen threads with the models of a map and its region cache, and saves
/// the icon cache afterwards. Also returns the icons found in that cache and made for it.
pub(crate) fn with_models<R: Send>(
    opened: &OpenWorld,
    packs: &Packs,
    biome_tints: &Tints,
    setup: &Setup<'_>,
    work: impl FnOnce(&mut dyn MapModels, Option<RegionCache>) -> R + Send,
) -> Result<(R, (usize, usize)), Error> {
    // A source without a stamp cannot say when its data changed: no cache.
    let cache = match (setup.cache_dir, opened.source().stamp()) {
        (Some(dir), Some(stamp)) => Some(RegionCache::new(dir, stamp, setup.start)),
        _ => None,
    };
    let biomes = opened.biomes();
    let biomes = biomes.as_ref().map(|b| b as &dyn map::BiomeSource);
    let (done, saved, icons) = map::with_threads(setup.threads, || {
        let mut registry = Registry::new();
        let mut models = WorldModels::new(packs, &mut registry, setup.tint_colours, biomes);
        if setup.column_tints {
            models = models.with_biome_tints(biome_tints);
        }
        // The icons are kept beside the region cache, when there is one.
        if let (Some(dir), Some(_)) = (setup.cache_dir, &cache) {
            models = models.with_icon_cache(dir.join("icons.bin"));
        }
        let done = work(&mut models, cache);
        let saved = models.save_icons();
        (done, saved, models.icon_counts())
    })
    .map_err(Error::Other)?;
    saved.map_err(|e| Error::Other(format!("icon cache: {e}")))?;
    Ok((done, icons))
}

impl MapDrawing {
    /// Writes the image as a PNG, RGBA when it has alpha; the file is complete or not written.
    pub fn write_png(&self, path: &Path) -> Result<(), Error> {
        write_map_png(path, &self.image, &self.alpha)
    }
}

/// The colours of a biome as the GPU scene takes them.
pub(crate) fn biome_colours(t: &TintColours) -> gpu::BiomeColours {
    gpu::BiomeColours {
        grass: t.grass,
        foliage: t.foliage,
        dry_foliage: t.dry_foliage,
        water: t.water,
        water_coverage: t.water_coverage,
    }
}

/// Adds a loaded region to the GPU scene.
pub(crate) fn add_region(
    scene: &mut gpu::MapScene,
    tinted: bool,
    loaded: &map::LoadedRegion<'_>,
    models: &dyn MapModels,
) -> Result<(), String> {
    let ids = tinted.then(|| map::region_biome_ids(loaded.columns.region, loaded.biome_ids));
    let colours = |id: u16| models.biome_colours(id).map(|c| biome_colours(&c));
    let tint = ids.as_deref().map(|ids| {
        let input = gpu::TintInput {
            ids,
            colours: &colours,
        };
        (input, biome_colours(&models.default_colours()))
    });
    pack_region(scene, loaded, tint)
}

/// Adds a loaded region to the GPU scene; with tints, `tint` also has the colours of a column
/// with no biome.
pub(crate) fn pack_region(
    scene: &mut gpu::MapScene,
    loaded: &map::LoadedRegion<'_>,
    tint: Option<(gpu::TintInput<'_>, gpu::BiomeColours)>,
) -> Result<(), String> {
    if let Some((input, default)) = tint {
        // The GPU blends the tints from the biome ids and their colours.
        scene.set_default_colours(default);
        return scene.add_tinted_region(loaded.columns, loaded.looks, loaded.grid, &input);
    }
    match loaded.grid {
        Some(grid) => scene.add_shaded_region(loaded.columns, loaded.looks, grid),
        None => scene.add_region(loaded.columns, loaded.looks),
    }
}

impl MapJob {
    /// The block area the job would draw, after the checks of its scale and of the image size.
    pub fn area_of(&self, opened: &OpenWorld) -> Result<[i32; 4], Error> {
        self.check_scale()?;
        let area = self.resolve_area(opened.source())?;
        self.check_size(area)?;
        Ok(area)
    }

    /// Draws the map; `None` when cancelled. Region cache files and icons made before a cancel
    /// are kept.
    ///
    /// `biome_tints` has the colours of the world's biomes, used with `column_tints`.
    pub fn draw(
        &self,
        opened: &OpenWorld,
        packs: &Packs,
        biome_tints: &Tints,
        state: &JobState,
    ) -> Result<Option<MapDrawing>, Error> {
        self.check_scale()?;
        if state.cancelled() {
            return Ok(None);
        }
        state.set_stage(Stage::Regions);
        let view = opened.view_source(packs);
        let source: &dyn WorldSource = &*view;
        let area = self.resolve_area(source)?;
        self.check_size(area)?;
        let request = FlatRequest {
            dim: self.dim,
            start: self.start,
            area,
            blocks_per_pixel: self.blocks_per_pixel,
            pixels_per_block: self.pixels_per_block,
            shade: self.shade.map(shade_options),
            biome_colours: self.biome_colours,
            column_tints: self.column_tints && opened.biomes().is_some(),
            empty: self.empty,
        };
        let on_gpu = self.device.is_gpu();
        let setup = Setup {
            start: self.start,
            column_tints: self.column_tints,
            tint_colours: self.tint_colours,
            cache_dir: self.cache_dir.as_deref(),
            threads: self.threads,
        };
        let ((drawn, scene, scene_error), (icons_cached, icons_made)) =
            with_models(opened, packs, biome_tints, &setup, |models, cache| {
                let mut scene = gpu::MapScene::new();
                let mut scene_error = None;
                let drawn = if on_gpu {
                    // The regions are loaded in the CPU's order and handed to the GPU scene.
                    map::load_flat_regions_watched(
                        source,
                        &request,
                        models,
                        cache.as_ref(),
                        &mut |loaded, models| {
                            if scene_error.is_none() {
                                scene_error =
                                    add_region(&mut scene, request.column_tints, loaded, models)
                                        .err();
                            }
                        },
                        state,
                    )
                } else {
                    map::draw_flat_watched(source, &request, models, cache.as_ref(), state)
                };
                (drawn, scene, scene_error)
            })?;
        let Some(mut map) = drawn.map_err(other)? else {
            return Ok(None);
        };
        if state.cancelled() {
            return Ok(None);
        }
        let mut gpu_stats = None;
        if on_gpu {
            if let Some(e) = scene_error {
                return Err(Error::Other(e));
            }
            state.set_stage(Stage::Drawing);
            let device = self.device.gpu()?;
            if state.cancelled() {
                return Ok(None);
            }
            let image = gpu::draw_map(
                &device,
                &gpu::MapRequest {
                    area,
                    blocks_per_pixel: self.blocks_per_pixel,
                    pixels_per_block: self.pixels_per_block,
                    empty: self.empty,
                    shade: request.shade,
                },
                &scene,
            )
            .map_err(Error::Other)?;
            gpu_stats = Some(MapGpuStats {
                adapter: device.adapter.get_info().name,
                regions: scene.regions(),
                looks: scene.looks(),
                look_bytes: image.look_bytes,
                tint_bytes_per_region: request
                    .column_tints
                    .then(|| image.tint_bytes / scene.regions().max(1) as u64),
                upload: image.upload,
                draw: image.draw,
            });
            map.draw = image.upload + image.draw;
            map.width = image.width;
            map.height = image.height;
            map.rgb = image.rgb;
            map.alpha = image.alpha;
        }
        Ok(Some(drawing(
            map,
            area,
            (icons_cached, icons_made),
            gpu_stats,
        )))
    }

    /// Refuses a scale that cannot be drawn.
    fn check_scale(&self) -> Result<(), Error> {
        let (n, p) = (self.blocks_per_pixel, self.pixels_per_block);
        MapLevel::new(n, p).map(drop).map_err(Error::Other)
    }

    /// The area asked for, or the one of the whole dimension.
    fn resolve_area(&self, source: &dyn WorldSource) -> Result<[i32; 4], Error> {
        let area = match self.area {
            Some(a) => a,
            None => {
                let b = source
                    .bounds(self.dim)
                    .map_err(other)?
                    .ok_or_else(|| Error::Other("the dimension has no chunks".to_string()))?;
                [
                    b.min.x * 16,
                    b.min.z * 16,
                    (b.max.x + 1) * 16,
                    (b.max.z + 1) * 16,
                ]
            }
        };
        if area[2] <= area[0] || area[3] <= area[1] {
            return Err(Error::Other(
                "the area must have x1 > x0 and z1 > z0".to_string(),
            ));
        }
        Ok(area)
    }

    /// Refuses an image above the pixel limit.
    fn check_size(&self, area: [i32; 4]) -> Result<(), Error> {
        let (w, h) = (
            (area[2] - area[0]) as u64 * self.pixels_per_block as u64,
            (area[3] - area[1]) as u64 * self.pixels_per_block as u64,
        );
        let n = self.blocks_per_pixel as u64;
        let pixels = w.div_ceil(n) * h.div_ceil(n);
        if pixels > MAX_PIXELS {
            return Err(Error::ImageTooLarge {
                pixels,
                limit: MAX_PIXELS,
            });
        }
        Ok(())
    }
}

/// The drawing of a finished map.
fn drawing(
    map: FlatMap,
    area: [i32; 4],
    (icons_cached, icons_made): (usize, usize),
    gpu: Option<MapGpuStats>,
) -> MapDrawing {
    MapDrawing {
        image: Image {
            width: map.width as u32,
            height: map.height as u32,
            rgb: map.rgb,
        },
        alpha: map.alpha,
        area,
        regions: map.regions,
        scanned: map.scanned,
        loaded: map.loaded,
        reads: map.reads,
        icons_cached,
        icons_made,
        chunks: map.chunks,
        cache_bytes: map.cache_bytes,
        columns: map.columns,
        empty_columns: map.empty_columns,
        fallback_columns: map.fallback_columns,
        missing_blocks: map.missing_blocks,
        tilted_columns: map.tilted_columns,
        columns_checksum: map.columns_checksum,
        biome_columns: map.biome_columns,
        scan: map.scan,
        load: map.load,
        resolve: map.resolve,
        draw: map.draw,
        shade: map.shade,
        gpu,
    }
}
