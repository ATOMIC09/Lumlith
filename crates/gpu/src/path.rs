//! The path-traced image on the GPU: samples added to a sum per pixel, batch by batch.
//!
//! The shader (`shaders/path.wgsl`) is a port of `trace`'s path mode, with its aimed emitter rays
//! (see `GpuScene::set_aimed_rays`).
//! The GPU only adds up linear light; the image is finished on the CPU by [`trace::finish_path`].

use std::time::Instant;

use wgpu::util::DeviceExt;

use crate::albedo::{CameraParams, GpuScene, build_pipeline, limit_error};

/// The path shader: the walk, then the path part.
pub(crate) const PATH_WGSL: &str = concat!(
    include_str!("shaders/walk.wgsl"),
    "\n",
    include_str!("shaders/path.wgsl")
);

/// How long one dispatch should take, in seconds.
const TARGET_SECONDS: f64 = 0.15;

/// No dispatch should run longer than this, in seconds (a driver may reset the device).
const MAX_SECONDS: f64 = 2.0;

/// The light and the batch of a dispatch; matches `LightU` in `path.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct LightParams {
    sun: [f32; 4],
    sky_horizon: [f32; 4],
    sky_zenith: [f32; 4],
    /// Cosine of the sun's radius, one minus it, `k`, the day factor.
    consts: [f32; 4],
    seed: [u32; 2],
    /// The samples of the batch: `first` to `end` (exclusive).
    first: u32,
    end: u32,
    depth: u32,
    pub(crate) sun_up: u32,
    /// 1 when aimed emitter rays are on and the scene has emitters.
    aim: u32,
    pad: u32,
}

/// A path render on the GPU: the sums of the samples per pixel.
#[derive(Debug, Clone, PartialEq)]
pub struct PathSums {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Samples added per pixel.
    pub samples: u32,
    /// `width * height * 3` sums of linear light, rows from the top.
    pub sums: Vec<f32>,
    /// Per pixel: the first hit of sample 0 was a fallback face.
    pub fallback: Vec<bool>,
    /// Per pixel: the camera ray of sample 0 met a see-through surface.
    pub see_through: Vec<bool>,
    /// Dispatches run.
    pub batches: u32,
}

impl GpuScene {
    /// Builds the path pipeline if it is not built yet; returns the milliseconds it took (0 when
    /// it was built before).
    pub fn prepare_path(&self) -> Result<f64, String> {
        if self.path_pipeline.get().is_some() {
            return Ok(0.0);
        }
        let started = Instant::now();
        let pipeline = build_pipeline(&self.device, "path", PATH_WGSL)?;
        let _ = self.path_pipeline.set(pipeline);
        Ok(started.elapsed().as_secs_f64() * 1000.0)
    }
}

pub(crate) fn light_params(
    path: &trace::PathSettings,
    seed: u64,
    (first, end): (u32, u32),
    aim: bool,
) -> Result<LightParams, String> {
    let len = path.sun.iter().map(|c| c * c).sum::<f64>().sqrt();
    if !(len.is_finite() && len > 0.0) || !path.exposure.is_finite() {
        return Err("the sun direction and the exposure must be finite".to_string());
    }
    let sun = path.sun.map(|c| c / len);
    let cos_radius = trace::SUN_RADIUS_DEGREES.to_radians().cos();
    let v4 = |c: [f32; 3]| [c[0], c[1], c[2], 0.0];
    Ok(LightParams {
        sun: [sun[0] as f32, sun[1] as f32, sun[2] as f32, 0.0],
        sky_horizon: v4(trace::sky_radiance(0.0)),
        sky_zenith: v4(trace::sky_radiance(1.0)),
        consts: [
            cos_radius as f32,
            (1.0 - cos_radius) as f32,
            trace::sky_k(),
            trace::day_factor(sun[1]),
        ],
        seed: [seed as u32, (seed >> 32) as u32],
        first,
        end,
        // The shader's bounce loop `bounce <= depth` would never end at the u32 maximum.
        depth: path.depth.min(u32::MAX - 1),
        sun_up: u32::from(sun[1] >= 0.0),
        aim: u32::from(aim),
        pad: 0,
    })
}

/// Adds `settings.samples` samples of every pixel on the GPU, in batches whose size grows so that
/// a dispatch takes about 0.15 s (never over 2 s). The sums do not depend on the batch size.
pub fn render_path(
    scene: &GpuScene,
    camera: &CameraParams,
    settings: &trace::Settings,
    path: &trace::PathSettings,
) -> Result<PathSums, String> {
    render_path_batched(scene, camera, settings, path, None)
}

/// Like [`render_path`]; with `Some(n)` every batch has `n` samples (the last one the rest).
pub fn render_path_batched(
    scene: &GpuScene,
    camera: &CameraParams,
    settings: &trace::Settings,
    path: &trace::PathSettings,
    fixed_batch: Option<u32>,
) -> Result<PathSums, String> {
    render_path_watched(
        scene,
        camera,
        settings,
        path,
        fixed_batch,
        &trace::Unwatched,
    )?
    .ok_or_else(|| "the render was cancelled".to_string())
}

/// Like [`render_path_batched`], reporting to `watch` after each batch; `None` when it cancelled
/// the render, which it can do before any batch.
pub fn render_path_watched(
    scene: &GpuScene,
    camera: &CameraParams,
    settings: &trace::Settings,
    path: &trace::PathSettings,
    fixed_batch: Option<u32>,
    watch: &dyn trace::Watch,
) -> Result<Option<PathSums>, String> {
    let [width, height] = camera.size;
    if width == 0 || height == 0 {
        return Err("the size must not be zero".to_string());
    }
    if settings.samples == 0 || fixed_batch == Some(0) {
        return Err("samples and the batch size must be at least 1".to_string());
    }
    scene.prepare_path()?;
    let pipeline = scene
        .path_pipeline
        .get()
        .ok_or("the path pipeline is missing")?;
    let device = &scene.device;
    let pixels = u64::from(width) * u64::from(height);
    let limits = device.limits();
    let max_buffer = limits
        .max_storage_buffer_binding_size
        .min(limits.max_buffer_size);
    limit_error("the sum buffer", pixels * 12, max_buffer)?;

    let cam = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("camera"),
        contents: bytemuck::bytes_of(camera),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let light = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("light"),
        size: std::mem::size_of::<LightParams>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let storage = |label: &str, size: u64| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            // New buffers are zeroed: the sums start at 0.
            mapped_at_creation: false,
        })
    };
    let sums = storage("sums", pixels * 12);
    let flags = storage("flags", pixels * 4);
    fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry { binding, resource }
    }
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("path"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            entry(0, cam.as_entire_binding()),
            entry(1, scene.words.as_entire_binding()),
            entry(2, scene.pages[0].as_entire_binding()),
            entry(3, scene.pages[1].as_entire_binding()),
            entry(4, scene.pages[2].as_entire_binding()),
            entry(5, scene.pages[3].as_entire_binding()),
            entry(6, wgpu::BindingResource::TextureView(&scene.atlas)),
            entry(7, sums.as_entire_binding()),
            entry(8, flags.as_entire_binding()),
            entry(9, light.as_entire_binding()),
        ],
    });

    let mut first = 0u32;
    let mut batch = fixed_batch.unwrap_or(1);
    let mut batches = 0u32;
    while first < settings.samples {
        if watch.cancelled() {
            return Ok(None);
        }
        let end = first.saturating_add(batch).min(settings.samples);
        let params = light_params(path, settings.seed, (first, end), scene.aims())?;
        scene
            .queue
            .write_buffer(&light, 0, bytemuck::bytes_of(&params));
        let started = Instant::now();
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("path"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("path"),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
        }
        scene.queue.submit([encoder.finish()]);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| format!("GPU wait failed: {e}"))?;
        let seconds = started.elapsed().as_secs_f64();
        batches += 1;
        let done = end - first;
        first = end;
        watch.progress(
            pixels * u64::from(first),
            pixels * u64::from(settings.samples),
        );
        if fixed_batch.is_none() {
            // The next batch takes about the target time, at most twice as many samples as this
            // one and never more than the time cap allows.
            let per_sample = (seconds / f64::from(done)).max(1e-7);
            let by_target = (TARGET_SECONDS / per_sample) as u32;
            let by_cap = (MAX_SECONDS / per_sample) as u32;
            batch = by_target.min(by_cap).min(done.saturating_mul(2)).max(1);
        }
    }

    let read = |size: u64| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    };
    let (sums_back, flags_back) = (read(pixels * 12), read(pixels * 4));
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("path readback"),
    });
    encoder.copy_buffer_to_buffer(&sums, 0, &sums_back, 0, pixels * 12);
    encoder.copy_buffer_to_buffer(&flags, 0, &flags_back, 0, pixels * 4);
    scene.queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    for buffer in [&sums_back, &flags_back] {
        let tx = tx.clone();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
    }
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| format!("GPU wait failed: {e}"))?;
    for _ in 0..2 {
        rx.recv()
            .map_err(|_| "the read-back callback never ran".to_string())?
            .map_err(|e| format!("cannot map the read-back buffer: {e}"))?;
    }
    let sums_out: Vec<f32> = {
        let view = sums_back
            .slice(..)
            .get_mapped_range()
            .map_err(|e| e.to_string())?;
        bytemuck::pod_collect_to_vec(&view)
    };
    let flag_words: Vec<u32> = {
        let view = flags_back
            .slice(..)
            .get_mapped_range()
            .map_err(|e| e.to_string())?;
        bytemuck::pod_collect_to_vec(&view)
    };
    sums_back.unmap();
    flags_back.unmap();
    Ok(Some(PathSums {
        width,
        height,
        samples: settings.samples,
        sums: sums_out,
        fallback: flag_words.iter().map(|f| f & 1 != 0).collect(),
        see_through: flag_words.iter().map(|f| f & 2 != 0).collect(),
        batches,
    }))
}
