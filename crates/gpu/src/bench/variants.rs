//! Shader variants that each test one cause of the cost of a sample, and their times against the
//! unchanged shader.
//!
//! Every variant is the production path shader changed in memory by text replacements, as the
//! counting shader is.

use wgpu::util::DeviceExt;

use super::{
    Schedule, TimeCase, bind_group, buffer, check_size, encode_dispatch, production_pipeline,
    read_words, time_cases_with, variant_source,
};
use crate::albedo::{CameraParams, GpuScene, build_pipeline_with};
use crate::path::{LightParams, light_params, render_path_batched};

/// One set of `(find, replace)` pairs of [`variant_source`].
type Changes = &'static [(&'static str, &'static str)];

/// Which run-time checks a shader is built with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checks {
    /// All of them, as the production shader.
    All,
    /// All but the index bounds checks.
    NoIndex,
    /// All but the forced bounding of loops.
    NoLoopBounds,
    /// None.
    Off,
}

impl Checks {
    /// The checks to build with; `None` for all of them.
    fn runtime(self) -> Option<wgpu::ShaderRuntimeChecks> {
        let mut checks = wgpu::ShaderRuntimeChecks::checked();
        match self {
            Checks::All => return None,
            Checks::NoIndex => checks.bounds_checks = false,
            Checks::NoLoopBounds => checks.force_loop_bounding = false,
            Checks::Off => checks = wgpu::ShaderRuntimeChecks::unchecked(),
        }
        Some(checks)
    }
}

/// One shader variant.
pub struct Variant {
    /// The name in the table.
    pub name: &'static str,
    /// The variant traces the same paths as the production shader, so it must give the same sums.
    pub same_paths: bool,
    /// The shader's run-time checks it is built with.
    pub checks: Checks,
    /// The case its time is divided by.
    pub base: &'static str,
    /// The change sets, applied one after the other.
    pub changes: &'static [Changes],
}

/// The most pixels the `shuffled` variant takes: `index * 4651` must fit in 32 bits.
const SHUFFLE_FACTOR: u64 = 4651;

// ---- Helpers of the variants that repeat work.

/// `zero`, the unused uniform word (always 0, which the compiler cannot know), and `b_sink`,
/// which repeated work is mixed into so that it cannot be dropped.
const HELPERS: Changes = &[
    (
        "    aim: u32,\n}\n",
        "    aim: u32,
    // Always 0.
    zero: u32,
}

var<private> b_sink: u32 = 0u;

fn b_mix_hit(h: Hit) {
    b_sink ^= u32(h.found) ^ h.rgb ^ bitcast<u32>(h.coverage) ^ bitcast<u32>(h.t) ^ h.part ^ h.pword;
    let v = bitcast<vec3<u32>>(h.normal) ^ bitcast<vec3<u32>>(h.albedo) ^ vec3<u32>(h.cell);
    b_sink ^= v.x ^ v.y ^ v.z ^ bitcast<u32>(h.lum) ^ u32(h.fallback);
}
",
    ),
    // The flags change only if the sink equals one fixed number.
    (
        "sums[index * 3u + 2u] = sum.z;\n",
        "sums[index * 3u + 2u] = sum.z;
    if b_sink == 0x9d2c5681u {
        flags[index] ^= 1u;
    }
",
    ),
];

// ---- Group A: repeated work.

const TWICE_ALL: Changes = &[(
    "fn trace_counting(o: vec3<f32>, d: vec3<f32>) -> Hit {\n",
    "fn trace_counting(o: vec3<f32>, d: vec3<f32>) -> Hit {
    let h = b_walk_once(o, d);
    let keep = skipped;
    b_mix_hit(b_walk_once(o + vec3<f32>(f32(light.zero)), d));
    skipped = keep;
    return h;
}

fn b_walk_once(o: vec3<f32>, d: vec3<f32>) -> Hit {
",
)];

const TWICE_BRICKS: Changes = &[(
    "fn trace_counting(o: vec3<f32>, d: vec3<f32>) -> Hit {\n",
    "fn trace_counting(o: vec3<f32>, d: vec3<f32>) -> Hit {
    let h = b_walk_once(o, d);
    b_bricks_again(o + vec3<f32>(f32(light.zero)), d, h.found, h.t);
    return h;
}

// The brick loop of the walk up to the hit, without entering a brick.
fn b_bricks_again(o: vec3<f32>, d: vec3<f32>, found: bool, t_hit: f32) {
    let cl = clip(o, d, vec3<f32>(g_size));
    if !cl.ok {
        return;
    }
    var bricks = dda_new(o, d, cl.t0, 8.0, vec3<i32>(0), g_grid);
    var t_in = cl.t0;
    for (var iter = 0u; iter < MAX_BRICK_STEPS; iter++) {
        let c = bricks.cell;
        let t_out = max(min(dda_t_exit(&bricks), cl.t1), t_in);
        b_sink ^= words[o_top + u32((c.y * g_grid.z + c.z) * g_grid.x + c.x) + light.zero];
        if t_out >= cl.t1 || (found && t_out >= t_hit) || !dda_advance(&bricks) {
            break;
        }
        t_in = t_out;
    }
}

fn b_walk_once(o: vec3<f32>, d: vec3<f32>) -> Hit {
",
)];

const FAR_CELL_READ: Changes = &[(
    "        let id = brick_cell(entry, c - lo);\n",
    "        let id = brick_cell(entry, c - lo);
        let mixed = (u32(c.x) * 0x8da6b343u) ^ (u32(c.y) * 0xd8163841u) ^ (u32(c.z) * 0xcb1ab31fu) ^ entry ^ light.zero;
        b_sink ^= pool0[hash32(mixed) % arrayLength(&pool0)];
",
)];

const TWICE_PARTS: Changes = &[(
    "        let cand = nearest(first, count, local_o, d, length, after_t, after_i, skip_part);\n",
    "        let cand = nearest(first, count, local_o, d, length, after_t, after_i, skip_part);
        let again = nearest(first + light.zero, count, local_o + vec3<f32>(f32(light.zero)), d, length, after_t, after_i, skip_part);
        b_sink ^= u32(again.found) ^ bitcast<u32>(again.t) ^ again.index ^ again.face ^ again.part ^ u32(again.box_face);
        let an = bitcast<vec3<u32>>(again.normal);
        let ap = bitcast<vec2<u32>>(again.position);
        b_sink ^= an.x ^ an.y ^ an.z ^ ap.x ^ ap.y;
",
)];

const TWICE_NEIGHBOUR: Changes = &[(
    "                if same_across(id, part, u32(cand.box_face), pmin, pmax, cell, point) {\n",
    "                let same = same_across(id, part, u32(cand.box_face), pmin, pmax, cell, point);
                b_sink ^= u32(same_across(id + light.zero, part + light.zero, u32(cand.box_face) + light.zero, pmin, pmax, cell + vec3<i32>(i32(light.zero)), point + vec3<f32>(f32(light.zero))));
                if same {
",
)];

// ---- Group B: the same work done differently.

/// `dda_new` and `dda_advance` with whole-vector maths; the indexed originals stay, unused.
const PLAIN_DDA: Changes = &[
    (
        "fn dda_new(o: vec3<f32>, d: vec3<f32>, t0: f32, size: f32, lo: vec3<i32>, hi: vec3<i32>) -> Dda {\n",
        "fn dda_new(o: vec3<f32>, d: vec3<f32>, t0: f32, size: f32, lo: vec3<i32>, hi: vec3<i32>) -> Dda {
    let p = o + d * t0;
    let c = clamp(vec3<i32>(clamp(floor(p / size), vec3<f32>(-1e9), vec3<f32>(1e9))), lo, hi - vec3<i32>(1));
    let pos = d > vec3<f32>(0.0);
    let neg = d < vec3<f32>(0.0);
    // An axis with a direction component of 0 never steps.
    let moves = pos | neg;
    let step = select(select(vec3<i32>(0), vec3<i32>(-1), neg), vec3<i32>(1), pos);
    let edge = select(vec3<f32>(c), vec3<f32>(c + vec3<i32>(1)), pos);
    let t_max = select(vec3<f32>(FAR), (edge * size - o) / d, moves);
    let t_delta = select(vec3<f32>(FAR), select(vec3<f32>(-size) / d, vec3<f32>(size) / d, pos), moves);
    return Dda(c, step, t_max, t_delta, lo, hi);
}

fn b_dda_new_indexed(o: vec3<f32>, d: vec3<f32>, t0: f32, size: f32, lo: vec3<i32>, hi: vec3<i32>) -> Dda {
",
    ),
    (
        "fn dda_advance(dda: ptr<function, Dda>) -> bool {\n",
        "fn dda_advance(dda: ptr<function, Dda>) -> bool {
    let t = (*dda).t_max;
    // The same tie order: x, then y, then z.
    let x = t.x <= t.y && t.x <= t.z;
    let y = !x && t.y <= t.z;
    let mask = vec3<bool>(x, y, !x && !y);
    (*dda).cell = (*dda).cell + select(vec3<i32>(0), (*dda).step, mask);
    (*dda).t_max = select(t, t + (*dda).t_delta, mask);
    let c = (*dda).cell;
    return all(c >= (*dda).lo) && all(c < (*dda).hi);
}

fn b_dda_advance_indexed(dda: ptr<function, Dda>) -> bool {
",
    ),
];

/// Every pixel once, but the pixels of a workgroup far apart.
const SHUFFLED: Changes = &[
    (
        "    let index = gid.y * cam.size.x + gid.x;\n",
        "    let index = ((gid.y * cam.size.x + gid.x) * 4651u) % (cam.size.x * cam.size.y);
    let at = vec2<u32>(index % cam.size.x, index / cam.size.x);
",
    ),
    (
        "var px = f32(gid.x) + 0.5;\n        var py = f32(gid.y) + 0.5;\n",
        "var px = f32(at.x) + 0.5;\n        var py = f32(at.y) + 0.5;\n",
    ),
    (
        "px = f32(gid.x) + j.x;\n            py = f32(gid.y) + j.y;\n",
        "px = f32(at.x) + j.x;\n            py = f32(at.y) + j.y;\n",
    ),
];

// ---- Group C: one cause removed.

/// The first pixel of the tile of 8 wide by 4 high, and its index.
const TILE_LEAD: (&str, &str) = (
    "    let index = gid.y * cam.size.x + gid.x;\n",
    "    let index = gid.y * cam.size.x + gid.x;
    let lead = vec2<u32>(gid.x & ~7u, gid.y & ~3u);
    let lead_index = lead.y * cam.size.x + lead.x;
",
);

const TILE_SAME_RAY: Changes = &[
    TILE_LEAD,
    (
        "let key = make_key(index, s);",
        "let key = make_key(lead_index, s);",
    ),
    (
        "var px = f32(gid.x) + 0.5;\n        var py = f32(gid.y) + 0.5;\n",
        "var px = f32(lead.x) + 0.5;\n        var py = f32(lead.y) + 0.5;\n",
    ),
    (
        "px = f32(gid.x) + j.x;\n            py = f32(gid.y) + j.y;\n",
        "px = f32(lead.x) + j.x;\n            py = f32(lead.y) + j.y;\n",
    ),
];

// The jitter comes from the key, so it is the tile's too; the pixel position stays the pixel's.
const TILE_SAME_RANDOM: Changes = &[
    TILE_LEAD,
    (
        "let key = make_key(index, s);",
        "let key = make_key(lead_index, s);",
    ),
];

/// Walks of bounces 1 and later, and all shadow rays, leave the box after 64 blocks.
const SHORT_BOUNCES: Changes = &[
    (
        "    let cl = clip(o, d, vec3<f32>(g_size));\n    if !cl.ok {\n        return no_hit();\n    }\n",
        "    var cl = clip(o, d, vec3<f32>(g_size));
    cl.t1 = min(cl.t1, b_limit);
    if !cl.ok || cl.t0 > cl.t1 {
        return no_hit();
    }
",
    ),
    (
        "see: ptr<function, bool>) -> Stop {\n",
        "see: ptr<function, bool>) -> Stop {\n    b_limit = select(64.0, FAR, bounce == 0u);\n",
    ),
    (
        "skip_cell: vec3<i32>, skip_part: u32) -> f32 {\n    var o = origin;\n",
        "skip_cell: vec3<i32>, skip_part: u32) -> f32 {\n    b_limit = 64.0;\n    var o = origin;\n",
    ),
    (
        "skip_part: u32, u: vec4<f32>) -> f32 {\n",
        "skip_part: u32, u: vec4<f32>) -> f32 {\n    b_limit = 64.0;\n",
    ),
    (
        "const NO_PART: u32 = 0xffffffffu;\n",
        "const NO_PART: u32 = 0xffffffffu;\nvar<private> b_limit: f32 = FAR;\n",
    ),
];

/// Every cell with a model is a full grey cube; the original `hit_cell` stays, unused.
const SOLID_CUBES: Changes = &[(
    "fn hit_cell(m: u32, id: u32, cell: vec3<i32>, o: vec3<f32>, d: vec3<f32>, t_in: f32, t_out: f32) -> Hit {\n",
    "fn hit_cell(m: u32, id: u32, cell: vec3<i32>, o: vec3<f32>, d: vec3<f32>, t_in: f32, t_out: f32) -> Hit {
    let first = words[o_models + 2u * m];
    if words[o_models + 2u * m + 1u] == 0u || (g_skip_on && all(g_skip_cell == cell)) {
        return no_hit();
    }
    // The cell face nearest to the entry point.
    let local = o + d * t_in - vec3<f32>(cell);
    let near = min(abs(local), abs(vec3<f32>(1.0) - local));
    var n = vec3<f32>(0.0, 0.0, 1.0);
    if near.x <= near.y && near.x <= near.z {
        n = vec3<f32>(1.0, 0.0, 0.0);
    } else if near.y <= near.z {
        n = vec3<f32>(0.0, 1.0, 0.0);
    }
    if dot(n, d) > 0.0 {
        n = -n;
    }
    return Hit(true, 0x00808080u, 1.0, t_in, cell, 0u, o_parts + first * PART_WORDS, n, vec3<f32>(0.5), 0.5, false);
}

fn b_hit_cell_parts(m: u32, id: u32, cell: vec3<i32>, o: vec3<f32>, d: vec3<f32>, t_in: f32, t_out: f32) -> Hit {
",
)];

const fn variant(name: &'static str, same_paths: bool, changes: &'static [Changes]) -> Variant {
    Variant {
        name,
        same_paths,
        checks: Checks::All,
        base: "base",
        changes,
    }
}

const fn checked_as(name: &'static str, checks: Checks) -> Variant {
    Variant {
        name,
        same_paths: true,
        checks,
        base: "base",
        changes: &[],
    }
}

/// A variant without any check, timed against `no_checks`.
const fn unchecked(name: &'static str, same_paths: bool, changes: &'static [Changes]) -> Variant {
    Variant {
        name,
        same_paths,
        checks: Checks::Off,
        base: "no_checks",
        changes,
    }
}

/// The variants: repeated work, the same work done differently, one cause removed, checks left
/// out, then changes on top of no checks.
pub const VARIANTS: &[Variant] = &[
    variant("twice_all", true, &[HELPERS, TWICE_ALL]),
    variant("twice_bricks", true, &[HELPERS, TWICE_BRICKS]),
    variant("far_cell_read", true, &[HELPERS, FAR_CELL_READ]),
    variant("twice_parts", true, &[HELPERS, TWICE_PARTS]),
    variant("twice_neighbour", true, &[HELPERS, TWICE_NEIGHBOUR]),
    variant("plain_dda", true, &[PLAIN_DDA]),
    variant("shuffled", true, &[SHUFFLED]),
    variant("tile_same_ray", false, &[TILE_SAME_RAY]),
    variant("tile_same_random", false, &[TILE_SAME_RANDOM]),
    variant("short_bounces", false, &[SHORT_BOUNCES]),
    variant("solid_cubes", false, &[SOLID_CUBES]),
    checked_as("no_index_checks", Checks::NoIndex),
    checked_as("no_loop_bounds", Checks::NoLoopBounds),
    checked_as("no_checks", Checks::Off),
    unchecked("no_checks_twice_parts", true, &[HELPERS, TWICE_PARTS]),
    unchecked("no_checks_twice_bricks", true, &[HELPERS, TWICE_BRICKS]),
    unchecked("no_checks_far_cell_read", true, &[HELPERS, FAR_CELL_READ]),
    unchecked(
        "no_checks_twice_neighbour",
        true,
        &[HELPERS, TWICE_NEIGHBOUR],
    ),
    unchecked("no_checks_plain_dda", true, &[PLAIN_DDA]),
    unchecked("no_checks_shuffled", true, &[SHUFFLED]),
    unchecked("no_checks_tile_same_ray", false, &[TILE_SAME_RAY]),
    unchecked("no_checks_solid_cubes", false, &[SOLID_CUBES]),
];

/// The variants timed again with depth 0 and no aimed rays, against `base_d0`.
const DEPTH0: [&str; 3] = ["shuffled", "no_checks", "solid_cubes"];

/// The shader source of `variant`.
pub fn source_of(variant: &Variant) -> Result<String, String> {
    let changes: Vec<(&str, &str)> = variant
        .changes
        .iter()
        .flat_map(|set| set.iter().copied())
        .collect();
    variant_source(&changes)
}

/// Builds the pipeline of `variant`.
pub fn build_variant(scene: &GpuScene, variant: &Variant) -> Result<wgpu::ComputePipeline, String> {
    build_pipeline_with(
        &scene.device,
        variant.name,
        &source_of(variant)?,
        variant.checks.runtime(),
    )
}

/// The sums of samples 0 and 1 of every pixel by `pipeline`, as bits.
pub fn variant_sums(
    scene: &GpuScene,
    camera: &CameraParams,
    seed: u64,
    path: &trace::PathSettings,
    aimed: bool,
    pipeline: &wgpu::ComputePipeline,
) -> Result<Vec<u32>, String> {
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
    let params = light_params(path, seed, (0, 2), aimed && scene.emitters > 0)?;
    let light = scene
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("light"),
            contents: bytemuck::bytes_of::<LightParams>(&params),
            usage: U::UNIFORM,
        });
    let sums = buffer(scene, "sums", sum_bytes, U::STORAGE | U::COPY_SRC);
    let flags = buffer(scene, "flags", (pixels * 4) as u64, U::STORAGE);
    let back = buffer(scene, "sums readback", sum_bytes, U::MAP_READ | U::COPY_DST);
    let group = bind_group(scene, pipeline, &cam, &sums, &flags, &light, None);
    let mut encoder = scene
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("bench sums"),
        });
    encode_dispatch(&mut encoder, pipeline, &group, camera.size);
    encoder.copy_buffer_to_buffer(&sums, 0, &back, 0, sum_bytes);
    scene.queue.submit([encoder.finish()]);
    read_words(scene, &back)
}

/// One row of the variants table.
#[derive(Debug, Clone, PartialEq)]
pub struct VariantTime {
    /// The name of the case.
    pub name: String,
    /// The case `ratio` is relative to.
    pub base: String,
    /// The case traces the same paths as its base.
    pub same_paths: bool,
    /// Its sums equal those of the production render at the same depth and aim setting.
    pub sums_equal: bool,
    /// Samples per pixel in one dispatch.
    pub batch: u32,
    /// Median milliseconds per sample per pixel image.
    pub median_ms: f64,
    /// Smallest milliseconds per sample per pixel image.
    pub min_ms: f64,
    /// Largest milliseconds per sample per pixel image.
    pub max_ms: f64,
    /// Median over the rounds of this case's time over its base's time in the same round.
    pub ratio: f64,
    /// Smallest of these ratios.
    pub ratio_min: f64,
    /// Largest of these ratios.
    pub ratio_max: f64,
}

struct Case {
    name: String,
    base: &'static str,
    same_paths: bool,
    /// Index into the pipelines; 0 is the production one.
    pipeline: usize,
    depth0: bool,
}

fn median(sorted: &[f64]) -> f64 {
    let n = sorted.len();
    (sorted[(n - 1) / 2] + sorted[n / 2]) / 2.0
}

/// Times the production shader and every variant at depth 5 with aimed rays, then a few of them at
/// depth 0 without, and compares their sums with the production render.
pub fn run_variants(
    scene: &mut GpuScene,
    camera: &CameraParams,
    seed: u64,
    path: &trace::PathSettings,
) -> Result<Vec<VariantTime>, String> {
    let pixels = check_size(camera)? as u64;
    if (pixels - 1) * SHUFFLE_FACTOR > u64::from(u32::MAX) || pixels.is_multiple_of(SHUFFLE_FACTOR)
    {
        return Err("the shuffled variant cannot take this image size".to_string());
    }
    let deep = trace::PathSettings { depth: 5, ..*path };
    let flat = trace::PathSettings { depth: 0, ..*path };

    // The production sums, with aimed rays at depth 5 and without them at depth 0.
    let settings = trace::Settings {
        samples: 2,
        seed,
        threads: None,
    };
    let was_aimed = scene.aimed;
    let mut references = Vec::new();
    for (aimed, path) in [(true, &deep), (false, &flat)] {
        scene.set_aimed_rays(aimed);
        let sums = render_path_batched(scene, camera, &settings, path, Some(2));
        scene.set_aimed_rays(was_aimed);
        references.push(sums?.sums.iter().map(|v| v.to_bits()).collect::<Vec<u32>>());
    }

    let scene = &*scene;
    let mut pipelines = vec![production_pipeline(scene)?.clone()];
    for v in VARIANTS {
        pipelines.push(build_variant(scene, v)?);
    }
    let case = |name: &str, base, same_paths, pipeline, depth0| Case {
        name: name.to_string(),
        base,
        same_paths,
        pipeline,
        depth0,
    };
    let mut cases = vec![case("base", "base", true, 0, false)];
    for (i, v) in VARIANTS.iter().enumerate() {
        cases.push(case(v.name, v.base, v.same_paths, i + 1, false));
    }
    cases.push(case("base_again", "base", true, 0, false));
    cases.push(case("base_d0", "base_d0", true, 0, true));
    for name in DEPTH0 {
        let i = VARIANTS
            .iter()
            .position(|v| v.name == name)
            .ok_or_else(|| format!("no variant {name}"))?;
        cases.push(case(
            &format!("{name}_d0"),
            "base_d0",
            VARIANTS[i].same_paths,
            i + 1,
            true,
        ));
    }

    let mut equal = Vec::with_capacity(cases.len());
    for c in &cases {
        let (path, aimed) = if c.depth0 {
            (&flat, false)
        } else {
            (&deep, true)
        };
        let sums = variant_sums(scene, camera, seed, path, aimed, &pipelines[c.pipeline])?;
        equal.push(sums == references[usize::from(c.depth0)]);
    }

    let timed: Vec<TimeCase<'_>> = cases
        .iter()
        .map(|c| TimeCase {
            name: c.name.clone(),
            pipeline: &pipelines[c.pipeline],
            path: if c.depth0 { flat } else { deep },
            aimed: !c.depth0,
            sun_rays: true,
        })
        .collect();
    let times = time_cases_with(scene, camera, seed, &timed, &Schedule::VARIANTS)?;

    cases
        .iter()
        .zip(&times)
        .zip(equal)
        .map(|((c, t), sums_equal)| {
            let of = times
                .iter()
                .find(|b| b.name == c.base)
                .ok_or_else(|| format!("no case {}", c.base))?;
            let mut ratios: Vec<f64> = t
                .rounds
                .iter()
                .zip(&of.rounds)
                .map(|(a, b)| a / b)
                .collect();
            ratios.sort_by(f64::total_cmp);
            Ok(VariantTime {
                name: c.name.clone(),
                base: c.base.to_string(),
                same_paths: c.same_paths,
                sums_equal,
                batch: t.batch,
                median_ms: t.median_ms,
                min_ms: t.min_ms,
                max_ms: t.max_ms,
                ratio: median(&ratios),
                ratio_min: ratios[0],
                ratio_max: ratios[ratios.len() - 1],
            })
        })
        .collect()
}
