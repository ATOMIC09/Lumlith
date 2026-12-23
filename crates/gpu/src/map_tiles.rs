//! The 2D map as tiles that stay on the GPU: a region is uploaded once and painted into the tile
//! textures of its place, with the passes of `draw_map`. Above one block per pixel the region is
//! drawn at one block per pixel first and then averaged (`reduce` in the shader).

use std::sync::Mutex;
use std::time::Instant;

use map::{Empty, MapLevel, ShadeOptions, TILE_PIXELS, TileKey};

use crate::Gpu;
use crate::map_draw::{
    Batch, MapScene, Params, Pipelines, base_params, batches, biome_buffer, buffer, look_buffer,
    slope_buffer, table_buffer, upload_batch,
};

/// The narrowest area drawn: a copy to a texture needs rows of a multiple of 256 bytes.
const MIN_DRAWN_WIDTH: usize = 64;

/// The bytes of a tile's row and of the whole tile.
const TILE_ROW: usize = TILE_PIXELS * 4;
const TILE_BYTES: u64 = (TILE_ROW * TILE_PIXELS) as u64;

/// One region on the GPU, for the painter that uploaded it.
pub struct MapRegion {
    position: (i32, i32),
    texels: usize,
    tinted: bool,
    batch: Batch,
    looks: wgpu::Buffer,
    slopes: wgpu::Buffer,
    biomes: wgpu::Buffer,
    /// The slope step pairs of the region, from which the table of another sun is made.
    steps: Vec<(u32, u32)>,
    /// The sun `slopes` was made for.
    sun: Option<[f64; 3]>,
    /// The region came with its height grid.
    heights: bool,
}

impl MapRegion {
    /// The region's position (x, z) in regions.
    pub fn position(&self) -> (i32, i32) {
        self.position
    }

    /// The bytes of the region's buffers on the GPU.
    pub fn bytes(&self) -> u64 {
        [
            &self.batch.regions,
            &self.batch.cols,
            &self.batch.layers,
            &self.batch.heights,
            &self.looks,
            &self.slopes,
            &self.biomes,
        ]
        .iter()
        .map(|b| b.size())
        .sum()
    }
}

/// The texture of one tile.
pub struct MapTile {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

impl MapTile {
    /// The `Rgba8Unorm` texture, [`TILE_PIXELS`] a side.
    pub fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }

    /// A view of the whole texture.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }
}

/// Paints regions into tiles with one shading and one empty colour.
pub struct MapPainter {
    gpu: Gpu,
    shade: Option<ShadeOptions>,
    empty: Empty,
    pipelines: Pipelines,
    params: wgpu::Buffer,
    /// The parameters of the drawing at one block per pixel that comes before an average.
    block_params: wgpu::Buffer,
    tables: wgpu::Buffer,
    sums: wgpu::Buffer,
    out: wgpu::Buffer,
    /// Held while painting: all paints share the parameters and work buffers.
    busy: Mutex<()>,
}

impl MapPainter {
    /// A painter on `gpu`; `shade` and `empty` mean what they do in `MapRequest`.
    pub fn new(gpu: &Gpu, shade: Option<ShadeOptions>, empty: Empty) -> MapPainter {
        let device = &gpu.device;
        let uniform = || {
            buffer(
                device,
                std::mem::size_of::<Params>() as u64,
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            )
        };
        // Sums are used above one block per pixel only, where a region is half a tile at most.
        let sums_pixels = (TILE_PIXELS / 2) * (TILE_PIXELS / 2);
        MapPainter {
            shade,
            empty,
            pipelines: Pipelines::new(device),
            params: uniform(),
            block_params: uniform(),
            tables: table_buffer(gpu),
            sums: buffer(device, sums_pixels as u64 * 16, wgpu::BufferUsages::STORAGE),
            out: buffer(
                device,
                TILE_BYTES,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            ),
            busy: Mutex::new(()),
            gpu: Gpu {
                adapter: gpu.adapter.clone(),
                device: device.clone(),
                queue: gpu.queue.clone(),
            },
        }
    }

    /// Uploads a scene of exactly one region, with the looks at the texel size of `level`; it
    /// serves every level of that texel size.
    pub fn upload(&self, scene: &MapScene, level: MapLevel) -> Result<MapRegion, String> {
        if scene.regions() != 1 {
            return Err(format!(
                "a map region is uploaded from a scene of one region, not {}",
                scene.regions()
            ));
        }
        if self.shade.is_some() && !scene.has_heights() {
            return Err("a shaded map needs the height grid of every region".to_string());
        }
        // Checks the region against the buffer limit.
        batches(scene, &[0])?;
        let texels = level.texels();
        let (looks, _) = look_buffer(&self.gpu, scene, texels)?;
        let biomes = biome_buffer(&self.gpu, scene)?;
        let steps = scene.steps();
        Ok(MapRegion {
            position: scene.position(0),
            texels,
            tinted: scene.tinted(),
            batch: upload_batch(&self.gpu, scene, &[0]),
            looks,
            slopes: slope_buffer(&self.gpu, &steps, self.shade.as_ref()),
            biomes,
            steps,
            sun: self.shade.map(|s| s.sun),
            heights: scene.has_heights(),
        })
    }

    /// Changes the shading of the paints to come. Regions uploaded before need
    /// [`MapPainter::relight`].
    pub fn set_shade(&mut self, shade: Option<ShadeOptions>) {
        self.shade = shade;
    }

    /// Makes an uploaded region fit the painter's sun, without uploading it again; false when it
    /// cannot be shaded for want of its height grid.
    pub fn relight(&self, region: &mut MapRegion) -> bool {
        let Some(shade) = self.shade else {
            return true;
        };
        if !region.heights {
            return false;
        }
        if region.sun != Some(shade.sun) {
            region.slopes = slope_buffer(&self.gpu, &region.steps, Some(&shade));
            region.sun = Some(shade.sun);
        }
        true
    }

    /// A new tile, transparent everywhere.
    pub fn new_tile(&self) -> MapTile {
        // wgpu clears a new texture to zero.
        let texture = self.gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("map tile"),
            size: extent(TILE_PIXELS, TILE_PIXELS),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        MapTile { texture, view }
    }

    /// Draws the region's part of the tile `key` into `tile`, leaving its other pixels, and waits
    /// for it; returns the seconds taken.
    pub fn paint(&self, region: &MapRegion, key: TileKey, tile: &MapTile) -> Result<f64, String> {
        let _busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        let started = Instant::now();
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.encode(
            &mut encoder,
            (region, key, tile),
            (&self.params, &self.block_params),
            None,
        )?;
        self.run(encoder)?;
        Ok(started.elapsed().as_secs_f64())
    }

    /// Like [`MapPainter::paint`] for several draws, in order, waiting once for all of them;
    /// returns the seconds taken.
    pub fn paint_all(&self, draws: &[(&MapRegion, TileKey, &MapTile)]) -> Result<f64, String> {
        let _busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        let started = Instant::now();
        let device = &self.gpu.device;
        let uniform = || {
            buffer(
                device,
                std::mem::size_of::<Params>() as u64,
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            )
        };
        let mut encoder = device.create_command_encoder(&Default::default());
        for &draw in draws {
            // Each draw has its own parameters: all are written before any of them runs.
            self.encode(&mut encoder, draw, (&uniform(), &uniform()), None)?;
        }
        self.run(encoder)?;
        Ok(started.elapsed().as_secs_f64())
    }

    /// Like [`MapPainter::paint_all`] at one block per pixel, but of each draw only the listed
    /// parts of the tile, as `[x, y, width, height]` in pixels, are written.
    pub fn paint_parts(
        &self,
        draws: &[(&MapRegion, TileKey, &MapTile, &[[usize; 4]])],
    ) -> Result<f64, String> {
        let _busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        let started = Instant::now();
        let device = &self.gpu.device;
        let uniform = || {
            buffer(
                device,
                std::mem::size_of::<Params>() as u64,
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            )
        };
        let mut encoder = device.create_command_encoder(&Default::default());
        for &(region, key, tile, parts) in draws {
            if key.level != MapLevel::ONE {
                return Err("parts are painted at one block per pixel only".to_string());
            }
            self.encode(
                &mut encoder,
                (region, key, tile),
                (&uniform(), &uniform()),
                Some(parts),
            )?;
        }
        self.run(encoder)?;
        Ok(started.elapsed().as_secs_f64())
    }

    /// Submits the commands and waits for them.
    fn run(&self, encoder: wgpu::CommandEncoder) -> Result<(), String> {
        let submission = self.gpu.queue.submit([encoder.finish()]);
        self.gpu
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: None,
            })
            .map_err(|e| format!("GPU wait failed: {e}"))?;
        Ok(())
    }

    /// Adds the commands of one draw, with its parameters written to the two buffers.
    fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        (region, key, tile): (&MapRegion, TileKey, &MapTile),
        (params_buffer, block_buffer): (&wgpu::Buffer, &wgpu::Buffer),
        parts: Option<&[[usize; 4]]>,
    ) -> Result<(), String> {
        let (n, p) = (key.level.blocks_per_pixel(), key.level.pixels_per_block());
        if key.level.texels() != region.texels {
            return Err(format!(
                "the region was uploaded for {} texels per block, not {}",
                region.texels,
                key.level.texels()
            ));
        }
        let (rx, rz) = region.position;
        if !key.regions().iter().any(|r| (r.x, r.z) == (rx, rz)) {
            return Err(format!("region ({rx}, {rz}) is not in the tile"));
        }
        // The area drawn, its size in pixels, the size copied and where it goes in the tile.
        let (area, drawn, copied, at) = if p > 1 {
            // The tile lies inside the region.
            let whole = (TILE_PIXELS, TILE_PIXELS);
            (key.area(), whole, whole, (0, 0))
        } else {
            let side = map::REGION_BLOCKS as i32;
            let (x0, z0) = (rx * side, rz * side);
            let part = map::REGION_BLOCKS / n;
            let width = part.max(MIN_DRAWN_WIDTH);
            let [tx, tz, ..] = key.area();
            (
                [x0, z0, x0 + (width * n) as i32, z0 + side],
                (width, part),
                (part, part),
                ((x0 - tx) as usize / n, (z0 - tz) as usize / n),
            )
        };

        let device = &self.gpu.device;
        let params = Params {
            area,
            size: [drawn.0 as u32, drawn.1 as u32, 0, 1],
            ..base_params(n, p, self.empty, self.shade.as_ref(), region.tinted)
        };
        self.gpu
            .queue
            .write_buffer(params_buffer, 0, bytemuck::bytes_of(&params));
        let bind = |params: &wgpu::Buffer| {
            self.pipelines.bind(
                device,
                [
                    params,
                    &region.batch.regions,
                    &self.tables,
                    &region.batch.cols,
                    &region.batch.layers,
                    &region.looks,
                    &self.sums,
                    &self.out,
                    &region.batch.heights,
                    &region.slopes,
                    &region.biomes,
                ],
            )
        };
        let group = bind(params_buffer);
        // Above one block per pixel: the region's columns at one block per pixel, into `out`.
        let blocks = (n > 1).then(|| {
            let side = map::REGION_BLOCKS;
            let params = Params {
                area: [area[0], area[1], area[0] + side as i32, area[3]],
                size: [side as u32, side as u32, 0, 1],
                ..base_params(1, 1, self.empty, self.shade.as_ref(), region.tinted)
            };
            self.gpu
                .queue
                .write_buffer(block_buffer, 0, bytemuck::bytes_of(&params));
            (bind(block_buffer), side.div_ceil(8) as u32)
        });
        let groups = (drawn.0.div_ceil(8) as u32, drawn.1.div_ceil(8) as u32);
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            let pl = &self.pipelines;
            // `paint` and `reduce` write every pixel, so only the drawing at n = 1 needs `init`.
            let passes: &[&wgpu::ComputePipeline] = if let Some((blocks, side)) = &blocks {
                pass.set_bind_group(0, blocks, &[]);
                pass.set_pipeline(&pl.paint);
                pass.dispatch_workgroups(*side, *side, 1);
                &[&pl.reduce, &pl.finish]
            } else {
                &[&pl.init, &pl.paint]
            };
            pass.set_bind_group(0, &group, &[]);
            for pipeline in passes {
                pass.set_pipeline(pipeline);
                pass.dispatch_workgroups(groups.0, groups.1, 1);
            }
        }
        // All that was drawn, or the parts asked for (of an image as large as the tile).
        let whole = [[at.0, at.1, copied.0, copied.1]];
        for &[x, y, width, height] in parts.unwrap_or(&whole) {
            let from = parts.map_or(0, |_| (y * TILE_PIXELS + x) * 4);
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: &self.out,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: from as u64,
                        ..rows(drawn.0 * 4)
                    },
                },
                wgpu::TexelCopyTextureInfo {
                    texture: &tile.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: x as u32,
                        y: y as u32,
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                extent(width, height),
            );
        }
        Ok(())
    }

    /// The RGBA bytes of a tile, row by row, for checks.
    pub fn read_tile(&self, tile: &MapTile) -> Result<Vec<u8>, String> {
        let device = &self.gpu.device;
        let readback = buffer(
            device,
            TILE_BYTES,
            wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        );
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            tile.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: rows(TILE_ROW),
            },
            extent(TILE_PIXELS, TILE_PIXELS),
        );
        self.gpu.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| format!("GPU wait failed: {e}"))?;
        rx.recv()
            .map_err(|_| "the read-back callback never ran".to_string())?
            .map_err(|e| format!("cannot map the read-back buffer: {e}"))?;
        let view = readback
            .slice(..)
            .get_mapped_range()
            .map_err(|e| e.to_string())?;
        Ok(view.to_vec())
    }
}

/// The size of a 2D copy.
fn extent(width: usize, height: usize) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: width as u32,
        height: height as u32,
        depth_or_array_layers: 1,
    }
}

/// The layout of an image in a buffer with rows of `bytes_per_row` bytes.
fn rows(bytes_per_row: usize) -> wgpu::TexelCopyBufferLayout {
    wgpu::TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(bytes_per_row as u32),
        rows_per_image: None,
    }
}
