//! Quick light: rays lit by the sun or the moon, an ambient sky and lamps, without noise
//! (`shaders/quick.wgsl`). One ray per pixel goes through its centre; more go through fixed places
//! in it, the same every time.
//!
//! Flat light has no sun, shadow or night: a surface shows its texel, shaded only by the way it
//! looks, and a face that looks up shows the bytes of the texel itself.

use std::ops::Range;
use std::sync::OnceLock;
use std::time::Instant;

use wgpu::util::DeviceExt;

use crate::camera::CameraParams;
use crate::path::{LightParams, SkyAt, light_params};
use crate::scene::{Traceable, private};
use crate::session::WINDOW_TARGET_SECONDS;

/// The rays per pixel of a quick picture at rest.
pub const QUICK_RAYS: u32 = 16;

/// The rays per pixel of a quick picture at rest of `camera`: more with a blurring lens.
pub fn quick_rays(camera: &CameraParams) -> u32 {
    if camera.eye[3] > 0.0 {
        MOST_RAYS
    } else {
        QUICK_RAYS
    }
}

/// The most sub-pictures of one dispatch, as `places` in the shader holds.
pub(crate) const PER_DISPATCH: u32 = 16;

/// The sRGB grey of a cell that was not read, seen under a ceiling.
pub const HIDDEN_GREY: u8 = 104;

/// The linear light that finishes to [`HIDDEN_GREY`] with the exposure and tone curve of `path`.
fn hidden_linear(path: &trace::PathSettings) -> f32 {
    static SHOULDER: OnceLock<[f32; 255]> = OnceLock::new();
    static PLAIN: OnceLock<[f32; 255]> = OnceLock::new();
    let kept = match path.tone {
        trace::Tone::None => &PLAIN,
        trace::Tone::Shoulder => &SHOULDER,
    };
    let steps = kept.get_or_init(|| trace::byte_steps(path.tone));
    // The middle of the values of the byte, before the exposure.
    let at = usize::from(HIDDEN_GREY);
    (steps[at - 1] + steps[at]) / 2.0 / path.exposure.exp2()
}

/// The image rows of the first dispatch of a watched picture, before one is timed.
const FIRST_BAND: u32 = 64;

/// The most rays per pixel; more than [`QUICK_RAYS`] are for reference pictures.
const MOST_RAYS: u32 = 256;

/// The sixteenth of a pixel, across and down, of each of the 16 rays: every column and row of
/// sixteenths once, four in every quarter of the pixel, no two close and on no regular lattice.
/// The first four are a rotated grid of their own.
const SPOTS: [[u32; 2]; 16] = [
    [5, 1],
    [14, 6],
    [1, 9],
    [10, 14],
    [7, 7],
    [12, 10],
    [6, 13],
    [11, 4],
    [3, 5],
    [15, 3],
    [4, 8],
    [9, 11],
    [0, 12],
    [8, 2],
    [2, 0],
    [13, 15],
];

/// What flat light is finished with, and the sky behind it: the sun of noon, no exposure and no
/// tone curve.
pub fn flat_light() -> trace::PathSettings {
    trace::PathSettings {
        sun: trace::sun_at_time(6000.0),
        exposure: 0.0,
        tone: trace::Tone::None,
        ..trace::PathSettings::default()
    }
}

/// Where in its pixel the ray of sub-picture `k` of `of` goes. Above 16 rays, each group of 16
/// takes another place inside the sixteenths.
fn place(k: u32, of: u32) -> [f32; 2] {
    if of <= 1 {
        return [0.5; 2];
    }
    let spot = SPOTS[k as usize % SPOTS.len()];
    if of <= QUICK_RAYS {
        return spot.map(|s| (s as f32 + 0.5) / 16.0);
    }
    let fine = SPOTS[(k / 16) as usize % SPOTS.len()];
    [0, 1].map(|a| ((spot[a] * 16 + fine[a]) as f32 + 0.5) / 256.0)
}

/// Fails unless `rays` is a number of rays per pixel that can be drawn.
pub(crate) fn check_rays(rays: u32) -> Result<(), String> {
    if rays == 0 || rays > MOST_RAYS {
        return Err(format!("the rays per pixel must be 1 to {MOST_RAYS}"));
    }
    Ok(())
}

/// The part of a quick picture one dispatch draws.
pub(crate) struct Part {
    /// The sub-pictures it adds, at most [`PER_DISPATCH`]; from 0 the sum starts anew.
    pub subs: Range<u32>,
    /// The rays per pixel of the whole picture.
    pub of: u32,
    /// The image rows, from a multiple of 8.
    pub rows: Range<u32>,
}

/// What a quick light draw needs beside the scene and the camera.
pub(crate) struct QuickBuffers {
    light: wgpu::Buffer,
    /// The places in the pixel of the sub-pictures of a dispatch.
    places: wgpu::Buffer,
    /// Three `f32` of linear light per pixel (more for the game's own light).
    pub linear: wgpu::Buffer,
}

impl QuickBuffers {
    /// Buffers for pictures of `size`.
    pub fn new(device: &wgpu::Device, size: [u32; 2]) -> Result<QuickBuffers, String> {
        QuickBuffers::with_floats(device, size, 3)
    }

    /// Buffers for pictures of `size` with `floats` numbers per pixel.
    pub fn with_floats(
        device: &wgpu::Device,
        size: [u32; 2],
        floats: u32,
    ) -> Result<QuickBuffers, String> {
        let bytes = u64::from(size[0]) * u64::from(size[1]) * u64::from(floats) * 4;
        let limits = device.limits();
        crate::albedo::limit_error(
            "the buffer of linear light",
            bytes,
            limits
                .max_storage_buffer_binding_size
                .min(limits.max_buffer_size),
        )?;
        let buffer = |label: &str, size: u64, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        Ok(QuickBuffers {
            light: buffer(
                "quick light",
                size_of::<LightParams>() as u64,
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            ),
            places: buffer(
                "quick places",
                u64::from(PER_DISPATCH) * 16,
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            ),
            linear: buffer(
                "quick picture",
                bytes,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            ),
        })
    }

    /// Puts the sun of `path` and what `part` says on the card; with `lamps`, lamps light the
    /// surfaces near them. `flat` asks for flat light, whose `path` is [`flat_light`].
    pub fn write_light(
        &self,
        queue: &wgpu::Queue,
        path: &trace::PathSettings,
        lamps: bool,
        part: &Part,
        flat: bool,
        sky_at: SkyAt,
    ) -> Result<(), String> {
        if !path.exposure.is_finite() {
            return Err("the exposure must be finite".to_string());
        }
        // The quick shader reads no seed, so its low word says flat light.
        let subs = (part.subs.start, part.subs.end);
        let mut light = light_params(path, u64::from(flat), subs, lamps, sky_at)?;
        light.row0 = part.rows.start;
        queue.write_buffer(&self.light, 0, bytemuck::bytes_of(&light));
        let mut places = [[0.0f32; 4]; PER_DISPATCH as usize];
        for (at, k) in places.iter_mut().zip(part.subs.clone()) {
            let [x, y] = place(k, part.of);
            *at = [x, y, 0.0, 0.0];
        }
        places[0][2] = hidden_linear(path);
        places[0][3] = f32::from(u8::from(part.of > 1));
        queue.write_buffer(&self.places, 0, bytemuck::cast_slice(&places));
        Ok(())
    }

    /// The bind group of the quick light pipeline of a scene.
    pub fn bind_group(
        &self,
        bound: &private::Bound<'_>,
        pipeline: &wgpu::ComputePipeline,
        camera: &wgpu::Buffer,
        more: &[wgpu::BindGroupEntry<'_>],
    ) -> wgpu::BindGroup {
        fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry { binding, resource }
        }
        let mut entries = vec![
            entry(0, camera.as_entire_binding()),
            entry(1, bound.words.as_entire_binding()),
            entry(2, bound.pages[0].as_entire_binding()),
            entry(3, bound.pages[1].as_entire_binding()),
            entry(4, bound.pages[2].as_entire_binding()),
            entry(5, bound.pages[3].as_entire_binding()),
            entry(6, wgpu::BindingResource::TextureView(bound.atlas)),
            entry(7, self.linear.as_entire_binding()),
            entry(8, self.places.as_entire_binding()),
            entry(9, self.light.as_entire_binding()),
        ];
        entries.extend_from_slice(more);
        bound.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("quick"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        })
    }
}

/// Draws `camera` in quick light: the sun of `path`, an ambient sky and the glow of lamps, finished
/// with its exposure and tone curve like path samples; `width * height * 3` RGB bytes. One ray per
/// pixel, the same every time. `ViewImage::draw_quick` draws the same without a read-back.
pub fn render_quick(
    scene: &impl Traceable,
    camera: &CameraParams,
    path: &trace::PathSettings,
) -> Result<Vec<u8>, String> {
    render_quick_rays(scene, camera, path, 1)
}

/// [`render_quick`] with `rays` rays per pixel, whose linear light is averaged.
/// `ViewImage::refine_quick` arrives at the same picture.
pub fn render_quick_rays(
    scene: &impl Traceable,
    camera: &CameraParams,
    path: &trace::PathSettings,
    rays: u32,
) -> Result<Vec<u8>, String> {
    // One sub-picture for each submission, so that none runs long.
    render_stepped(scene, camera, path, rays, 1, false)
}

/// [`render_quick_rays`] in flat light ([`flat_light`]).
pub fn render_flat_rays(
    scene: &impl Traceable,
    camera: &CameraParams,
    rays: u32,
) -> Result<Vec<u8>, String> {
    render_stepped(scene, camera, &flat_light(), rays, 1, true)
}

/// [`render_quick_rays`] with `step` sub-pictures (1 to 16) in each dispatch, for checks that the
/// cut does not show in the picture.
#[doc(hidden)]
pub fn render_quick_stepped(
    scene: &impl Traceable,
    camera: &CameraParams,
    path: &trace::PathSettings,
    rays: u32,
    step: u32,
) -> Result<Vec<u8>, String> {
    render_stepped(scene, camera, path, rays, step, false)
}

/// The linear light of [`render_quick_rays`], `width * height * 3` sums over the rays, drawn in
/// dispatches of about [`WINDOW_TARGET_SECONDS`] that are each waited for, so that a window on the
/// card draws between them; `None` when `watch` cancels.
pub fn render_quick_linear(
    scene: &impl Traceable,
    camera: &CameraParams,
    path: &trace::PathSettings,
    rays: u32,
    watch: &dyn trace::Watch,
) -> Result<Option<Vec<f32>>, String> {
    draw_sums(scene, camera, path, rays, 1, false, Some(watch))
}

fn render_stepped(
    scene: &impl Traceable,
    camera: &CameraParams,
    path: &trace::PathSettings,
    rays: u32,
    step: u32,
    flat: bool,
) -> Result<Vec<u8>, String> {
    let linear = draw_sums(scene, camera, path, rays, step, flat, None)?
        .ok_or("the picture was cancelled")?;
    let [width, height] = camera.size;
    Ok(trace::finish_path(width, height, &linear, rays, path)?
        .image
        .rgb)
}

/// The sums of `rays` sub-pictures in quick light, `step` of them in a dispatch.
fn draw_sums(
    scene: &impl Traceable,
    camera: &CameraParams,
    path: &trace::PathSettings,
    rays: u32,
    step: u32,
    flat: bool,
    watch: Option<&dyn trace::Watch>,
) -> Result<Option<Vec<f32>>, String> {
    let shader = Shader {
        pipeline: scene.quick_pipeline()?,
        floats: 3,
        more: &[],
        flat,
        lamps: scene.bound().aims,
    };
    draw_rays(scene, camera, path, &shader, rays, step, watch)
}

/// A pipeline that draws pictures as quick light does, and what it needs beside it.
pub(crate) struct Shader<'a> {
    pub pipeline: &'a wgpu::ComputePipeline,
    /// The numbers per pixel it writes.
    pub floats: u32,
    /// The bindings it has beside those of quick light.
    pub more: &'a [wgpu::BindGroupEntry<'a>],
    pub flat: bool,
    /// Lamps light the surfaces near them.
    pub lamps: bool,
}

/// The numbers of `rays` sub-pictures, `step` of them in a dispatch. With `watch` a dispatch draws
/// a band of rows, is waited for and reported, and the draw can be cancelled before the next.
pub(crate) fn draw_rays(
    scene: &impl Traceable,
    camera: &CameraParams,
    path: &trace::PathSettings,
    shader: &Shader<'_>,
    rays: u32,
    step: u32,
    watch: Option<&dyn trace::Watch>,
) -> Result<Option<Vec<f32>>, String> {
    let [width, height] = camera.size;
    if width == 0 || height == 0 {
        return Err("the size must not be zero".to_string());
    }
    check_rays(rays)?;
    let bound = scene.bound();
    let device = bound.device;
    let pipeline = shader.pipeline;
    let quick = QuickBuffers::with_floats(device, camera.size, shader.floats)?;
    let cam = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("camera"),
        contents: bytemuck::bytes_of(camera),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let size = quick.linear.size();
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let group = quick.bind_group(&bound, pipeline, &cam, shader.more);
    let step = step.clamp(1, PER_DISPATCH);
    let mut band = match watch {
        Some(_) => FIRST_BAND.min(height),
        None => height,
    };
    let pixels = u64::from(width) * u64::from(height);
    let total = pixels * u64::from(rays);
    if let Some(watch) = watch {
        watch.progress(0, total);
    }
    for k in (0..rays).step_by(step as usize) {
        let mut row = 0;
        while row < height {
            if watch.is_some_and(|w| w.cancelled()) {
                return Ok(None);
            }
            let part = Part {
                subs: k..(k + step).min(rays),
                of: rays,
                rows: row..row.saturating_add(band).min(height),
            };
            let rows = part.rows.end - part.rows.start;
            quick.write_light(
                bound.queue,
                path,
                shader.lamps,
                &part,
                shader.flat,
                bound.sky_at,
            )?;
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(width.div_ceil(8), rows.div_ceil(8), 1);
            }
            let started = Instant::now();
            bound.queue.submit([encoder.finish()]);
            row = part.rows.end;
            if let Some(watch) = watch {
                crate::wait::wait(device, bound.queue)?;
                let per_row = started.elapsed().as_secs_f64() / f64::from(rows);
                // Bands start at multiples of 8, as the dispatches do.
                let fits = (WINDOW_TARGET_SECONDS / per_row.max(1e-9)) as u32;
                band = fits.clamp(1, height).next_multiple_of(8);
                let done = u64::from(k) * pixels
                    + u64::from(row) * u64::from(width) * u64::from(part.subs.end - k);
                watch.progress(done, total);
            }
        }
    }
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(&quick.linear, 0, &readback, 0, size);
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
    let linear: Vec<f32> = bytemuck::cast_slice(&view).to_vec();
    drop(view);
    readback.unmap();
    Ok(Some(linear))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_places_are_spread_over_the_pixel() {
        assert_eq!(place(0, 1), [0.5, 0.5]);
        for of in [16, 256] {
            let places: Vec<[f32; 2]> = (0..of).map(|k| place(k, of)).collect();
            for quarter in 0..4 {
                let inside = places
                    .iter()
                    .filter(|p| u32::from(p[0] >= 0.5) + 2 * u32::from(p[1] >= 0.5) == quarter);
                assert_eq!(
                    inside.count() as u32,
                    of / 4,
                    "{of} rays, quarter {quarter}"
                );
            }
            // Every column and every row of an even cut holds one.
            for axis in 0..2 {
                let mut cells: Vec<u32> = places
                    .iter()
                    .map(|p| (p[axis] * of.min(16) as f32) as u32)
                    .collect();
                cells.sort_unstable();
                cells.dedup();
                assert_eq!(cells.len(), 16);
            }
        }
        // The first four alone have one in each quarter, and no two share a column or a row.
        let four: Vec<[u32; 2]> = SPOTS[..4].to_vec();
        for axis in 0..2 {
            let mut quarters: Vec<u32> = four.iter().map(|s| s[axis] / 4).collect();
            quarters.sort_unstable();
            assert_eq!(quarters, [0, 1, 2, 3]);
            assert_eq!(four.iter().map(|s| s[axis] * 2 + 1).sum::<u32>(), 4 * 16);
        }
        let mut quadrants: Vec<[u32; 2]> = four.iter().map(|s| s.map(|v| v / 8)).collect();
        quadrants.sort_unstable();
        assert_eq!(quadrants, [[0, 0], [0, 1], [1, 0], [1, 1]]);
    }
}
