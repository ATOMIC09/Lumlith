//! Measuring the GPU path tracer: counts of the work of its walks, and times of its dispatches.
//!
//! The counting shader is the production path shader changed in memory by text replacements; the
//! shader files and the production pipeline are not touched.

use std::time::Instant;

use wgpu::util::DeviceExt;

mod session;
mod variants;
pub use session::{SessionCase, session_cases};
pub use variants::{
    Checks, VARIANTS, Variant, VariantTime, build_variant, run_variants, source_of, variant_sums,
};

use crate::albedo::{GpuScene, build_pipeline, limit_error};
use crate::camera::CameraParams;
use crate::path::{LightParams, PATH_WGSL, light_params, render_path_batched};

/// A compute pipeline, as [`TimeCase`] takes it.
pub type Pipeline = wgpu::ComputePipeline;

/// The number of counters per pixel.
pub const FIELD_COUNT: usize = 9;

/// The names of the counters, in the order of [`CountRow::totals`].
pub const FIELDS: [&str; FIELD_COUNT] = [
    "walks",
    "brick_steps",
    "bricks_entered",
    "cell_steps",
    "cells_tested",
    "parts_tested",
    "texels",
    "neighbour_tests",
    "candidates",
];

/// The number of ray kinds: 0 path ray, 1 sun shadow ray, 2 aimed emitter shadow ray.
pub const KINDS: u32 = 3;

/// The lane tile, in pixels.
const TILE_W: usize = 8;
const TILE_H: usize = 4;

/// Bytes before the per-pixel counters: the chosen bounce and kind, and padding.
const HEADER_BYTES: u64 = 16;

/// The declarations the counting shader adds after the last binding.
const DECLARATIONS: &str = "@group(0) @binding(9) var<uniform> light: LightU;

struct BenchBuf { bounce: u32, kind: u32, pad0: u32, pad1: u32, counts: array<u32> }
@group(0) @binding(10) var<storage, read_write> bench: BenchBuf;
var<private> b_bounce: u32 = 0u;
var<private> b_kind: u32 = 0u;
var<private> b_on: bool = false;
var<private> b_counts: array<u32, 9>;

fn b_select(kind: u32) {
    b_kind = kind;
    b_on = kind == bench.kind && b_bounce == bench.bounce;
}

fn b_add(field: u32) {
    if b_on {
        b_counts[field] += 1u;
    }
}
";

/// The `(find, replace)` pairs that turn the production path shader into the counting shader.
/// Every `find` must occur exactly once.
pub const COUNT_CHANGES: &[(&str, &str)] = &[
    (
        "@group(0) @binding(9) var<uniform> light: LightU;\n",
        DECLARATIONS,
    ),
    (
        "fn trace_counting(o: vec3<f32>, d: vec3<f32>) -> Hit {\n",
        "fn trace_counting(o: vec3<f32>, d: vec3<f32>) -> Hit {\n    b_add(0u);\n",
    ),
    (
        "for (var iter = 0u; iter < MAX_BRICK_STEPS; iter++) {\n",
        "for (var iter = 0u; iter < MAX_BRICK_STEPS; iter++) {\n        b_add(1u);\n",
    ),
    (
        "fn walk_brick(entry: u32, at: vec3<i32>, o: vec3<f32>, d: vec3<f32>, t_in: f32, t_out: f32, axis: i32) -> Hit {\n",
        "fn walk_brick(entry: u32, at: vec3<i32>, o: vec3<f32>, d: vec3<f32>, t_in: f32, t_out: f32, axis: i32) -> Hit {\n    b_add(2u);\n",
    ),
    (
        "for (var iter = 0u; iter < MAX_CELL_STEPS; iter++) {\n",
        "for (var iter = 0u; iter < MAX_CELL_STEPS; iter++) {\n        b_add(3u);\n",
    ),
    (
        "let first = words[o_models + 2u * m];\n",
        "b_add(4u);\n    let first = words[o_models + 2u * m];\n",
    ),
    (
        "for (var pi = 0u; pi < count; pi++) {\n",
        "for (var pi = 0u; pi < count; pi++) {\n        b_add(5u);\n",
    ),
    (
        "let s = colour(cand.face, part, cand.position, cell);\n",
        "b_add(6u);\n        let s = colour(cand.face, part, cand.position, cell);\n",
    ),
    (
        "fn same_across(id: u32, part: u32, face: u32, pmin: vec3<f32>, pmax: vec3<f32>, cell: vec3<i32>, point: vec3<f32>) -> bool {\n",
        "fn same_across(id: u32, part: u32, face: u32, pmin: vec3<f32>, pmax: vec3<f32>, cell: vec3<i32>, point: vec3<f32>) -> bool {\n    b_add(7u);\n",
    ),
    // The ray kinds.
    (
        "see: ptr<function, bool>) -> Stop {\n",
        "see: ptr<function, bool>) -> Stop {\n    b_select(0u);\n",
    ),
    (
        "skip_cell: vec3<i32>, skip_part: u32) -> f32 {\n    var o = origin;\n",
        "skip_cell: vec3<i32>, skip_part: u32) -> f32 {\n    b_select(1u);\n    var o = origin;\n",
    ),
    (
        "skip_part: u32, u: vec4<f32>) -> f32 {\n",
        "skip_part: u32, u: vec4<f32>) -> f32 {\n    b_select(2u);\n",
    ),
    (
        "dist: f32, cos_e: f32) -> f32 {\n",
        "dist: f32, cos_e: f32) -> f32 {\n    b_select(2u);\n",
    ),
    // The emitter list entries visited: the sum and the choice of `aim`, the search and the sum
    // of `aim_density`.
    (
        "if range.x == range.y {\n        return 0.0;\n    }\n    var total = 0.0;\n    // Ends: `k` counts up to `range.y`, a list end from our tables.\n    for (var k = range.x; k < range.y; k++) {\n",
        "if range.x == range.y {\n        return 0.0;\n    }\n    var total = 0.0;\n    // Ends: `k` counts up to `range.y`, a list end from our tables.\n    for (var k = range.x; k < range.y; k++) {\n        b_add(8u);\n",
    ),
    (
        "let e = list_emitter(k);\n        let w = candidate_weight(e, point, shade);\n",
        "b_add(8u);\n        let e = list_emitter(k);\n        let w = candidate_weight(e, point, shade);\n",
    ),
    (
        "let mid = (lo + hi) / 2u;\n",
        "b_add(8u);\n        let mid = (lo + hi) / 2u;\n",
    ),
    (
        "if !found || cos_e <= 0.0 {\n        return 0.0;\n    }\n    var total = 0.0;\n    // Ends: `k` counts up to `range.y`, a list end from our tables.\n    for (var k = range.x; k < range.y; k++) {\n",
        "if !found || cos_e <= 0.0 {\n        return 0.0;\n    }\n    var total = 0.0;\n    // Ends: `k` counts up to `range.y`, a list end from our tables.\n    for (var k = range.x; k < range.y; k++) {\n        b_add(8u);\n",
    ),
    // The bounce, and the counters of the pixel at the end.
    (
        "for (var bounce = 0u; bounce <= light.depth; bounce++) {\n",
        "for (var bounce = 0u; bounce <= light.depth; bounce++) {\n        b_bounce = bounce;\n",
    ),
    (
        "sums[index * 3u + 2u] = sum.z;\n",
        "sums[index * 3u + 2u] = sum.z;\n    for (var f = 0u; f < 9u; f++) {\n        bench.counts[index * 9u + f] = b_counts[f];\n    }\n",
    ),
];

/// The production path shader with `changes` applied in order; an error names a `find` text that
/// does not occur exactly once.
pub fn variant_source(changes: &[(&str, &str)]) -> Result<String, String> {
    // A checkout may have CRLF line ends; the find texts use LF.
    let mut source = PATH_WGSL.replace("\r\n", "\n");
    for (find, replace) in changes {
        let n = source.matches(find).count();
        if n != 1 {
            return Err(format!(
                "the shader change text {find:?} occurs {n} times, not once"
            ));
        }
        source = source.replacen(find, replace, 1);
    }
    Ok(source)
}

/// Builds the pipeline of a shader variant (see [`variant_source`]).
pub fn variant_pipeline(
    scene: &GpuScene,
    label: &str,
    changes: &[(&str, &str)],
) -> Result<wgpu::ComputePipeline, String> {
    let source = variant_source(changes)?;
    build_pipeline(&scene.device, label, &source, scene.page_shift)
}

/// The unchanged pipeline of the path render, built if it is not yet.
pub fn production_pipeline(scene: &GpuScene) -> Result<&wgpu::ComputePipeline, String> {
    scene.prepare_path()?;
    scene
        .path_pipeline
        .get()
        .ok_or_else(|| "the path pipeline is missing".to_string())
}

/// The counts of one ray kind, at one bounce or over all bounces.
#[derive(Debug, Clone, PartialEq)]
pub struct CountRow {
    /// The bounce; `None` in a total row.
    pub bounce: Option<u32>,
    /// The ray kind (see [`KINDS`]).
    pub kind: u32,
    /// The counters (see [`FIELDS`]), summed over pixels and samples.
    pub totals: [u64; FIELD_COUNT],
    /// The share of pixels with at least one walk in any sample.
    pub alive: f64,
    /// Brick and cell steps over the steps of 8 x 4 pixel tiles that all take as long as their
    /// slowest pixel, per sample; `None` without steps.
    pub lane_use: Option<f64>,
}

/// What [`count`] measured.
#[derive(Debug, Clone, PartialEq)]
pub struct Counts {
    /// One row per bounce and kind, then one total row per kind.
    pub rows: Vec<CountRow>,
    /// Every counting run added up the same sums, bit for bit, as the production shader.
    pub sums_equal: bool,
}

/// The sum of `steps`, and the sum over the tiles of the largest value times the tile's pixels.
fn tile_use(steps: &[u32], width: usize, height: usize) -> (u64, u64) {
    let (mut used, mut held) = (0u64, 0u64);
    for y0 in (0..height).step_by(TILE_H) {
        for x0 in (0..width).step_by(TILE_W) {
            let (x1, y1) = ((x0 + TILE_W).min(width), (y0 + TILE_H).min(height));
            let mut largest = 0u32;
            for y in y0..y1 {
                for &v in &steps[y * width + x0..y * width + x1] {
                    used += u64::from(v);
                    largest = largest.max(v);
                }
            }
            held += u64::from(largest) * ((x1 - x0) * (y1 - y0)) as u64;
        }
    }
    (used, held)
}

fn ratio(used: u64, held: u64) -> Option<f64> {
    (held > 0).then(|| used as f64 / held as f64)
}

fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource }
}

fn buffer(scene: &GpuScene, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    scene.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage,
        mapped_at_creation: false,
    })
}

/// The bind group of the bindings 0 to 9 of the path shader, and `extra`.
fn bind_group(
    scene: &GpuScene,
    pipeline: &wgpu::ComputePipeline,
    cam: &wgpu::Buffer,
    sums: &wgpu::Buffer,
    flags: &wgpu::Buffer,
    light: &wgpu::Buffer,
    extra: Option<&wgpu::Buffer>,
) -> wgpu::BindGroup {
    let mut entries = vec![
        entry(0, cam.as_entire_binding()),
        entry(1, scene.words.as_entire_binding()),
        entry(2, scene.pages[0].as_entire_binding()),
        entry(3, scene.pages[1].as_entire_binding()),
        entry(4, scene.pages[2].as_entire_binding()),
        entry(5, scene.pages[3].as_entire_binding()),
        entry(6, wgpu::BindingResource::TextureView(&scene.atlas)),
        entry(7, sums.as_entire_binding()),
        entry(8, flags.as_entire_binding()),
        entry(9, light.as_entire_binding()),
    ];
    if let Some(b) = extra {
        entries.push(entry(10, b.as_entire_binding()));
    }
    scene.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("bench"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    })
}

fn encode_dispatch(
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::ComputePipeline,
    group: &wgpu::BindGroup,
    [width, height]: [u32; 2],
) {
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some("bench"),
        timestamp_writes: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
}

fn wait(scene: &GpuScene) -> Result<(), String> {
    scene
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .map(|_| ())
        .map_err(|e| format!("GPU wait failed: {e}"))
}

/// The words of a mappable buffer that the GPU has filled.
fn read_words(scene: &GpuScene, from: &wgpu::Buffer) -> Result<Vec<u32>, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    from.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    wait(scene)?;
    rx.recv()
        .map_err(|_| "the read-back callback never ran".to_string())?
        .map_err(|e| format!("cannot map the read-back buffer: {e}"))?;
    let words = {
        let view = from
            .slice(..)
            .get_mapped_range()
            .map_err(|e| e.to_string())?;
        bytemuck::pod_collect_to_vec(&view)
    };
    from.unmap();
    Ok(words)
}

fn check_size(camera: &CameraParams) -> Result<usize, String> {
    let [width, height] = camera.size;
    if width == 0 || height == 0 {
        return Err("the size must not be zero".to_string());
    }
    Ok(width as usize * height as usize)
}

/// Counts the work of every bounce and ray kind over `settings.samples` samples per pixel, one
/// dispatch per bounce, kind and sample.
pub fn count(
    scene: &GpuScene,
    camera: &CameraParams,
    settings: &trace::Settings,
    path: &trace::PathSettings,
) -> Result<Counts, String> {
    let pixels = check_size(camera)?;
    if settings.samples == 0 {
        return Err("samples must be at least 1".to_string());
    }
    let [width, height] = camera.size.map(|v| v as usize);
    let count_bytes = (pixels * FIELD_COUNT * 4) as u64;
    let sum_bytes = (pixels * 12) as u64;
    let limits = scene.device.limits();
    limit_error(
        "the counter buffer",
        HEADER_BYTES + count_bytes,
        limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size),
    )?;
    let reference = render_path_batched(scene, camera, settings, path, Some(1))?;
    let reference: Vec<u32> = reference.sums.iter().map(|v| v.to_bits()).collect();

    let pipeline = variant_pipeline(scene, "bench counts", COUNT_CHANGES)?;
    use wgpu::BufferUsages as U;
    let cam = scene
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("camera"),
            contents: bytemuck::bytes_of(camera),
            usage: U::UNIFORM,
        });
    let light = buffer(
        scene,
        "light",
        std::mem::size_of::<LightParams>() as u64,
        U::UNIFORM | U::COPY_DST,
    );
    let sums = buffer(
        scene,
        "sums",
        sum_bytes,
        U::STORAGE | U::COPY_SRC | U::COPY_DST,
    );
    let flags = buffer(scene, "flags", (pixels * 8) as u64, U::STORAGE);
    let bench = buffer(
        scene,
        "bench",
        HEADER_BYTES + count_bytes,
        U::STORAGE | U::COPY_SRC | U::COPY_DST,
    );
    let counts_back = buffer(
        scene,
        "counts readback",
        count_bytes,
        U::MAP_READ | U::COPY_DST,
    );
    let sums_back = buffer(scene, "sums readback", sum_bytes, U::MAP_READ | U::COPY_DST);
    let group = bind_group(scene, &pipeline, &cam, &sums, &flags, &light, Some(&bench));

    let samples = settings.samples as usize;
    let mut rows = Vec::new();
    let mut sums_equal = true;
    // Per kind: the totals, the pixels with a walk, and per sample the steps of each pixel over
    // all bounces.
    let mut total = [[0u64; FIELD_COUNT]; KINDS as usize];
    let mut total_alive = vec![vec![false; pixels]; KINDS as usize];
    let mut total_steps = vec![vec![0u32; pixels * samples]; KINDS as usize];
    for bounce in 0..=path.depth {
        for kind in 0..KINDS {
            let k = kind as usize;
            let mut totals = [0u64; FIELD_COUNT];
            let mut alive = vec![false; pixels];
            let (mut used, mut held) = (0u64, 0u64);
            let mut steps = vec![0u32; pixels];
            for s in 0..settings.samples {
                let params =
                    light_params(path, settings.seed, (s, s + 1), scene.aims(), scene.sky_at)?;
                scene
                    .queue
                    .write_buffer(&light, 0, bytemuck::bytes_of(&params));
                scene
                    .queue
                    .write_buffer(&bench, 0, bytemuck::cast_slice(&[bounce, kind, 0, 0]));
                let mut encoder =
                    scene
                        .device
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("bench counts"),
                        });
                if s == 0 {
                    encoder.clear_buffer(&sums, 0, None);
                }
                encode_dispatch(&mut encoder, &pipeline, &group, camera.size);
                encoder.copy_buffer_to_buffer(&bench, HEADER_BYTES, &counts_back, 0, count_bytes);
                let last = s + 1 == settings.samples;
                if last {
                    encoder.copy_buffer_to_buffer(&sums, 0, &sums_back, 0, sum_bytes);
                }
                scene.queue.submit([encoder.finish()]);
                let words = read_words(scene, &counts_back)?;
                for (i, c) in words.as_chunks::<FIELD_COUNT>().0.iter().enumerate() {
                    for (t, v) in totals.iter_mut().zip(c) {
                        *t += u64::from(*v);
                    }
                    if c[0] > 0 {
                        alive[i] = true;
                        total_alive[k][i] = true;
                    }
                    steps[i] = c[1] + c[3];
                    total_steps[k][s as usize * pixels + i] += steps[i];
                }
                let (u, h) = tile_use(&steps, width, height);
                used += u;
                held += h;
                if last {
                    sums_equal &= read_words(scene, &sums_back)? == reference;
                }
            }
            for (t, v) in total[k].iter_mut().zip(totals) {
                *t += v;
            }
            rows.push(CountRow {
                bounce: Some(bounce),
                kind,
                totals,
                alive: alive.iter().filter(|a| **a).count() as f64 / pixels as f64,
                lane_use: ratio(used, held),
            });
        }
    }
    for kind in 0..KINDS {
        let k = kind as usize;
        let (mut used, mut held) = (0u64, 0u64);
        for steps in total_steps[k].chunks(pixels) {
            let (u, h) = tile_use(steps, width, height);
            used += u;
            held += h;
        }
        rows.push(CountRow {
            bounce: None,
            kind,
            totals: total[k],
            alive: total_alive[k].iter().filter(|a| **a).count() as f64 / pixels as f64,
            lane_use: ratio(used, held),
        });
    }
    Ok(Counts { rows, sums_equal })
}

/// How [`time_cases_with`] times: the length of one dispatch and the number of rounds.
struct Schedule {
    /// What one timed dispatch aims to take, the least and the most, in seconds.
    aim: f64,
    least: f64,
    most: f64,
    /// Rounds over all cases; the first is a warm-up.
    rounds: usize,
}

impl Schedule {
    /// Of `--bench times`.
    const TIMES: Schedule = Schedule {
        aim: 0.3,
        least: 0.2,
        most: 0.4,
        rounds: 5,
    };
    /// Of the variants: more cases, so shorter dispatches, and more rounds.
    const VARIANTS: Schedule = Schedule {
        aim: 0.22,
        least: 0.15,
        most: 0.3,
        rounds: 7,
    };
}

/// One case to time: a pipeline and the light it runs with.
pub struct TimeCase<'a> {
    /// The name in the table.
    pub name: String,
    /// A path pipeline with the bindings 0 to 9 of the production one.
    pub pipeline: &'a wgpu::ComputePipeline,
    /// Sun, depth and exposure.
    pub path: trace::PathSettings,
    /// Aimed emitter rays (only when the scene has emitters).
    pub aimed: bool,
    /// The sun's shadow rays; `false` sets the shader's `sun_up` to 0.
    pub sun_rays: bool,
}

/// The times of one case.
#[derive(Debug, Clone, PartialEq)]
pub struct CaseTime {
    /// The name of the case.
    pub name: String,
    /// Samples per pixel in one dispatch.
    pub batch: u32,
    /// Median milliseconds per sample per pixel image.
    pub median_ms: f64,
    /// Smallest milliseconds per sample per pixel image.
    pub min_ms: f64,
    /// Largest milliseconds per sample per pixel image.
    pub max_ms: f64,
    /// Million samples per second, from the median.
    pub msamples_per_second: f64,
    /// Milliseconds per sample of the counted rounds, in the order of the rounds.
    pub rounds: Vec<f64>,
}

struct Prepared<'a> {
    case: &'a TimeCase<'a>,
    light: wgpu::Buffer,
    group: wgpu::BindGroup,
    batch: u32,
    /// Milliseconds per sample of the counted rounds.
    times: Vec<f64>,
}

/// Times every case in turn, round by round, so that a drift of the card's clock hits all cases
/// alike.
pub fn time_cases(
    scene: &GpuScene,
    camera: &CameraParams,
    seed: u64,
    cases: &[TimeCase<'_>],
) -> Result<Vec<CaseTime>, String> {
    time_cases_with(scene, camera, seed, cases, &Schedule::TIMES)
}

fn time_cases_with(
    scene: &GpuScene,
    camera: &CameraParams,
    seed: u64,
    cases: &[TimeCase<'_>],
    schedule: &Schedule,
) -> Result<Vec<CaseTime>, String> {
    let pixels = check_size(camera)?;
    let sum_bytes = (pixels * 12) as u64;
    use wgpu::BufferUsages as U;
    let cam = scene
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("camera"),
            contents: bytemuck::bytes_of(camera),
            usage: U::UNIFORM,
        });
    let sums = buffer(scene, "sums", sum_bytes, U::STORAGE);
    let flags = buffer(scene, "flags", (pixels * 8) as u64, U::STORAGE);

    let dispatch = |p: &Prepared<'_>, batch: u32| -> Result<f64, String> {
        let aim = p.case.aimed && scene.emitters > 0;
        let mut params = light_params(&p.case.path, seed, (0, batch), aim, scene.sky_at)?;
        if !p.case.sun_rays {
            params.sun_up = 0;
        }
        scene
            .queue
            .write_buffer(&p.light, 0, bytemuck::bytes_of(&params));
        let started = Instant::now();
        let mut encoder = scene
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("bench times"),
            });
        encode_dispatch(&mut encoder, p.case.pipeline, &p.group, camera.size);
        scene.queue.submit([encoder.finish()]);
        wait(scene)?;
        Ok(started.elapsed().as_secs_f64())
    };

    let mut prepared = Vec::with_capacity(cases.len());
    for case in cases {
        let light = buffer(
            scene,
            "light",
            std::mem::size_of::<LightParams>() as u64,
            U::UNIFORM | U::COPY_DST,
        );
        let group = bind_group(scene, case.pipeline, &cam, &sums, &flags, &light, None);
        let mut p = Prepared {
            case,
            light,
            group,
            batch: 1,
            times: Vec::new(),
        };
        // Grow the batch (at most fourfold a step) until a dispatch is long enough.
        for _ in 0..12 {
            let seconds = dispatch(&p, p.batch)?;
            let wanted = (schedule.aim / (seconds / f64::from(p.batch)).max(1e-7)) as u32;
            let next = if seconds < schedule.least {
                wanted.min(p.batch.saturating_mul(4))
            } else if seconds > schedule.most {
                wanted.min(p.batch)
            } else {
                p.batch
            }
            .max(1);
            if next == p.batch {
                break;
            }
            p.batch = next;
        }
        prepared.push(p);
    }
    for round in 0..schedule.rounds {
        for p in &mut prepared {
            let seconds = dispatch(p, p.batch)?;
            if round > 0 {
                p.times.push(seconds * 1000.0 / f64::from(p.batch));
            }
        }
    }
    Ok(prepared
        .into_iter()
        .map(|mut p| {
            let rounds = p.times.clone();
            p.times.sort_by(f64::total_cmp);
            let n = p.times.len();
            let median = (p.times[(n - 1) / 2] + p.times[n / 2]) / 2.0;
            CaseTime {
                name: p.case.name.clone(),
                batch: p.batch,
                median_ms: median,
                min_ms: p.times[0],
                max_ms: p.times[n - 1],
                msamples_per_second: pixels as f64 / (median / 1000.0) / 1e6,
                rounds,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::tile_use;

    #[test]
    fn edge_tiles_count_their_own_pixels() {
        // 9 x 5 pixels: tiles of 32, 4 (right), 8 (bottom) and 1 pixels.
        let mut steps = vec![1u32; 45];
        steps[0] = 3;
        steps[44] = 5;
        assert_eq!(tile_use(&steps, 9, 5), (51, 3 * 32 + 4 + 8 + 5));
    }
}
