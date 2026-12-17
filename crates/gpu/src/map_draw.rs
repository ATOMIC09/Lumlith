//! The 2D map on the GPU: the flat map (1 to 16 blocks per pixel) and the textured map (1 to 16
//! pixels per block) with one tint for the whole map, byte for byte what `map::Canvas` draws.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use map::{Empty, Look, REGION_COLUMNS, RegionColumns, from_linear, to_linear};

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
}

/// The regions of a map in paint order, and the looks they use.
#[derive(Default)]
pub struct MapScene {
    regions: Vec<Packed>,
    /// Kept so that the pointers in `index` stay valid.
    looks: Vec<Arc<Look>>,
    index: HashMap<usize, u32>,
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
            layers.push(global[l.palette as usize]);
            layers.push(l.y as u32);
        }
        self.regions.push(Packed {
            x: columns.region.x,
            z: columns.region.z,
            cols,
            layers,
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
    let (mut cols, mut layers) = (0u64, 0u64);
    for &i in wanted {
        let c = scene.regions[i].cols.len() as u64 * 4;
        let l = scene.regions[i].layers.len() as u64 * 4;
        if c > BUFFER_LIMIT || l > BUFFER_LIMIT {
            return Err("a region is larger than the buffer limit".to_string());
        }
        let fits = out
            .last()
            .is_some_and(|b| b.len() < BATCH_REGIONS && cols + c <= BUFFER_LIMIT)
            && layers + l <= BUFFER_LIMIT;
        if fits {
            out.last_mut().expect("a batch").push(i);
            cols += c;
            layers += l;
        } else {
            out.push(vec![i]);
            (cols, layers) = (c, l);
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
    let side = map::REGION_BLOCKS as i32;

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
    let bind = |regions: &wgpu::Buffer, cols: &wgpu::Buffer, layers: &wgpu::Buffer| {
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
            ],
        })
    };
    let bare = bind(&no_regions, &no_words, &no_words);
    upload += started.elapsed();

    let empty_mode = match request.empty {
        Empty::Sky => 0,
        Empty::Black => 1,
        Empty::Grey => 2,
        Empty::Transparent => 3,
    };
    let transparent = request.empty == Empty::Transparent;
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
                let mut table = vec![[0i32; 4]; BATCH_REGIONS];
                let (mut col_at, mut layer_at) = (0usize, 0usize);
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
                });
            }
            upload += started.elapsed();
            let started = Instant::now();
            let b = kept.as_ref().expect("a batch");
            let group = bind(&b.regions, &b.cols, &b.layers);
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
