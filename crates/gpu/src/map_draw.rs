//! The 2D map on the GPU: the flat map (1 to 16 blocks per pixel) and the textured map (1 to 16
//! pixels per block) with one tint for the whole map, byte for byte what `map::Canvas` draws.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use map::{
    Empty, HALO, HeightGrid, Look, REGION_BLOCKS, REGION_COLUMNS, RegionColumns, ShadeOptions,
    from_linear, has_height, height_step, slope_factor, to_linear, water_colour_factor,
};

use crate::Gpu;

/// The map shader.
const MAP_WGSL: &str = include_str!("shaders/map.wgsl");

/// The largest buffer made for one band or one batch of regions.
const BUFFER_LIMIT: u64 = 64 << 20;

/// Regions in one batch (the size of the region table in the shader).
const BATCH_REGIONS: usize = 64;

/// What to draw; the fields mean what they do in `map::FlatRequest`.
#[derive(Debug, Clone, Copy)]
pub struct MapRequest {
    /// The block area `[x0, z0, x1, z1]`, max exclusive.
    pub area: [i32; 4],
    /// Blocks per pixel along each side: 1, 2, 4, 8 or 16.
    pub blocks_per_pixel: usize,
    /// Pixels per block along each side: 1, 2, 4, 8 or 16; above 1 only with one block per pixel.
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
    /// Time to make and fill the GPU buffers.
    pub upload: Duration,
    /// Time to draw and read the image back.
    pub draw: Duration,
}

/// One region as the shader reads it.
struct Packed {
    x: i32,
    z: i32,
    /// Per column: start in the region's layers << 5 | missing << 4 | layer count.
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

    /// The number of distinct looks the regions use.
    pub fn looks(&self) -> usize {
        self.looks.len()
    }

    /// Adds a region; `looks` has the look of each palette entry. Regions must be added in the
    /// order the CPU paints them.
    pub fn add_region(
        &mut self,
        columns: &RegionColumns,
        looks: &[Arc<Look>],
    ) -> Result<(), String> {
        self.add(columns, looks, None)
    }

    /// Like [`MapScene::add_region`], with the heights of the region and its [`HALO`] columns
    /// around it, for shading.
    pub fn add_shaded_region(
        &mut self,
        columns: &RegionColumns,
        looks: &[Arc<Look>],
        grid: &HeightGrid,
    ) -> Result<(), String> {
        self.add(columns, looks, Some(grid))
    }

    /// Notes the slope steps of the columns of the region `grid` is around.
    fn collect_steps(&mut self, grid: &HeightGrid) {
        let v = grid.values();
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
                    self.steps.insert((dx.to_bits(), dz.to_bits()));
                }
            }
        }
        self.too_many_steps = self.steps.len() > MAX_STEPS;
    }

    /// The slope table of the shader for `sun`: the number of slots (a power of two; 0 when there
    /// are too many pairs for a table), then per slot the bits of the west step, the north step
    /// and `map::slope_factor` of them. An empty slot has `u32::MAX` for the west step.
    fn slope_table(&self, sun: [f64; 3]) -> Vec<u32> {
        if self.too_many_steps || self.steps.is_empty() {
            return vec![0];
        }
        let slots = (self.steps.len() * 2).next_power_of_two();
        let mut words = vec![u32::MAX; 1 + slots * 3];
        words[0] = slots as u32;
        for &(a, b) in &self.steps {
            let mut at = slope_slot(a, b, slots);
            while words[1 + at * 3] != u32::MAX {
                at = (at + 1) & (slots - 1);
            }
            let f = slope_factor(sun, f32::from_bits(a), f32::from_bits(b));
            words[1 + at * 3..4 + at * 3].copy_from_slice(&[a, b, f.to_bits()]);
        }
        words
    }

    fn add(
        &mut self,
        columns: &RegionColumns,
        looks: &[Arc<Look>],
        grid: Option<&HeightGrid>,
    ) -> Result<(), String> {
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

/// Shader parameters; matches `Params` in `map.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    area: [i32; 4],
    size: [u32; 4],
    mode: [u32; 4],
    /// Always 0; see `product` in the shader.
    zero: [u32; 4],
    /// The sun as f32, and 1 / p.
    sun: [f32; 4],
    /// The shadow ray (`map::shadow_ray`): ux, uz, rise, 1 when there is a shadow to test.
    ray: [f32; 4],
    /// Shading on, water depth on, the shadow's share of light (f32 bits).
    shade: [u32; 4],
    /// `map::water_colour_factor` of depth 1 to 8.
    water: [f32; 8],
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

/// The uploaded columns and layers of some regions.
struct Batch {
    /// The scene regions, by index.
    members: Vec<usize>,
    regions: wgpu::Buffer,
    cols: wgpu::Buffer,
    layers: wgpu::Buffer,
    heights: wgpu::Buffer,
}

/// A buffer of `size` bytes (at least 16).
fn buffer(device: &wgpu::Device, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("map"),
        size: size.max(16),
        usage,
        mapped_at_creation: false,
    })
}

/// Groups `wanted` scene regions, in order, so that no batch has more than 64 regions or a buffer
/// above the limit.
fn batches(scene: &MapScene, wanted: &[usize]) -> Result<Vec<Vec<usize>>, String> {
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
    if ![1, 2, 4, 8, 16].contains(&n) || ![1, 2, 4, 8, 16].contains(&p) || (n > 1 && p > 1) {
        return Err(
            "blocks per pixel and pixels per block must be 1, 2, 4, 8 or 16, and not both above 1"
                .to_string(),
        );
    }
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
    if request.shade.is_some() && scene.regions.iter().any(|r| r.grid.is_empty()) {
        return Err("a shaded map needs the height grid of every region".to_string());
    }

    let mut upload = Duration::ZERO;
    let mut draw = Duration::ZERO;
    let started = Instant::now();
    // The looks: the level of `p` texels a side, which is the 1 x 1 level for the flat map.
    let mut look_words: Vec<f32> = Vec::with_capacity(scene.looks.len() * p * p * 4);
    for look in &scene.looks {
        let level = look
            .level(p)
            .ok_or_else(|| format!("a look has no {p} x {p} level"))?;
        for (c, l) in level.acc.iter().zip(&level.left) {
            look_words.extend_from_slice(&[c[0], c[1], c[2], *l]);
        }
    }
    if look_words.len() as u64 * 4 > BUFFER_LIMIT {
        return Err("the looks of the map are larger than the buffer limit".to_string());
    }
    let looks = buffer(
        device,
        look_words.len() as u64 * 4,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
    );
    if !look_words.is_empty() {
        gpu.queue
            .write_buffer(&looks, 0, bytemuck::cast_slice(&look_words));
    }
    let slope_words = match &request.shade {
        Some(s) => scene.slope_table(s.sun),
        None => vec![0],
    };
    let slopes = buffer(
        device,
        slope_words.len() as u64 * 4,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
    );
    gpu.queue
        .write_buffer(&slopes, 0, bytemuck::cast_slice(&slope_words));
    let table_buf = buffer(
        device,
        2048,
        wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    );
    gpu.queue
        .write_buffer(&table_buf, 0, bytemuck::cast_slice(&tables()));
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
    let (init, paint, accumulate, finish) = (
        pipeline("init"),
        pipeline("paint"),
        pipeline("accumulate"),
        pipeline("finish"),
    );
    let bind = |regions: &wgpu::Buffer,
                cols: &wgpu::Buffer,
                layers: &wgpu::Buffer,
                heights: &wgpu::Buffer| {
        fn res(binding: u32, b: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry {
                binding,
                resource: b.as_entire_binding(),
            }
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("map"),
            layout: &layout,
            entries: &[
                res(0, &params_buf),
                res(1, regions),
                res(2, &table_buf),
                res(3, cols),
                res(4, layers),
                res(5, &looks),
                res(6, &sums),
                res(7, &out),
                res(8, heights),
                res(9, &slopes),
            ],
        })
    };
    let bare = bind(&no_regions, &no_words, &no_words, &no_words);
    upload += started.elapsed();

    let empty_mode = match request.empty {
        Empty::Sky => 0,
        Empty::Black => 1,
        Empty::Grey => 2,
        Empty::Transparent => 3,
    };
    let transparent = request.empty == Empty::Transparent;
    // What the shader needs of the sun, from the CPU's own f64 arithmetic.
    let (sun, ray, shade) = match &request.shade {
        Some(s) => {
            let r = map::shadow_ray(s.sun);
            (
                [s.sun[0] as f32, s.sun[1] as f32, s.sun[2] as f32],
                [r.ux, r.uz, r.rise, f32::from(u8::from(r.active))],
                [1, u32::from(s.water_depth), map::SHADOW.to_bits(), 0],
            )
        }
        None => ([0.0; 3], [0.0; 4], [0; 4]),
    };
    let mut water = [0f32; 8];
    for (d, w) in water.iter_mut().enumerate() {
        *w = water_colour_factor(d as u32 + 1);
    }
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
            mode: [
                n as u32,
                p as u32,
                empty_mode,
                request.empty.colour()[0].into(),
            ],
            zero: [0; 4],
            sun: [sun[0], sun[1], sun[2], 1.0 / p as f32],
            ray,
            shade,
            water,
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
        run(&init, &bare);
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
                let cols_len: usize = members.len() * REGION_COLUMNS;
                let layers_len: usize =
                    members.iter().map(|&i| scene.regions[i].layers.len()).sum();
                let regions_buf = buffer(
                    device,
                    1024,
                    wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                );
                let cols = buffer(
                    device,
                    cols_len as u64 * 4,
                    wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                );
                let layers = buffer(
                    device,
                    layers_len as u64 * 4,
                    wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                );
                let heights_len: usize = members.iter().map(|&i| scene.regions[i].grid.len()).sum();
                let heights = buffer(
                    device,
                    heights_len as u64 * 4,
                    wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                );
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
                    .write_buffer(&regions_buf, 0, bytemuck::cast_slice(&table));
                kept = Some(Batch {
                    members: members.clone(),
                    regions: regions_buf,
                    cols,
                    layers,
                    heights,
                });
            }
            upload += started.elapsed();
            let started = Instant::now();
            let b = kept.as_ref().expect("a batch");
            let group = bind(&b.regions, &b.cols, &b.layers, &b.heights);
            gpu.queue
                .write_buffer(&params_buf, 0, bytemuck::bytes_of(&params(members.len())));
            run(if n > 1 { &accumulate } else { &paint }, &group);
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .map_err(|e| format!("GPU wait failed: {e}"))?;
            draw += started.elapsed();
        }
        let started = Instant::now();
        gpu.queue
            .write_buffer(&params_buf, 0, bytemuck::bytes_of(&params(0)));
        if n > 1 {
            run(&finish, &bare);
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
        upload,
        draw,
    })
}
