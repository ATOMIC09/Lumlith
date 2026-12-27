//! The picture a window shows, kept on the GPU: albedo, quick light or the present state of a path
//! session, drawn into an `Rgba8Unorm` texture without a read-back (`shaders/view.wgsl`).

use std::time::Instant;

use crate::albedo::{bind_group, limit_error};
use crate::camera::CameraParams;
use crate::clean::Cleaner;
use crate::quick::{PER_DISPATCH, Part, QuickBuffers, check_rays, flat_light};
use crate::scene::{Traceable, private};
use crate::session::PathSession;

/// The graphics time one step of refining a quick picture aims at.
const REFINE_SECONDS: f64 = 0.008;

/// The rays per pixel after which a refining quick picture is shown before it has all.
const SHOWN_FIRST: u32 = 4;

/// What one [`ViewImage::refine_quick`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refined {
    /// The rays every pixel of the sum has.
    pub rays: u32,
    /// The texture now shows the mean of `rays` rays.
    pub shown: bool,
}

/// How far the refining of a quick picture is.
#[derive(Clone, Copy, Default)]
struct Refining {
    /// The sub-pictures every row has.
    done: u32,
    /// The first row the sub-picture in progress lacks, and its band of rows; 0 between them.
    row: u32,
    band: u32,
}

/// The shader that writes the texture.
const VIEW_WGSL: &str = include_str!("shaders/view.wgsl");

/// The pipelines of `view.wgsl`, built once per scene.
pub struct ViewPipelines {
    albedo: wgpu::ComputePipeline,
    path: wgpu::ComputePipeline,
}

/// What a pass of `view.wgsl` draws; matches `ViewU`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ViewParams {
    size: [u32; 2],
    split: u32,
    above: f32,
    below: f32,
    /// The rows and columns of the sums left out on each side.
    skip: u32,
    pad: [u32; 2],
}

/// The pipelines of [`ViewImage`] of a scene, built if they are not yet.
fn view_pipelines<'a>(bound: &private::Bound<'a>) -> Result<&'a ViewPipelines, String> {
    if let Some(p) = bound.view.get() {
        return Ok(p);
    }
    let device = bound.device;
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("view"),
        source: wgpu::ShaderSource::Wgsl(VIEW_WGSL.into()),
    });
    let pipeline = |entry_point: &str| {
        device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("view"),
            layout: None,
            module: &module,
            entry_point: Some(entry_point),
            compilation_options: Default::default(),
            cache: None,
        })
    };
    let built = ViewPipelines {
        albedo: pipeline("albedo_image"),
        path: pipeline("path_image"),
    };
    if let Some(e) = pollster::block_on(scope.pop()) {
        return Err(format!("the view shader is not valid: {e}"));
    }
    Ok(bound.view.get_or_init(|| built))
}

/// The texture of a [`ViewImage`], shared with whoever draws it.
#[derive(Clone, Debug)]
pub struct SharedImage(wgpu::TextureView);

impl SharedImage {
    /// The view of the texture.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.0
    }
}

/// A texture on the GPU that albedo and path pictures are drawn into, opaque everywhere.
pub struct ViewImage {
    device: wgpu::Device,
    queue: wgpu::Queue,
    size: [u32; 2],
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    albedo: wgpu::ComputePipeline,
    path: wgpu::ComputePipeline,
    camera: wgpu::Buffer,
    params: wgpu::Buffer,
    /// The pixel words the albedo shader writes.
    pixels: wgpu::Buffer,
    steps: wgpu::Buffer,
    /// The tone curve `steps` holds.
    tone: Option<trace::Tone>,
    /// The light and the linear picture of quick light, made at its first draw.
    quick: Option<QuickBuffers>,
    refining: Refining,
    /// The seconds one ray per pixel of the whole image last took, as far as known.
    ray_seconds: f64,
}

fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource }
}

/// Submits `encoder` and waits for it; returns the seconds taken.
fn submit_and_wait(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: wgpu::CommandEncoder,
) -> Result<f64, String> {
    let started = Instant::now();
    queue.submit([encoder.finish()]);
    // Right after the submission: another thread may keep the queue busy.
    crate::wait::wait(device, queue)?;
    Ok(started.elapsed().as_secs_f64())
}

/// Adds a compute pass that covers `width` x `height` pixels.
fn dispatch(
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::ComputePipeline,
    group: &wgpu::BindGroup,
    [width, height]: [u32; 2],
) {
    let mut pass = encoder.begin_compute_pass(&Default::default());
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
}

impl ViewImage {
    /// An opaque black image of `size`, for scenes and sessions on the device of `scene`.
    pub fn new(scene: &impl Traceable, size: [u32; 2]) -> Result<ViewImage, String> {
        let [width, height] = size;
        if width == 0 || height == 0 {
            return Err("the size must not be zero".to_string());
        }
        let bound = scene.bound();
        let device = bound.device.clone();
        let limits = device.limits();
        let max_dim = limits.max_texture_dimension_2d;
        if width > max_dim || height > max_dim {
            return Err(format!(
                "the image is {width} x {height}, more than the device limit of {max_dim}"
            ));
        }
        let bytes = u64::from(width) * u64::from(height) * 4;
        limit_error(
            "the image buffer",
            bytes,
            limits
                .max_storage_buffer_binding_size
                .min(limits.max_buffer_size),
        )?;
        let pipelines = view_pipelines(&bound)?;
        let buffer = |label: &str, size: u64, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let uniform = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
        let camera = buffer("camera", size_of::<CameraParams>() as u64, uniform);
        let params = buffer("view", size_of::<ViewParams>() as u64, uniform);
        let pixels = buffer("pixels", bytes, wgpu::BufferUsages::STORAGE);
        let steps = buffer(
            "byte steps",
            size_of::<[f32; 255]>() as u64,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        );
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("view image"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let image = ViewImage {
            queue: bound.queue.clone(),
            size,
            view: texture.create_view(&Default::default()),
            texture,
            albedo: pipelines.albedo.clone(),
            path: pipelines.path.clone(),
            camera,
            params,
            pixels,
            steps,
            tone: None,
            quick: None,
            refining: Refining::default(),
            ray_seconds: 0.0,
            device,
        };
        // The new pixel words are zero, so this draws opaque black.
        image.write_params(height, 0, [0.0; 2]);
        let mut encoder = image.device.create_command_encoder(&Default::default());
        image.draw_pixels(&mut encoder);
        image.queue.submit([encoder.finish()]);
        Ok(image)
    }

    /// The view of the texture, for the window to draw.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// The texture for a window to draw, which stays when this image is dropped.
    pub fn shared(&self) -> SharedImage {
        SharedImage(self.view.clone())
    }

    /// Replaces the picture with `rgba` bytes, row by row.
    pub fn write(&mut self, rgba: &[u8]) -> Result<(), String> {
        let [width, height] = self.size;
        if rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 {
            return Err("the bytes do not match the image".to_string());
        }
        self.queue.write_texture(
            self.texture.as_image_copy(),
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: None,
            },
            self.texture.size(),
        );
        Ok(())
    }

    /// Width and height in pixels.
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    fn check_size(&self, what: &str, size: [u32; 2]) -> Result<(), String> {
        if size != self.size {
            return Err(format!(
                "the image is {} x {}, not the {what}'s {} x {}",
                self.size[0], self.size[1], size[0], size[1]
            ));
        }
        Ok(())
    }

    fn write_params(&self, rows: u32, split: u32, [above, below]: [f32; 2]) {
        let params = ViewParams {
            size: [self.size[0], rows],
            split,
            above,
            below,
            skip: 0,
            pad: [0; 2],
        };
        self.queue
            .write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
    }

    /// Adds the pass that moves the pixel words into the texture.
    fn draw_pixels(&self, encoder: &mut wgpu::CommandEncoder) {
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("view albedo"),
            layout: &self.albedo.get_bind_group_layout(0),
            entries: &[
                entry(0, self.params.as_entire_binding()),
                entry(1, self.pixels.as_entire_binding()),
                entry(4, wgpu::BindingResource::TextureView(&self.view)),
            ],
        });
        dispatch(encoder, &self.albedo, &group, self.size);
    }

    /// Draws what [`crate::render_albedo`] draws into the texture and waits for it; returns the
    /// seconds taken.
    pub fn draw_albedo(
        &mut self,
        scene: &impl Traceable,
        camera: &CameraParams,
    ) -> Result<f64, String> {
        self.check_size("camera", camera.size)?;
        self.queue
            .write_buffer(&self.camera, 0, bytemuck::bytes_of(camera));
        self.write_params(self.size[1], 0, [0.0; 2]);
        let bound = scene.bound();
        let group = bind_group(&bound, &self.camera, &self.pixels);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        dispatch(&mut encoder, bound.albedo, &group, self.size);
        self.draw_pixels(&mut encoder);
        submit_and_wait(&self.device, &self.queue, encoder)
    }

    /// Draws the sums the session has now into the texture, finished as [`trace::finish_path`]
    /// does, and waits for it; returns the seconds taken. In the middle of a pass each row has the
    /// samples it got; pixels without a sample keep what they showed.
    pub fn draw_path(&mut self, session: &PathSession) -> Result<f64, String> {
        self.draw_session(session, session.sums_buffer())
    }

    /// [`ViewImage::draw_path`] of the picture `cleaner` has made of the session's samples.
    pub fn draw_cleaned(
        &mut self,
        session: &PathSession,
        cleaner: &Cleaner,
    ) -> Result<f64, String> {
        self.draw_session(session, cleaner.output())
    }

    /// [`ViewImage::draw_cleaned`] without a margin of `margin` pixels on each side, for a session
    /// and cleaner that much larger than the image; only between the passes of the session.
    pub fn draw_cleaned_part(
        &mut self,
        session: &PathSession,
        cleaner: &Cleaner,
        margin: u32,
    ) -> Result<f64, String> {
        self.check_size(
            "session",
            session.size().map(|s| s.saturating_sub(2 * margin)),
        )?;
        let (path, done) = (session.settings(), session.samples());
        if done == 0 || session.next_row() != 0 {
            return Err("the session has no whole pass to show".to_string());
        }
        if !path.exposure.is_finite() {
            return Err("the exposure must be finite".to_string());
        }
        self.write_steps(path.tone);
        let factor = trace::sample_scale(path.exposure.exp2(), done);
        let params = ViewParams {
            size: self.size,
            split: 0,
            above: factor,
            below: factor,
            skip: margin,
            pad: [0; 2],
        };
        self.queue
            .write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.finish_sums(&mut encoder, cleaner.output(), self.size[1]);
        submit_and_wait(&self.device, &self.queue, encoder)
    }

    fn draw_session(&mut self, session: &PathSession, sums: &wgpu::Buffer) -> Result<f64, String> {
        self.check_size("session", session.size())?;
        let path = session.settings();
        if !path.exposure.is_finite() {
            return Err("the exposure must be finite".to_string());
        }
        let (done, split) = (session.samples(), session.next_row());
        // With no sample below the split, only the rows above it are drawn.
        let rows = if done == 0 { split } else { self.size[1] };
        if rows == 0 {
            return Ok(0.0);
        }
        self.write_steps(path.tone);
        let gain = path.exposure.exp2();
        let above = if split == 0 {
            done
        } else {
            done + session.pass_samples()
        };
        // A factor for no samples is infinite, and no row uses it.
        let factors = [above, done].map(|n| trace::sample_scale(gain, n));
        self.write_params(rows, split, factors);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.finish_sums(&mut encoder, sums, rows);
        submit_and_wait(&self.device, &self.queue, encoder)
    }

    /// Draws quick light (see [`crate::render_quick`]) into the texture and waits for it; returns
    /// the seconds taken. `path` gives the sun, the exposure and the tone curve.
    pub fn draw_quick(
        &mut self,
        scene: &impl Traceable,
        camera: &CameraParams,
        path: &trace::PathSettings,
    ) -> Result<f64, String> {
        self.draw_one_ray(scene, camera, path, false)
    }

    /// [`ViewImage::draw_quick`] in flat light ([`crate::flat_light`]).
    pub fn draw_flat(
        &mut self,
        scene: &impl Traceable,
        camera: &CameraParams,
    ) -> Result<f64, String> {
        self.draw_one_ray(scene, camera, &flat_light(), true)
    }

    fn draw_one_ray(
        &mut self,
        scene: &impl Traceable,
        camera: &CameraParams,
        path: &trace::PathSettings,
        flat: bool,
    ) -> Result<f64, String> {
        self.check_size("camera", camera.size)?;
        let quick = match self.quick.take() {
            Some(quick) => quick,
            None => QuickBuffers::new(&self.device, self.size)?,
        };
        let bound = scene.bound();
        let pipeline = scene.quick_pipeline()?;
        let part = Part {
            subs: 0..1,
            of: 1,
            rows: 0..self.size[1],
        };
        // The sum is this picture now: refining starts over.
        self.refining = Refining::default();
        quick.write_light(&self.queue, path, bound.aims, &part, flat, bound.sky_at)?;
        self.queue
            .write_buffer(&self.camera, 0, bytemuck::bytes_of(camera));
        self.write_steps(path.tone);
        let factor = trace::sample_scale(path.exposure.exp2(), 1);
        self.write_params(self.size[1], 0, [factor; 2]);
        let group = quick.bind_group(&bound, pipeline, &self.camera, &[]);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        dispatch(&mut encoder, pipeline, &group, self.size);
        self.finish_sums(&mut encoder, &quick.linear, self.size[1]);
        self.quick = Some(quick);
        let seconds = submit_and_wait(&self.device, &self.queue, encoder)?;
        self.ray_seconds = seconds;
        Ok(seconds)
    }

    /// Takes one short step from the picture of [`ViewImage::draw_quick`] towards the mean of
    /// `rays` rays per pixel, and waits for it. The texture changes only when every pixel has 4
    /// rays and when it has all `rays`; then it is what [`crate::render_quick_rays`] draws. The
    /// scene, camera and light must be those of the last quick draw.
    pub fn refine_quick(
        &mut self,
        scene: &impl Traceable,
        camera: &CameraParams,
        path: &trace::PathSettings,
        rays: u32,
    ) -> Result<Refined, String> {
        self.refine(scene, camera, path, rays, false)
    }

    /// [`ViewImage::refine_quick`] after [`ViewImage::draw_flat`].
    pub fn refine_flat(
        &mut self,
        scene: &impl Traceable,
        camera: &CameraParams,
        rays: u32,
    ) -> Result<Refined, String> {
        self.refine(scene, camera, &flat_light(), rays, true)
    }

    fn refine(
        &mut self,
        scene: &impl Traceable,
        camera: &CameraParams,
        path: &trace::PathSettings,
        rays: u32,
        flat: bool,
    ) -> Result<Refined, String> {
        self.check_size("camera", camera.size)?;
        check_rays(rays)?;
        let mut at = self.refining;
        if at.done >= rays {
            return Ok(Refined {
                rays: at.done,
                shown: false,
            });
        }
        let quick = match self.quick.take() {
            Some(quick) => quick,
            None => {
                // The sum went with the buffers.
                at = Refining::default();
                QuickBuffers::new(&self.device, self.size)?
            }
        };
        let [width, height] = self.size;
        let next = if at.done < SHOWN_FIRST {
            SHOWN_FIRST.min(rays)
        } else {
            rays
        };
        // Several sub-pictures at once where they are cheap, a band of rows where one is dear.
        let fits = REFINE_SECONDS / self.ray_seconds.max(1e-6);
        let count = (fits as u32).clamp(1, (next - at.done).min(PER_DISPATCH));
        if at.row == 0 {
            at.band = if fits < 1.0 {
                ((f64::from(height) * fits) as u32)
                    .next_multiple_of(8)
                    .max(8)
            } else {
                height
            };
        }
        // Between the bands of a sub-picture, only it is added.
        let count = if at.band < height { 1 } else { count };
        let part = Part {
            subs: at.done..at.done + count,
            of: rays,
            rows: at.row..at.row.saturating_add(at.band).min(height),
        };
        let bound = scene.bound();
        let pipeline = scene.quick_pipeline()?;
        quick.write_light(&self.queue, path, bound.aims, &part, flat, bound.sky_at)?;
        self.queue
            .write_buffer(&self.camera, 0, bytemuck::bytes_of(camera));
        let group = quick.bind_group(&bound, pipeline, &self.camera, &[]);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let rows = part.rows.end - part.rows.start;
        dispatch(&mut encoder, pipeline, &group, [width, rows]);
        let mut shown = false;
        if part.rows.end == height {
            at.done = part.subs.end;
            at.row = 0;
            shown = at.done == next;
        } else {
            at.row = part.rows.end;
        }
        if shown {
            self.write_steps(path.tone);
            let factor = trace::sample_scale(path.exposure.exp2(), at.done);
            self.write_params(height, 0, [factor; 2]);
            self.finish_sums(&mut encoder, &quick.linear, height);
        }
        self.quick = Some(quick);
        let seconds = submit_and_wait(&self.device, &self.queue, encoder)?;
        self.ray_seconds = seconds * f64::from(height) / f64::from(rows) / f64::from(count);
        self.refining = at;
        Ok(Refined {
            rays: at.done,
            shown,
        })
    }

    /// Frees the buffers of quick light, for an image that keeps its picture; the next quick draw
    /// makes them again.
    pub fn release_quick(&mut self) {
        self.quick = None;
    }

    /// Puts the byte steps of `tone` on the card, if they are not there.
    fn write_steps(&mut self, tone: trace::Tone) {
        if self.tone != Some(tone) {
            let steps = trace::byte_steps(tone);
            self.queue
                .write_buffer(&self.steps, 0, bytemuck::cast_slice(&steps));
            self.tone = Some(tone);
        }
    }

    /// Adds the pass that finishes `sums` into the top `rows` rows of the texture.
    fn finish_sums(&self, encoder: &mut wgpu::CommandEncoder, sums: &wgpu::Buffer, rows: u32) {
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("view path"),
            layout: &self.path.get_bind_group_layout(0),
            entries: &[
                entry(0, self.params.as_entire_binding()),
                entry(2, sums.as_entire_binding()),
                entry(3, self.steps.as_entire_binding()),
                entry(4, wgpu::BindingResource::TextureView(&self.view)),
            ],
        });
        dispatch(encoder, &self.path, &group, [self.size[0], rows]);
    }

    /// The RGBA bytes of the image, row by row, for checks.
    pub fn read(&self) -> Result<Vec<u8>, String> {
        let [width, height] = self.size;
        let row = width as usize * 4;
        // A copy from a texture needs rows of a multiple of 256 bytes.
        let padded = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(padded) * u64::from(height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: None,
                },
            },
            self.texture.size(),
        );
        self.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        crate::wait::wait_mapped(&self.device, &rx)?;
        let view = readback
            .slice(..)
            .get_mapped_range()
            .map_err(|e| e.to_string())?;
        Ok(view
            .chunks_exact(padded as usize)
            .flat_map(|r| &r[..row])
            .copied()
            .collect())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_view_image_can_move_to_another_thread() {
        fn send<T: Send + 'static>() {}
        send::<super::ViewImage>();
    }
}
