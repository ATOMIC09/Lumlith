//! Rendering an image: one ray per sample, albedo colour, averaged per pixel.

use std::io::{BufWriter, Cursor, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder};
use rayon::prelude::*;

use crate::colour::{srgb_table, to_srgb, to_srgb16};
use crate::walk::MAX_PARTIAL;
use crate::{Camera, Tracer, Unwatched, Watch};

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
    /// Pixels with any channel at or above 1.0 before the tone curve (always 0 in albedo mode).
    pub clipped_pixels: u64,
    /// Pixels whose centre camera ray met a surface with coverage between 0 and 1, or skipped a
    /// face between cells of the same medium, before its first full-coverage hit.
    pub see_through_pixels: u64,
    /// FNV-1a 64 over the RGB8 bytes.
    pub checksum: u64,
}

/// An image and its statistics.
#[derive(Debug, Clone, PartialEq)]
pub struct Render {
    /// The picture.
    pub image: Image,
    /// The same picture as `width * height * 3` 16-bit sRGB values (the 8-bit values are these,
    /// rounded to a byte).
    pub rgb16: Vec<u16>,
    /// The linear light per pixel, before exposure and tone curve, `width * height * 3` values.
    pub linear: Vec<f32>,
    /// What the render did.
    pub stats: RenderStats,
}

/// FNV-1a 64 over `bytes`.
pub(crate) fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// A 64-bit mixing function (two multiply-xor-shift rounds).
pub(crate) fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The jitter of sample `sample` of pixel (`x`, `y`): two values in [0, 1), a pure function of
/// its inputs so it does not depend on the order or the thread.
pub(crate) fn jitter(seed: u64, x: u32, y: u32, sample: u32) -> (f64, f64) {
    let pixel = (u64::from(y) << 32) | u64::from(x);
    let h = mix(mix(mix(seed) ^ pixel) ^ u64::from(sample));
    let g = mix(h ^ 0x9e37_79b9_7f4a_7c15);
    let unit = |v: u64| (v >> 11) as f64 / (1u64 << 53) as f64;
    (unit(h), unit(g))
}

/// Renders `camera`'s view of the scene in albedo mode: the texture colour of the first surface,
/// no lighting; rays that meet nothing get [`SKY`].
///
/// With more than one sample the samples of a pixel are averaged in linear light. All samples of
/// one pixel are taken in order by one thread, so the image is the same for any thread count.
pub fn render(tracer: &Tracer<'_>, camera: &Camera, settings: &Settings) -> Result<Render, String> {
    render_watched(tracer, camera, settings, &Unwatched)?
        .ok_or_else(|| "the render was cancelled".to_string())
}

/// Like [`render`], reporting to `watch`; `None` when it cancelled the render.
pub fn render_watched(
    tracer: &Tracer<'_>,
    camera: &Camera,
    settings: &Settings,
    watch: &dyn Watch,
) -> Result<Option<Render>, String> {
    camera.validate()?;
    if settings.samples == 0 {
        return Err("samples must be at least 1".to_string());
    }
    let started = Instant::now();
    let out = in_pool(settings.threads, || draw(tracer, camera, settings, watch))?;
    let Some(out) = out else {
        return Ok(None);
    };
    let render_time = started.elapsed();
    let samples = u64::from(camera.width) * u64::from(camera.height) * u64::from(settings.samples);
    let stats = RenderStats {
        width: camera.width,
        height: camera.height,
        samples: settings.samples,
        render_time,
        samples_per_second: samples as f64 / render_time.as_secs_f64().max(1e-9),
        magenta_pixels: out.magenta,
        clipped_pixels: out.clipped,
        see_through_pixels: out.see_through,
        checksum: fnv1a(&out.image.rgb),
    };
    Ok(Some(Render {
        image: out.image,
        rgb16: out.rgb16,
        linear: out.linear,
        stats,
    }))
}

/// Runs `work` in a pool of `threads` threads, or in rayon's global pool for `None`.
pub(crate) fn in_pool<T: Send>(
    threads: Option<usize>,
    work: impl FnOnce() -> T + Send,
) -> Result<T, String> {
    match threads {
        None => Ok(work()),
        Some(n) => {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(n)
                .build()
                .map_err(|e| e.to_string())?;
            Ok(pool.install(work))
        }
    }
}

/// One finished pixel.
pub(crate) struct Pixel {
    pub rgb: [u8; 3],
    pub rgb16: [u16; 3],
    pub linear: [f32; 3],
    pub fallback: bool,
    pub clipped: bool,
    pub see_through: bool,
}

/// The buffers of a drawn image and its counts.
pub(crate) struct Drawn {
    pub image: Image,
    pub rgb16: Vec<u16>,
    pub linear: Vec<f32>,
    pub magenta: u64,
    pub clipped: u64,
    pub see_through: u64,
}

/// Calls `pixel` for every pixel, rows in parallel, and gathers the buffers and counts.
///
/// `samples` per pixel only scales what `watch` is told. `None` when `watch` cancelled.
pub(crate) fn draw_with(
    camera: &Camera,
    samples: u32,
    watch: &dyn Watch,
    pixel: impl Fn(u32, u32) -> Pixel + Sync,
) -> Option<Drawn> {
    let (w, h) = (camera.width as usize, camera.height as usize);
    let mut rgb = vec![0u8; w * h * 3];
    let mut rgb16 = vec![0u16; w * h * 3];
    let mut linear = vec![0f32; w * h * 3];
    let per_row = u64::from(camera.width) * u64::from(samples);
    let total = per_row * u64::from(camera.height);
    let done = AtomicU64::new(0);
    let (magenta, clipped, see_through) = rgb
        .par_chunks_mut(w * 3)
        .zip(rgb16.par_chunks_mut(w * 3))
        .zip(linear.par_chunks_mut(w * 3))
        .enumerate()
        .map(|(y, ((row, row16), row_lin))| {
            let (mut magenta, mut clipped, mut see_through) = (0u64, 0u64, 0u64);
            for x in 0..w {
                if watch.cancelled() {
                    return None;
                }
                let p = pixel(x as u32, y as u32);
                row[x * 3..x * 3 + 3].copy_from_slice(&p.rgb);
                row16[x * 3..x * 3 + 3].copy_from_slice(&p.rgb16);
                row_lin[x * 3..x * 3 + 3].copy_from_slice(&p.linear);
                magenta += u64::from(p.fallback);
                clipped += u64::from(p.clipped);
                see_through += u64::from(p.see_through);
            }
            let finished = done.fetch_add(per_row, Ordering::Relaxed) + per_row;
            watch.progress(finished, total);
            Some((magenta, clipped, see_through))
        })
        .try_reduce(|| (0, 0, 0), |a, b| Some((a.0 + b.0, a.1 + b.1, a.2 + b.2)))?;
    Some(Drawn {
        image: Image {
            width: camera.width,
            height: camera.height,
            rgb,
        },
        rgb16,
        linear,
        magenta,
        clipped,
        see_through,
    })
}

/// Traces every pixel of an albedo render.
fn draw(
    tracer: &Tracer<'_>,
    camera: &Camera,
    settings: &Settings,
    watch: &dyn Watch,
) -> Option<Drawn> {
    let linear = srgb_table();
    draw_with(camera, settings.samples, watch, |x, y| {
        pixel(tracer, camera, settings, &linear, x, y)
    })
}

/// Adds `weight` times the colour `rgb` to `acc`.
pub(crate) fn add(acc: &mut [f32; 3], weight: f32, rgb: [u8; 3]) {
    for (a, c) in acc.iter_mut().zip(rgb) {
        *a += weight * f32::from(c);
    }
}

/// What one ray showed.
struct Shot {
    rgb: [u8; 3],
    /// True when the first surface was a fallback face.
    fallback: bool,
    /// True when the ray met a partial surface or skipped a same-medium face.
    see_through: bool,
}

/// What the surfaces of one ray add up to, before the sky.
pub(crate) struct Accum {
    /// The sum of each surface's `coverage * left` times its sRGB byte colour.
    pub acc: [f32; 3],
    /// The share of the ray no surface covered (0 after a full-coverage surface).
    pub left: f32,
    /// True when the first surface was a fallback face.
    pub fallback: bool,
    /// True when the ray met a partial surface or skipped a same-medium face.
    pub see_through: bool,
}

/// The surfaces a ray meets front to back, each adding its coverage of what is left, until a
/// full-coverage surface, 16 partial ones or the end of the box. The mix is done on sRGB byte
/// values; what is left is not yet filled with [`SKY`].
pub(crate) fn accumulate(tracer: &Tracer<'_>, start: [f64; 3], dir: [f64; 3]) -> Accum {
    let (first, skipped) = tracer.trace_counting(start, dir, None);
    let see = skipped > 0;
    match first {
        // The ordinary case, with no see-through surface: the first surface's colour.
        Some(hit) if hit.coverage >= 1.0 => {
            return Accum {
                acc: hit.rgb.map(f32::from),
                left: 0.0,
                fallback: hit.fallback,
                see_through: see,
            };
        }
        None => {
            return Accum {
                acc: [0.0; 3],
                left: 1.0,
                fallback: false,
                see_through: see,
            };
        }
        Some(_) => {}
    }
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    let unit = dir.map(|c| c / len);
    let fallback = first.is_some_and(|h| h.fallback);
    let (mut acc, mut left) = ([0f32; 3], 1.0f32);
    let (mut origin, mut hit, mut crossed) = (start, first, 0);
    while let Some(h) = hit {
        if h.coverage >= 1.0 {
            add(&mut acc, left, h.rgb);
            left = 0.0;
            break;
        }
        let w = h.coverage * left;
        add(&mut acc, w, h.rgb);
        left -= w;
        crossed += 1;
        if crossed == MAX_PARTIAL {
            break;
        }
        origin = std::array::from_fn(|a| origin[a] + unit[a] * h.t);
        hit = tracer.trace_skipping(origin, unit, Some(h.spot));
    }
    Accum {
        acc,
        left,
        fallback,
        see_through: true,
    }
}

/// The colour of one ray: [`accumulate`], then what is left is [`SKY`].
fn shoot(tracer: &Tracer<'_>, camera: &Camera, px: f64, py: f64) -> Shot {
    let (start, dir) = camera.ray_from(px, py);
    let Accum {
        mut acc,
        left,
        fallback,
        see_through,
    } = accumulate(tracer, start, dir);
    add(&mut acc, left, SKY);
    Shot {
        rgb: sky_rounded(acc),
        fallback,
        see_through,
    }
}

/// An accumulated colour rounded to bytes, as [`render`] does.
pub(crate) fn sky_rounded(acc: [f32; 3]) -> [u8; 3] {
    acc.map(|c| c.round().clamp(0.0, 255.0) as u8)
}

/// One pixel: the centre sample, then jittered samples, averaged in linear light.
fn pixel(
    tracer: &Tracer<'_>,
    camera: &Camera,
    settings: &Settings,
    linear: &[f32; 256],
    x: u32,
    y: u32,
) -> Pixel {
    let Shot {
        rgb: centre,
        fallback,
        see_through,
    } = shoot(tracer, camera, f64::from(x) + 0.5, f64::from(y) + 0.5);
    if settings.samples == 1 {
        return Pixel {
            rgb: centre,
            rgb16: centre.map(|c| u16::from(c) * 257),
            linear: centre.map(|c| linear[usize::from(c)]),
            fallback,
            clipped: false,
            see_through,
        };
    }
    let mut sum = centre.map(|c| linear[usize::from(c)]);
    for s in 1..settings.samples {
        let (jx, jy) = jitter(settings.seed, x, y, s);
        let c = shoot(tracer, camera, f64::from(x) + jx, f64::from(y) + jy).rgb;
        for k in 0..3 {
            sum[k] += linear[usize::from(c[k])];
        }
    }
    let n = settings.samples as f32;
    let avg = sum.map(|v| v / n);
    Pixel {
        rgb: avg.map(to_srgb),
        rgb16: avg.map(to_srgb16),
        linear: avg,
        fallback,
        clipped: false,
        see_through,
    }
}

/// Writes `image` as an RGB16 PNG from `width * height * 3` values; same fixed encoder settings.
pub fn write_png16(path: &Path, width: u32, height: u32, rgb16: &[u16]) -> Result<(), String> {
    if rgb16.len() != width as usize * height as usize * 3 {
        return Err("the 16-bit buffer does not match the size".to_string());
    }
    // The encoder takes 16-bit samples as native-endian bytes.
    let bytes: Vec<u8> = rgb16.iter().flat_map(|v| v.to_ne_bytes()).collect();
    let mut out = Cursor::new(Vec::new());
    PngEncoder::new_with_quality(&mut out, CompressionType::Default, FilterType::Adaptive)
        .write_image(&bytes, width, height, ExtendedColorType::Rgb16)
        .map_err(|e| e.to_string())?;
    write_whole(path, |part| {
        std::fs::write(part, out.into_inner()).map_err(|e| e.to_string())
    })
}

/// Writes linear RGB (`width * height * 3` values, rows from the top) as a 32-bit float EXR.
pub fn write_exr(path: &Path, width: u32, height: u32, linear: &[f32]) -> Result<(), String> {
    let (w, h) = (width as usize, height as usize);
    if linear.len() != w * h * 3 {
        return Err("the linear buffer does not match the size".to_string());
    }
    write_whole(path, |part| {
        exr::prelude::write_rgb_file(part, w, h, |x, y| {
            let i = (y * w + x) * 3;
            (linear[i], linear[i + 1], linear[i + 2])
        })
        .map_err(|e| e.to_string())
    })
}

/// Lets `write` fill `<path>.part` and renames that to `path`, so the file at `path` is either
/// complete or not written at all. Creates the folder of `path` if it is missing.
pub(crate) fn write_whole(
    path: &Path,
    write: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    make_dir(path)?;
    let failed = |e: String| format!("{}: {e}", path.display());
    let mut name = path
        .file_name()
        .ok_or_else(|| failed("not a file name".to_string()))?
        .to_os_string();
    name.push(".part");
    let part = path.with_file_name(name);
    let done = write(&part).and_then(|()| std::fs::rename(&part, path).map_err(|e| e.to_string()));
    if done.is_err() {
        // The write error is the one worth reporting.
        let _ = std::fs::remove_file(&part);
    }
    done.map_err(failed)
}

/// Creates the folder of `path` if it is missing.
fn make_dir(path: &Path) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    Ok(())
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
    write_whole(path, |part| {
        std::fs::write(part, bytes.into_inner()).map_err(|e| e.to_string())
    })
}

/// The bytes of image data in one chunk of [`write_png_watched`].
const CHUNK: usize = 1 << 20;
/// The rows [`write_png_watched`] writes between two reports.
const ROWS: usize = 16;

/// Writes an RGB8 PNG of `width` x `height` whose pixels `fill` makes and writes a few rows at a
/// time, so that the picture is never whole in memory. `fill` gives `false` to stop; then, as
/// after an error, no part is left and an older file stays.
pub fn write_png_rows(
    path: &Path,
    [width, height]: [u32; 2],
    fill: &mut dyn FnMut(&mut dyn Write) -> Result<bool, String>,
) -> Result<bool, String> {
    let mut stopped = false;
    let written = write_whole(path, |part| {
        let failed = |e: png::EncodingError| e.to_string();
        let file = std::fs::File::create(part).map_err(|e| e.to_string())?;
        let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Balanced);
        encoder.set_filter(png::Filter::Adaptive);
        let mut writer = encoder.write_header().map_err(failed)?;
        let mut stream = writer.stream_writer_with_size(CHUNK).map_err(failed)?;
        stopped = !fill(&mut stream)?;
        if stopped {
            return Err(String::new());
        }
        stream.finish().map_err(failed)?;
        writer.finish().map_err(failed)
    });
    if stopped {
        return Ok(false);
    }
    written.map(|()| true)
}

/// Writes `image` as an RGB8 PNG row by row into the file, for a picture too large to be encoded
/// in memory first: `watch` is told the rows done of all rows and asked between them whether to
/// stop. `false` when it was stopped; then, as after an error, no part is left and an older file
/// stays. The pixels are those [`write_png`] writes, the bytes of the file are not.
pub fn write_png_watched(path: &Path, image: &Image, watch: &dyn Watch) -> Result<bool, String> {
    let (width, height) = (image.width as usize, image.height as usize);
    if width == 0 || height == 0 || image.rgb.len() != width * height * 3 {
        return Err("the pixels do not match the size".to_string());
    }
    write_png_rows(path, [image.width, image.height], &mut |stream| {
        watch.progress(0, height as u64);
        for (n, rows) in image.rgb.chunks(width * 3 * ROWS).enumerate() {
            if watch.cancelled() {
                break;
            }
            stream.write_all(rows).map_err(|e| e.to_string())?;
            watch.progress((n * ROWS + rows.len() / (width * 3)) as u64, height as u64);
        }
        // Asked once more: nothing may take the place of an older file after a stop.
        Ok(!watch.cancelled())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture with noise, so that no two rows are alike.
    fn noisy(width: u32, height: u32) -> Image {
        let rgb = (0..width * height * 3)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
            .collect();
        Image { width, height, rgb }
    }

    /// Keeps the rows told and stops once `after` of them are done.
    struct Rows {
        told: std::sync::Mutex<Vec<(u64, u64)>>,
        after: u64,
    }

    impl Watch for Rows {
        fn progress(&self, done: u64, total: u64) {
            self.told.lock().unwrap().push((done, total));
        }

        fn cancelled(&self) -> bool {
            self.told
                .lock()
                .unwrap()
                .last()
                .is_some_and(|t| t.0 >= self.after)
        }
    }

    fn rows(after: u64) -> Rows {
        Rows {
            told: Default::default(),
            after,
        }
    }

    fn temp(tag: &str) -> std::path::PathBuf {
        let name = format!("lumlith-trace-png-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_watched_png_has_the_pixels_of_the_other() {
        let dir = temp("same");
        for (width, height) in [(1, 1), (3, 2), (7, 16), (300, 129), (1000, 700)] {
            let image = noisy(width, height);
            let (a, b) = (dir.join("a.png"), dir.join("b.png"));
            write_png(&a, &image).unwrap();
            let watch = rows(u64::MAX);
            assert!(write_png_watched(&b, &image, &watch).unwrap());
            let read = |path| image::open(path).unwrap().into_rgb8();
            assert_eq!(read(&b).dimensions(), (width, height));
            assert_eq!(read(&b).into_raw(), read(&a).into_raw());
            let told = watch.told.into_inner().unwrap();
            assert_eq!(told[0], (0, u64::from(height)));
            assert!(told.windows(2).all(|w| w[0].0 < w[1].0));
            assert_eq!(
                told.last(),
                Some(&(u64::from(height), u64::from(height))),
                "{width} x {height}"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_stopped_png_leaves_nothing_and_keeps_an_older_file() {
        let dir = temp("stop");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.png");
        let image = noisy(300, 100);
        // Before the first row, in the middle and after the last.
        for after in [0, 48, 100] {
            let watch = rows(after);
            assert!(!write_png_watched(&path, &image, &watch).unwrap());
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "{after}");
        }
        std::fs::write(&path, b"older").unwrap();
        assert!(!write_png_watched(&path, &image, &rows(48)).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"older");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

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
}
