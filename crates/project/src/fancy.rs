//! Renders in the game's own light ([`Mode::Fancy`]): on a GPU, with the two light levels of
//! every cell of the box.

use std::path::Path;
use std::time::Instant;

use serde::Deserialize;
use trace::{Image, Levels, PathSettings, Place, Tone, Tracer, Watch};

use crate::render::{GpuStats, fnv1a};
use crate::{Error, JobState, LoadedScene, Mode, RenderJob, RenderResult, Stage, other};

/// The stops of a scene's brightness at either end of the game's brightness setting.
pub const BRIGHTNESS_STOPS: f32 = 3.0;

/// The game's brightness setting, 0 to 1, of a scene's brightness in stops: 0 stops are the
/// middle.
pub fn game_brightness(stops: f32) -> f32 {
    (0.5 + stops / (2.0 * BRIGHTNESS_STOPS)).clamp(0.0, 1.0)
}

/// The stops whose [`game_brightness`] is `setting`.
pub fn brightness_stops(setting: f32) -> f32 {
    (setting - 0.5) * 2.0 * BRIGHTNESS_STOPS
}

/// What a render in the game's own light gives beside its picture.
#[derive(Clone, Debug, PartialEq)]
pub struct FancyExtra {
    /// The time the box's light levels took, in milliseconds.
    pub levels_ms: f64,
    /// The measured values of [`gpu::FancyPainter::facts`], if asked for.
    pub facts: Option<Vec<f32>>,
}

/// The numbers of the file of `--fancy-params`: those left out keep their value.
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Numbers {
    side: [f32; 4],
    lamp: f32,
    dark_openness: f32,
}

impl Default for Numbers {
    fn default() -> Numbers {
        let n = gpu::FancyNumbers::default();
        Numbers {
            side: n.side,
            lamp: n.lamp,
            dark_openness: n.dark_openness,
        }
    }
}

/// The numbers of the game's own light from a JSON file.
pub fn fancy_numbers(file: &Path) -> Result<gpu::FancyNumbers, Error> {
    let fail = |e: String| Error::Other(format!("{}: {e}", file.display()));
    let text = std::fs::read_to_string(file).map_err(|e| fail(e.to_string()))?;
    let n: Numbers = serde_json::from_str(&text).map_err(|e| fail(e.to_string()))?;
    Ok(gpu::FancyNumbers {
        side: n.side,
        lamp: n.lamp,
        dark_openness: n.dark_openness,
    })
}

impl RenderJob {
    /// Like [`RenderJob::run`] of a [`Mode::Fancy`] job with `numbers`, and with `facts` the
    /// measured values too.
    pub fn run_fancy(
        &self,
        loaded: &LoadedScene,
        state: &JobState,
        numbers: gpu::FancyNumbers,
        facts: bool,
    ) -> Result<Option<(RenderResult, FancyExtra)>, Error> {
        let Mode::Fancy(path, brightness) = self.mode else {
            return Err(Error::Other(
                "the job is not in the game's own light".to_string(),
            ));
        };
        if !self.device.is_gpu() {
            return Err(Error::Other(crate::render::FANCY_NEEDS_GPU.to_string()));
        }
        let look = gpu::FancyLook {
            brightness,
            numbers,
        };
        let tracer = loaded.tracer();
        let Some(drawn) = self.gpu_fancy(loaded, &tracer, &path, &look, state, facts)? else {
            return Ok(None);
        };
        // The last chance to cancel: from here on files are written.
        if state.cancelled() {
            return Ok(None);
        }
        self.write(&drawn.0)?;
        Ok(Some(drawn))
    }

    /// Draws the box in the game's own light; `None` when cancelled.
    pub(crate) fn gpu_fancy(
        &self,
        loaded: &LoadedScene,
        tracer: &Tracer<'_>,
        path: &PathSettings,
        look: &gpu::FancyLook,
        state: &JobState,
        facts: bool,
    ) -> Result<Option<(RenderResult, FancyExtra)>, Error> {
        // This light has no exposure.
        let path = PathSettings {
            exposure: 0.0,
            ..*path
        };
        let start = Instant::now();
        // Only the Overworld has sky light.
        let open_sky = path.place == Place::Overworld;
        let Some(levels) = Levels::of(loaded.scene(), loaded.registry(), open_sky, state) else {
            return Ok(None);
        };
        let levels_ms = start.elapsed().as_secs_f64() * 1000.0;
        // The levels count as loading.
        state.set_stage(Stage::Rendering);
        let start = Instant::now();
        let words = tracer.pack_without_lists().map_err(Error::Other)?;
        let pack_ms = start.elapsed().as_secs_f64() * 1000.0;
        let device = self.device.gpu()?;
        let name = device.adapter.get_info().name;
        let start = Instant::now();
        let on_gpu = gpu::GpuScene::new(&device, &words).map_err(Error::Other)?;
        let upload_ms = start.elapsed().as_secs_f64() * 1000.0;
        let start = Instant::now();
        let painter = gpu::FancyPainter::new(&on_gpu, &levels).map_err(other)?;
        let pipeline_ms = on_gpu.pipeline_ms + start.elapsed().as_secs_f64() * 1000.0;
        let params = gpu::CameraParams::new(&self.camera, on_gpu.box_min());
        let start = Instant::now();
        let rays = gpu::quick_rays(&params);
        let drawn = painter.sums(&on_gpu, &params, &path, look, rays, state);
        let Some(drawn) = drawn.map_err(Error::Other)? else {
            return Ok(None);
        };
        let render_time = start.elapsed();
        let (width, height) = (self.camera.width, self.camera.height);
        let finish = |tone| {
            let path = PathSettings { tone, ..path };
            trace::finish_path(width, height, &drawn.sums, rays, &path).map_err(Error::Other)
        };
        // The surfaces take no tone curve; the sky alone is finished as in quick light.
        let mut finished = finish(Tone::None)?;
        let sky = finish(path.tone)?;
        for (p, _) in drawn.met.iter().enumerate().filter(|(_, met)| !**met) {
            let at = p * 3..p * 3 + 3;
            finished.image.rgb[at.clone()].copy_from_slice(&sky.image.rgb[at.clone()]);
            finished.rgb16[at.clone()].copy_from_slice(&sky.rgb16[at]);
        }
        let facts = match facts {
            true => Some(
                painter
                    .facts(&on_gpu, &params, &path, look)
                    .map_err(Error::Other)?,
            ),
            false => None,
        };
        let pixels = f64::from(width) * f64::from(height);
        let image: Image = finished.image;
        let result = RenderResult {
            checksum: fnv1a(&image.rgb),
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
                pipeline_ms,
                render_ms: render_time.as_secs_f64() * 1000.0,
                batches: 1,
                longest_ms: None,
            }),
            image,
            rgb16: Some(finished.rgb16),
            linear: Some(finished.linear),
        };
        Ok(Some((result, FancyExtra { levels_ms, facts })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_brightness_in_stops_is_the_games_setting() {
        assert_eq!(game_brightness(0.0), 0.5);
        assert_eq!(game_brightness(-BRIGHTNESS_STOPS), 0.0);
        assert_eq!(game_brightness(BRIGHTNESS_STOPS), 1.0);
        assert_eq!(game_brightness(1.5), 0.75);
        assert_eq!(game_brightness(9.0), 1.0);
        for percent in 0..=100 {
            let setting = percent as f32 / 100.0;
            let back = game_brightness(brightness_stops(setting));
            assert!((back - setting).abs() < 1e-6, "{percent}");
        }
    }
}
