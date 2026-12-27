//! A path render on the GPU as a session: batches of some rows and samples are added to sums that
//! stay on the GPU until they are read.

use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use wgpu::util::DeviceExt;

use crate::albedo::limit_error;
use crate::camera::CameraParams;
use crate::path::{PathSums, SkyAt, light_params};
use crate::scene::Traceable;

/// The time a batch of a window should take, in seconds: half of the 20 ms a window can wait
/// without stuttering, as the rows inside a group of strips differ in cost.
pub const WINDOW_TARGET_SECONDS: f64 = 0.010;

/// The height of a strip in rows: the workgroup height of the path shader.
const STRIP: u32 = 8;

/// The most strips without a measurement in one batch, as their cost is a guess.
const MAX_UNMEASURED: usize = 8;

/// Chooses the rows and samples of the timed batches from the times of earlier batches.
struct Planner {
    /// Seconds per sample of each strip of this view; `None` before it was measured.
    strips: Vec<Option<f64>>,
    /// The dearest strip of an earlier view.
    carried: Option<f64>,
}

impl Planner {
    fn new(strips: usize) -> Planner {
        Planner {
            strips: vec![None; strips],
            carried: None,
        }
    }

    /// Records that `count` strips from `first` took `seconds` for `samples` samples; the time is
    /// spread evenly over the strips and replaces what was known.
    fn measured(&mut self, first: usize, count: usize, samples: u32, seconds: f64) {
        let each = seconds / f64::from(samples) / count as f64;
        for strip in &mut self.strips[first..first + count] {
            *strip = Some(each);
        }
    }

    /// The dearest strip measured in this view.
    fn measured_dearest(&self) -> Option<f64> {
        self.strips.iter().flatten().copied().reduce(f64::max)
    }

    /// The samples of a new pass, with `left` (at least 1) samples left to add: as many as let the
    /// whole image fit in one batch, and 1 while a strip is unmeasured.
    fn pass_samples(&self, target: f64, left: u32) -> u32 {
        let image: Option<f64> = self.strips.iter().copied().sum();
        match image {
            // The cast saturates.
            Some(seconds) => ((target / seconds) as u32).clamp(1, left),
            None => 1,
        }
    }

    /// The number of strips, at least one, of a batch of `samples` samples that starts at strip
    /// `first`.
    fn batch_strips(&self, first: usize, samples: u32, target: f64) -> usize {
        let dearest = self.measured_dearest().into_iter().chain(self.carried);
        let dearest = dearest.reduce(f64::max);
        let (mut taken, mut unmeasured, mut sum) = (0, 0, 0.0);
        for strip in &self.strips[first..] {
            if strip.is_none() {
                // With nothing known at all, one strip finds out.
                if unmeasured == MAX_UNMEASURED || (dearest.is_none() && taken > 0) {
                    break;
                }
                unmeasured += 1;
            }
            sum += strip.or(dearest).unwrap_or(0.0) * f64::from(samples);
            if taken > 0 && sum > target {
                break;
            }
            taken += 1;
        }
        taken
    }

    /// Forgets the strips for a new view, keeping the dearest as the estimate for them.
    fn reset(&mut self) {
        self.carried = self.measured_dearest().or(self.carried);
        self.strips.fill(None);
    }
}

/// What one batch of a [`PathSession`] did.
#[derive(Debug, Clone, PartialEq)]
pub struct PathBatch {
    /// The image rows it covered.
    pub rows: Range<u32>,
    /// The samples it added to each pixel of these rows.
    pub samples: Range<u32>,
    /// The time from the submission to the end of the wait, in seconds.
    pub seconds: f64,
}

/// A path render on the GPU whose sums stay there between batches.
///
/// It works in passes: a pass adds the same number of samples to every row, from the top down, in
/// one or more batches. How the batches are cut does not change which samples a pixel gets, or
/// their order.
///
/// The sums are the same to the last bit only while the GPU runs the same compiled code. Beside a
/// window, a driver was seen to give two results for the same dispatch of the same pipeline on the
/// same sums: most of the pixels that differ do so in the last places of the `f32` sum, and a few
/// paths then take another turn.
pub struct PathSession {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    bind_group: wgpu::BindGroup,
    camera: wgpu::Buffer,
    light: wgpu::Buffer,
    sums: wgpu::Buffer,
    flags: wgpu::Buffer,
    /// Built with sunbeams: the pipeline has their code and `flags` room for their sums.
    beams: bool,
    size: [u32; 2],
    path: trace::PathSettings,
    seed: u64,
    aim: bool,
    /// Where the scene's sky pictures are, see [`crate::path::light_params`].
    sky_at: SkyAt,
    /// Samples every pixel has.
    done: u32,
    /// The first row the pass in progress has not covered; 0 between passes.
    next_row: u32,
    /// The samples of the pass in progress.
    pass_samples: u32,
    batches: u32,
    planner: Planner,
    /// A number of this session's present view, unlike that of any other.
    view: u64,
}

/// A new number for a view of a session.
fn new_view() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl PathSession {
    /// A session of `camera` on `scene` with no samples yet; aimed emitter rays are on or off as
    /// the scene has them now.
    pub fn new(
        scene: &impl Traceable,
        camera: &CameraParams,
        path: &trace::PathSettings,
        seed: u64,
    ) -> Result<PathSession, String> {
        let [width, height] = camera.size;
        if width == 0 || height == 0 {
            return Err("the size must not be zero".to_string());
        }
        let beams = path.sunbeams > 0.0;
        let pipeline = scene.path_pipeline(beams, path.vibrant)?.clone();
        let bound = scene.bound();
        let device = bound.device.clone();
        let pixels = u64::from(width) * u64::from(height);
        let limits = device.limits();
        let max_buffer = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);
        limit_error("the sum buffer", pixels * 12, max_buffer)?;

        let cam = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("camera"),
            contents: bytemuck::bytes_of(camera),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let light = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("light"),
            size: std::mem::size_of::<crate::path::LightParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let storage = |label: &str, size: u64| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_SRC
                    | wgpu::BufferUsages::COPY_DST,
                // New buffers are zeroed: the sums start at 0.
                mapped_at_creation: false,
            })
        };
        let sums = storage("sums", pixels * 12);
        // Per pixel a word of flags; behind them all the sum of the squared luminances of its
        // samples; with sunbeams, behind those their three sums.
        let flag_bytes = pixels * if beams { 20 } else { 8 };
        limit_error("the flag buffer", flag_bytes, max_buffer)?;
        let flags = storage("flags", flag_bytes);
        let bind_group = bind(&bound, &pipeline, [&cam, &sums, &flags, &light]);
        Ok(PathSession {
            queue: bound.queue.clone(),
            aim: bound.aims,
            sky_at: bound.sky_at,
            device,
            beams,
            pipeline,
            bind_group,
            camera: cam,
            light,
            sums,
            flags,
            size: camera.size,
            path: *path,
            seed,
            done: 0,
            next_row: 0,
            pass_samples: 0,
            batches: 0,
            planner: Planner::new(height.div_ceil(STRIP) as usize),
            view: new_view(),
        })
    }

    /// Binds the buffers of `scene` anew, keeping the samples: for a scene whose buffers may have
    /// changed, such as a [`crate::RegionScene`] after adding regions. It must be the scene of the
    /// session, showing the same blocks.
    pub fn rebind(&mut self, scene: &impl Traceable) -> Result<(), String> {
        // Regions added since may have brought stained surfaces.
        self.pipeline = scene.path_pipeline(self.beams, self.path.vibrant)?.clone();
        let buffers = [&self.camera, &self.sums, &self.flags, &self.light];
        let bound = scene.bound();
        self.bind_group = bind(&bound, &self.pipeline, buffers);
        self.sky_at = bound.sky_at;
        Ok(())
    }

    /// Samples every pixel has.
    pub fn samples(&self) -> u32 {
        self.done
    }

    /// The first row the pass in progress has not covered; 0 between passes. The rows above it
    /// have the samples of the pass on top of [`PathSession::samples`].
    pub fn next_row(&self) -> u32 {
        self.next_row
    }

    pub(crate) fn size(&self) -> [u32; 2] {
        self.size
    }

    /// The light, exposure and tone curve of the session.
    pub(crate) fn settings(&self) -> &trace::PathSettings {
        &self.path
    }

    /// The samples of the pass in progress; without meaning between passes.
    pub(crate) fn pass_samples(&self) -> u32 {
        self.pass_samples
    }

    /// The sums on the GPU, three `f32` per pixel, rows from the top.
    pub(crate) fn sums_buffer(&self) -> &wgpu::Buffer {
        &self.sums
    }

    pub(crate) fn camera_buffer(&self) -> &wgpu::Buffer {
        &self.camera
    }

    /// The flags and, behind them, the sums of squares (see `path.wgsl`).
    pub(crate) fn flags_buffer(&self) -> &wgpu::Buffer {
        &self.flags
    }

    pub(crate) fn seed(&self) -> u64 {
        self.seed
    }

    pub(crate) fn view(&self) -> u64 {
        self.view
    }

    /// Adds the next batch and waits for it: `rows` rows (rounded up to a multiple of 8, cut at
    /// the bottom) from the next row of the pass. A new pass takes `samples` samples; in the middle
    /// of a pass `samples` must be the pass's.
    pub fn add(&mut self, rows: u32, samples: u32) -> Result<PathBatch, String> {
        if rows == 0 || samples == 0 {
            return Err("the rows and samples of a batch must be at least 1".to_string());
        }
        if self.next_row != 0 && samples != self.pass_samples {
            return Err(format!(
                "the pass in progress has {} samples, not {samples}",
                self.pass_samples
            ));
        }
        let [width, height] = self.size;
        let first = self.next_row;
        let end = first
            .saturating_add(rows.div_ceil(STRIP).saturating_mul(STRIP))
            .min(height);
        let sample_end = self
            .done
            .checked_add(samples)
            .ok_or("too many samples per pixel")?;
        let samples_of = (self.done, sample_end);
        let mut params = light_params(&self.path, self.seed, samples_of, self.aim, self.sky_at)?;
        params.row0 = first;
        self.queue
            .write_buffer(&self.light, 0, bytemuck::bytes_of(&params));
        let started = Instant::now();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("path"),
            });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("path"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.dispatch_workgroups(width.div_ceil(8), (end - first).div_ceil(STRIP), 1);
        }
        self.queue.submit([encoder.finish()]);
        // Right after the submission: another thread may keep the queue busy.
        crate::wait::wait(&self.device, &self.queue)?;
        let seconds = started.elapsed().as_secs_f64();

        let batch = PathBatch {
            rows: first..end,
            samples: self.done..sample_end,
            seconds,
        };
        self.batches += 1;
        self.planner.measured(
            (first / STRIP) as usize,
            (end - first).div_ceil(STRIP) as usize,
            samples,
            seconds,
        );
        self.pass_samples = samples;
        if end == height {
            self.next_row = 0;
            self.done = sample_end;
        } else {
            self.next_row = end;
        }
        Ok(batch)
    }

    /// Like [`PathSession::add`], with rows and samples chosen so that the batch takes about
    /// `target_seconds`, and never more than `until` samples per pixel; `None` when every pixel
    /// has `until`. An error in the middle of a pass that ends above `until`.
    pub fn add_timed(
        &mut self,
        target_seconds: f64,
        until: u32,
    ) -> Result<Option<PathBatch>, String> {
        if self.done >= until {
            return Ok(None);
        }
        let left = until - self.done;
        let samples = if self.next_row == 0 {
            self.planner.pass_samples(target_seconds, left)
        } else if self.pass_samples <= left {
            self.pass_samples
        } else {
            return Err(format!(
                "the pass in progress goes past {until} samples per pixel"
            ));
        };
        let strips =
            self.planner
                .batch_strips((self.next_row / STRIP) as usize, samples, target_seconds);
        let rows = u32::try_from(strips).map_or(u32::MAX, |s| s.saturating_mul(STRIP));
        self.add(rows, samples).map(Some)
    }

    /// Reads the sums and flags; an error in the middle of a pass.
    pub fn read(&self) -> Result<PathSums, String> {
        self.read_in_pieces(u64::MAX).map(|(sums, _)| sums)
    }

    /// Like [`PathSession::read`], copying at most `piece` bytes per submission, so that others
    /// can use the device in between; also gives the longest of these waits in seconds.
    pub(crate) fn read_in_pieces(&self, piece: u64) -> Result<(PathSums, f64), String> {
        if self.next_row != 0 {
            return Err("the sums cannot be read in the middle of a pass".to_string());
        }
        let [width, height] = self.size;
        let pixels = u64::from(width) * u64::from(height);
        let mut longest = 0.0;
        let sums_out: Vec<f32> = self.read_buffer(&self.sums, pixels * 12, piece, &mut longest)?;
        let flag_words: Vec<u32> =
            self.read_buffer(&self.flags, pixels * 4, piece, &mut longest)?;
        let sums = PathSums {
            width,
            height,
            samples: self.done,
            sums: sums_out,
            fallback: flag_words.iter().map(|f| f & 1 != 0).collect(),
            see_through: flag_words.iter().map(|f| f & 2 != 0).collect(),
            batches: self.batches,
        };
        Ok((sums, longest))
    }

    /// The sums alone, `piece` bytes per submission; an error in the middle of a pass.
    pub(crate) fn read_sums(&self, piece: u64) -> Result<Vec<f32>, String> {
        if self.next_row != 0 {
            return Err("the sums cannot be read in the middle of a pass".to_string());
        }
        let [width, height] = self.size;
        let size = u64::from(width) * u64::from(height) * 12;
        self.read_buffer(&self.sums, size, piece, &mut 0.0)
    }

    /// The `size` bytes of a buffer of the session, read `piece` bytes at a time; raises
    /// `longest` to the longest submission and wait, in seconds.
    fn read_buffer<T: bytemuck::Pod>(
        &self,
        buffer: &wgpu::Buffer,
        size: u64,
        piece: u64,
        longest: &mut f64,
    ) -> Result<Vec<T>, String> {
        let device = &self.device;
        // Copies need offsets and sizes in whole words.
        let piece = piece.min(size).max(4) & !3;
        let back = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: piece,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut out = Vec::with_capacity(size as usize / std::mem::size_of::<T>());
        let mut at = 0;
        while at < size {
            let length = piece.min(size - at);
            let started = Instant::now();
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("path readback"),
            });
            encoder.copy_buffer_to_buffer(buffer, at, &back, 0, length);
            self.queue.submit([encoder.finish()]);
            let (tx, rx) = std::sync::mpsc::channel();
            back.slice(..length)
                .map_async(wgpu::MapMode::Read, move |r| {
                    let _ = tx.send(r);
                });
            crate::wait::wait_mapped(device, &rx)?;
            *longest = longest.max(started.elapsed().as_secs_f64());
            let view = back
                .slice(..length)
                .get_mapped_range()
                .map_err(|e| e.to_string())?;
            out.extend_from_slice(bytemuck::cast_slice(&view));
            drop(view);
            back.unmap();
            at += length;
        }
        Ok(out)
    }

    /// Changes the exposure and tone curve the sums are shown with; the samples stay, as they do
    /// not depend on these.
    pub fn set_display(&mut self, exposure: f32, tone: trace::Tone) -> Result<(), String> {
        if !exposure.is_finite() {
            return Err("the exposure must be finite".to_string());
        }
        self.path.exposure = exposure;
        self.path.tone = tone;
        Ok(())
    }

    /// Starts again at sample 0 with another camera of the same size, light or seed; allowed at
    /// any time.
    pub fn reset(
        &mut self,
        camera: &CameraParams,
        path: &trace::PathSettings,
        seed: u64,
    ) -> Result<(), String> {
        if camera.size != self.size {
            return Err(format!(
                "the session's image is {} x {}, not {} x {}",
                self.size[0], self.size[1], camera.size[0], camera.size[1]
            ));
        }
        if path.sunbeams > 0.0 && !self.beams {
            return Err("a session without sunbeams cannot take them on".to_string());
        }
        if path.vibrant != self.path.vibrant {
            return Err("a session cannot change to or from the look Vibrant".to_string());
        }
        self.queue
            .write_buffer(&self.camera, 0, bytemuck::bytes_of(camera));
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("path reset"),
            });
        encoder.clear_buffer(&self.sums, 0, None);
        encoder.clear_buffer(&self.flags, 0, None);
        self.queue.submit([encoder.finish()]);
        self.path = *path;
        self.seed = seed;
        self.done = 0;
        self.next_row = 0;
        self.batches = 0;
        self.planner.reset();
        self.view = new_view();
        Ok(())
    }
}

/// The bindings of the path shader: the scene's buffers, and the session's camera, sums, flags
/// and light.
fn bind(
    bound: &crate::scene::private::Bound<'_>,
    pipeline: &wgpu::ComputePipeline,
    [camera, sums, flags, light]: [&wgpu::Buffer; 4],
) -> wgpu::BindGroup {
    fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry { binding, resource }
    }
    bound.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("path"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            entry(0, camera.as_entire_binding()),
            entry(1, bound.words.as_entire_binding()),
            entry(2, bound.pages[0].as_entire_binding()),
            entry(3, bound.pages[1].as_entire_binding()),
            entry(4, bound.pages[2].as_entire_binding()),
            entry(5, bound.pages[3].as_entire_binding()),
            entry(6, wgpu::BindingResource::TextureView(bound.atlas)),
            entry(7, sums.as_entire_binding()),
            entry(8, flags.as_entire_binding()),
            entry(9, light.as_entire_binding()),
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::{PathSession, Planner};

    #[test]
    fn a_session_can_move_to_another_thread() {
        fn send<T: Send + 'static>() {}
        send::<PathSession>();
    }

    #[test]
    fn with_nothing_known_a_batch_is_one_strip_of_one_sample() {
        let plan = Planner::new(20);
        assert_eq!(plan.pass_samples(1.0, 64), 1);
        assert_eq!(plan.batch_strips(0, 1, 1.0), 1);
        // A manual pass of many samples too.
        assert_eq!(plan.batch_strips(3, 100, 1.0), 1);
    }

    #[test]
    fn strips_are_taken_while_they_fit_and_at_least_one() {
        let mut plan = Planner::new(10);
        plan.measured(0, 4, 2, 8.0); // 1 s per sample and strip
        plan.measured(4, 6, 1, 24.0); // 4 s
        assert_eq!(plan.batch_strips(0, 1, 9.0), 5);
        assert_eq!(plan.batch_strips(0, 1, 8.0), 5);
        assert_eq!(plan.batch_strips(0, 2, 8.0), 4);
        assert_eq!(plan.batch_strips(4, 1, 0.5), 1);
        assert_eq!(plan.batch_strips(8, 1, 100.0), 2);
        // The newest value wins.
        plan.measured(0, 1, 1, 100.0);
        assert_eq!(plan.batch_strips(0, 1, 9.0), 1);
    }

    #[test]
    fn unmeasured_strips_count_as_the_dearest_and_are_limited() {
        let mut plan = Planner::new(30);
        plan.measured(0, 1, 1, 1.0);
        plan.measured(1, 1, 1, 3.0);
        // 1 + 3 + 3 * 3.
        assert_eq!(plan.batch_strips(0, 1, 13.0), 5);
        // The two measured ones and 8 others.
        assert_eq!(plan.batch_strips(0, 1, 1000.0), 10);
        assert_eq!(plan.batch_strips(2, 1, 1000.0), 8);
    }

    #[test]
    fn a_pass_has_the_samples_that_let_the_image_fit() {
        let mut plan = Planner::new(4);
        plan.measured(0, 3, 1, 3.0);
        assert_eq!(plan.pass_samples(100.0, 64), 1);
        plan.measured(3, 1, 1, 1.0);
        assert_eq!(plan.pass_samples(100.0, 64), 25);
        assert_eq!(plan.pass_samples(100.0, 10), 10);
        assert_eq!(plan.pass_samples(0.001, 64), 1);
    }

    #[test]
    fn reset_keeps_only_the_dearest_strip() {
        let mut plan = Planner::new(20);
        plan.measured(0, 1, 1, 2.0);
        plan.measured(1, 1, 1, 1.0);
        plan.reset();
        assert_eq!(plan.pass_samples(100.0, 64), 1);
        assert_eq!(plan.batch_strips(0, 1, 6.0), 3);
        // Without a measurement the estimate stays over another reset.
        plan.reset();
        assert_eq!(plan.batch_strips(0, 1, 6.0), 3);
        // A measured view replaces it.
        plan.measured(19, 1, 1, 1.0);
        plan.reset();
        assert_eq!(plan.batch_strips(0, 1, 6.0), 6);
    }
}
