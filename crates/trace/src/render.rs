//! Rendering an image: one ray per sample, albedo colour, averaged per pixel.

use std::io::Cursor;
use std::path::Path;
use std::time::{Duration, Instant};

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder};
use rayon::prelude::*;

use crate::{Camera, Tracer};

/// The colour of a ray that meets nothing: a plain light blue.
pub const SKY: [u8; 3] = [135, 206, 235];

/// How to render.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// Samples per pixel, at least 1. Sample 0 is the pixel centre; the others are jittered.
    pub samples: u32,
    /// Seed of the jitter.
    pub seed: u64,
    /// The size of the thread pool; `None` uses rayon's global pool (all cores).
    pub threads: Option<usize>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            samples: 1,
            seed: 0,
            threads: None,
        }
    }
}

/// An RGB8 image, rows from the top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 3` bytes.
    pub rgb: Vec<u8>,
}

/// What a render did.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderStats {
    /// Image width.
    pub width: u32,
    /// Image height.
    pub height: u32,
    /// Samples per pixel.
    pub samples: u32,
    /// Time spent rendering (not preparing the models).
    pub render_time: Duration,
    /// Pixels times samples, over the render time.
    pub samples_per_second: f64,
    /// Pixels whose centre sample first hit a fallback face or a face with no image.
    pub magenta_pixels: u64,
    /// FNV-1a 64 over the RGB8 bytes.
    pub checksum: u64,
}

/// An image and its statistics.
#[derive(Debug, Clone, PartialEq)]
pub struct Render {
    /// The picture.
    pub image: Image,
    /// What the render did.
    pub stats: RenderStats,
}

/// FNV-1a 64 over `bytes`.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// A 64-bit mixing function (two multiply-xor-shift rounds).
fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The jitter of sample `sample` of pixel (`x`, `y`): two values in [0, 1), a pure function of
/// its inputs so it does not depend on the order or the thread.
fn jitter(seed: u64, x: u32, y: u32, sample: u32) -> (f64, f64) {
    let pixel = (u64::from(y) << 32) | u64::from(x);
    let h = mix(mix(mix(seed) ^ pixel) ^ u64::from(sample));
    let g = mix(h ^ 0x9e37_79b9_7f4a_7c15);
    let unit = |v: u64| (v >> 11) as f64 / (1u64 << 53) as f64;
    (unit(h), unit(g))
}

/// sRGB byte to linear light.
fn to_linear(v: u8) -> f32 {
    let c = f32::from(v) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear light to an sRGB byte.
fn to_srgb(l: f32) -> u8 {
    let l = l.clamp(0.0, 1.0);
    let c = if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    (c * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Renders `camera`'s view of the scene in albedo mode: the texture colour of the first surface,
/// no lighting; rays that meet nothing get [`SKY`].
///
/// With more than one sample the samples of a pixel are averaged in linear light. All samples of
/// one pixel are taken in order by one thread, so the image is the same for any thread count.
pub fn render(tracer: &Tracer<'_>, camera: &Camera, settings: &Settings) -> Result<Render, String> {
    camera.validate()?;
    if settings.samples == 0 {
        return Err("samples must be at least 1".to_string());
    }
    let started = Instant::now();
    let (image, magenta_pixels) = match settings.threads {
        None => draw(tracer, camera, settings),
        Some(n) => {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(n)
                .build()
                .map_err(|e| e.to_string())?;
            pool.install(|| draw(tracer, camera, settings))
        }
    };
    let render_time = started.elapsed();
    let samples = u64::from(camera.width) * u64::from(camera.height) * u64::from(settings.samples);
    let stats = RenderStats {
        width: camera.width,
        height: camera.height,
        samples: settings.samples,
        render_time,
        samples_per_second: samples as f64 / render_time.as_secs_f64().max(1e-9),
        magenta_pixels,
        checksum: fnv1a(&image.rgb),
    };
    Ok(Render { image, stats })
}

/// Traces every pixel, rows in parallel; also counts the magenta pixels.
fn draw(tracer: &Tracer<'_>, camera: &Camera, settings: &Settings) -> (Image, u64) {
    let (w, h) = (camera.width as usize, camera.height as usize);
    let linear: [f32; 256] = std::array::from_fn(|i| to_linear(i as u8));
    let mut rgb = vec![0u8; w * h * 3];
    let magenta: u64 = rgb
        .par_chunks_mut(w * 3)
        .enumerate()
        .map(|(y, row)| {
            let mut magenta = 0u64;
            for x in 0..w {
                let (colour, fallback) =
                    pixel(tracer, camera, settings, &linear, x as u32, y as u32);
                row[x * 3..x * 3 + 3].copy_from_slice(&colour);
                magenta += u64::from(fallback);
            }
            magenta
        })
        .sum();
    (
        Image {
            width: camera.width,
            height: camera.height,
            rgb,
        },
        magenta,
    )
}

/// The colour of one ray, and whether it first hit a fallback face.
fn shoot(tracer: &Tracer<'_>, camera: &Camera, px: f64, py: f64) -> ([u8; 3], bool) {
    match tracer.trace(camera.eye, camera.ray(px, py)) {
        Some(hit) => (hit.rgb, hit.fallback),
        None => (SKY, false),
    }
}

/// One pixel: the centre sample, then jittered samples, averaged in linear light.
fn pixel(
    tracer: &Tracer<'_>,
    camera: &Camera,
    settings: &Settings,
    linear: &[f32; 256],
    x: u32,
    y: u32,
) -> ([u8; 3], bool) {
    let (centre, fallback) = shoot(tracer, camera, f64::from(x) + 0.5, f64::from(y) + 0.5);
    if settings.samples == 1 {
        return (centre, fallback);
    }
    let mut sum = centre.map(|c| linear[usize::from(c)]);
    for s in 1..settings.samples {
        let (jx, jy) = jitter(settings.seed, x, y, s);
        let (c, _) = shoot(tracer, camera, f64::from(x) + jx, f64::from(y) + jy);
        for k in 0..3 {
            sum[k] += linear[usize::from(c[k])];
        }
    }
    let n = settings.samples as f32;
    (sum.map(|v| to_srgb(v / n)), fallback)
}

/// Writes `image` as an RGB8 PNG; the compression and filter are fixed, so the same image always
/// gives the same bytes. Creates the folder of `path` if it is missing.
pub fn write_png(path: &Path, image: &Image) -> Result<(), String> {
    let mut bytes = Cursor::new(Vec::new());
    PngEncoder::new_with_quality(&mut bytes, CompressionType::Default, FilterType::Adaptive)
        .write_image(
            &image.rgb,
            image.width,
            image.height,
            ExtendedColorType::Rgb8,
        )
        .map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, bytes.into_inner()).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv_known_values() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn jitter_is_a_pure_function_in_range() {
        for s in 0..50 {
            let (a, b) = jitter(7, 3, 9, s);
            assert!((0.0..1.0).contains(&a) && (0.0..1.0).contains(&b));
            assert_eq!(jitter(7, 3, 9, s), (a, b));
        }
        assert_ne!(jitter(7, 3, 9, 1), jitter(7, 3, 9, 2));
        assert_ne!(jitter(7, 3, 9, 1), jitter(7, 4, 9, 1));
        assert_ne!(jitter(7, 3, 9, 1), jitter(8, 3, 9, 1));
    }

    #[test]
    fn colour_spaces_round_trip() {
        for v in 0..=255u8 {
            assert_eq!(to_srgb(to_linear(v)), v);
        }
        // Black and white average to the linear middle, a brighter grey than 127.
        assert_eq!(to_srgb((to_linear(0) + to_linear(255)) / 2.0), 188);
    }
}
