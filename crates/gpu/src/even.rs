//! The CPU twin of `shaders/even.wgsl`, to test the even numbers of the path shader.

use crate::{Gpu, test_lock};

/// The shader whose functions are tested.
const EVEN_WGSL: &str = include_str!("shaders/even.wgsl");

fn hash32(v: u32) -> u32 {
    let mut x = v;
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

fn low_to_high(v: u32, seed: u32) -> u32 {
    let mut x = v.wrapping_add(seed);
    x ^= x.wrapping_mul(0x12d6_7200);
    x = x.wrapping_mul((seed >> 16) | 1);
    x ^= x.wrapping_mul(0xd565_6b44);
    x ^ x.wrapping_mul(0x907e_ffc0)
}

/// The second dimension of the Sobol sequence at `i`, from its direction numbers.
fn second_dimension(i: u32) -> u32 {
    let (mut v, mut x, mut n) = (0x8000_0000u32, 0, i);
    while n != 0 {
        if n & 1 != 0 {
            x ^= v;
        }
        v ^= v >> 1;
        n >>= 1;
    }
    x
}

/// `even_point` as whole numbers of 32 bits, of which the shader keeps the top 24.
fn even_bits(s: u32, seed: u32) -> [u32; 2] {
    let shuffle = hash32(seed);
    let seed_x = hash32(shuffle);
    let seed_y = hash32(seed_x);
    let i = low_to_high(s.reverse_bits(), shuffle).reverse_bits();
    let x = low_to_high(i, seed_x).reverse_bits();
    let y = low_to_high(second_dimension(i).reverse_bits(), seed_y).reverse_bits();
    [x, y]
}

fn point(s: u32, seed: u32) -> [f64; 2] {
    even_bits(s, seed).map(|v| f64::from(v >> 8) / f64::from(1u32 << 24))
}

#[test]
fn every_set_has_one_point_in_each_elementary_interval() {
    for seed in (0..500).map(|k| hash32(k ^ 0x1234)) {
        for bits in [4u32, 6] {
            let n = 1u32 << bits;
            // All ways to cut the square into `n` boxes of halves of halves, the two
            // dimensions alone among them.
            for of_x in 0..=bits {
                let mut seen = vec![false; n as usize];
                for s in 0..n {
                    let [x, y] = even_bits(s, seed);
                    let top = |v: u32, b: u32| if b == 0 { 0 } else { v >> (32 - b) };
                    let at = (top(x, of_x) << (bits - of_x)) | top(y, bits - of_x);
                    assert!(!seen[at as usize], "seed {seed}, {n} points, {of_x}");
                    seen[at as usize] = true;
                }
            }
        }
    }
}

#[test]
fn two_uses_are_not_correlated() {
    // The mean product of the offsets from the middle of two independent uniform values is 0,
    // with the standard error 1 / (12 sqrt(count)).
    let (pixels, samples) = (4096u32, 64u32);
    let mut sums = [[0f64; 2]; 2];
    let mut same_interval = 0u32;
    for p in 0..pixels {
        for s in 0..samples {
            let a = point(s, hash32(p.wrapping_mul(2)));
            let b = point(s, hash32(p.wrapping_mul(2) + 1));
            for (i, row) in sums.iter_mut().enumerate() {
                for (j, sum) in row.iter_mut().enumerate() {
                    *sum += (a[i] - 0.5) * (b[j] - 0.5);
                }
            }
            same_interval += u32::from((a[0] * 8.0) as u32 == (b[0] * 8.0) as u32);
        }
    }
    let count = f64::from(pixels * samples);
    let error = 1.0 / (12.0 * count.sqrt());
    for sum in sums.iter().flatten() {
        assert!((sum / count).abs() < 5.0 * error, "{}", sum / count);
    }
    let share = f64::from(same_interval) / count;
    assert!((share - 0.125).abs() < 0.005, "{share}");
}

#[test]
fn the_same_sample_of_many_pixels_is_flat() {
    let pixels = 1u32 << 16;
    for s in [0, 1, 2, 3, 7, 16, 63, 255, 1000] {
        let mut bins = [[0u32; 64]; 2];
        for p in 0..pixels {
            // Neighbouring seeds, to find any that goes through.
            let at = point(s, p);
            for (bin, v) in bins.iter_mut().zip(at) {
                bin[(v * 64.0) as usize] += 1;
            }
        }
        // 1024 in a bin, with a standard deviation of 32.
        for n in bins.iter().flatten() {
            assert!((864..=1184).contains(n), "sample {s}: {n}");
        }
    }
}

#[test]
fn the_shader_gives_the_points_of_the_cpu_twin() {
    let _guard = test_lock();
    let device = match Gpu::open(None) {
        Ok(g) => g,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("skipped: {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let count = 4096u32;
    let source = format!(
        "{EVEN_WGSL}
@group(0) @binding(0) var<storage, read_write> out: array<vec2<f32>>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {{
    out[id.x] = even_point(id.x / 4u, hash32(id.x % 4u));
}}
"
    );
    let found = run(&device, &source, count);
    for (n, p) in found.iter().enumerate() {
        let n = n as u32;
        let want = point(n / 4, hash32(n % 4)).map(|v| v as f32);
        assert_eq!(*p, want, "point {n}");
    }
}

/// Runs `source`, which writes `count` pairs of values, and reads them.
fn run(gpu: &Gpu, source: &str, count: u32) -> Vec<[f32; 2]> {
    let device = &gpu.device;
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let size = u64::from(count) * 8;
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let out = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
    let back = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: out.as_entire_binding(),
        }],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(count.div_ceil(64), 1, 1);
    }
    encoder.copy_buffer_to_buffer(&out, 0, &back, 0, size);
    gpu.queue.submit([encoder.finish()]);
    back.slice(..)
        .map_async(wgpu::MapMode::Read, |r| r.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let view = back.slice(..).get_mapped_range().unwrap();
    bytemuck::cast_slice(&view).to_vec()
}
