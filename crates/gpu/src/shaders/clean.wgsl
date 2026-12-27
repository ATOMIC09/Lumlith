// The noise filter of path traced pictures (`clean.rs`). It works on the reflected light without
// the surface's texture: (mean - own light) / albedo, so that textures stay as they are. The
// passes, over a window of image rows: `prepare`, `dots` (rare bright samples), `pool` (the noise
// estimate), five of `smooth_round` with holes between the neighbours, and `finish`.

struct CameraU {
    eye: vec4<f32>,
    forward: vec4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    step: vec2<f32>,
    size: vec2<u32>,
    ortho: u32,
}

struct CleanU {
    // Image width and window height.
    size: vec2<u32>,
    // The image row of the window's first row.
    top: u32,
    // The image rows above this one have `above` samples, the others `below`.
    split: u32,
    above: u32,
    below: u32,
    // The distance between the neighbours of a round.
    step: u32,
    // The window rows `finish` writes.
    first: u32,
    end: u32,
    // The widest round whose own change is spread again: two rounds come after it.
    spread: u32,
    // The most of the light cut off dots and spread that `finish` gives back to a pixel, in that
    // pixel's own smoothed light.
    most: f32,
    // 1 when the render has sunbeams: their sums are left out of the filter and added back.
    beams: u32,
}

// A pixel between the passes: the light without texture and the variance of its luminance (below
// 0 for a pixel that is left alone), and what was cut off it, to be spread over its surface.
struct Px {
    light: vec4<f32>,
    cut: vec4<f32>,
}

@group(0) @binding(0) var<uniform> cam: CameraU;
@group(0) @binding(1) var<uniform> clean: CleanU;
// Three sums per image pixel.
@group(0) @binding(2) var<storage, read> sums: array<f32>;
// Behind one word of flags per image pixel: the sum of the squared luminances of its samples;
// with sunbeams, behind those three sums of the light the air added (see `path.wgsl`).
@group(0) @binding(3) var<storage, read> moments: array<u32>;
// Two values per window pixel (`guides.wgsl`).
@group(0) @binding(4) var<storage, read> guides: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read> src: array<Px>;
@group(0) @binding(6) var<storage, read_write> dst: array<Px>;
// Three per image pixel, on the scale of the sums.
@group(0) @binding(7) var<storage, read_write> out: array<f32>;

const LUMA: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

// The sums of the sunbeams of the image pixel `index`.
fn beam_sum(index: u32) -> vec3<f32> {
    if clean.beams == 0u {
        return vec3<f32>(0.0);
    }
    let b = 2u * cam.size.x * cam.size.y + index * 3u;
    return vec3<f32>(bitcast<f32>(moments[b]), bitcast<f32>(moments[b + 1u]), bitcast<f32>(moments[b + 2u]));
}
// The least albedo divided by.
const FLOOR: f32 = 0.02;
// How many spreads of its neighbours a pixel may stand above their mean.
const DOT_SPREAD: f32 = 1.5;
// The most that is cut off, in the pixel's own standard errors: more samples cut less.
const DOT_ROOM: f32 = 2.0;
// How large a difference in light may be, in standard errors, to count as noise.
const LIGHT_ROOM: f32 = 2.0;

fn own_only(p: u32) -> bool {
    return all(guides[p * 2u + 1u].xyz == vec3<f32>(0.0));
}

fn albedo_of(p: u32) -> vec3<f32> {
    return max(guides[p * 2u + 1u].xyz, vec3<f32>(FLOOR));
}

fn normal_of(p: u32) -> vec3<f32> {
    let f = unpack2x16snorm(bitcast<u32>(guides[p * 2u + 1u].w));
    var n = vec3<f32>(f, 1.0 - abs(f.x) - abs(f.y));
    if n.z < 0.0 {
        n = vec3<f32>((vec2<f32>(1.0) - abs(f.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), f >= vec2<f32>(0.0)), n.z);
    }
    return normalize(n);
}

// A pixel as a place on a surface.
struct Place {
    point: vec3<f32>,
    normal: vec3<f32>,
    // The width of a pixel there, in blocks.
    wide: f32,
}

fn place(x: u32, y: u32) -> Place {
    let p = y * clean.size.x + x;
    let px = f32(x) + 0.5;
    let py = f32(y + clean.top) + 0.5;
    let u = (px - 0.5 * f32(cam.size.x)) * cam.step.x;
    let v = (0.5 * f32(cam.size.y) - py) * cam.step.y;
    let t = guides[p * 2u].w;
    var point: vec3<f32>;
    var wide = cam.step.y;
    if cam.right.w != 0.0 {
        let d = (cam.forward.xyz * cos(u) + cam.right.xyz * sin(u)) * cos(v) + cam.up.xyz * sin(v);
        point = cam.eye.xyz + d * t;
        wide *= t;
    } else if cam.ortho == 0u {
        point = cam.eye.xyz + normalize(cam.forward.xyz + cam.right.xyz * u + cam.up.xyz * v) * t;
        wide *= t;
    } else {
        point = cam.eye.xyz + cam.right.xyz * u + cam.up.xyz * v + cam.forward.xyz * t;
    }
    return Place(point, normal_of(p), wide);
}

// How much `q` is of the same surface as `p`: 1 the same, 0 another.
fn same_surface(p: Place, q: Place) -> f32 {
    let turn = max(dot(p.normal, q.normal), 0.0);
    let off = abs(dot(p.normal, q.point - p.point)) / (p.wide + 1e-4);
    return pow(turn, 8.0) * exp(-off * 0.1);
}

fn inside(q: vec2<i32>) -> bool {
    return q.x >= 0 && q.y >= 0 && q.x < i32(clean.size.x) && q.y < i32(clean.size.y);
}

@compute @workgroup_size(8, 8)
fn prepare(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= clean.size.x || id.y >= clean.size.y {
        return;
    }
    let p = id.y * clean.size.x + id.x;
    let y = id.y + clean.top;
    let index = y * cam.size.x + id.x;
    let samples = select(clean.below, clean.above, y < clean.split);
    var px = Px(vec4<f32>(0.0, 0.0, 0.0, -1.0), vec4<f32>(0.0));
    if samples != 0u && !own_only(p) {
        let n = f32(samples);
        let mean = (vec3<f32>(sums[index * 3u], sums[index * 3u + 1u], sums[index * 3u + 2u]) - beam_sum(index)) / n;
        let squares = bitcast<f32>(moments[cam.size.x * cam.size.y + index]) / n;
        let lum = dot(mean, LUMA);
        // With very few samples nothing is known: as noisy as it is bright.
        var variance = lum * lum;
        if samples >= 4u {
            variance = max(squares - lum * lum, 0.0) / (n - 1.0);
        }
        let albedo = albedo_of(p);
        let under = max(dot(albedo, LUMA), FLOOR);
        px.light = vec4<f32>((mean - guides[p * 2u].xyz) / albedo, variance / (under * under));
    }
    dst[p] = px;
}

// Cuts a pixel that stands far above its neighbours of the same surface, at most by what its own
// noise explains.
@compute @workgroup_size(8, 8)
fn dots(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= clean.size.x || id.y >= clean.size.y {
        return;
    }
    let p = id.y * clean.size.x + id.x;
    var px = src[p];
    if px.light.w < 0.0 {
        dst[p] = px;
        return;
    }
    let here = place(id.x, id.y);
    var count = 0.0;
    var sum = 0.0;
    var squares = 0.0;
    // Ends: `dy` counts from -2 to 2.
    for (var dy = -2; dy <= 2; dy++) {
        // Ends: `dx` counts from -2 to 2.
        for (var dx = -2; dx <= 2; dx++) {
            let q = vec2<i32>(id.xy) + vec2<i32>(dx, dy);
            if (dx == 0 && dy == 0) || !inside(q) {
                continue;
            }
            let other = src[u32(q.y) * clean.size.x + u32(q.x)].light;
            if other.w < 0.0 || same_surface(here, place(u32(q.x), u32(q.y))) < 0.5 {
                continue;
            }
            let l = dot(other.xyz, LUMA);
            count += 1.0;
            sum += l;
            squares += l * l;
        }
    }
    if count >= 1.0 {
        let mean = sum / count;
        let spread = sqrt(max(squares / count - mean * mean, 0.0));
        let l = dot(px.light.xyz, LUMA);
        let over = l - (mean + DOT_SPREAD * spread);
        if over > 0.0 && l > 0.0 {
            let keep = 1.0 - min(over, DOT_ROOM * sqrt(px.light.w)) / l;
            px.cut = vec4<f32>(px.light.xyz * (1.0 - keep), 0.0);
            px.light = vec4<f32>(px.light.xyz * keep, px.light.w * keep * keep);
        }
    }
    dst[p] = px;
}

// The noise estimate over 7 x 7 pixels of the same surface: a pixel that had no rare hit yet
// looks calm but is not.
@compute @workgroup_size(8, 8)
fn pool(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= clean.size.x || id.y >= clean.size.y {
        return;
    }
    let p = id.y * clean.size.x + id.x;
    var px = src[p];
    if px.light.w < 0.0 {
        dst[p] = px;
        return;
    }
    let here = place(id.x, id.y);
    var total = 0.0;
    var variance = 0.0;
    // Ends: `dy` counts from -3 to 3.
    for (var dy = -3; dy <= 3; dy++) {
        // Ends: `dx` counts from -3 to 3.
        for (var dx = -3; dx <= 3; dx++) {
            let q = vec2<i32>(id.xy) + vec2<i32>(dx, dy);
            if !inside(q) {
                continue;
            }
            let v = src[u32(q.y) * clean.size.x + u32(q.x)].light.w;
            if v < 0.0 {
                continue;
            }
            let w = same_surface(here, place(u32(q.x), u32(q.y)));
            total += w;
            variance += w * v;
        }
    }
    if total > 0.0 {
        px.light.w = variance / total;
    }
    dst[p] = px;
}

// The weights of a 5 wide kernel by the distance from the middle.
fn kernel(d: i32) -> f32 {
    if d == 0 {
        return 0.375;
    }
    return select(0.0625, 0.25, abs(d) == 1);
}

@compute @workgroup_size(8, 8)
fn smooth_round(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= clean.size.x || id.y >= clean.size.y {
        return;
    }
    let p = id.y * clean.size.x + id.x;
    let px = src[p];
    if px.light.w < 0.0 {
        dst[p] = px;
        return;
    }
    let here = place(id.x, id.y);
    let l = dot(px.light.xyz, LUMA);
    var light = vec3<f32>(0.0);
    var cut = vec3<f32>(0.0);
    var variance = 0.0;
    var total = 0.0;
    var near = 0.0;
    // Ends: `dy` counts from -2 to 2.
    for (var dy = -2; dy <= 2; dy++) {
        // Ends: `dx` counts from -2 to 2.
        for (var dx = -2; dx <= 2; dx++) {
            let q = vec2<i32>(id.xy) + vec2<i32>(dx, dy) * i32(clean.step);
            if !inside(q) {
                continue;
            }
            let other = src[u32(q.y) * clean.size.x + u32(q.x)];
            if other.light.w < 0.0 {
                continue;
            }
            var w = kernel(dx) * kernel(dy) * same_surface(here, place(u32(q.x), u32(q.y)));
            // What was cut off is spread over the surface, whatever its light.
            near += w;
            cut += w * other.cut.xyz;
            let apart = abs(dot(other.light.xyz, LUMA) - l);
            w *= exp(-apart * apart / (LIGHT_ROOM * LIGHT_ROOM * (px.light.w + other.light.w) + 1e-10));
            total += w;
            light += w * other.light.xyz;
            variance += w * w * other.light.w;
        }
    }
    var result = px;
    if total > 0.0 {
        result.light = vec4<f32>(light / total, variance / (total * total));
    }
    if near > 0.0 {
        result.cut = vec4<f32>(cut / near, 0.0);
        // What this round took from or gave to the pixel goes into the spread too, so that the
        // mean light stays; not of the widest rounds, whose changes would not be spread again.
        if clean.step <= clean.spread {
            result.cut += vec4<f32>(px.light.xyz - result.light.xyz, 0.0);
        }
    }
    dst[p] = result;
}

@compute @workgroup_size(8, 8)
fn finish(@builtin(global_invocation_id) id: vec3<u32>) {
    let row = id.y + clean.first;
    if id.x >= clean.size.x || row >= clean.end {
        return;
    }
    let p = row * clean.size.x + id.x;
    let y = row + clean.top;
    let index = (y * cam.size.x + id.x) * 3u;
    let px = src[p];
    // A pixel left alone keeps its sums to the bit.
    if px.light.w < 0.0 {
        out[index] = sums[index];
        out[index + 1u] = sums[index + 1u];
        out[index + 2u] = sums[index + 2u];
        return;
    }
    let samples = f32(select(clean.below, clean.above, y < clean.split));
    var back = px.cut.xyz;
    let most = clean.most * max(dot(px.light.xyz, LUMA), 0.0);
    let more = dot(back, LUMA);
    if more > most {
        back *= most / more;
    }
    let value = guides[p * 2u].xyz + albedo_of(p) * (px.light.xyz + back);
    let sum = max(value, vec3<f32>(0.0)) * samples + beam_sum(y * cam.size.x + id.x);
    out[index] = sum.x;
    out[index + 1u] = sum.y;
    out[index + 2u] = sum.z;
}
