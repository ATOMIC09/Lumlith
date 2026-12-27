//! The filter on made-up pictures: sums, moments and guides written by hand.

use wgpu::util::DeviceExt;

use super::{Filter, Passes, band_of, windows};
use crate::camera::CameraParams;
use crate::{Gpu, test_lock};

const W: u32 = 96;
const H: u32 = 96;
const N: u32 = 64;

/// A pixel of a made-up picture.
#[derive(Clone, Copy)]
struct Pixel {
    /// The mean light and the variance of that mean.
    mean: f32,
    variance: f32,
    own: f32,
    albedo: f32,
    /// Faces +x instead of towards the eye.
    turned: bool,
}

const FLAT: Pixel = Pixel {
    mean: 0.2,
    variance: 0.0,
    own: 0.0,
    albedo: 0.5,
    turned: false,
};

/// Cleans the picture of `pixel`, in windows of at most `window_pixels`; gives the mean light.
fn clean(pixel: impl Fn(u32, u32) -> Pixel, window_pixels: u64) -> Option<(Vec<f32>, Vec<f32>)> {
    let gpu = match Gpu::open(None) {
        Ok(g) => g,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("skipped: {e}");
            return None;
        }
        Err(e) => panic!("{e}"),
    };
    let passes = Passes::new(&gpu.device).unwrap();
    let filter = Filter::new(&gpu.device, &gpu.queue, passes, [W, H], window_pixels).unwrap();
    let mut sums = Vec::new();
    let mut flags = vec![0u32; (W * H) as usize];
    for y in 0..H {
        for x in 0..W {
            let p = pixel(x, y);
            sums.extend([p.mean * N as f32; 3]);
            // The variance of the mean is (squares / n - mean^2) / (n - 1).
            let squares = (p.variance * (N - 1) as f32 + p.mean * p.mean) * N as f32;
            flags.push(squares.to_bits());
        }
    }
    let buffer = |contents: &[u8], usage| {
        gpu.device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents,
                usage,
            })
    };
    let storage = wgpu::BufferUsages::STORAGE;
    let sums_buffer = buffer(bytemuck::cast_slice(&sums), storage);
    let flags = buffer(bytemuck::cast_slice(&flags), storage);
    // Parallel rays towards -z: a surface at one distance is a plane.
    let camera = trace::Camera {
        eye: [0.0; 3],
        yaw: 180.0,
        pitch: 0.0,
        fov: 60.0,
        horizontal_fov: false,
        width: W,
        height: H,
        ortho: Some(f64::from(H) / 16.0),
        blur: 0.0,
        sharp: f64::INFINITY,
        panorama: false,
    };
    let camera = buffer(
        bytemuck::bytes_of(&CameraParams::new(&camera, [0; 3])),
        wgpu::BufferUsages::UNIFORM,
    );
    for window in windows(H, filter.band) {
        let mut guides: Vec<f32> = Vec::new();
        for y in window.top..window.top + window.rows {
            for x in 0..W {
                let p = pixel(x, y);
                // The normal folded to two numbers: +z is (0, 0), +x is (1, 0).
                let folded: u32 = if p.turned { 0x7fff } else { 0 };
                guides.extend([p.own, p.own, p.own, 10.0]);
                guides.extend([p.albedo, p.albedo, p.albedo, f32::from_bits(folded)]);
            }
        }
        gpu.queue
            .write_buffer(&filter.guides, 0, bytemuck::cast_slice(&guides));
        filter
            .run(window, (0, N, N), &camera, &sums_buffer, &flags)
            .unwrap();
    }
    let out = filter.read().unwrap();
    let means = out.iter().step_by(3).map(|v| v / N as f32).collect();
    Some((
        means,
        sums.iter().step_by(3).map(|v| v / N as f32).collect(),
    ))
}

/// A number in [-1, 1) that differs from pixel to pixel.
fn jitter(x: u32, y: u32) -> f32 {
    let h = (x.wrapping_mul(0x9e37_79b9) ^ y.wrapping_mul(0x85eb_ca6b)).wrapping_mul(0x2545_f491);
    (h >> 8) as f32 / (1u32 << 23) as f32 - 1.0
}

fn mean(values: &[f32]) -> f32 {
    // In f64: an f32 sum of thousands of values is too coarse for these checks.
    (values.iter().map(|v| f64::from(*v)).sum::<f64>() / values.len() as f64) as f32
}

fn spread(values: &[f32]) -> f32 {
    let m = mean(values);
    (values.iter().map(|v| (v - m) * (v - m)).sum::<f32>() / values.len() as f32).sqrt()
}

#[test]
fn a_noisy_wall_gets_calm_and_keeps_its_mean() {
    let _guard = test_lock();
    // Uniform in +-0.1: a variance of 0.1^2 / 3.
    let wall = |x, y| Pixel {
        mean: 0.2 + 0.1 * jitter(x, y),
        variance: 0.01 / 3.0,
        ..FLAT
    };
    let Some((out, raw)) = clean(wall, 1 << 20) else {
        return;
    };
    assert!(
        spread(&out) < spread(&raw) / 4.0,
        "{} {}",
        spread(&out),
        spread(&raw)
    );
    assert!((mean(&out) / mean(&raw) - 1.0).abs() < 0.01);
}

#[test]
fn edges_and_textures_stay() {
    let _guard = test_lock();
    // Left and right face different ways and have different light with little noise; the lower
    // half has a chequered texture under even light.
    let picture = |x: u32, y: u32| {
        let albedo = if y >= H / 2 && (x + y).is_multiple_of(2) {
            0.8
        } else {
            0.4
        };
        let light = if x < W / 2 { 0.2 } else { 0.6 };
        Pixel {
            mean: albedo * light,
            variance: 1e-8,
            albedo,
            turned: x >= W / 2,
            ..FLAT
        }
    };
    let Some((out, raw)) = clean(picture, 1 << 20) else {
        return;
    };
    for (a, b) in out.iter().zip(&raw) {
        assert!((a - b).abs() < 0.002, "{a} {b}");
    }
    // The same two lights on one surface.
    let lights = |x: u32, _| Pixel {
        mean: if x < W / 2 { 0.1 } else { 0.3 },
        variance: 1e-8,
        ..FLAT
    };
    let (out, raw) = clean(lights, 1 << 20).unwrap();
    for (a, b) in out.iter().zip(&raw) {
        assert!((a - b).abs() < 0.002, "{a} {b}");
    }
}

#[test]
fn a_white_dot_goes_and_its_light_stays_around() {
    let _guard = test_lock();
    // One sample of N was 20 bright.
    let dot = |x, y| {
        let mut p = FLAT;
        if (x, y) == (40, 40) {
            p.mean += 20.0 / N as f32;
            p.variance = (20.0 / N as f32).powi(2);
        }
        p
    };
    let Some((out, raw)) = clean(dot, 1 << 20) else {
        return;
    };
    let at = (40 * W + 40) as usize;
    assert!(out[at] < 0.22, "{}", out[at]);
    let given = (mean(&out) - 0.2) * (W * H) as f32;
    let taken = (mean(&raw) - 0.2) * (W * H) as f32;
    assert!((given / taken - 1.0).abs() < 0.2, "{given} {taken}");
}

#[test]
fn own_light_stays_to_the_bit() {
    let _guard = test_lock();
    let sky = |x: u32, y: u32| {
        let mut p = Pixel {
            mean: 0.3 + 0.1 * jitter(x, y),
            variance: 0.01,
            ..FLAT
        };
        if x < 20 {
            p.albedo = 0.0;
            p.own = 0.3;
        }
        p
    };
    let Some((out, raw)) = clean(sky, 1 << 20) else {
        return;
    };
    for y in 0..H {
        for x in 0..20 {
            let i = (y * W + x) as usize;
            assert_eq!(out[i].to_bits(), raw[i].to_bits());
        }
    }
}

#[test]
fn bands_give_the_picture_of_one_window() {
    let _guard = test_lock();
    let wall = |x, y| Pixel {
        mean: 0.2 + 0.1 * jitter(x, y),
        variance: 0.01 / 3.0,
        ..FLAT
    };
    let Some((whole, _)) = clean(wall, 1 << 20) else {
        return;
    };
    // Bands of 8 rows with their borders.
    let (bands, _) = clean(wall, u64::from(W) * 50).unwrap();
    assert_eq!(whole, bands);
}

#[test]
fn windows_cover_the_rows_once() {
    assert_eq!(band_of(100, 200, 1 << 20), (200, 200));
    let (band, window) = band_of(1000, 4000, 1_000_000);
    assert_eq!((band, window), (856, 1000));
    let all: Vec<_> = windows(4000, band).collect();
    assert_eq!(all.first().map(|w| (w.top, w.first)), Some((0, 0)));
    assert!(all.windows(2).all(|p| p[0].end == p[1].first));
    assert_eq!(all.last().map(|w| w.end), Some(4000));
    assert!(all.iter().all(|w| w.rows <= window));
}
