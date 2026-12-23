//! The 2D map on the GPU: the flat map (1 to 16 blocks per pixel) and the textured map (1 to 64
//! pixels per block) with one tint for the whole map, byte for byte what `map::Canvas` draws.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use map::{
    Empty, HALO, HeightGrid, Look, MapLevel, NO_BIOME, REGION_BLOCKS, REGION_COLUMNS,
    RegionColumns, ShadeOptions, TINT_SIDE, from_linear, has_height, height_step, slope_factor,
    to_linear, water_colour_factor,
};
use trace::Vary;

use crate::Gpu;

/// The map shader.
const MAP_WGSL: &str = include_str!("shaders/map.wgsl");

/// The largest buffer made for one band or one batch of regions.
pub(crate) const BUFFER_LIMIT: u64 = 64 << 20;

/// Regions in one batch (the size of the region table in the shader).
const BATCH_REGIONS: usize = 64;

/// What to draw; the fields mean what they do in `map::FlatRequest`.
#[derive(Debug, Clone, Copy)]
pub struct MapRequest {
    /// The block area `[x0, z0, x1, z1]`, max exclusive.
    pub area: [i32; 4],
    /// Blocks per pixel along each side: 1, 2, 4, 8 or 16.
    pub blocks_per_pixel: usize,
    /// Pixels per block along each side: 1, 2, 4, 8, 16, 32 or 64; above 1 only with one block
    /// per pixel.
    pub pixels_per_block: usize,
    /// What empty columns and missing chunks are drawn as.
    pub empty: Empty,
    /// Slope shading, shadows and water depth; `None` for the plain map. Every region of the
    /// scene must then have its height grid ([`MapScene::add_shaded_region`]).
    pub shade: Option<ShadeOptions>,
}

/// The image and what it took.
#[derive(Debug, Clone)]
pub struct MapImage {
    /// Image width.
    pub width: usize,
    /// Image height.
    pub height: usize,
    /// `width * height * 3` bytes.
    pub rgb: Vec<u8>,
    /// With [`Empty::Transparent`]: `width * height` alpha bytes; empty otherwise.
    pub alpha: Vec<u8>,
    /// Bytes of the look buffer (headers, plain levels and tint terms).
    pub look_bytes: u64,
    /// Bytes of tint data uploaded in all, for the regions of the scene (0 without tints).
    pub tint_bytes: u64,
    /// Time to make and fill the GPU buffers.
    pub upload: Duration,
    /// Time to draw and read the image back.
    pub draw: Duration,
}

/// One region as the shader reads it.
struct Packed {
    x: i32,
    z: i32,
    /// Per column: start in the region's layers << 5 | missing << 4 | layer count. With tints,
    /// then the biome slots of the columns and their halo ([`TINT_SIDE`] squared of them, two
    /// to a word, the lower half first).
    cols: Vec<u32>,
    /// Per layer two words: the global look index and the block y.
    layers: Vec<u32>,
    /// With shading: the largest height of the grid (as the bits of an f32), then the heights of
    /// the region and its halo; empty otherwise.
    grid: Vec<u32>,
}

/// Columns along a side of a height grid: a region and its halo on both sides.
const GRID_SIDE: usize = REGION_BLOCKS + 2 * HALO;

/// Words of a height grid in the shader: the maximum, then the heights.
const GRID_WORDS: usize = 1 + GRID_SIDE * GRID_SIDE;

/// The colours of one biome, as `blocks::surface::TintColours` has them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BiomeColours {
    /// Grass.
    pub grass: [u8; 3],
    /// Leaves that use the foliage map.
    pub foliage: [u8; 3],
    /// Dry foliage.
    pub dry_foliage: [u8; 3],
    /// Water.
    pub water: [u8; 3],
    /// The share of the light a water surface covers.
    pub water_coverage: f32,
}

/// What a region needs for tints per column.
pub struct TintInput<'a> {
    /// The biome ids of the region and its tint halo (`map::region_biome_ids`).
    pub ids: &'a [u16],
    /// The colours of a biome id; `None` for an id with no colours (the column has no biome).
    pub colours: &'a dyn Fn(u16) -> Option<BiomeColours>,
}

/// Biome slots in the shader's table: the last one is the default colours.
const BIOME_SLOTS: usize = 2048;

/// The slot value of a column with no biome.
const NO_SLOT: u16 = u16::MAX;

/// Set in the look word of a layer whose look is water.
const WATER_BIT: u32 = 1 << 31;

/// The regions of a map in paint order, and the looks they use.
#[derive(Default)]
pub struct MapScene {
    regions: Vec<Packed>,
    /// Kept so that the pointers in `index` stay valid.
    looks: Vec<Arc<Look>>,
    index: HashMap<usize, u32>,
    /// The bits of the pairs (west step, north step) of the shaded regions' columns that are not
    /// both 0 (see `slope_table`).
    steps: HashSet<(u32, u32)>,
    /// True when there are more distinct pairs than the table holds.
    too_many_steps: bool,
    /// The regions are tinted per column (all of them or none).
    tinted: bool,
    /// The slot of each biome id met (`NO_SLOT` for an id without colours).
    slots: HashMap<u16, u16>,
    /// The colours of the slots, in order.
    biomes: Vec<BiomeColours>,
    /// The colours of a column with no biome around it.
    default_colours: Option<BiomeColours>,
}

/// The most distinct slope step pairs the table holds.
const MAX_STEPS: usize = 1 << 20;

/// The slot of the pair (a, b) in a slope table of `slots` slots (a power of two); the shader
/// has the same function.
fn slope_slot(a: u32, b: u32, slots: usize) -> usize {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h as usize & (slots - 1)
}

impl MapScene {
    /// An empty scene.
    pub fn new() -> MapScene {
        MapScene::default()
    }

    /// The number of regions added.
    pub fn regions(&self) -> usize {
        self.regions.len()
    }

    /// The position of region `i`, in regions.
    pub(crate) fn position(&self, i: usize) -> (i32, i32) {
        (self.regions[i].x, self.regions[i].z)
    }

    /// True when every region has its height grid.
    pub(crate) fn has_heights(&self) -> bool {
        self.regions.iter().all(|r| !r.grid.is_empty())
    }

    /// True when the regions are tinted per column.
    pub(crate) fn tinted(&self) -> bool {
        self.tinted
    }

    /// The number of distinct looks the regions use.
    pub fn looks(&self) -> usize {
        self.looks.len()
    }

    /// Sets the colours of a column with no biome in its 5 x 5 columns (and of its water
    /// coverage when it has none of its own); needed before a tinted region is added.
    pub fn set_default_colours(&mut self, colours: BiomeColours) {
        self.default_colours = Some(colours);
    }

    /// Adds a region; `looks` has the look of each palette entry. Regions must be added in the
    /// order the CPU paints them.
    pub fn add_region(
        &mut self,
        columns: &RegionColumns,
        looks: &[Arc<Look>],
    ) -> Result<(), String> {
        self.add(columns, looks, None, None)
    }

    /// Adds a region whose columns are tinted from the biomes around them; `looks` must be split
    /// by tint (`Look::split`). Give every region of a scene a tint, or none.
    pub fn add_tinted_region(
        &mut self,
        columns: &RegionColumns,
        looks: &[Arc<Look>],
        grid: Option<&HeightGrid>,
        tint: &TintInput<'_>,
    ) -> Result<(), String> {
        self.add(columns, looks, grid, Some(tint))
    }

    /// Like [`MapScene::add_region`], with the heights of the region and its [`HALO`] columns
    /// around it, for shading.
    pub fn add_shaded_region(
        &mut self,
        columns: &RegionColumns,
        looks: &[Arc<Look>],
        grid: &HeightGrid,
    ) -> Result<(), String> {
        self.add(columns, looks, Some(grid), None)
    }

    /// Notes the slope steps of the columns of the region `grid` is around.
    fn collect_steps(&mut self, grid: &HeightGrid) {
        let v = grid.values();
        // The pair seen last in each slot: most columns repeat one, and skip the set. The pair
        // of a flat column, (0, 0), is never looked up.
        let mut last = [(0u32, 0u32); 256];
        for z in HALO..HALO + REGION_BLOCKS {
            for x in HALO..HALO + REGION_BLOCKS {
                let at = z * GRID_SIDE + x;
                if self.too_many_steps || !has_height(v[at]) {
                    continue;
                }
                // Adding 0.0 turns -0.0 into 0.0.
                let dx = height_step(v[at], v[at - 1]) + 0.0;
                let dz = height_step(v[at], v[at - GRID_SIDE]) + 0.0;
                // A flat column has the factor 1 in any case.
                if dx != 0.0 || dz != 0.0 {
                    let pair = (dx.to_bits(), dz.to_bits());
                    let slot = slope_slot(pair.0, pair.1, last.len());
                    if last[slot] != pair {
                        last[slot] = pair;
                        self.steps.insert(pair);
                    }
                }
            }
        }
        self.too_many_steps = self.steps.len() > MAX_STEPS;
    }

    /// The pairs of slope steps the table of a sun is made for; none when there are too many.
    pub(crate) fn steps(&self) -> Vec<(u32, u32)> {
        if self.too_many_steps {
            return Vec::new();
        }
        self.steps.iter().copied().collect()
    }

    fn add(
        &mut self,
        columns: &RegionColumns,
        looks: &[Arc<Look>],
        grid: Option<&HeightGrid>,
        tint: Option<&TintInput<'_>>,
    ) -> Result<(), String> {
        if !self.regions.is_empty() && self.tinted != tint.is_some() {
            return Err("every region of a scene needs tints, or none".to_string());
        }
        if looks.len() != columns.palette.len() {
            return Err("a region needs one look per palette entry".to_string());
        }
        let global: Vec<u32> = looks
            .iter()
            .map(|l| {
                let key = Arc::as_ptr(l) as usize;
                *self.index.entry(key).or_insert_with(|| {
                    self.looks.push(l.clone());
                    (self.looks.len() - 1) as u32
                })
            })
            .collect();
        let mut cols = Vec::with_capacity(REGION_COLUMNS);
        let mut start = 0u32;
        for i in 0..REGION_COLUMNS {
            let count = u32::from(columns.counts[i]);
            cols.push((start << 5) | (u32::from(columns.missing[i]) << 4) | count);
            start += count;
        }
        if let Some(t) = tint {
            if t.ids.len() != TINT_SIDE * TINT_SIDE {
                return Err("the biome ids must cover a region and its tint halo".to_string());
            }
            if self.default_colours.is_none() {
                return Err("a tinted scene needs its default colours".to_string());
            }
            let mut slot_of = |id: u16| -> Result<u16, String> {
                if id == NO_BIOME {
                    return Ok(NO_SLOT);
                }
                if let Some(&s) = self.slots.get(&id) {
                    return Ok(s);
                }
                let slot = match (t.colours)(id) {
                    None => NO_SLOT,
                    Some(c) => {
                        if self.biomes.len() >= BIOME_SLOTS - 1 {
                            return Err("too many distinct biomes for the GPU map".to_string());
                        }
                        self.biomes.push(c);
                        (self.biomes.len() - 1) as u16
                    }
                };
                self.slots.insert(id, slot);
                Ok(slot)
            };
            let mut slots = Vec::with_capacity(t.ids.len());
            // Neighbouring columns mostly have the same biome.
            let mut last = (NO_BIOME, NO_SLOT);
            for &id in t.ids {
                if id != last.0 {
                    last = (id, slot_of(id)?);
                }
                slots.push(last.1);
            }
            // The side is even, so the slots make whole words.
            cols.extend(
                slots
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u32::from(c[0]) | (u32::from(c[1]) << 16)),
            );
            self.tinted = true;
        }
        let mut layers = Vec::with_capacity(columns.layers.len() * 2);
        for l in &columns.layers {
            let water = if looks[l.palette as usize].water {
                WATER_BIT
            } else {
                0
            };
            layers.push(global[l.palette as usize] | water);
            layers.push(l.y as u32);
        }
        let grid = match grid {
            None => Vec::new(),
            Some(g) => {
                self.collect_steps(g);
                if g.values().len() != GRID_SIDE * GRID_SIDE {
                    return Err("a height grid must cover a region and its halo".to_string());
                }
                let mut words = Vec::with_capacity(GRID_WORDS);
                words.push(g.max_height().to_bits());
                words.extend(g.values().iter().map(|h| h.to_bits()));
                words
            }
        };
        self.regions.push(Packed {
            x: columns.region.x,
            z: columns.region.z,
            cols,
            layers,
            grid,
        });
        Ok(())
    }
}

/// The slope table of the shader for `sun` and the step pairs of a scene: the number of slots (a
/// power of two; 0 without pairs), then per slot the bits of the west step, the north step and
/// `map::slope_factor` of them. An empty slot has `u32::MAX` for the west step.
fn slope_table(steps: &[(u32, u32)], sun: [f64; 3]) -> Vec<u32> {
    if steps.is_empty() {
        return vec![0];
    }
    let slots = (steps.len() * 2).next_power_of_two();
    let mut words = vec![u32::MAX; 1 + slots * 3];
    words[0] = slots as u32;
    for &(a, b) in steps {
        let mut at = slope_slot(a, b, slots);
        while words[1 + at * 3] != u32::MAX {
            at = (at + 1) & (slots - 1);
        }
        let f = slope_factor(sun, f32::from_bits(a), f32::from_bits(b));
        words[1 + at * 3..4 + at * 3].copy_from_slice(&[a, b, f.to_bits()]);
    }
    words
}

/// Shader parameters; matches `Params` in `map.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Params {
    pub(crate) area: [i32; 4],
    pub(crate) size: [u32; 4],
    pub(crate) mode: [u32; 4],
    /// Always 0; see `product` in the shader.
    pub(crate) zero: [u32; 4],
    /// x: 1 when the columns are tinted. y: pixels along a side of a texel.
    pub(crate) tint: [u32; 4],
    /// The sun as f32, and 1 / texels.
    pub(crate) sun: [f32; 4],
    /// The shadow ray (`map::shadow_ray`): ux, uz, rise, 1 when there is a shadow to test.
    pub(crate) ray: [f32; 4],
    /// Shading on, the strength of the water depth (f32 bits), the shadow's share of light
    /// (f32 bits).
    pub(crate) shade: [u32; 4],
    /// `map::water_colour_factor` of depth 1 to 8.
    pub(crate) water: [f32; 8],
}

/// The sRGB curves as the CPU has them: `to_linear` of every byte, then the 255 thresholds (the
/// smallest f32 whose `from_linear` is at least k, found by bisection on `from_linear` itself),
/// then infinity. The shader's byte is the number of thresholds at or below the value.
fn tables() -> Vec<f32> {
    let mut t = vec![f32::INFINITY; 512];
    for b in 0..=255u8 {
        t[usize::from(b)] = to_linear(b);
    }
    for k in 1..=255u8 {
        // from_linear(lo) < k <= from_linear(hi); positive floats order like their bits.
        let (mut lo, mut hi) = (0u32, 1f32.to_bits());
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if from_linear(f32::from_bits(mid)) >= k {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        t[256 + usize::from(k) - 1] = f32::from_bits(hi);
    }
    t
}

/// The bits of a `Vary` kind in a look header and the column's colours: grass 0, foliage 1, dry
/// foliage 2, water 3.
fn kind_code(kind: Vary) -> u32 {
    match kind {
        Vary::Grass => 0,
        Vary::Foliage => 1,
        Vary::DryFoliage => 2,
        Vary::Water => 3,
    }
}

/// The look buffer in words, four to a texel. First one header per look: the index of its data
/// (in groups of four words), the number of variants, and the number of terms with the kind code
/// of each, four bits apiece, from bit 4. Then per look its variants, each of
/// `1 + texels * (1 + terms)` groups: the water coverage (f32 bits, first word), the plain texels
/// (acc rgb, left), and per term the texels' colour deltas (rgb, 0). A look with no split is one
/// variant with no terms; so is every look of an untinted scene. `p` is the level's side.
fn pack_looks(looks: &[Arc<Look>], p: usize, tinted: bool) -> Result<Vec<u32>, String> {
    let mut words: Vec<u32> = vec![0; looks.len() * 4];
    let put = |w: &mut Vec<u32>, v: [f32; 4]| w.extend(v.map(f32::to_bits));
    for (i, look) in looks.iter().enumerate() {
        let index = look
            .levels
            .iter()
            .position(|l| l.size == p)
            .ok_or_else(|| format!("a look has no {p} x {p} level"))?;
        let head = (words.len() / 4) as u32;
        if tinted && !look.split.is_empty() {
            let kinds: Vec<Vary> = look.split[0].terms.iter().map(|t| t.kind).collect();
            if kinds.len() > 4
                || look
                    .split
                    .iter()
                    .any(|s| s.terms.iter().map(|t| t.kind).ne(kinds.iter().copied()))
            {
                return Err("the variants of a look differ in their tint kinds".to_string());
            }
            let mut codes = kinds.len() as u32;
            for (j, k) in kinds.iter().enumerate() {
                codes |= kind_code(*k) << (4 + 4 * j);
            }
            for v in &look.split {
                put(&mut words, [v.coverage.unwrap_or(0.0), 0.0, 0.0, 0.0]);
                let level = &v.icon.levels[index];
                for (c, l) in level.acc.iter().zip(&level.left) {
                    put(&mut words, [c[0], c[1], c[2], *l]);
                }
                for term in &v.terms {
                    for d in &term.levels[index] {
                        put(&mut words, [d[0], d[1], d[2], 0.0]);
                    }
                }
            }
            words[i * 4..i * 4 + 3].copy_from_slice(&[head, look.split.len() as u32, codes]);
        } else {
            let level = &look.levels[index];
            put(&mut words, [0.0; 4]);
            for (c, l) in level.acc.iter().zip(&level.left) {
                put(&mut words, [c[0], c[1], c[2], *l]);
            }
            words[i * 4..i * 4 + 3].copy_from_slice(&[head, 1, 0]);
        }
    }
    Ok(words)
}

impl MapScene {
    /// The biome table of the shader: per slot two groups of four words (the grass, foliage, dry
    /// foliage and water colours as r | g << 8 | b << 16, then the water coverage's f32 bits and
    /// three zeros); the last slot is the default colours.
    fn biome_table(&self) -> Result<Vec<u32>, String> {
        let mut words = vec![0u32; BIOME_SLOTS * 8];
        let pack = |c: [u8; 3]| u32::from(c[0]) | (u32::from(c[1]) << 8) | (u32::from(c[2]) << 16);
        let mut set = |slot: usize, c: &BiomeColours| {
            words[slot * 8..slot * 8 + 5].copy_from_slice(&[
                pack(c.grass),
                pack(c.foliage),
                pack(c.dry_foliage),
                pack(c.water),
                c.water_coverage.to_bits(),
            ]);
        };
        for (slot, c) in self.biomes.iter().enumerate() {
            set(slot, c);
        }
        if let Some(c) = &self.default_colours {
            set(BIOME_SLOTS - 1, c);
        }
        Ok(words)
    }
}

/// The uploaded columns and layers of some regions.
pub(crate) struct Batch {
    /// The scene regions, by index.
    members: Vec<usize>,
    pub(crate) regions: wgpu::Buffer,
    pub(crate) cols: wgpu::Buffer,
    pub(crate) layers: wgpu::Buffer,
    pub(crate) heights: wgpu::Buffer,
}

/// A buffer of `size` bytes (at least 16).
pub(crate) fn buffer(device: &wgpu::Device, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("map"),
        size: size.max(16),
        usage,
        mapped_at_creation: false,
    })
}

/// A buffer with `words` in it, usable as `usage`.
fn filled(gpu: &Gpu, words: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
    let b = buffer(
        &gpu.device,
        words.len() as u64,
        usage | wgpu::BufferUsages::COPY_DST,
    );
    if !words.is_empty() {
        gpu.queue.write_buffer(&b, 0, words);
    }
    b
}

/// The look buffer of the scene at `p` texels a side, and its bytes of data.
pub(crate) fn look_buffer(
    gpu: &Gpu,
    scene: &MapScene,
    p: usize,
) -> Result<(wgpu::Buffer, u64), String> {
    let words = pack_looks(&scene.looks, p, scene.tinted)?;
    let bytes = words.len() as u64 * 4;
    if bytes > BUFFER_LIMIT {
        return Err("the looks of the map are larger than the buffer limit".to_string());
    }
    let b = filled(
        gpu,
        bytemuck::cast_slice(&words),
        wgpu::BufferUsages::STORAGE,
    );
    Ok((b, bytes))
}

/// The biome table of the scene.
pub(crate) fn biome_buffer(gpu: &Gpu, scene: &MapScene) -> Result<wgpu::Buffer, String> {
    Ok(filled(
        gpu,
        bytemuck::cast_slice(&scene.biome_table()?),
        wgpu::BufferUsages::UNIFORM,
    ))
}

/// The slope table of the step pairs (empty without shading).
pub(crate) fn slope_buffer(
    gpu: &Gpu,
    steps: &[(u32, u32)],
    shade: Option<&ShadeOptions>,
) -> wgpu::Buffer {
    let words = match shade {
        Some(s) => slope_table(steps, s.sun),
        None => vec![0],
    };
    filled(
        gpu,
        bytemuck::cast_slice(&words),
        wgpu::BufferUsages::STORAGE,
    )
}

/// The sRGB tables of the shader.
pub(crate) fn table_buffer(gpu: &Gpu) -> wgpu::Buffer {
    filled(
        gpu,
        bytemuck::cast_slice(&tables()),
        wgpu::BufferUsages::UNIFORM,
    )
}

/// Uploads the scene regions `members` (at most 64) with their region table.
pub(crate) fn upload_batch(gpu: &Gpu, scene: &MapScene, members: &[usize]) -> Batch {
    let device = &gpu.device;
    let words = |len: fn(&Packed) -> usize| -> u64 {
        members.iter().map(|&i| len(&scene.regions[i]) as u64).sum()
    };
    let storage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
    let regions = buffer(
        device,
        1024,
        wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    );
    let cols = buffer(device, words(|r| r.cols.len()) * 4, storage);
    let layers = buffer(device, words(|r| r.layers.len()) * 4, storage);
    let heights = buffer(device, words(|r| r.grid.len()) * 4, storage);
    let mut table = vec![[0i32; 4]; BATCH_REGIONS];
    let (mut col_at, mut layer_at, mut height_at) = (0usize, 0usize, 0usize);
    for (slot, &i) in members.iter().enumerate() {
        let r = &scene.regions[i];
        table[slot] = [r.x, r.z, col_at as i32, (layer_at / 2) as i32];
        gpu.queue
            .write_buffer(&cols, col_at as u64 * 4, bytemuck::cast_slice(&r.cols));
        if !r.layers.is_empty() {
            gpu.queue.write_buffer(
                &layers,
                layer_at as u64 * 4,
                bytemuck::cast_slice(&r.layers),
            );
        }
        if !r.grid.is_empty() {
            gpu.queue.write_buffer(
                &heights,
                height_at as u64 * 4,
                bytemuck::cast_slice(&r.grid),
            );
        }
        height_at += r.grid.len();
        col_at += r.cols.len();
        layer_at += r.layers.len();
    }
    gpu.queue
        .write_buffer(&regions, 0, bytemuck::cast_slice(&table));
    Batch {
        members: members.to_vec(),
        regions,
        cols,
        layers,
        heights,
    }
}

/// The layout and the passes of the map shader.
pub(crate) struct Pipelines {
    layout: wgpu::BindGroupLayout,
    pub(crate) init: wgpu::ComputePipeline,
    pub(crate) paint: wgpu::ComputePipeline,
    pub(crate) accumulate: wgpu::ComputePipeline,
    pub(crate) reduce: wgpu::ComputePipeline,
    pub(crate) finish: wgpu::ComputePipeline,
}

impl Pipelines {
    pub(crate) fn new(device: &wgpu::Device) -> Pipelines {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("map"),
            source: wgpu::ShaderSource::Wgsl(MAP_WGSL.into()),
        });
        let entry = |binding: u32, ty: wgpu::BufferBindingType| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let uniform = wgpu::BufferBindingType::Uniform;
        let read = wgpu::BufferBindingType::Storage { read_only: true };
        let write = wgpu::BufferBindingType::Storage { read_only: false };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("map"),
            entries: &[
                entry(0, uniform),
                entry(1, uniform),
                entry(2, uniform),
                entry(3, read),
                entry(4, read),
                entry(5, read),
                entry(6, write),
                entry(7, write),
                entry(8, read),
                entry(9, read),
                entry(10, uniform),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("map"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |name: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Pipelines {
            init: pipeline("init"),
            paint: pipeline("paint"),
            accumulate: pipeline("accumulate"),
            reduce: pipeline("reduce"),
            finish: pipeline("finish"),
            layout,
        }
    }

    /// A bind group of `buffers`, in the order of the shader's bindings.
    pub(crate) fn bind(
        &self,
        device: &wgpu::Device,
        buffers: [&wgpu::Buffer; 11],
    ) -> wgpu::BindGroup {
        let entries: Vec<wgpu::BindGroupEntry<'_>> = buffers
            .iter()
            .zip(0..)
            .map(|(b, binding)| wgpu::BindGroupEntry {
                binding,
                resource: b.as_entire_binding(),
            })
            .collect();
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("map"),
            layout: &self.layout,
            entries: &entries,
        })
    }
}

/// The parameters that do not depend on what is drawn where: `area` and `size` are zero.
pub(crate) fn base_params(
    n: usize,
    p: usize,
    empty: Empty,
    shade: Option<&ShadeOptions>,
    tinted: bool,
) -> Params {
    let empty_mode = match empty {
        Empty::Sky => 0,
        Empty::Black => 1,
        Empty::Grey => 2,
        Empty::Transparent => 3,
    };
    // What the shader needs of the sun, from the CPU's own f64 arithmetic.
    let (sun, ray, shade) = match shade {
        Some(s) => {
            let r = map::shadow_ray(s.sun);
            (
                [s.sun[0] as f32, s.sun[1] as f32, s.sun[2] as f32],
                [r.ux, r.uz, r.rise, f32::from(u8::from(r.active))],
                [1, s.water_depth.to_bits(), map::SHADOW.to_bits(), 0],
            )
        }
        None => ([0.0; 3], [0.0; 4], [0; 4]),
    };
    // Block textures have 16 texels a side: closer, the shader divides the pixel's place down.
    let texels = p.min(16);
    let mut water = [0f32; 8];
    for (d, w) in water.iter_mut().enumerate() {
        *w = water_colour_factor(d as u32 + 1);
    }
    Params {
        area: [0; 4],
        size: [0; 4],
        mode: [
            n as u32,
            texels as u32,
            empty_mode,
            empty.colour()[0].into(),
        ],
        zero: [0; 4],
        tint: [u32::from(tinted), (p / texels) as u32, 0, 0],
        sun: [sun[0], sun[1], sun[2], 1.0 / texels as f32],
        ray,
        shade,
        water,
    }
}

/// Groups `wanted` scene regions, in order, so that no batch has more than 64 regions or a buffer
/// above the limit.
pub(crate) fn batches(scene: &MapScene, wanted: &[usize]) -> Result<Vec<Vec<usize>>, String> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    // The bytes of the columns, layers and heights of the batch being filled.
    let mut used = [0u64; 3];
    for &i in wanted {
        let r = &scene.regions[i];
        let size = [
            r.cols.len() as u64 * 4,
            r.layers.len() as u64 * 4,
            r.grid.len() as u64 * 4,
        ];
        if size.iter().any(|&s| s > BUFFER_LIMIT) {
            return Err("a region is larger than the buffer limit".to_string());
        }
        let fits = out.last().is_some_and(|b| b.len() < BATCH_REGIONS)
            && (0..3).all(|k| used[k] + size[k] <= BUFFER_LIMIT);
        if fits {
            out.last_mut().expect("a batch").push(i);
            for k in 0..3 {
                used[k] += size[k];
            }
        } else {
            out.push(vec![i]);
            used = size;
        }
    }
    Ok(out)
}

/// Draws the map of `request` from `scene` on `gpu`, in horizontal bands so that no buffer is
/// above 64 MiB, with the regions of each band uploaded in batches. The bytes are those of
/// `map::Canvas` painted with the same regions in the same order.
pub fn draw_map(gpu: &Gpu, request: &MapRequest, scene: &MapScene) -> Result<MapImage, String> {
    let (n, p) = (request.blocks_per_pixel, request.pixels_per_block);
    let texels = MapLevel::new(n, p)?.texels();
    let [ax0, az0, ax1, az1] = request.area;
    if ax1 <= ax0 || az1 <= az0 {
        return Err("the area must have x1 > x0 and z1 > z0".to_string());
    }
    let (bw, bh) = ((ax1 - ax0) as usize, (az1 - az0) as usize);
    let (width, height) = ((bw * p).div_ceil(n), (bh * p).div_ceil(n));
    // A band holds the 16-byte sums of its pixels (n above 1) or their 4-byte colours.
    let max_pixels = (BUFFER_LIMIT / 16) as usize;
    if width > max_pixels || width.div_ceil(8) > 65535 {
        return Err("the image is too wide for the GPU map".to_string());
    }
    let rows = (max_pixels / width).max(1).min(height);
    let device = &gpu.device;
    let side = REGION_BLOCKS as i32;
    if request.shade.is_some() && !scene.has_heights() {
        return Err("a shaded map needs the height grid of every region".to_string());
    }

    let mut upload = Duration::ZERO;
    let mut draw = Duration::ZERO;
    let started = Instant::now();
    let (looks, look_bytes) = look_buffer(gpu, scene, texels)?;
    let tint_bytes: u64 = if scene.tinted {
        scene
            .regions
            .iter()
            .map(|r| (r.cols.len() - REGION_COLUMNS) as u64 * 4)
            .sum()
    } else {
        0
    };
    let biome_buf = biome_buffer(gpu, scene)?;
    let slopes = slope_buffer(gpu, &scene.steps(), request.shade.as_ref());
    let table_buf = table_buffer(gpu);
    let params_buf = buffer(
        device,
        std::mem::size_of::<Params>() as u64,
        wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    );
    let max_band = (width * rows) as u64;
    let sums = buffer(
        device,
        if n > 1 { max_band * 16 } else { 16 },
        wgpu::BufferUsages::STORAGE,
    );
    let out = buffer(
        device,
        max_band * 4,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let readback = buffer(
        device,
        max_band * 4,
        wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
    );
    // Stand-ins for the init and finish passes, which read no regions.
    let no_regions = buffer(
        device,
        1024,
        wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    );
    let no_words = buffer(device, 16, wgpu::BufferUsages::STORAGE);

    let pipelines = Pipelines::new(device);
    let bind = |regions: &wgpu::Buffer,
                cols: &wgpu::Buffer,
                layers: &wgpu::Buffer,
                heights: &wgpu::Buffer| {
        pipelines.bind(
            device,
            [
                &params_buf,
                regions,
                &table_buf,
                cols,
                layers,
                &looks,
                &sums,
                &out,
                heights,
                &slopes,
                &biome_buf,
            ],
        )
    };
    let bare = bind(&no_regions, &no_words, &no_words, &no_words);
    upload += started.elapsed();

    let transparent = request.empty == Empty::Transparent;
    let base = base_params(n, p, request.empty, request.shade.as_ref(), scene.tinted);
    let mut rgb = Vec::with_capacity(width * height * 3);
    let mut alpha = Vec::new();
    if transparent {
        alpha.reserve(width * height);
    }
    let mut kept: Option<Batch> = None;
    let mut row0 = 0usize;
    while row0 < height {
        let band = rows.min(height - row0);
        let started = Instant::now();
        let params = |count: usize| Params {
            area: request.area,
            size: [width as u32, band as u32, row0 as u32, count as u32],
            ..base
        };
        let groups = (width.div_ceil(8) as u32, band.div_ceil(8) as u32);
        let run = |pipeline: &wgpu::ComputePipeline, group: &wgpu::BindGroup| {
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, group, &[]);
                pass.dispatch_workgroups(groups.0, groups.1, 1);
            }
            gpu.queue.submit([encoder.finish()]);
        };
        gpu.queue
            .write_buffer(&params_buf, 0, bytemuck::bytes_of(&params(0)));
        run(&pipelines.init, &bare);
        // The rows of the area's blocks this band covers.
        let (first, last) = if n > 1 {
            (row0 * n, ((row0 + band) * n).min(bh))
        } else {
            (row0 / p, (row0 + band).div_ceil(p))
        };
        let (z_from, z_to) = (az0 + first as i32, az0 + last as i32);
        let wanted: Vec<usize> = scene
            .regions
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                let (x, z) = (r.x * side, r.z * side);
                x < ax1 && x + side > ax0 && z < z_to && z + side > z_from
            })
            .map(|(i, _)| i)
            .collect();
        draw += started.elapsed();
        for members in batches(scene, &wanted)? {
            let started = Instant::now();
            if kept.as_ref().is_none_or(|b| b.members != members) {
                // The previous batch is released first.
                drop(kept.take());
                kept = Some(upload_batch(gpu, scene, &members));
            }
            upload += started.elapsed();
            let started = Instant::now();
            let b = kept.as_ref().expect("a batch");
            let group = bind(&b.regions, &b.cols, &b.layers, &b.heights);
            gpu.queue
                .write_buffer(&params_buf, 0, bytemuck::bytes_of(&params(members.len())));
            run(
                if n > 1 {
                    &pipelines.accumulate
                } else {
                    &pipelines.paint
                },
                &group,
            );
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .map_err(|e| format!("GPU wait failed: {e}"))?;
            draw += started.elapsed();
        }
        let started = Instant::now();
        gpu.queue
            .write_buffer(&params_buf, 0, bytemuck::bytes_of(&params(0)));
        if n > 1 {
            run(&pipelines.finish, &bare);
        }
        let bytes = (width * band * 4) as u64;
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&out, 0, &readback, 0, bytes);
        gpu.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        readback
            .slice(..bytes)
            .map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| format!("GPU wait failed: {e}"))?;
        rx.recv()
            .map_err(|_| "the read-back callback never ran".to_string())?
            .map_err(|e| format!("cannot map the read-back buffer: {e}"))?;
        {
            let view = readback
                .slice(..bytes)
                .get_mapped_range()
                .map_err(|e| e.to_string())?;
            for px in view.as_chunks::<4>().0 {
                rgb.extend_from_slice(&px[..3]);
                if transparent {
                    alpha.push(px[3]);
                }
            }
        }
        readback.unmap();
        draw += started.elapsed();
        row0 += band;
    }
    Ok(MapImage {
        width,
        height,
        rgb,
        alpha,
        look_bytes,
        tint_bytes,
        upload,
        draw,
    })
}
