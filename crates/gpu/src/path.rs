//! The path-traced image on the GPU: samples added to a sum per pixel, batch by batch.
//!
//! The shader (`shaders/path.wgsl`) is a port of `trace`'s path mode, with its aimed emitter rays
//! (see `GpuScene::set_aimed_rays`).
//! The GPU only adds up linear light; the image is finished on the CPU by [`trace::finish_path`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::albedo::GpuScene;
use crate::camera::CameraParams;
use crate::clean::{CleanTimes, Cleaner};
use crate::scene::{Traceable, private, shader_source};
use crate::session::{PathSession, WINDOW_TARGET_SECONDS};

/// The path shader of one box.
pub(crate) const PATH_WGSL: &str = shader_source!(
    "box_scene.wgsl",
    "light.wgsl",
    "even.wgsl",
    "vibrant.wgsl",
    "path.wgsl"
);

/// How long one dispatch should take, in seconds.
const TARGET_SECONDS: f64 = 0.15;

/// No dispatch should run longer than this, in seconds (a driver may reset the device).
const MAX_SECONDS: f64 = 2.0;

/// How long one dispatch should take beside a window that is not in use, in seconds.
const IDLE_TARGET_SECONDS: f64 = 0.050;

/// The most bytes of the result copied in one submission beside a window.
const PIECE_BYTES: u64 = 4 << 20;

/// The light and the batch of a dispatch; matches `LightU` in `path.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct LightParams {
    /// Towards the sun, or the moon with the sun below the horizon.
    sun: [f32; 4],
    sky_horizon: [f32; 4],
    sky_zenith: [f32; 4],
    /// Cosine of the sun's radius, one minus it, `k`, the day factor.
    consts: [f32; 4],
    /// The colour of the sunlight or the moonlight.
    sun_colour: [f32; 3],
    /// The word of the scene's words where the sky's pictures begin; 0 without them.
    sky_at: u32,
    /// The sky as seen, see `trace::SeenSky`.
    seen: [[f32; 4]; 9],
    /// The box minimum, which the clouds need: they lie in block coordinates; then 0.
    box_min: [i32; 4],
    /// The linear light of the fog, then the distance of the full fog (0: none).
    fog: [f32; 4],
    /// The sky as light, per channel; then 0.
    sky_light: [f32; 4],
    /// Outside the overworld: the linear colour of the sky and the fog, then 1 (the Nether), 2 (the
    /// End) or 3 (the End with its purple glow); else all 0.
    plain: [f32; 4],
    /// The factors of the even light outside the overworld: up, side, down.
    even: [[f32; 4]; 3],
    /// The light at the surface of water, per channel; then 0.
    water: [f32; 4],
    seed: [u32; 2],
    /// The samples of the batch: `first` to `end` (exclusive).
    first: u32,
    end: u32,
    depth: u32,
    pub(crate) sun_up: u32,
    /// 1 when aimed emitter rays are on and the scene has emitters.
    aim: u32,
    /// `PathSettings::sunbeams`.
    sunbeams: f32,
    /// The first image row of the batch.
    pub(crate) row0: u32,
    /// The size of a uniform is a multiple of 16 bytes.
    pad: [u32; 3],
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
    /// Builds the path pipeline for renders with or without sunbeams and the look Vibrant if it
    /// is not built yet; returns the milliseconds it took (about 0 when it was built before).
    pub fn prepare_path(&self, sunbeams: bool, vibrant: bool) -> Result<f64, String> {
        let started = Instant::now();
        private::Sealed::path_pipeline(self, sunbeams, vibrant)?;
        Ok(started.elapsed().as_secs_f64() * 1000.0)
    }
}

/// Where the sky's pictures and the box of a scene are.
#[derive(Clone, Copy, Debug, Default)]
pub struct SkyAt {
    /// The word of the scene's words where the pictures begin; 0 without them.
    pub word: u32,
    /// The box minimum in block coordinates.
    pub box_min: [i32; 3],
}

pub(crate) fn light_params(
    path: &trace::PathSettings,
    seed: u64,
    (first, end): (u32, u32),
    aim: bool,
    sky_at: SkyAt,
) -> Result<LightParams, String> {
    let len = path.sun.iter().map(|c| c * c).sum::<f64>().sqrt();
    if !(len.is_finite() && len > 0.0)
        || !path.exposure.is_finite()
        || !path.fog.is_finite()
        || !(0.0..=1.0).contains(&path.sunbeams)
    {
        return Err(
            "the sun direction, the exposure and the fog must be finite, sunbeams 0 to 1"
                .to_string(),
        );
    }
    let sun = path.sun.map(|c| c / len);
    let cos_radius = trace::SUN_RADIUS_DEGREES.to_radians().cos();
    let v4 = |c: [f32; 3]| [c[0], c[1], c[2], 0.0];
    let plain = path.place.plain_sky();
    let [r, g, b] = plain.unwrap_or_else(|| trace::SeenSky::new(sun).horizon_light());
    let from_sky = path.place.sky_light(sun);
    let towards = from_sky.towards.map(|c| c as f32);
    Ok(LightParams {
        sun: [towards[0], towards[1], towards[2], 0.0],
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
        sun_up: from_sky.lamp as u32,
        aim: u32::from(aim),
        row0: 0,
        sunbeams: path.sunbeams,
        pad: [0; 3],
        fog: [r, g, b, path.fog],
        sun_colour: from_sky.colour,
        sky_light: v4(from_sky.sky),
        plain: plain.map_or([0.0; 4], |[r, g, b]| {
            let kind = match path.place {
                trace::Place::End { glow } => 2.0 + f32::from(u8::from(glow)),
                _ => 1.0,
            };
            [r, g, b, kind]
        }),
        even: path.place.even_faces().unwrap_or_default().map(v4),
        water: v4(trace::water_level(path.place, sun)),
        sky_at: sky_at.word,
        seen: trace::SeenSky::new(sun)
            .with_clouds(path.clouds)
            .at_height(path.cloud_height)
            .to_array(),
        box_min: {
            let [x, y, z] = sky_at.box_min;
            [x, y, z, 0]
        },
    })
}

/// Adds `settings.samples` samples of every pixel on the GPU, in batches whose size grows so that
/// a dispatch takes about 0.15 s (never over 2 s). The batch size changes neither the samples nor
/// their order (see [`PathSession`] for when the sums are the same to the last bit).
pub fn render_path(
    scene: &impl Traceable,
    camera: &CameraParams,
    settings: &trace::Settings,
    path: &trace::PathSettings,
) -> Result<PathSums, String> {
    render_path_batched(scene, camera, settings, path, None)
}

/// Like [`render_path`]; with `Some(n)` every batch has `n` samples (the last one the rest).
pub fn render_path_batched(
    scene: &impl Traceable,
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
    scene: &impl Traceable,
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
    let mut session = PathSession::new(scene, camera, path, settings.seed)?;
    if !add_all(&mut session, settings.samples, fixed_batch, watch)? {
        return Ok(None);
    }
    session.read().map(Some)
}

/// Adds samples up to `until` in long batches; `false` when `watch` cancelled.
fn add_all(
    session: &mut PathSession,
    until: u32,
    fixed_batch: Option<u32>,
    watch: &dyn trace::Watch,
) -> Result<bool, String> {
    let [width, height] = session.size();
    let pixels = u64::from(width) * u64::from(height);
    let mut batch = fixed_batch.unwrap_or(1);
    while session.samples() < until {
        if watch.cancelled() {
            return Ok(false);
        }
        let added = session.add(height, batch.min(until - session.samples()))?;
        watch.progress(
            pixels * u64::from(session.samples()),
            pixels * u64::from(until),
        );
        if fixed_batch.is_none() {
            // The next batch takes about the target time, at most twice as many samples as this
            // one and never more than the time cap allows.
            let done = added.samples.end - added.samples.start;
            let per_sample = (added.seconds / f64::from(done)).max(1e-7);
            let by_target = (TARGET_SECONDS / per_sample) as u32;
            let by_cap = (MAX_SECONDS / per_sample) as u32;
            batch = by_target.min(by_cap).min(done.saturating_mul(2)).max(1);
        }
    }
    Ok(true)
}

/// A paced render at the end of a pass, when every pixel has the same number of samples and more
/// are to come.
pub struct SoFar<'a> {
    session: &'a PathSession,
    /// The scene and the render's noise filter, made when first needed, of a render that cleans.
    filter: Option<(&'a GpuScene, &'a mut Option<Cleaner>)>,
}

impl SoFar<'_> {
    /// Samples every pixel has.
    pub fn samples(&self) -> u32 {
        self.session.samples()
    }

    /// The sums now, three values per pixel, cleaned of noise if the render cleans; with them
    /// the seconds of work done now that the end of the render would have done. Reading changes
    /// nothing in the render.
    pub fn read(&mut self) -> Result<(Vec<f32>, f64), String> {
        let Some((scene, cleaner)) = &mut self.filter else {
            return Ok((self.session.read_sums(PIECE_BYTES)?, 0.0));
        };
        // Making the filter and its guides is done once: the end of the render takes them over.
        let started = Instant::now();
        let first = cleaner.is_none();
        if first {
            **cleaner = Some(Cleaner::new(*scene, self.session.size())?);
        }
        let made = started.elapsed().as_secs_f64();
        let cleaner = cleaner.as_mut().ok_or("no noise filter")?;
        let times = cleaner.run(*scene, self.session)?;
        let kept = if first {
            made + times.guides_ms / 1000.0
        } else {
            0.0
        };
        Ok((cleaner.read()?, kept))
    }
}

/// Like [`render_path_watched`] for a device that a window draws with too: a batch takes about
/// [`WINDOW_TARGET_SECONDS`] when `in_use` says before it that the window is in use, else about
/// 0.05 s, and the result is read in small pieces. Neither changes the samples (see
/// [`PathSession`]). Also gives the longest submission and wait of the batches made in use and of
/// the pieces, in seconds. `pass_end` is called between passes; `true` ends the render there,
/// with the samples every pixel then has.
pub fn render_path_paced(
    scene: &impl Traceable,
    camera: &CameraParams,
    settings: &trace::Settings,
    path: &trace::PathSettings,
    in_use: &AtomicBool,
    watch: &dyn trace::Watch,
    pass_end: &mut dyn FnMut(SoFar<'_>) -> bool,
) -> Result<Option<(PathSums, f64)>, String> {
    if settings.samples == 0 {
        return Err("samples must be at least 1".to_string());
    }
    let mut session = PathSession::new(scene, camera, path, settings.seed)?;
    let mut plain = |session: &PathSession| {
        pass_end(SoFar {
            session,
            filter: None,
        })
    };
    let longest = add_paced(&mut session, settings.samples, in_use, watch, &mut plain)?;
    let Some(mut longest) = longest else {
        return Ok(None);
    };
    let (sums, read) = session.read_in_pieces(PIECE_BYTES)?;
    longest = longest.max(read);
    Ok(Some((sums, longest)))
}

/// Adds samples up to `until` in short batches; gives the longest one made while the window was in
/// use, in seconds, or `None` when `watch` cancelled.
fn add_paced(
    session: &mut PathSession,
    until: u32,
    in_use: &AtomicBool,
    watch: &dyn trace::Watch,
    pass_end: &mut dyn FnMut(&PathSession) -> bool,
) -> Result<Option<f64>, String> {
    let [width, height] = session.size();
    let pixels = u64::from(width) * u64::from(height);
    let total = pixels * u64::from(until);
    let mut longest: f64 = 0.0;
    watch.progress(0, total);
    loop {
        if watch.cancelled() {
            return Ok(None);
        }
        let short = in_use.load(Ordering::Relaxed);
        let target = if short {
            WINDOW_TARGET_SECONDS
        } else {
            IDLE_TARGET_SECONDS
        };
        let Some(batch) = session.add_timed(target, until)? else {
            break;
        };
        if short {
            longest = longest.max(batch.seconds);
        }
        // Whole samples only: a pass in progress does not count.
        watch.progress(pixels * u64::from(session.samples()), total);
        let between = session.next_row() == 0 && session.samples() < until;
        if between && pass_end(session) {
            break;
        }
    }
    Ok(Some(longest))
}

/// A path render with the noise filter's picture of it.
pub struct Cleaned {
    /// The samples, as without the filter.
    pub sums: PathSums,
    /// The cleaned picture, on the scale of the sums.
    pub cleaned: Vec<f32>,
    /// What the filter took.
    pub times: CleanTimes,
    /// The longest batch made while the window was in use or read-back piece, in seconds, of a
    /// paced render.
    pub longest: Option<f64>,
}

/// Like [`render_path_watched`], or [`render_path_paced`] with `in_use`, and then cleans the
/// picture of noise on the card. `pass_end` is called only of a paced render.
pub fn render_path_cleaned(
    scene: &GpuScene,
    camera: &CameraParams,
    settings: &trace::Settings,
    path: &trace::PathSettings,
    in_use: Option<&AtomicBool>,
    watch: &dyn trace::Watch,
    pass_end: &mut dyn FnMut(SoFar<'_>) -> bool,
) -> Result<Option<Cleaned>, String> {
    if settings.samples == 0 {
        return Err("samples must be at least 1".to_string());
    }
    let mut session = PathSession::new(scene, camera, path, settings.seed)?;
    let mut cleaner = None;
    let (sums, longest) = match in_use {
        Some(in_use) => {
            let mut filtered = |session: &PathSession| {
                pass_end(SoFar {
                    session,
                    filter: Some((scene, &mut cleaner)),
                })
            };
            let until = settings.samples;
            let longest = add_paced(&mut session, until, in_use, watch, &mut filtered)?;
            let Some(longest) = longest else {
                return Ok(None);
            };
            let (sums, read) = session.read_in_pieces(PIECE_BYTES)?;
            (sums, Some(longest.max(read)))
        }
        None => {
            if !add_all(&mut session, settings.samples, None, watch)? {
                return Ok(None);
            }
            (session.read()?, None)
        }
    };
    let mut cleaner = match cleaner {
        Some(cleaner) => cleaner,
        None => Cleaner::new(scene, camera.size)?,
    };
    let times = cleaner.run(scene, &session)?;
    Ok(Some(Cleaned {
        sums,
        cleaned: cleaner.read()?,
        times,
        longest,
    }))
}
