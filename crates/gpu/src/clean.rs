//! A filter on the card that takes the noise out of path traced pictures and leaves textures,
//! edges and shadows (`shaders/guides.wgsl`, `shaders/clean.wgsl`). It does less the less noise a
//! pixel has, so that with more samples the picture goes to the same end as without it.

use std::time::Instant;

use crate::albedo::{build_entry_pipeline, limit_error};
use crate::path::{LightParams, light_params};
use crate::scene::Traceable;
use crate::session::PathSession;

/// The filter's passes.
const CLEAN_WGSL: &str = include_str!("shaders/clean.wgsl");

/// Window rows around a band that the passes reach into: 2, 3 and the rounds' 62.
const BORDER: u32 = 72;
/// The most pixels of a window: larger pictures are cleaned in bands.
const WINDOW_PIXELS: u64 = 4_500_000;
/// Window rows of guides in one dispatch, so that no dispatch runs long.
const GUIDE_ROWS: u32 = 128;
/// Bytes per window pixel of the guides and of a pixel between the passes.
const GUIDE_BYTES: u64 = 32;
const PIXEL_BYTES: u64 = 32;
/// `most` of `clean.wgsl` as usual: more than any light, so that all that is cut comes back.
const ALL_BACK: f32 = 1e30;
/// The distances between neighbours of the rounds.
const STEPS: [u32; 5] = [1, 2, 4, 8, 16];

/// The uniform of a pass; matches `CleanU` in `clean.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct CleanParams {
    size: [u32; 2],
    top: u32,
    split: u32,
    above: u32,
    below: u32,
    step: u32,
    first: u32,
    end: u32,
    spread: u32,
    most: f32,
    beams: u32,
}

/// The milliseconds the last cleaning took.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CleanTimes {
    /// Guides; 0 when those of the view were kept.
    pub guides_ms: f64,
    /// The filter.
    pub filter_ms: f64,
}

/// The pipelines of `clean.wgsl`.
#[derive(Clone)]
struct Passes {
    prepare: wgpu::ComputePipeline,
    dots: wgpu::ComputePipeline,
    pool: wgpu::ComputePipeline,
    round: wgpu::ComputePipeline,
    finish: wgpu::ComputePipeline,
}

impl Passes {
    fn new(device: &wgpu::Device) -> Result<Passes, String> {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("clean"),
            source: wgpu::ShaderSource::Wgsl(CLEAN_WGSL.into()),
        });
        let pipeline = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("clean"),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let passes = Passes {
            prepare: pipeline("prepare"),
            dots: pipeline("dots"),
            pool: pipeline("pool"),
            round: pipeline("smooth_round"),
            finish: pipeline("finish"),
        };
        if let Some(e) = pollster::block_on(scope.pop()) {
            return Err(format!("the noise filter's shader is not valid: {e}"));
        }
        Ok(passes)
    }
}

/// The pipelines of the noise filter for one scene, built once.
#[derive(Clone)]
pub struct CleanPipelines {
    guides: wgpu::ComputePipeline,
    passes: Passes,
}

/// The pipelines of `scene`, built if they are not yet.
fn pipelines(scene: &impl Traceable) -> Result<CleanPipelines, String> {
    let bound = scene.bound();
    if let Some(built) = bound.clean.get() {
        return Ok(built.clone());
    }
    let guides = build_entry_pipeline(
        bound.device,
        "guides",
        bound.guides,
        "guides_main",
        bound.page_shift,
    )?;
    let passes = Passes::new(bound.device)?;
    let built = CleanPipelines { guides, passes };
    Ok(bound.clean.get_or_init(|| built).clone())
}

/// The passes of `clean.wgsl` and their buffers for windows of at most `window` rows.
struct Filter {
    device: wgpu::Device,
    queue: wgpu::Queue,
    passes: Passes,
    /// One uniform per round, the first also for the other passes.
    params: [wgpu::Buffer; 5],
    guides: wgpu::Buffer,
    pixels: [wgpu::Buffer; 2],
    out: wgpu::Buffer,
    width: u32,
    height: u32,
    /// The image rows a window writes, but for the last.
    band: u32,
    window: u32,
    /// The rounds of the filter, 3 to 5.
    rounds: usize,
    /// `most` of `clean.wgsl`.
    most: f32,
    /// 1 when the render has sunbeams.
    beams: u32,
}

/// The rows of the picture one window writes and reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Window {
    top: u32,
    rows: u32,
    /// The image rows written.
    first: u32,
    end: u32,
}

/// The band and window heights for a picture, at most `pixels` pixels a window.
fn band_of(width: u32, height: u32, pixels: u64) -> (u32, u32) {
    let fit = (pixels / u64::from(width.max(1))).min(u64::from(u32::MAX)) as u32;
    if height <= fit {
        return (height, height);
    }
    let band = fit.saturating_sub(2 * BORDER).max(8);
    (band, (band + 2 * BORDER).min(height))
}

/// The windows of a picture of `height` rows.
fn windows(height: u32, band: u32) -> impl Iterator<Item = Window> {
    (0..height).step_by(band.max(1) as usize).map(move |first| {
        let end = first.saturating_add(band).min(height);
        let top = if band >= height {
            0
        } else {
            first.saturating_sub(BORDER)
        };
        let bottom = end.saturating_add(BORDER).min(height);
        Window {
            top,
            rows: bottom - top,
            first,
            end,
        }
    })
}

impl Filter {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        passes: Passes,
        [width, height]: [u32; 2],
        window_pixels: u64,
    ) -> Result<Filter, String> {
        if width == 0 || height == 0 {
            return Err("the size must not be zero".to_string());
        }
        let limits = device.limits();
        let max_buffer = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);
        let window_pixels = window_pixels.min(max_buffer / GUIDE_BYTES.max(PIXEL_BYTES));
        let (band, window) = band_of(width, height, window_pixels);
        let pixels = u64::from(width) * u64::from(height);
        let in_window = u64::from(width) * u64::from(window);
        limit_error("the cleaned picture", pixels * 12, max_buffer)?;
        limit_error(
            "the noise filter's buffer",
            in_window * PIXEL_BYTES,
            max_buffer,
        )?;
        let buffer = |label: &str, size: u64, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let storage = wgpu::BufferUsages::STORAGE;
        let both = storage | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST;
        Ok(Filter {
            device: device.clone(),
            queue: queue.clone(),
            passes,
            params: std::array::from_fn(|_| {
                buffer(
                    "clean",
                    size_of::<CleanParams>() as u64,
                    wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                )
            }),
            guides: buffer("guides", in_window * GUIDE_BYTES, both),
            pixels: std::array::from_fn(|_| buffer("clean pixels", in_window * PIXEL_BYTES, both)),
            out: buffer("cleaned", pixels * 12, both),
            width,
            height,
            band,
            window,
            rounds: STEPS.len(),
            most: ALL_BACK,
            beams: 0,
        })
    }

    /// Cleans one window: the guides of its rows must be in `guides`. The image rows above
    /// `split` have `above` samples, the others `below`.
    fn run(
        &self,
        window: Window,
        (split, above, below): (u32, u32, u32),
        camera: &wgpu::Buffer,
        sums: &wgpu::Buffer,
        flags: &wgpu::Buffer,
    ) -> Result<(), String> {
        for (buffer, step) in self.params.iter().zip(STEPS) {
            let params = CleanParams {
                size: [self.width, window.rows],
                top: window.top,
                split,
                above,
                below,
                step,
                first: window.first - window.top,
                end: window.end - window.top,
                spread: STEPS[self.rounds - 3],
                most: self.most,
                beams: self.beams,
            };
            self.queue
                .write_buffer(buffer, 0, bytemuck::bytes_of(&params));
        }
        let [a, b] = &self.pixels;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut pass =
            |pipeline: &wgpu::ComputePipeline, entries: &[(u32, &wgpu::Buffer)], rows: u32| {
                let entries: Vec<wgpu::BindGroupEntry<'_>> = entries
                    .iter()
                    .map(|&(binding, buffer)| wgpu::BindGroupEntry {
                        binding,
                        resource: buffer.as_entire_binding(),
                    })
                    .collect();
                let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("clean"),
                    layout: &pipeline.get_bind_group_layout(0),
                    entries: &entries,
                });
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(self.width.div_ceil(8), rows.div_ceil(8), 1);
            };
        let first = &self.params[0];
        let guides = &self.guides;
        let passes = &self.passes;
        pass(
            &passes.prepare,
            &[
                (0, camera),
                (1, first),
                (2, sums),
                (3, flags),
                (4, guides),
                (6, a),
            ],
            window.rows,
        );
        let around = |params, from, to| [(0, camera), (1, params), (4, guides), (5, from), (6, to)];
        pass(&passes.dots, &around(first, a, b), window.rows);
        pass(&passes.pool, &around(first, b, a), window.rows);
        for (i, params) in self.params.iter().take(self.rounds).enumerate() {
            let (from, to) = if i % 2 == 0 { (a, b) } else { (b, a) };
            pass(&passes.round, &around(params, from, to), window.rows);
        }
        pass(
            &passes.finish,
            &[
                (0, camera),
                (1, first),
                (2, sums),
                (3, flags),
                (4, guides),
                (5, if self.rounds % 2 == 1 { b } else { a }),
                (7, &self.out),
            ],
            window.end - window.first,
        );
        self.queue.submit([encoder.finish()]);
        crate::wait::wait(&self.device, &self.queue)
    }

    /// The cleaned picture, on the scale of the sums.
    fn read(&self) -> Result<Vec<f32>, String> {
        let size = self.out.size();
        let back = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.out, 0, &back, 0, size);
        self.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        back.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        crate::wait::wait_mapped(&self.device, &rx)?;
        let view = back
            .slice(..)
            .get_mapped_range()
            .map_err(|e| e.to_string())?;
        Ok(bytemuck::cast_slice(&view).to_vec())
    }
}

/// The noise filter for path sessions of one size on one scene: its guides, buffers and result.
pub struct Cleaner {
    filter: Filter,
    guides: wgpu::ComputePipeline,
    light: wgpu::Buffer,
    /// The session's view whose guides are held, when the whole picture is one window.
    guides_of: Option<u64>,
}

impl Cleaner {
    /// A filter for pictures of `size` of `scene`.
    pub fn new(scene: &impl Traceable, size: [u32; 2]) -> Result<Cleaner, String> {
        let CleanPipelines { guides, passes } = pipelines(scene)?;
        let bound = scene.bound();
        let filter = Filter::new(bound.device, bound.queue, passes, size, WINDOW_PIXELS)?;
        let light = bound.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("guides light"),
            size: size_of::<LightParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Ok(Cleaner {
            filter,
            guides,
            light,
            guides_of: None,
        })
    }

    /// Smooths in `rounds` rounds, 3 to 5 (the usual), which reach 14, 30 or 62 pixels.
    pub fn set_rounds(&mut self, rounds: usize) {
        self.filter.rounds = rounds.clamp(3, STEPS.len());
    }

    /// Gives a pixel back at most `most` times its own smoothed light of what was cut off dots
    /// around it. Without this all of it comes back, which keeps the mean light but can show a
    /// rare bright hit on a dark surface as a soft spot.
    pub fn limit_given_back(&mut self, most: f32) {
        self.filter.most = most;
    }

    /// The bytes of the filter's buffers on the card.
    pub fn card_bytes(&self) -> u64 {
        let [a, b] = &self.filter.pixels;
        self.filter.guides.size() + a.size() + b.size() + self.filter.out.size()
    }

    /// Cleans what `session`, a session on `scene`, has now. In the middle of a pass each row has
    /// the samples it got; rows without a sample are not to be shown.
    pub fn run(
        &mut self,
        scene: &impl Traceable,
        session: &PathSession,
    ) -> Result<CleanTimes, String> {
        let [width, height] = [self.filter.width, self.filter.height];
        if session.size() != [width, height] {
            return Err("the session's image has another size".to_string());
        }
        let (done, split) = (session.samples(), session.next_row());
        let above = if split == 0 {
            done
        } else {
            done + session.pass_samples()
        };
        let whole = self.filter.band >= height;
        let fresh = !whole || self.guides_of != Some(session.view());
        let mut times = CleanTimes::default();
        self.filter.beams = u32::from(session.settings().sunbeams > 0.0);
        for window in windows(height, self.filter.band) {
            // Rows without a sample below the split need nothing.
            if done == 0 && window.first >= split {
                break;
            }
            if fresh {
                let started = Instant::now();
                self.draw_guides(scene, session, window)?;
                times.guides_ms += started.elapsed().as_secs_f64() * 1000.0;
            }
            let started = Instant::now();
            self.filter.run(
                window,
                (split, above, done),
                session.camera_buffer(),
                session.sums_buffer(),
                session.flags_buffer(),
            )?;
            times.filter_ms += started.elapsed().as_secs_f64() * 1000.0;
        }
        self.guides_of = whole.then(|| session.view());
        Ok(times)
    }

    /// The guides of the rows of `window`.
    fn draw_guides(
        &self,
        scene: &impl Traceable,
        session: &PathSession,
        window: Window,
    ) -> Result<(), String> {
        debug_assert!(window.rows <= self.filter.window);
        let device = &self.filter.device;
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let bound = scene.bound();
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("guides"),
            layout: &self.guides.get_bind_group_layout(0),
            entries: &[
                entry(0, session.camera_buffer().as_entire_binding()),
                entry(1, bound.words.as_entire_binding()),
                entry(2, bound.pages[0].as_entire_binding()),
                entry(3, bound.pages[1].as_entire_binding()),
                entry(4, bound.pages[2].as_entire_binding()),
                entry(5, bound.pages[3].as_entire_binding()),
                entry(6, wgpu::BindingResource::TextureView(bound.atlas)),
                entry(9, self.light.as_entire_binding()),
                entry(10, self.filter.guides.as_entire_binding()),
            ],
        });
        let mut row = 0;
        while row < window.rows {
            // `first` is the window's top row and `end` its height (see `guides.wgsl`).
            let mut params = light_params(
                session.settings(),
                session.seed(),
                (window.top, window.rows),
                false,
                bound.sky_at,
            )?;
            params.row0 = row;
            self.filter
                .queue
                .write_buffer(&self.light, 0, bytemuck::bytes_of(&params));
            let rows = GUIDE_ROWS.min(window.rows - row);
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&self.guides);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(self.filter.width.div_ceil(8), rows.div_ceil(8), 1);
            }
            self.filter.queue.submit([encoder.finish()]);
            crate::wait::wait(device, &self.filter.queue)?;
            row += rows;
        }
        Ok(())
    }

    /// The cleaned picture, three values per pixel on the scale of the session's sums.
    pub(crate) fn output(&self) -> &wgpu::Buffer {
        &self.filter.out
    }

    /// Reads the cleaned picture: three values per pixel, on the scale of the session's sums.
    pub fn read(&self) -> Result<Vec<f32>, String> {
        self.filter.read()
    }
}

#[cfg(test)]
#[path = "clean_tests.rs"]
mod tests;
