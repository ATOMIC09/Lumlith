//! Many regions of 512 x 512 blocks on the GPU, added and removed one by one.
//!
//! # The `words` buffer
//!
//! One buffer, with a free list for its blocks. Word 0 starts the header:
//!
//! ```text
//! 0       the block of the place table     1       the block of the models table
//! 2       models                           3, 4    the parts and the faces table
//! 5..8    lowest cell of the scene (x, y, z), counted from the table's corner
//! 8..11   the cell just past the highest   11      places along one side of the table
//! 12, 13  the emit data and the emit faces table
//! 14      the block of the lamp place table
//! 15      the cells along y rays meet: the height of the scene, or less under a ceiling
//! 16      under a ceiling, the scene id of the cover of hidden bricks; else 0
//! ```
//!
//! The place table has one word per region place (x fastest): the block of the region there, or 0.
//! Models, parts, faces and the emit data are the sections of `trace`'s packing, all regions'
//! together; they only get longer. The lamp place table is like the place table, with the block of
//! the emitter lists of the place's border (`region_lamps.rs`), which a place without a region may
//! have too. A region's block:
//!
//! ```text
//! 0       bit 0: column numbers are one word each, not 16 bits; the rest: bricks along y
//! 1       where the tint sets start, counted from the block
//! 2       where the emitter lists of the inner columns start, counted from the block; 0: none
//! 3..     the top grid, 64 x bricks high x 64 (x fastest, then z, then y), entries as in a box;
//!         a stored entry is one more than the brick's number in the pool
//! then    per column of the region (x fastest) the number of its tint set
//! then    the tint sets, 5 words each: grass, foliage, dry foliage, water, water coverage
//! then    the emitter lists of the inner columns (`region_lamps.rs`)
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use crate::Gpu;
use crate::albedo::{PathPipelines, build_pipeline, stains};
use crate::path::SkyAt;
use crate::region_atlas::{Image, ImageAtlas};
use crate::region_data::{BLOCK_HEAD, BRICK_WORDS, PreparedRegion, REGION_BRICKS};
use crate::region_lamps::{Lamp, border_block, neighbours, reaches};
use crate::region_levels::{LevelStore, PreparedLevels};
use crate::region_store::{Pool, SharedTable, Words};
use crate::region_table::{REGION_BLOCKS, TABLE_SIDE, table};
use crate::scene::{private, shader_source};
use crate::{FancyPainter, albedo::limit_error};

const ALBEDO_WGSL: &str = shader_source!("region_scene.wgsl", "albedo.wgsl");
const PATH_WGSL: &str = shader_source!(
    "region_scene.wgsl",
    "light.wgsl",
    "even.wgsl",
    "vibrant.wgsl",
    "path.wgsl"
);
const QUICK_WGSL: &str =
    shader_source!("region_scene.wgsl", "light.wgsl", "ray.wgsl", "quick.wgsl");
const FANCY_WGSL: &str = shader_source!(
    "region_scene.wgsl",
    "light.wgsl",
    "ray.wgsl",
    "fancy_region.wgsl",
    "fancy.wgsl"
);
const GUIDES_WGSL: &str = shader_source!(
    "region_scene.wgsl",
    "light.wgsl",
    "even.wgsl",
    "vibrant.wgsl",
    "path.wgsl",
    "guides.wgsl"
);

const HEADER_WORDS: u32 = 17;
const UNIFORM: u32 = 1 << 31;
/// The word of a place whose region is not loaded yet, as `region_scene.wgsl` has it.
const NOT_LOADED: u32 = u32::MAX;

/// A region in the scene.
struct Held {
    block: u32,
    len: u32,
    runs: Vec<(u32, u32)>,
    top: i32,
    lamps: Vec<Lamp>,
    /// A bit per place around (as [`neighbours`] counts them, from this region) whose border
    /// lists its lamps are in.
    reach: u16,
}

/// What a region scene holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionStats {
    /// Regions held.
    pub regions: usize,
    /// Models all regions share.
    pub models: usize,
    /// Images in the atlas.
    pub images: usize,
    /// Bytes of the stored bricks in use, and of the pages made for them.
    pub brick_bytes: u64,
    /// Bytes of the pool pages on the card.
    pub page_bytes: u64,
    /// Bytes of the word buffer in use, and its size.
    pub word_bytes: u64,
    /// The size of the word buffer.
    pub word_buffer_bytes: u64,
    /// The atlas size in pixels.
    pub atlas: [u32; 2],
    /// Times the word buffer was made larger.
    pub buffer_grows: u32,
    /// Times a shared table moved to a larger block.
    pub table_moves: u32,
    /// Times the atlas was made larger.
    pub atlas_grows: u32,
    /// Emitter cells of the regions held.
    pub lamps: usize,
    /// Bytes of the emitter lists of the places' borders; the inner lists are in the regions' blocks.
    pub lamp_bytes: u64,
    /// The longest the emitter lists took to build again at an add or a remove.
    pub lamps_longest: Duration,
}

/// Regions on the GPU, drawn like a box.
///
/// A [`crate::PathSession`] draws the scene as it was when the session was made: make a new one
/// after adding or removing regions.
pub struct RegionScene {
    device: wgpu::Device,
    queue: wgpu::Queue,
    albedo: wgpu::ComputePipeline,
    path_pipelines: PathPipelines,
    /// Some model has surfaces that colour the light that gets through them.
    stains: bool,
    quick_pipeline: std::sync::OnceLock<wgpu::ComputePipeline>,
    /// The noise filter's pipelines, built on first use.
    clean_pipelines: std::sync::OnceLock<crate::clean::CleanPipelines>,
    /// The pipelines of [`crate::ViewImage`], built on first use.
    view_pipelines: std::sync::OnceLock<crate::view_image::ViewPipelines>,
    fancy_pipeline: std::sync::OnceLock<wgpu::ComputePipeline>,
    /// The light levels of the regions, made at the first use of the game's own light.
    levels: Option<LevelStore>,
    /// Per scene id (0 is air) what the model does to light.
    flags: Vec<u32>,
    /// The most bytes the buffer of levels grows to.
    levels_limit: u64,
    words: Words,
    /// Models, parts, faces, emit data, emit faces.
    tables: [SharedTable; 5],
    /// The block of the place table.
    places: u32,
    /// The block of the lamp place table.
    lamp_places: u32,
    /// Per place with emitter lists, its block, its length and the regions around it was built
    /// from (a bit each, as [`neighbours`] counts them).
    lamp_blocks: BTreeMap<[i32; 2], (u32, u32, u16)>,
    lamps_longest: Duration,
    /// Aimed emitter rays on (the default).
    aimed: bool,
    pool: Pool,
    atlas: ImageAtlas,
    held: BTreeMap<[i32; 2], Held>,
    /// The region (x, z) at the table's corner.
    origin: [i32; 2],
    /// The only regions rays meet; `None` for all that are held.
    shown: Option<BTreeSet<[i32; 2]>>,
    /// The highest block that is there for rays and the scene id of hidden bricks, under a ceiling.
    ceiling: Option<(i32, u16)>,
    /// The regions rays are told are not there yet, for a draft.
    not_loaded: Vec<[i32; 2]>,
    /// The lowest block of the dimension and the bricks above it.
    min_y: i32,
    bricks_y: usize,
}

impl RegionScene {
    /// An empty scene for regions of blocks `min_y..max_y` (on brick borders), with room for
    /// `brick_budget` bytes of stored bricks.
    pub fn new(
        gpu: &Gpu,
        min_y: i32,
        max_y: i32,
        brick_budget: u64,
    ) -> Result<RegionScene, String> {
        if max_y <= min_y || min_y % 8 != 0 {
            return Err("the heights do not fit the bricks".to_string());
        }
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        let pool = Pool::new(&device, &queue, brick_budget)?;
        let mut words = Words::new(&device, &queue);
        // The header comes first, so that it is at word 0.
        words.alloc(HEADER_WORDS)?;
        let places = words.alloc((TABLE_SIDE * TABLE_SIDE) as u32)?;
        let lamp_places = words.alloc((TABLE_SIDE * TABLE_SIDE) as u32)?;
        // Small first sizes: the tables move as regions bring models.
        let tables = [
            SharedTable::new(&mut words, 64)?,
            SharedTable::new(&mut words, 256)?,
            SharedTable::new(&mut words, 256)?,
            SharedTable::new(&mut words, 256)?,
            SharedTable::new(&mut words, 64)?,
        ];
        let albedo = build_pipeline(&device, "region albedo", ALBEDO_WGSL, pool.page_shift)?;
        let atlas = ImageAtlas::new(&device);
        let mut scene = RegionScene {
            device,
            queue,
            albedo,
            path_pipelines: PathPipelines::default(),
            stains: false,
            quick_pipeline: std::sync::OnceLock::new(),
            clean_pipelines: std::sync::OnceLock::new(),
            view_pipelines: std::sync::OnceLock::new(),
            fancy_pipeline: std::sync::OnceLock::new(),
            levels: None,
            flags: vec![0],
            levels_limit: u64::MAX,
            words,
            tables,
            places,
            lamp_places,
            lamp_blocks: BTreeMap::new(),
            lamps_longest: Duration::ZERO,
            aimed: true,
            pool,
            atlas,
            held: BTreeMap::new(),
            origin: [0; 2],
            shown: None,
            ceiling: None,
            not_loaded: Vec::new(),
            min_y,
            bricks_y: ((max_y - min_y) as usize).div_ceil(8),
        };
        scene.commit();
        Ok(scene)
    }

    /// Appends models and the images they need first. `words` counts its parts and faces from its
    /// own first model, and a face's word 0 is the number of its image, counted over all images ever
    /// added. The new models get the scene ids after those there are.
    pub fn add_models(
        &mut self,
        words: &trace::ModelWords,
        images: &[Image],
    ) -> Result<(), String> {
        let have = self.tables[0].data.len() / 2;
        if have + words.models.len() / 2 >= usize::from(u16::MAX) {
            return Err("more than 65535 models in one scene".to_string());
        }
        // Before anything is changed, so that no table is left with half of the models.
        if !self.reserve(words, 0)? {
            return Err(self.words.full());
        }
        for image in images {
            self.atlas.add(&self.device, &self.queue, image)?;
        }
        let first_part = (self.tables[1].data.len() / trace::PART_WORDS) as u32;
        let first_face = (self.tables[2].data.len() / trace::FACE_WORDS) as u32;
        let mut models = words.models.clone();
        for m in models.chunks_mut(2) {
            m[0] += first_part;
        }
        self.stains |= stains(&words.parts);
        let mut parts = words.parts.clone();
        for p in parts.chunks_mut(trace::PART_WORDS) {
            p[7] += first_face;
        }
        let mut faces = words.faces.clone();
        for f in faces.chunks_mut(trace::FACE_WORDS) {
            if f[0] != trace::NO_TEXTURE {
                let place = self.atlas.places.get(f[0] as usize);
                let place = place.ok_or("a face names an image that was not added")?;
                f[..2].copy_from_slice(place);
            }
        }
        let first_emit_face = (self.tables[4].data.len() / 3) as u32;
        let mut emit = words.emit.clone();
        for e in emit.chunks_mut(4) {
            e[0] += first_emit_face;
        }
        let more = [models, parts, faces, emit, words.emit_faces.clone()];
        for (table, more) in self.tables.iter_mut().zip(more) {
            table.append(&mut self.words, &more)?;
        }
        self.commit();
        Ok(())
    }

    /// Makes sure that the tables all regions share have room for `models` and for the flags of
    /// `flags` of them. False when the word buffers have none: removing regions makes some, and
    /// without any region left the tables alone are too large.
    pub fn reserve(&mut self, models: &trace::ModelWords, flags: usize) -> Result<bool, String> {
        let more = [
            models.models.len(),
            models.parts.len(),
            models.faces.len(),
            models.emit.len(),
            models.emit_faces.len(),
        ];
        let mut fits = true;
        for (table, &more) in self.tables.iter_mut().zip(&more) {
            fits = fits && table.reserve(&mut self.words, more)?;
        }
        if !fits && self.held.is_empty() {
            fits = SharedTable::pack(&mut self.words, &mut self.tables, &more)?;
        }
        if let Some(levels) = &mut self.levels {
            fits = fits && levels.reserve_flags(flags)?;
        }
        // Tables may have moved.
        self.commit();
        Ok(fits)
    }

    /// Appends what the models of the last [`RegionScene::add_models`] do to light, one word per
    /// model as [`trace::Levels::flags`] has them; the game's own light needs them.
    pub fn add_model_flags(&mut self, flags: &[u32]) -> Result<(), String> {
        self.flags.extend_from_slice(flags);
        match &mut self.levels {
            Some(levels) => levels.add_flags(flags),
            None => Ok(()),
        }
    }

    /// The levels' store, made at its first use.
    fn level_store(&mut self) -> Result<&mut LevelStore, String> {
        if self.levels.is_none() {
            let mut store = LevelStore::new(&self.device, &self.queue)?;
            store.limit_to(self.levels_limit);
            store.add_flags(&self.flags)?;
            self.levels = Some(store);
        }
        self.levels.as_mut().ok_or_else(|| "no levels".to_string())
    }

    /// Puts the light levels of a region on the card. They are apart from the region: they stay
    /// until [`RegionScene::remove_levels`].
    pub fn add_levels(&mut self, levels: &PreparedLevels) -> Result<(), String> {
        if levels.bricks_y != self.bricks_y {
            return Err("the levels have another height than the scene".to_string());
        }
        self.level_store()?.add(levels)?;
        self.commit();
        Ok(())
    }

    /// Takes the levels of a region out; false when they were not there.
    pub fn remove_levels(&mut self, pos: [i32; 2]) -> bool {
        let removed = self.levels.as_mut().is_some_and(|l| l.remove(pos));
        if removed {
            self.commit();
        }
        removed
    }

    /// The bytes of the buffer of levels.
    pub fn levels_buffer_bytes(&self) -> u64 {
        self.levels.as_ref().map_or(0, LevelStore::buffer_bytes)
    }

    /// Never makes the buffer of levels larger than `bytes` bytes (or what it has already).
    pub fn limit_levels(&mut self, bytes: u64) {
        self.levels_limit = bytes;
        if let Some(levels) = &mut self.levels {
            levels.limit_to(bytes);
        }
    }

    /// The painter of the game's own light for what the scene holds now; take a new one after
    /// models, regions or levels came or went. A region without levels counts as open sky without
    /// lamps.
    pub fn fancy_painter(&mut self) -> Result<FancyPainter, String> {
        let pipeline = match self.fancy_pipeline.get() {
            Some(pipeline) => pipeline.clone(),
            None => {
                let shift = self.pool.page_shift;
                let built = build_pipeline(&self.device, "region fancy", FANCY_WGSL, shift)?;
                self.fancy_pipeline.get_or_init(|| built).clone()
            }
        };
        let first = self.levels.is_none();
        let (levels, top_at) = self.level_store()?.bound();
        if first {
            // The new buffer has no place table yet.
            self.commit();
        }
        limit_error(
            "the buffer of light levels",
            levels.size(),
            self.device.limits().max_storage_buffer_binding_size,
        )?;
        Ok(FancyPainter {
            pipeline,
            levels,
            top_at,
            pool_at: 0,
            outside: 0,
        })
    }

    /// Adds a region whose models were added. An error, with nothing changed, when it is there
    /// already or does not fit.
    pub fn add(&mut self, region: &PreparedRegion) -> Result<(), String> {
        let pos = region.pos;
        if self.held.contains_key(&pos) {
            return Err(format!("region {} {} is there already", pos[0], pos[1]));
        }
        if region.bricks_y != self.bricks_y {
            return Err("the region has another height than the scene".to_string());
        }
        let count = (region.bricks.len() / BRICK_WORDS) as u32;
        // The bricks are asked first, so that a region that does not fit leaves no trace.
        let (used, budget) = self.pool.usage();
        if count > budget - used {
            return Err(format!(
                "region {} {} does not fit: {count} bricks, {} of {budget} are free",
                pos[0],
                pos[1],
                budget - used
            ));
        }
        let len = region.block.len() as u32;
        let block = self.words.alloc(len)?;
        let runs = match self.pool.alloc(count) {
            Ok(Some(runs)) => runs,
            other => {
                self.words.free(block, len);
                return Err(other.err().unwrap_or("the brick pool has no room".into()));
            }
        };
        // The stored entries get the places in the pool.
        let spots: Vec<u32> = runs.iter().flat_map(|&(s, n)| s..s + n).collect();
        let mut words = region.block.clone();
        let cells = REGION_BRICKS * REGION_BRICKS * self.bricks_y;
        for e in &mut words[BLOCK_HEAD..BLOCK_HEAD + cells] {
            if *e != 0 && *e & UNIFORM == 0 {
                *e = spots[*e as usize - 1] + 1;
            }
        }
        self.words.write(block, &words);
        self.pool.write(&runs, &region.bricks);
        let reach = neighbours().enumerate().filter(|&(_, d)| {
            let from_there = [-d[0], -d[1]];
            region.lamps.iter().any(|l| reaches(l, from_there))
        });
        let held = Held {
            reach: reach.fold(0, |mask, (i, _)| mask | 1 << i),
            block,
            len,
            runs,
            top: region.top,
            lamps: region.lamps.clone(),
        };
        self.held.insert(pos, held);
        if let Err(e) = self.relight(pos) {
            self.remove(pos);
            return Err(e);
        }
        self.commit();
        Ok(())
    }

    /// Takes a region out; false when it was not there.
    pub fn remove(&mut self, pos: [i32; 2]) -> bool {
        let Some(held) = self.held.remove(&pos) else {
            return false;
        };
        self.words.free(held.block, held.len);
        self.pool.free(&held.runs);
        // Without room for new lists the places around keep none: only the noise is higher there.
        let _ = self.relight(pos);
        self.commit();
        true
    }

    /// Turns the aimed emitter rays of the path render on or off (on by default).
    pub fn set_aimed_rays(&mut self, on: bool) {
        self.aimed = on;
    }

    /// Builds again the border lists that the region at `pos` changes by coming or going.
    fn relight(&mut self, pos: [i32; 2]) -> Result<(), String> {
        let started = Instant::now();
        let mut result = Ok(());
        for d in neighbours() {
            result = result.and(self.refresh_lamps([pos[0] + d[0], pos[1] + d[1]]));
        }
        self.lamps_longest = self.lamps_longest.max(started.elapsed());
        result
    }

    /// The regions around the place `at` (and its own) whose lamps its border lists take: those
    /// held and shown with a lamp near enough.
    fn lamp_sources(&self, at: [i32; 2]) -> u16 {
        let mut mask = 0;
        for (i, d) in neighbours().enumerate() {
            let from = [at[0] + d[0], at[1] + d[1]];
            // `reach` counts from the region, from which the place lies the other way: bit 8 - i.
            let near = self
                .held
                .get(&from)
                .is_some_and(|h| h.reach >> (8 - i) & 1 == 1);
            if near && self.is_shown(&from) {
                mask |= 1 << i;
            }
        }
        mask
    }

    /// Builds the border lists of the place `at` again if other regions count for them now.
    fn refresh_lamps(&mut self, at: [i32; 2]) -> Result<(), String> {
        let sources = self.lamp_sources(at);
        if sources == self.lamp_blocks.get(&at).map_or(0, |b| b.2) {
            return Ok(());
        }
        if let Some((block, len, _)) = self.lamp_blocks.remove(&at) {
            self.words.free(block, len);
        }
        let around = neighbours().enumerate().filter_map(|(i, d)| {
            let held = self.held.get(&[at[0] + d[0], at[1] + d[1]])?;
            (sources >> i & 1 == 1).then_some((d, held.lamps.as_slice()))
        });
        if let Some(words) = border_block(self.bricks_y, around) {
            let len = words.len() as u32;
            let block = self.words.alloc(len)?;
            self.words.write(block, &words);
            self.lamp_blocks.insert(at, (block, len, sources));
        }
        Ok(())
    }

    fn is_shown(&self, pos: &[i32; 2]) -> bool {
        self.shown.as_ref().is_none_or(|s| s.contains(pos))
    }

    /// Moves the table's corner to the region `origin` (x, z). The 32 x 32 regions from there are
    /// drawn; rays and cells are counted from that corner (see [`RegionScene::corner`]).
    pub fn set_origin(&mut self, origin: [i32; 2]) {
        self.origin = origin;
        self.not_loaded.clear();
        self.commit();
    }

    /// Moves the table's corner to `origin` and lets rays meet only the regions of `shown`, so
    /// that a picture does not depend on what else is held. [`RegionScene::top`] is not changed.
    pub fn show(&mut self, origin: [i32; 2], shown: &[[i32; 2]]) {
        self.not_loaded.clear();
        self.origin = origin;
        self.shown = Some(shown.iter().copied().collect());
        // Lamps of regions that are not shown must not light the shown ones.
        let started = Instant::now();
        for &pos in shown {
            // Without room a place keeps no lists: only the noise is higher there.
            let _ = self.refresh_lamps(pos);
        }
        self.lamps_longest = self.lamps_longest.max(started.elapsed());
        self.commit();
    }

    /// [`RegionScene::show`] for a draft: the regions of `missing` exist but are not there yet, and
    /// quick light leaves a pixel transparent where one of them could hide what it would show.
    /// The lamp lists along the regions' borders stay as they are: building them takes long, and
    /// a draft can do with those there.
    pub fn show_draft(&mut self, origin: [i32; 2], shown: &[[i32; 2]], missing: &[[i32; 2]]) {
        self.not_loaded = missing.to_vec();
        self.origin = origin;
        self.shown = Some(shown.iter().copied().collect());
        self.commit();
    }

    /// Draws the scene as if every block above `ceiling.0` were not there: camera rays start at
    /// that plane, and shadow rays, lamps and bounced rays end there. No region is changed. A
    /// camera ray that meets a cell of the scene id `ceiling.1`, the cover of hidden bricks, shows
    /// a plain grey in quick light. `None` takes the ceiling away.
    pub fn set_ceiling(&mut self, ceiling: Option<(i32, u16)>) {
        if self.ceiling != ceiling {
            self.ceiling = ceiling;
            self.commit();
        }
    }

    /// True when a region rays meet has lamps, so that a picture does not depend on the others.
    fn shown_lamps(&self) -> bool {
        self.held
            .iter()
            .any(|(pos, h)| self.is_shown(pos) && !h.lamps.is_empty())
    }

    /// Builds the pipeline of quick light now, so that the first draw does not wait for it.
    pub fn prepare_quick(&self) -> Result<(), String> {
        private::Sealed::quick_pipeline(self).map(|_| ())
    }

    /// Never makes the word buffer larger than `bytes` bytes (or what it has already).
    pub fn limit_words(&mut self, bytes: u64) {
        self.words
            .limit_to(u32::try_from(bytes / 4).unwrap_or(u32::MAX));
    }

    /// Builds the pipeline of path sessions now, so that the first session does not wait for it.
    pub fn prepare_path(&self, vibrant: bool) -> Result<(), String> {
        private::Sealed::path_pipeline(self, false, vibrant).map(|_| ())
    }

    /// The block at the table's corner, at the dimension's lowest block: the origin of a camera's
    /// coordinates.
    pub fn corner(&self) -> [i32; 3] {
        [
            self.origin[0] * REGION_BLOCKS,
            self.min_y,
            self.origin[1] * REGION_BLOCKS,
        ]
    }

    /// The block y just above the highest block a ray can see of the regions in the table.
    pub fn top(&self) -> i32 {
        let inside = |pos: &[i32; 2]| {
            (0..2).all(|a| (0..TABLE_SIDE as i32).contains(&(pos[a] - self.origin[a])))
        };
        let tops = self.held.iter().filter(|h| inside(h.0)).map(|h| h.1.top);
        tops.max().unwrap_or(self.min_y)
    }

    /// Waits until the uploads so far are done.
    pub fn wait(&self) -> Result<(), String> {
        self.queue.submit([]);
        crate::wait::wait(&self.device, &self.queue)
    }

    /// What the scene holds now.
    pub fn stats(&self) -> RegionStats {
        let (words, capacity) = self.words.usage();
        RegionStats {
            regions: self.held.len(),
            models: self.tables[0].data.len() / 2,
            images: self.atlas.places.len(),
            brick_bytes: u64::from(self.pool.usage().0) * (BRICK_WORDS as u64 * 4),
            page_bytes: self.pool.page_bytes(),
            word_bytes: u64::from(words) * 4,
            word_buffer_bytes: u64::from(capacity) * 4,
            atlas: self.atlas.size(),
            buffer_grows: self.words.grown,
            table_moves: self.tables.iter().map(|t| t.moved).sum(),
            atlas_grows: self.atlas.grown,
            lamps: self.held.values().map(|h| h.lamps.len()).sum(),
            lamp_bytes: self.lamp_blocks.values().map(|b| u64::from(b.1) * 4).sum(),
            lamps_longest: self.lamps_longest,
        }
    }

    /// Writes the place table and the header.
    fn commit(&mut self) {
        let held = self.held.iter().filter(|h| self.is_shown(h.0));
        let mut blocks: BTreeMap<_, _> = held.map(|(&pos, h)| (pos, h.block)).collect();
        for &pos in &self.not_loaded {
            blocks.insert(pos, NOT_LOADED);
        }
        let t = table(self.origin, &blocks);
        self.words.write(self.places, &t.places);
        if let Some(levels) = &self.levels {
            levels.write_places(self.origin);
        }
        let lamps = self
            .lamp_blocks
            .iter()
            .map(|(&pos, b)| (pos, b.0))
            .collect();
        self.words
            .write(self.lamp_places, &table(self.origin, &lamps).places);
        let [models, parts, faces, emit, emit_faces] = &self.tables;
        let height = self.bricks_y as u32 * 8;
        let (cells, hidden) = self.ceiling.map_or((height, 0), |(top, hidden)| {
            let cells = (i64::from(top) + 1 - i64::from(self.min_y)).clamp(0, i64::from(height));
            (cells as u32, u32::from(hidden))
        });
        let header: [u32; HEADER_WORDS as usize] = [
            self.places,
            models.at,
            (models.data.len() / 2) as u32,
            parts.at,
            faces.at,
            t.lo[0],
            0,
            t.lo[1],
            t.hi[0],
            height,
            t.hi[1],
            TABLE_SIDE as u32,
            emit.at,
            emit_faces.at,
            self.lamp_places,
            cells,
            hidden,
        ];
        self.words.write(0, &header);
    }
}

impl private::Sealed for RegionScene {
    fn bound(&self) -> private::Bound<'_> {
        private::Bound {
            device: &self.device,
            queue: &self.queue,
            albedo: &self.albedo,
            words: &self.words.buffer,
            pages: &self.pool.pages,
            atlas: &self.atlas.view,
            // A region scene is drawn with parallel rays, which show the plain sky; the corner
            // puts the ripples of water at their place in the world.
            sky_at: SkyAt {
                word: 0,
                box_min: self.corner(),
            },
            aims: self.aimed && self.shown_lamps(),
            view: &self.view_pipelines,
            clean: &self.clean_pipelines,
            guides: GUIDES_WGSL,
            page_shift: self.pool.page_shift,
        }
    }

    fn path_pipeline(&self, beams: bool, vibrant: bool) -> Result<&wgpu::ComputePipeline, String> {
        let shift = self.pool.page_shift;
        let kind = (self.stains, beams, vibrant);
        self.path_pipelines
            .get(&self.device, "region path", PATH_WGSL, shift, kind)
    }

    fn quick_pipeline(&self) -> Result<&wgpu::ComputePipeline, String> {
        if let Some(pipeline) = self.quick_pipeline.get() {
            return Ok(pipeline);
        }
        let shift = self.pool.page_shift;
        let pipeline = build_pipeline(&self.device, "region quick", QUICK_WGSL, shift)?;
        Ok(self.quick_pipeline.get_or_init(|| pipeline))
    }
}
