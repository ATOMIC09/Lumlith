//! The albedo image on the GPU: one ray per pixel centre, first hit only.
//!
//! The tracer's tables are uploaded as the words and pool pages of [`trace::Packed`]; the atlas
//! is an `Rgba8Unorm` texture read with `textureLoad`. The shader is a port of the CPU tracer
//! (`shaders/albedo.wgsl`).

use crate::path::{PATH_WGSL, SkyAt};
use std::time::Instant;

use wgpu::util::DeviceExt;

use crate::Gpu;
use crate::camera::CameraParams;
use crate::scene::{Traceable, private, shader_source};

/// The albedo shader of one box.
const ALBEDO_WGSL: &str = shader_source!("box_scene.wgsl", "albedo.wgsl");
/// The quick light shader of one box.
const QUICK_WGSL: &str = shader_source!("box_scene.wgsl", "light.wgsl", "ray.wgsl", "quick.wgsl");
/// The guides shader of one box, for the noise filter.
const GUIDES_WGSL: &str = shader_source!(
    "box_scene.wgsl",
    "light.wgsl",
    "even.wgsl",
    "vibrant.wgsl",
    "path.wgsl",
    "guides.wgsl"
);

/// The tables of a tracer on the GPU, and the pipeline that draws them.
pub struct GpuScene {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) pipeline: wgpu::ComputePipeline,
    /// The pipelines of [`crate::ViewImage`], built on first use.
    pub(crate) view_pipelines: std::sync::OnceLock<crate::view_image::ViewPipelines>,
    /// The path pipelines, built on first use (see `GpuScene::prepare_path`).
    pub(crate) path_pipelines: PathPipelines,
    /// The scene has surfaces that colour the light that gets through them.
    pub(crate) stains: bool,
    quick_pipeline: std::sync::OnceLock<wgpu::ComputePipeline>,
    /// The noise filter's pipelines, built on first use.
    pub(crate) clean_pipelines: std::sync::OnceLock<crate::clean::CleanPipelines>,
    pub(crate) words: wgpu::Buffer,
    pub(crate) pages: [wgpu::Buffer; 4],
    /// Where the sky's pictures begin in `words`, and the box's place in the world.
    pub(crate) sky_at: SkyAt,
    /// The page size of the pool, which every pipeline of the walk is built for.
    pub(crate) page_shift: u32,
    pub(crate) atlas: wgpu::TextureView,
    box_min: [i32; 3],
    /// Emitter cells in the scene.
    pub(crate) emitters: usize,
    /// Aimed emitter rays on (the default); see [`GpuScene::set_aimed_rays`].
    pub(crate) aimed: bool,
    /// Milliseconds spent building the shader and pipeline.
    pub pipeline_ms: f64,
}

/// An image drawn on the GPU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbedoImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 3` RGB bytes, rows from the top.
    pub rgb: Vec<u8>,
    /// Per pixel: the first hit was partial, or the walk skipped a same-medium face.
    pub see_through: Vec<bool>,
}

/// Builds the compute pipeline of `source` (entry point `main`) for pool pages of `2^page_shift`
/// bricks; an error with the compiler's messages when the shader is not valid.
pub(crate) fn build_pipeline(
    device: &wgpu::Device,
    label: &str,
    source: &str,
    page_shift: u32,
) -> Result<wgpu::ComputePipeline, String> {
    build_pipeline_with(device, label, source, page_shift, Some(production_checks()))
}

/// The run-time checks of the tracing shaders: all but the counter that bounds every loop.
pub(crate) fn production_checks() -> wgpu::ShaderRuntimeChecks {
    let mut checks = wgpu::ShaderRuntimeChecks::checked();
    checks.force_loop_bounding = false;
    checks
}

/// Whether a part of `parts` (the words of a parts table) blends and holds no liquid; records of
/// shape 3 stand for groups of parts.
pub(crate) fn stains(parts: &[u32]) -> bool {
    parts
        .as_chunks::<{ trace::PART_WORDS }>()
        .0
        .iter()
        .any(|p| p[0] != 3 && p[1] == 2 && p[2] == 0)
}

/// The path pipelines of a scene, one for each mix of stained surfaces, sunbeams and the look
/// Vibrant, built on first use: the code of what a render has not is left out, which makes it faster.
#[derive(Default)]
pub(crate) struct PathPipelines([std::sync::OnceLock<wgpu::ComputePipeline>; 8]);

impl PathPipelines {
    /// The pipeline of `source` with or without (`stains`, `beams`, `vibrant`).
    pub(crate) fn get(
        &self,
        device: &wgpu::Device,
        label: &str,
        source: &str,
        page_shift: u32,
        (stains, beams, vibrant): (bool, bool, bool),
    ) -> Result<&wgpu::ComputePipeline, String> {
        let slot = &self.0[usize::from(vibrant) * 4 + usize::from(stains) * 2 + usize::from(beams)];
        if let Some(pipeline) = slot.get() {
            return Ok(pipeline);
        }
        let mut flags = vec![
            ("STAINS", f64::from(u8::from(stains))),
            ("BEAMS", f64::from(u8::from(beams))),
        ];
        if vibrant {
            flags.extend([
                ("VIBRANT", 1.0),
                ("VIB_CONTRAST", f64::from(trace::VIBRANT_CONTRAST)),
                ("VIB_SATURATION", f64::from(trace::VIBRANT_SATURATION)),
            ]);
        }
        let checks = Some(production_checks());
        let pipeline = compile(device, label, source, "main", page_shift, &flags, checks)?;
        Ok(slot.get_or_init(|| pipeline))
    }
}

/// Like [`build_pipeline`] with the entry point `entry`.
pub(crate) fn build_entry_pipeline(
    device: &wgpu::Device,
    label: &str,
    source: &str,
    entry: &str,
    page_shift: u32,
) -> Result<wgpu::ComputePipeline, String> {
    let checks = Some(production_checks());
    compile(device, label, source, entry, page_shift, &[], checks)
}

/// Like [`build_pipeline`] with `checks` as the shader's run-time checks; `None` for all of them
/// (bench only).
pub(crate) fn build_pipeline_with(
    device: &wgpu::Device,
    label: &str,
    source: &str,
    page_shift: u32,
    checks: Option<wgpu::ShaderRuntimeChecks>,
) -> Result<wgpu::ComputePipeline, String> {
    compile(device, label, source, "main", page_shift, &[], checks)
}

fn compile(
    device: &wgpu::Device,
    label: &str,
    source: &str,
    entry: &str,
    page_shift: u32,
    flags: &[(&str, f64)],
    checks: Option<wgpu::ShaderRuntimeChecks>,
) -> Result<wgpu::ComputePipeline, String> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let descriptor = wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    };
    let module = match checks {
        None => device.create_shader_module(descriptor),
        // SAFETY: the index checks stay on, and every loop of the shaders ends, as noted beside
        // each loop; the test `every_loop_says_why_it_ends` checks that the notes are there. Only
        // the bench case `no_index_checks` also turns the index checks off, to time them.
        Some(checks) => unsafe { device.create_shader_module_trusted(descriptor, checks) },
    };
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(label),
        layout: None,
        module: &module,
        entry_point: Some(entry),
        compilation_options: wgpu::PipelineCompilationOptions {
            constants: &[&[("PAGE_SHIFT", f64::from(page_shift))], flags].concat(),
            ..Default::default()
        },
        cache: None,
    });
    let info = pollster::block_on(module.get_compilation_info());
    let errors: Vec<String> = info
        .messages
        .iter()
        .filter(|m| m.message_type == wgpu::CompilationMessageType::Error)
        .map(|m| m.message.clone())
        .collect();
    if let Some(e) = pollster::block_on(scope.pop()) {
        return Err(format!(
            "the {label} shader is not valid: {e} {}",
            errors.join("; ")
        ));
    }
    if !errors.is_empty() {
        return Err(format!(
            "the {label} shader is not valid: {}",
            errors.join("; ")
        ));
    }
    Ok(pipeline)
}

pub(crate) fn limit_error(what: &str, bytes: u64, limit: u64) -> Result<(), String> {
    if bytes > limit {
        return Err(format!(
            "{what} is {} MiB, more than the device limit of {} MiB",
            bytes >> 20,
            limit >> 20
        ));
    }
    Ok(())
}

impl GpuScene {
    /// Uploads the words, the pool pages and the atlas, and builds the pipeline. Waits until the
    /// uploads are done. An error when a table passes a device limit.
    pub fn new(gpu: &Gpu, packed: &trace::Packed) -> Result<GpuScene, String> {
        let device = gpu.device.clone();
        let queue = gpu.queue.clone();
        let limits = device.limits();
        let max_buffer = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);
        if packed.pool_pages.len() > trace::MAX_PAGES {
            return Err("the brick pool needs more than 4 pages".to_string());
        }
        // The sky's pictures follow the tables in the same buffer, which is bound already.
        let words_len = packed.words.len() + packed.sky_pictures.len();
        let words_bytes = words_len as u64 * 4;
        let sky_at = if packed.sky_pictures.is_empty() {
            0
        } else {
            u32::try_from(packed.words.len()).map_err(|_| "the tables are too long")?
        };
        let page_bytes = packed.pool_pages.iter().map(|p| p.len() as u64 * 4);
        let page_bytes = page_bytes.max().unwrap_or(0);
        let pool_bytes: u64 = packed.pool_pages.iter().map(|p| p.len() as u64 * 4).sum();
        let numbers = format!(
            "pool {} MiB in pages of up to {} MiB, tables {} MiB, the card takes {} MiB a buffer",
            pool_bytes >> 20,
            page_bytes >> 20,
            words_bytes >> 20,
            max_buffer >> 20
        );
        if words_bytes.max(page_bytes) > max_buffer {
            return Err(trace::too_large(&numbers));
        }
        let (aw, ah, bytes) = &packed.atlas;
        let max_dim = limits.max_texture_dimension_2d;
        if *aw > max_dim || *ah > max_dim {
            return Err(format!(
                "the atlas is {aw} x {ah}, more than the device limit of {max_dim}"
            ));
        }
        if bytes.len() != *aw as usize * *ah as usize * 4 {
            return Err("the atlas bytes do not match its size".to_string());
        }
        let words_at = packed.section(0)?;
        let box_min = [0, 1, 2].map(|k| words_at[6 + k] as i32);

        // The card may run out of memory: that is caught here instead of ending the program. A
        // failed buffer cannot be mapped, which is why `create_buffer_init` is not used.
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let storage = |label: &str, parts: &[&[u32]]| -> Result<wgpu::Buffer, String> {
            let len: usize = parts.iter().map(|p| p.len()).sum();
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: len as u64 * 4,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: true,
            });
            let mut view = buffer
                .get_mapped_range_mut(..)
                .map_err(|e| format!("cannot fill the {label} buffer: {e}"))?;
            let mut at = 0;
            for part in parts {
                let end = at + part.len() * 4;
                view.slice(at..end)
                    .copy_from_slice(bytemuck::cast_slice(part));
                at = end;
            }
            drop(view);
            buffer.unmap();
            Ok(buffer)
        };
        // A small buffer stands in for each page the pool does not have.
        let page = |i: usize| match packed.pool_pages.get(i) {
            Some(p) if !p.is_empty() => storage("pool page", &[p]),
            _ => storage("no pool page", &[&[0; 4]]),
        };
        let buffers = (|| {
            Ok::<_, String>((
                storage("words", &[&packed.words, &packed.sky_pictures])?,
                [page(0)?, page(1)?, page(2)?, page(3)?],
            ))
        })();

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("atlas"),
            size: wgpu::Extent3d {
                width: *aw,
                height: *ah,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(aw * 4),
                rows_per_image: Some(*ah),
            },
            wgpu::Extent3d {
                width: *aw,
                height: *ah,
                depth_or_array_layers: 1,
            },
        );
        let atlas = texture.create_view(&wgpu::TextureViewDescriptor::default());
        queue.submit([]);
        let waited = crate::wait::wait(&device, &queue);
        if pollster::block_on(memory.pop()).is_some() {
            return Err(trace::too_large(&format!("out of memory; {numbers}")));
        }
        let (words, pages) = buffers?;
        waited?;

        let started = Instant::now();
        let page_shift = packed.page_shift;
        let pipeline = build_pipeline(&device, "albedo", ALBEDO_WGSL, page_shift)?;
        let pipeline_ms = started.elapsed().as_secs_f64() * 1000.0;
        Ok(GpuScene {
            device,
            queue,
            pipeline,
            view_pipelines: std::sync::OnceLock::new(),
            path_pipelines: PathPipelines::default(),
            stains: stains(packed.section(3)?),
            quick_pipeline: std::sync::OnceLock::new(),
            clean_pipelines: std::sync::OnceLock::new(),
            words,
            pages,
            sky_at: SkyAt {
                word: sky_at,
                box_min,
            },
            page_shift,
            atlas,
            box_min,
            emitters: packed.emitters,
            aimed: true,
            pipeline_ms,
        })
    }

    /// Turns the aimed emitter rays of the path render on or off (on by default), as
    /// `Tracer::set_aimed_rays` does on the CPU. Off, a bounce ray that meets an emitter receives
    /// its light with weight 1.
    pub fn set_aimed_rays(&mut self, on: bool) {
        self.aimed = on;
    }

    /// True when aimed rays are on and the scene has emitters (`Tracer::aims`).
    pub(crate) fn aims(&self) -> bool {
        self.aimed && self.emitters > 0
    }

    /// The minimum of the scene box in blocks, for [`CameraParams::new`].
    pub fn box_min(&self) -> [i32; 3] {
        self.box_min
    }
}

/// Draws the first surface each pixel-centre ray meets, one dispatch with one invocation per
/// pixel; the colour is the first hit's even when it is see-through (see [`AlbedoImage`]), and
/// [`trace::SKY`] where nothing is hit.
pub fn render_albedo(scene: &impl Traceable, camera: &CameraParams) -> Result<AlbedoImage, String> {
    let bound = scene.bound();
    let device = bound.device;
    let size = image_bytes(device, camera)?;
    let [width, height] = camera.size;
    let pixels = pixel_buffer(device, size);
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = draw(&bound, camera, &pixels);
    encoder.copy_buffer_to_buffer(&pixels, 0, &readback, 0, size);
    bound.queue.submit([encoder.finish()]);

    let (tx, rx) = std::sync::mpsc::channel();
    readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    crate::wait::wait_mapped(device, &rx)?;
    let view = readback
        .slice(..)
        .get_mapped_range()
        .map_err(|e| e.to_string())?;
    let n = width as usize * height as usize;
    let mut rgb = Vec::with_capacity(n * 3);
    let mut see_through = Vec::with_capacity(n);
    for px in view.as_chunks::<4>().0 {
        rgb.extend_from_slice(&px[..3]);
        see_through.push(px[3] & 1 != 0);
    }
    drop(view);
    readback.unmap();
    Ok(AlbedoImage {
        width,
        height,
        rgb,
        see_through,
    })
}

/// The seconds it takes to draw what [`render_albedo`] draws, without reading it back: from the
/// submission to the end of the wait.
pub fn time_albedo(scene: &impl Traceable, camera: &CameraParams) -> Result<f64, String> {
    let bound = scene.bound();
    let pixels = pixel_buffer(bound.device, image_bytes(bound.device, camera)?);
    let encoder = draw(&bound, camera, &pixels);
    let started = Instant::now();
    bound.queue.submit([encoder.finish()]);
    crate::wait::wait(bound.device, bound.queue)?;
    Ok(started.elapsed().as_secs_f64())
}

/// The bytes of the image of `camera`; an error when it has none or too many.
fn image_bytes(device: &wgpu::Device, camera: &CameraParams) -> Result<u64, String> {
    let [width, height] = camera.size;
    if width == 0 || height == 0 {
        return Err("the size must not be zero".to_string());
    }
    let size = u64::from(width) * u64::from(height) * 4;
    let limits = device.limits();
    limit_error(
        "the image buffer",
        size,
        limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size),
    )?;
    Ok(size)
}

fn pixel_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("pixels"),
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    })
}

/// The bind group of the albedo pipeline: the camera, the scene's tables and the pixel words it
/// writes.
pub(crate) fn bind_group(
    bound: &private::Bound<'_>,
    camera: &wgpu::Buffer,
    pixels: &wgpu::Buffer,
) -> wgpu::BindGroup {
    fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry { binding, resource }
    }
    bound.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("albedo"),
        layout: &bound.albedo.get_bind_group_layout(0),
        entries: &[
            entry(0, camera.as_entire_binding()),
            entry(1, bound.words.as_entire_binding()),
            entry(2, bound.pages[0].as_entire_binding()),
            entry(3, bound.pages[1].as_entire_binding()),
            entry(4, bound.pages[2].as_entire_binding()),
            entry(5, bound.pages[3].as_entire_binding()),
            entry(6, wgpu::BindingResource::TextureView(bound.atlas)),
            entry(7, pixels.as_entire_binding()),
        ],
    })
}

/// The commands that draw into `pixels`.
fn draw(
    bound: &private::Bound<'_>,
    camera: &CameraParams,
    pixels: &wgpu::Buffer,
) -> wgpu::CommandEncoder {
    let device = bound.device;
    let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("camera"),
        contents: bytemuck::bytes_of(camera),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let bind_group = bind_group(bound, &params, pixels);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("albedo"),
    });
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("albedo"),
            timestamp_writes: None,
        });
        pass.set_pipeline(bound.albedo);
        pass.set_bind_group(0, &bind_group, &[]);
        let [width, height] = camera.size;
        pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
    }
    encoder
}

impl private::Sealed for GpuScene {
    fn bound(&self) -> private::Bound<'_> {
        private::Bound {
            device: &self.device,
            queue: &self.queue,
            albedo: &self.pipeline,
            words: &self.words,
            pages: &self.pages,
            atlas: &self.atlas,
            aims: self.aims(),
            sky_at: self.sky_at,
            view: &self.view_pipelines,
            clean: &self.clean_pipelines,
            guides: GUIDES_WGSL,
            page_shift: self.page_shift,
        }
    }

    fn path_pipeline(&self, beams: bool, vibrant: bool) -> Result<&wgpu::ComputePipeline, String> {
        let shift = self.page_shift;
        let kind = (self.stains, beams, vibrant);
        self.path_pipelines
            .get(&self.device, "path", PATH_WGSL, shift, kind)
    }

    fn quick_pipeline(&self) -> Result<&wgpu::ComputePipeline, String> {
        if let Some(pipeline) = self.quick_pipeline.get() {
            return Ok(pipeline);
        }
        let pipeline = build_pipeline(&self.device, "quick", QUICK_WGSL, self.page_shift)?;
        Ok(self.quick_pipeline.get_or_init(|| pipeline))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_loop_says_why_it_ends() {
        let files = [
            ("walk.wgsl", include_str!("shaders/walk.wgsl")),
            ("box_scene.wgsl", include_str!("shaders/box_scene.wgsl")),
            (
                "region_scene.wgsl",
                include_str!("shaders/region_scene.wgsl"),
            ),
            ("path.wgsl", include_str!("shaders/path.wgsl")),
            ("vibrant.wgsl", include_str!("shaders/vibrant.wgsl")),
            ("light.wgsl", include_str!("shaders/light.wgsl")),
            ("ray.wgsl", include_str!("shaders/ray.wgsl")),
            ("quick.wgsl", include_str!("shaders/quick.wgsl")),
            ("fancy.wgsl", include_str!("shaders/fancy.wgsl")),
            ("fancy_box.wgsl", include_str!("shaders/fancy_box.wgsl")),
            (
                "fancy_region.wgsl",
                include_str!("shaders/fancy_region.wgsl"),
            ),
            ("albedo.wgsl", include_str!("shaders/albedo.wgsl")),
            ("view.wgsl", include_str!("shaders/view.wgsl")),
            ("guides.wgsl", include_str!("shaders/guides.wgsl")),
            ("clean.wgsl", include_str!("shaders/clean.wgsl")),
        ];
        for (name, source) in files {
            // Only line comments are stripped below.
            assert!(!source.contains("/*"), "{name} has a block comment");
            let mut above = "";
            let mut loops = 0;
            for (i, line) in source.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                let is_loop = code
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .any(|word| matches!(word, "for" | "while" | "loop"));
                if is_loop {
                    loops += 1;
                    assert!(
                        above.trim_start().starts_with("// Ends:"),
                        "{name}:{}: no `// Ends:` line above the loop",
                        i + 1
                    );
                }
                above = line;
            }
            assert!(
                loops > 0
                    || name.ends_with("_scene.wgsl")
                    || ["light.wgsl", "fancy_box.wgsl", "fancy_region.wgsl"].contains(&name),
                "{name}: no loop found"
            );
        }
    }
}
