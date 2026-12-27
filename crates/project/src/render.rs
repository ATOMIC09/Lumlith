//! Rendering a loaded scene to files.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::Serialize;
use trace::{Camera, Image, PathSettings, Settings, Tracer, Watch};

use crate::{Error, JobState, LoadedScene, Stage, other};

/// What is rendered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// The texture colour of the first surface, no lighting.
    Albedo,
    /// Path traced light.
    Path(PathSettings),
    /// The quick light: [`gpu::quick_rays`] rays per pixel without noise, on a GPU only.
    /// Samples, seed, aimed rays and noise removal do not count.
    Preview(PathSettings),
    /// The game's own light at its brightness setting, 0 to 1: [`gpu::QUICK_RAYS`] rays per pixel
    /// without noise, on a GPU only. Samples, seed, aimed rays and noise removal do not count.
    Fancy(PathSettings, f32),
}

/// Why the CPU refuses the looks Fancy and Vibrant.
pub(crate) const LOOK_NEEDS_GPU: &str =
    "the looks Fancy and Vibrant are drawn only on a graphics card: the CPU cannot, add --gpu";

/// What renders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Device {
    /// The CPU tracer.
    Cpu,
    /// A GPU.
    Gpu {
        /// Text the adapter's name contains; `None` takes the best one.
        adapter: Option<String>,
    },
    /// A GPU device that is already open.
    Open(gpu::Gpu),
}

impl Device {
    /// True when a GPU does the work.
    pub(crate) fn is_gpu(&self) -> bool {
        !matches!(self, Device::Cpu)
    }

    /// The open device, or one opened now by the adapter name.
    pub(crate) fn gpu(&self) -> Result<gpu::Gpu, Error> {
        match self {
            Device::Cpu => Err(Error::Other("the CPU is not a GPU".to_string())),
            Device::Gpu { adapter } => gpu::Gpu::open(adapter.as_deref()).map_err(Error::Other),
            Device::Open(open) => Ok(open.clone()),
        }
    }
}

/// How long the GPU submissions of a path render are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pace {
    /// Long ones, the fastest.
    #[default]
    Full,
    /// Shorter ones, for a device that a window draws with too; shortest while it is in use.
    Window,
}

/// The bits per channel of the PNG.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PngDepth {
    /// 8 bits.
    Eight,
    /// 16 bits.
    Sixteen,
}

/// The kind of file a queued render writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RenderFile {
    /// A PNG of 8 bits per channel.
    #[default]
    Png,
    /// A PNG of 16 bits per channel.
    Png16,
    /// The linear light, 32-bit float.
    Exr,
}

impl RenderFile {
    /// The ending of its file name, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            RenderFile::Png | RenderFile::Png16 => "png",
            RenderFile::Exr => "exr",
        }
    }
}

/// The files a render writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outputs {
    /// The PNG.
    pub png: PathBuf,
    /// The PNG's depth.
    pub depth: PngDepth,
    /// Where to write the linear light as an EXR, if at all.
    pub exr: Option<PathBuf>,
}

/// One render of a loaded scene.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderJob {
    /// The view.
    pub camera: Camera,
    /// Samples, seed and threads.
    pub settings: Settings,
    /// Albedo, path or preview.
    pub mode: Mode,
    /// CPU or GPU.
    pub device: Device,
    /// Aimed emitter rays.
    pub aimed: bool,
    /// Takes the noise out of the PNG of a path render on a GPU; the EXR keeps the light as it is.
    pub clean: bool,
    /// The files to write.
    pub outputs: Outputs,
    /// The length of the GPU submissions of a path render.
    pub pace: Pace,
}

/// Timings and names of a GPU render, in milliseconds.
#[derive(Clone, Debug, PartialEq)]
pub struct GpuStats {
    /// The adapter's name.
    pub adapter: String,
    /// Packing the tracer's tables.
    pub pack_ms: f64,
    /// Uploading them.
    pub upload_ms: f64,
    /// Building the pipeline.
    pub pipeline_ms: f64,
    /// Rendering.
    pub render_ms: f64,
    /// How many dispatches the render took.
    pub batches: u32,
    /// The longest batch made while the window was in use, or read-back piece, of a
    /// [`Pace::Window`] path render.
    pub longest_ms: Option<f64>,
}

/// What a finished render gave.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderResult {
    /// The 8-bit picture.
    pub image: Image,
    /// The 16-bit sRGB values; `None` for GPU albedo.
    pub rgb16: Option<Vec<u16>>,
    /// The linear light before exposure and tone; `None` for GPU albedo.
    pub linear: Option<Vec<f32>>,
    /// The linear light of the picture without noise, and what the filter took.
    pub cleaned: Option<(Vec<f32>, gpu::CleanTimes)>,
    /// FNV-1a 64 over the 8-bit values.
    pub checksum: u64,
    /// Samples per pixel; 0 for a preview.
    pub samples: u32,
    /// Cells of the scene that give light.
    pub emitter_cells: u64,
    /// Pixels that met a face with no image; `None` for GPU albedo.
    pub magenta_pixels: Option<u64>,
    /// Pixels clipped before the tone curve.
    pub clipped_pixels: u64,
    /// Pixels that saw through a surface.
    pub see_through_pixels: u64,
    /// Which pixels saw through; only from the GPU.
    pub see_through: Option<Vec<bool>>,
    /// Time spent rendering.
    pub render_time: Duration,
    /// Pixels times samples, over the render time.
    pub samples_per_second: f64,
    /// Set for a GPU render.
    pub gpu: Option<GpuStats>,
}

impl RenderJob {
    /// Renders and writes the files; `None` when cancelled, and then no file was written.
    pub fn run(
        &self,
        loaded: &LoadedScene,
        state: &JobState,
    ) -> Result<Option<RenderResult>, Error> {
        let Some(result) = self.render(loaded, state, &mut |_| false)? else {
            return Ok(None);
        };
        self.write(&result)?;
        Ok(Some(result))
    }

    /// Like [`RenderJob::run`] without writing the files; `pass_end` is that of
    /// [`gpu::render_path_paced`], called by a path render on the GPU with [`Pace::Window`].
    pub(crate) fn render(
        &self,
        loaded: &LoadedScene,
        state: &JobState,
        pass_end: &mut dyn FnMut(gpu::SoFar<'_>) -> bool,
    ) -> Result<Option<RenderResult>, Error> {
        self.check_device()?;
        if state.cancelled() {
            return Ok(None);
        }
        // The game's own light says it itself, after its levels.
        if !matches!(self.mode, Mode::Fancy(..)) {
            state.set_stage(Stage::Rendering);
        }
        let mut tracer = loaded.tracer();
        // The quick light's lamps come from the lists of the aimed rays.
        if !self.aimed && !matches!(self.mode, Mode::Preview(_)) {
            tracer.set_aimed_rays(false);
        }
        let result = if self.device.is_gpu() {
            match self.mode {
                Mode::Albedo => self.gpu_albedo(&tracer, state)?,
                Mode::Path(path) => self.gpu_path(&tracer, &path, state, pass_end)?,
                Mode::Preview(path) => self.gpu_preview(&tracer, &path, state)?,
                Mode::Fancy(path, brightness) => {
                    let look = gpu::FancyLook {
                        brightness,
                        numbers: Default::default(),
                    };
                    self.gpu_fancy(loaded, &tracer, &path, &look, state, false)?
                        .map(|(result, _)| result)
                }
            }
        } else {
            self.cpu(&tracer, state)?
        };
        let Some(result) = result else {
            return Ok(None);
        };
        state.set_stage(Stage::Writing);
        // The last chance to cancel: from here on files are written.
        if state.cancelled() {
            return Ok(None);
        }
        Ok(Some(result))
    }

    /// Refuses what the device cannot do.
    fn check_device(&self) -> Result<(), Error> {
        if !self.device.is_gpu() && matches!(self.mode, Mode::Preview(_)) {
            return Err(Error::Other(
                "quick light is drawn only on the GPU: the CPU cannot, add --gpu".to_string(),
            ));
        }
        let traced_look = matches!(self.mode, Mode::Path(path) if path.vibrant);
        if !self.device.is_gpu() && (traced_look || matches!(self.mode, Mode::Fancy(..))) {
            return Err(Error::Other(LOOK_NEEDS_GPU.to_string()));
        }
        if !self.device.is_gpu() || self.mode != Mode::Albedo {
            return Ok(());
        }
        if self.settings.samples != 1 {
            return Err(Error::Other(
                "the GPU draws albedo with one sample only".to_string(),
            ));
        }
        if self.outputs.depth != PngDepth::Eight || self.outputs.exr.is_some() {
            return Err(Error::Other(
                "the GPU writes albedo as an 8-bit PNG only".to_string(),
            ));
        }
        Ok(())
    }

    fn cpu(&self, tracer: &Tracer<'_>, state: &JobState) -> Result<Option<RenderResult>, Error> {
        let drawn = match &self.mode {
            Mode::Albedo => trace::render_watched(tracer, &self.camera, &self.settings, state),
            Mode::Path(path) => {
                trace::render_path_watched(tracer, &self.camera, &self.settings, path, state)
            }
            Mode::Preview(_) | Mode::Fancy(..) => {
                unreachable!("check_device refuses these on the CPU")
            }
        }
        .map_err(Error::Other)?;
        Ok(drawn.map(|r| RenderResult {
            checksum: r.stats.checksum,
            samples: r.stats.samples,
            emitter_cells: tracer.emitter_cells(),
            magenta_pixels: Some(r.stats.magenta_pixels),
            clipped_pixels: r.stats.clipped_pixels,
            see_through_pixels: r.stats.see_through_pixels,
            see_through: None,
            render_time: r.stats.render_time,
            samples_per_second: r.stats.samples_per_second,
            gpu: None,
            cleaned: None,
            image: r.image,
            rgb16: Some(r.rgb16),
            linear: Some(r.linear),
        }))
    }

    fn gpu_albedo(
        &self,
        tracer: &Tracer<'_>,
        state: &JobState,
    ) -> Result<Option<RenderResult>, Error> {
        let start = Instant::now();
        let words = tracer.pack_without_lists().map_err(Error::Other)?;
        let pack_ms = start.elapsed().as_secs_f64() * 1000.0;
        let device = self.device.gpu()?;
        let name = device.adapter.get_info().name;
        let start = Instant::now();
        let on_gpu = gpu::GpuScene::new(&device, &words).map_err(Error::Other)?;
        let upload_ms = start.elapsed().as_secs_f64() * 1000.0;
        let params = gpu::CameraParams::new(&self.camera, on_gpu.box_min());
        if state.cancelled() {
            return Ok(None);
        }
        let start = Instant::now();
        let pixels = u64::from(self.camera.width) * u64::from(self.camera.height);
        Watch::progress(state, 0, pixels);
        let drawn = gpu::render_albedo(&on_gpu, &params).map_err(Error::Other)?;
        let render_time = start.elapsed();
        let pixels = u64::from(drawn.width) * u64::from(drawn.height);
        let see_through_pixels = drawn.see_through.iter().filter(|s| **s).count() as u64;
        Ok(Some(RenderResult {
            checksum: fnv1a(&drawn.rgb),
            cleaned: None,
            samples: 1,
            emitter_cells: tracer.emitter_cells(),
            magenta_pixels: None,
            clipped_pixels: 0,
            see_through_pixels,
            see_through: Some(drawn.see_through),
            render_time,
            samples_per_second: pixels as f64 / render_time.as_secs_f64().max(1e-9),
            gpu: Some(GpuStats {
                adapter: name,
                pack_ms,
                upload_ms,
                pipeline_ms: on_gpu.pipeline_ms,
                render_ms: render_time.as_secs_f64() * 1000.0,
                batches: 1,
                longest_ms: None,
            }),
            image: Image {
                width: drawn.width,
                height: drawn.height,
                rgb: drawn.rgb,
            },
            rgb16: None,
            linear: None,
        }))
    }

    fn gpu_path(
        &self,
        tracer: &Tracer<'_>,
        path: &PathSettings,
        state: &JobState,
        pass_end: &mut dyn FnMut(gpu::SoFar<'_>) -> bool,
    ) -> Result<Option<RenderResult>, Error> {
        let start = Instant::now();
        let words = tracer.pack().map_err(Error::Other)?;
        let pack_ms = start.elapsed().as_secs_f64() * 1000.0;
        let device = self.device.gpu()?;
        let name = device.adapter.get_info().name;
        let start = Instant::now();
        let mut on_gpu = gpu::GpuScene::new(&device, &words).map_err(Error::Other)?;
        on_gpu.set_aimed_rays(self.aimed);
        let upload_ms = start.elapsed().as_secs_f64() * 1000.0;
        let pipeline_ms = on_gpu
            .prepare_path(path.sunbeams > 0.0, path.vibrant)
            .map_err(other)?;
        let params = gpu::CameraParams::new(&self.camera, on_gpu.box_min());
        let start = Instant::now();
        let in_use = (self.pace == Pace::Window).then(|| state.in_use());
        let drawn = if self.clean {
            let settings = &self.settings;
            gpu::render_path_cleaned(&on_gpu, &params, settings, path, in_use, state, pass_end)
                .map(|drawn| drawn.map(|d| (d.sums, d.longest, Some((d.cleaned, d.times)))))
        } else if let Some(in_use) = in_use {
            let settings = &self.settings;
            gpu::render_path_paced(&on_gpu, &params, settings, path, in_use, state, pass_end)
                .map(|sums| sums.map(|(sums, longest)| (sums, Some(longest), None)))
        } else {
            gpu::render_path_watched(&on_gpu, &params, &self.settings, path, None, state)
                .map(|sums| sums.map(|sums| (sums, None, None)))
        }
        .map_err(Error::Other)?;
        let Some((drawn, longest, cleaned)) = drawn else {
            return Ok(None);
        };
        let render_time = start.elapsed();
        let render_secs = render_time.as_secs_f64();
        let (width, height) = (drawn.width, drawn.height);
        let finish = |sums: &[f32]| {
            trace::finish_path(width, height, sums, drawn.samples, path).map_err(Error::Other)
        };
        let mut finished = finish(&drawn.sums)?;
        // The picture is the cleaned one; the linear light stays as it was rendered.
        let cleaned = match cleaned {
            Some((sums, times)) => {
                let clean = finish(&sums)?;
                finished.image = clean.image;
                finished.rgb16 = clean.rgb16;
                finished.clipped = clean.clipped;
                Some((clean.linear, times))
            }
            None => None,
        };
        let pixels = width as usize * height as usize;
        let magenta = drawn.fallback.iter().filter(|f| **f).count() as u64;
        let see_through_pixels = drawn.see_through.iter().filter(|s| **s).count() as u64;
        Ok(Some(RenderResult {
            checksum: fnv1a(&finished.image.rgb),
            samples: drawn.samples,
            emitter_cells: tracer.emitter_cells(),
            magenta_pixels: Some(magenta),
            clipped_pixels: finished.clipped,
            see_through_pixels,
            see_through: Some(drawn.see_through),
            render_time,
            samples_per_second: pixels as f64 * f64::from(drawn.samples) / render_secs.max(1e-9),
            gpu: Some(GpuStats {
                adapter: name,
                pack_ms,
                upload_ms,
                pipeline_ms,
                render_ms: render_secs * 1000.0,
                batches: drawn.batches,
                longest_ms: longest.map(|s| s * 1000.0),
            }),
            cleaned,
            image: finished.image,
            rgb16: Some(finished.rgb16),
            linear: Some(finished.linear),
        }))
    }

    fn gpu_preview(
        &self,
        tracer: &Tracer<'_>,
        path: &PathSettings,
        state: &JobState,
    ) -> Result<Option<RenderResult>, Error> {
        let start = Instant::now();
        let words = tracer.pack().map_err(Error::Other)?;
        let pack_ms = start.elapsed().as_secs_f64() * 1000.0;
        let device = self.device.gpu()?;
        let name = device.adapter.get_info().name;
        let start = Instant::now();
        let on_gpu = gpu::GpuScene::new(&device, &words).map_err(Error::Other)?;
        let upload_ms = start.elapsed().as_secs_f64() * 1000.0;
        let params = gpu::CameraParams::new(&self.camera, on_gpu.box_min());
        let start = Instant::now();
        let rays = gpu::quick_rays(&params);
        let drawn = gpu::render_quick_linear(&on_gpu, &params, path, rays, state);
        let Some(sums) = drawn.map_err(Error::Other)? else {
            return Ok(None);
        };
        let render_time = start.elapsed();
        let (width, height) = (self.camera.width, self.camera.height);
        let finished =
            trace::finish_path(width, height, &sums, rays, path).map_err(Error::Other)?;
        let pixels = f64::from(width) * f64::from(height);
        Ok(Some(RenderResult {
            checksum: fnv1a(&finished.image.rgb),
            cleaned: None,
            samples: 0,
            emitter_cells: tracer.emitter_cells(),
            magenta_pixels: None,
            clipped_pixels: finished.clipped,
            see_through_pixels: 0,
            see_through: None,
            render_time,
            samples_per_second: pixels * f64::from(rays) / render_time.as_secs_f64().max(1e-9),
            gpu: Some(GpuStats {
                adapter: name,
                pack_ms,
                upload_ms,
                pipeline_ms: on_gpu.pipeline_ms,
                render_ms: render_time.as_secs_f64() * 1000.0,
                batches: 1,
                longest_ms: None,
            }),
            image: finished.image,
            rgb16: Some(finished.rgb16),
            linear: Some(finished.linear),
        }))
    }

    /// Writes the PNG and then the EXR.
    pub(crate) fn write(&self, result: &RenderResult) -> Result<(), Error> {
        let (width, height) = (result.image.width, result.image.height);
        let missing = || Error::Other("the render has no such output".to_string());
        match self.outputs.depth {
            PngDepth::Eight => trace::write_png(&self.outputs.png, &result.image),
            PngDepth::Sixteen => {
                let rgb16 = result.rgb16.as_deref().ok_or_else(missing)?;
                trace::write_png16(&self.outputs.png, width, height, rgb16)
            }
        }
        .map_err(Error::Other)?;
        if self.camera.panorama {
            trace::mark_panorama(&self.outputs.png).map_err(Error::Other)?;
        }
        if let Some(exr) = &self.outputs.exr {
            let linear = result.linear.as_deref().ok_or_else(missing)?;
            trace::write_exr(exr, width, height, linear).map_err(Error::Other)?;
        }
        Ok(())
    }
}

/// FNV-1a 64 over `bytes`, the checksum the CPU renders report.
pub(crate) fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}
