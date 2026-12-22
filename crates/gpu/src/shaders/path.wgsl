// Path mode: samples of lit paths added to a sum per pixel. A port of `crates/trace/src/path.rs`
// (`pixel`, `radiance`, `first_stop`) with the sky of `sky.rs`, `day_factor` of `emitter.rs` and
// `transmittance` of `walk.rs`; every function names its CPU original. The walk is in `walk.wgsl`,
// which is placed before this file. The aimed emitter rays are a port of `aim.rs` (`aim`,
// `aim_density`, `candidate_weight`, `region_of`) over the emitter sections 6 and 7 of the words.
// All maths is f32.

struct CameraU {
    eye: vec4<f32>,
    forward: vec4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    // The step of the image plane per pixel, see `albedo.wgsl`.
    step: vec2<f32>,
    size: vec2<u32>,
    ortho: u32,
}

// What a path render adds, fixed for the render (`Light` in path.rs), and the batch.
struct LightU {
    // The unit vector towards the sun.
    sun: vec4<f32>,
    // The sky colour at the horizon and at the zenith, linear.
    sky_h: vec4<f32>,
    sky_z: vec4<f32>,
    // x: cosine of the sun's angular radius, y: 1 minus it (from f64), z: `k`, w: `day`.
    consts: vec4<f32>,
    // The seed (low and high word), and the samples `s0` to `s1` of this batch.
    seed_lo: u32,
    seed_hi: u32,
    s0: u32,
    s1: u32,
    // The bounces after the first hit, and 1 when the sun is above the horizon.
    depth: u32,
    sun_up: u32,
    // 1 when aimed emitter rays are on and the scene has emitters (`Tracer::aims`).
    aim: u32,
    // The first image row of the batch.
    row0: u32,
}

@group(0) @binding(0) var<uniform> cam: CameraU;
@group(0) @binding(7) var<storage, read_write> sums: array<f32>;
@group(0) @binding(8) var<storage, read_write> flags: array<u32>;
@group(0) @binding(9) var<uniform> light: LightU;

// How far (in blocks) a ray starts from the surface it leaves, along the surface normal (`OFFSET`).
const OFFSET: f32 = 1e-3;
const TAU: f32 = 6.283185307179586;
// `SUN_IRRADIANCE / PI`.
const SUN_OVER_PI: f32 = 0.75;

// ---- Random numbers: a counter-based 32-bit hash, in place of `random` and `mix` of the CPU.

// A 32-bit integer hash (a good bijection of u32).
fn hash32(v: u32) -> u32 {
    var x = v;
    x ^= x >> 16u;
    x *= 0x7feb352du;
    x ^= x >> 15u;
    x *= 0x846ca68bu;
    x ^= x >> 16u;
    return x;
}

// The key of a sample: a function of the seed, the pixel index and the sample (`pixel` in path.rs).
fn make_key(index: u32, s: u32) -> u32 {
    var h = hash32(light.seed_lo ^ 0x9e3779b9u);
    h = hash32(h ^ light.seed_hi ^ 0x85ebca6bu);
    h = hash32(h + index);
    return hash32(h ^ (s * 0x27d4eb2fu + 0x165667b1u));
}

// `random`: two uniform values in [0, 1) for one use at one bounce of a sample (24 bits each).
fn random(key: u32, bounce: u32, usage: u32) -> vec2<f32> {
    let counter = (bounce << 8u) | usage;
    let h = hash32(key ^ hash32(counter * 0x9e3779b9u + 0x7f4a7c15u));
    let g = hash32(h ^ 0x68e31da4u);
    return vec2<f32>(f32(h >> 8u), f32(g >> 8u)) * (1.0 / 16777216.0);
}

// ---- Light: sky.rs, emitter.rs

// `sky_radiance`: the seen radiance of the sky in the direction with vertical component `y`.
fn sky_radiance(y: f32) -> vec3<f32> {
    let elevation = degrees(asin(clamp(y, -1.0, 1.0)));
    let t = clamp(elevation / 70.0, 0.0, 1.0);
    let s = t * t * (3.0 - 2.0 * t);
    return light.sky_h.xyz + (light.sky_z.xyz - light.sky_h.xyz) * s;
}

// `sky_luminance`: the grey sky light, before `k`.
fn sky_luminance(y: f32) -> f32 {
    return dot(sky_radiance(y), vec3<f32>(0.2126, 0.7152, 0.0722));
}

// ---- Shading maths: path.rs

// `frame`: two unit vectors that with `n` make a right-handed frame.
fn frame_t(n: vec3<f32>) -> vec3<f32> {
    let sign = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (sign + n.z);
    let b = n.x * n.y * a;
    return vec3<f32>(1.0 + sign * n.x * n.x * a, sign * b, -sign * n.x);
}

fn frame_b(n: vec3<f32>) -> vec3<f32> {
    let sign = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (sign + n.z);
    let b = n.x * n.y * a;
    return vec3<f32>(b, sign + n.y * n.y * a, -n.y);
}

// `schlick`.
fn schlick(ior: f32, cos_i: f32) -> f32 {
    let r = (ior - 1.0) / (ior + 1.0);
    let r0 = r * r;
    let m = 1.0 - cos_i;
    let m2 = m * m;
    return r0 + (1.0 - r0) * (m2 * m2 * m);
}

// `reflect`.
fn reflect_dir(d: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    return d - 2.0 * dot(d, n) * n;
}

// `refract`: `d` bent by Snell's law going from air into a medium of index `ior`.
fn refract_dir(d: vec3<f32>, n: vec3<f32>, ior: f32) -> vec3<f32> {
    let eta = 1.0 / ior;
    let cos_i = -dot(d, n);
    let k = eta * cos_i - sqrt(max(1.0 - eta * eta * (1.0 - cos_i * cos_i), 0.0));
    return normalize(eta * d + k * n);
}

// `Tracer::transmittance`: the fraction of light that gets along a ray through see-through
// surfaces; the ray starts out ignoring the part (`skip_cell`, `skip_part`) when `skip_on`.
fn transmittance(origin: vec3<f32>, dir: vec3<f32>, skip_on: bool, skip_cell: vec3<i32>, skip_part: u32) -> f32 {
    var o = origin;
    var left = 1.0;
    g_skip_on = skip_on;
    g_skip_cell = skip_cell;
    g_skip_part = skip_part;
    // Only the distance, the coverage and the spot are read here.
    g_want_linear = false;
    // Ends: `i` counts up to the fixed cap `MAX_PARTIAL`.
    for (var i = 0u; i <= MAX_PARTIAL; i++) {
        let hit = trace_counting(o, dir);
        if !hit.found {
            g_want_linear = true;
            return left;
        }
        if hit.coverage >= 1.0 {
            g_want_linear = true;
            return 0.0;
        }
        left *= 1.0 - hit.coverage;
        o = o + dir * hit.t;
        g_skip_on = true;
        g_skip_cell = hit.cell;
        g_skip_part = hit.part;
    }
    g_want_linear = true;
    return 0.0;
}

// ---- Aimed rays: aim.rs

// How far (in blocks) the shadow ray's hit may lie from the chosen point (`TOLERANCE`).
const AIM_TOLERANCE: f32 = 2e-3;
const PI: f32 = 3.141592653589793;

// The emitter sections (6 and 7 of the words): their offsets, the emitter count, the region grid and
// the offsets of the per-region offsets and of the candidate list.
var<private> o_emit: u32;
var<private> o_edata: u32;
var<private> a_grid: vec3<i32>;
var<private> o_near: u32;
var<private> o_list: u32;

fn init_aim() {
    o_emit = words[14u];
    o_edata = words[16u];
    let n = words[o_emit];
    a_grid = vec3<i32>(i32(words[o_emit + 1u]), i32(words[o_emit + 2u]), i32(words[o_emit + 3u]));
    o_near = o_emit + 5u + 4u * n;
    o_list = o_near + u32(a_grid.x * a_grid.y * a_grid.z) + 1u;
}

// `Tracer::region_of` (and `EmitterIndex::region_of`): the region of a point, given relative to the
// box minimum as all points here are.
fn region_of(point: vec3<f32>) -> vec3<i32> {
    let r = vec3<i32>(floor(clamp(point / 16.0, vec3<f32>(-1e6), vec3<f32>(1e6))));
    return clamp(r, vec3<i32>(0), max(a_grid - vec3<i32>(1), vec3<i32>(0)));
}

// The candidates of `region` are the entries `x` to `y` of the list (`EmitterIndex::candidates`).
fn candidate_range(region: vec3<i32>) -> vec2<u32> {
    let r = o_near + u32((region.y * a_grid.z + region.z) * a_grid.x + region.x);
    return vec2<u32>(words[r], words[r + 1u]);
}

// The emitter index of list entry `k`, and the words of that emitter (cell x, y, z, model).
fn list_emitter(k: u32) -> u32 {
    return o_emit + 5u + 4u * words[o_list + k];
}

// `Tracer::candidate_weight`: the power of the emitter record at word `e` over the squared distance
// to its cell centre (at least 1) from `rel`.
fn candidate_weight(e: u32, rel: vec3<f32>) -> f32 {
    let c = vec3<f32>(f32(words[e]), f32(words[e + 1u]), f32(words[e + 2u])) + vec3<f32>(0.5);
    let d = c - rel;
    return pf(o_edata, 1u + 4u * words[e + 3u] + 3u) / max(dot(d, d), 1.0);
}

// `a` before `b` in cell order: y, then z, then x.
fn cell_before(a: vec3<u32>, b: vec3<u32>) -> bool {
    if a.y != b.y { return a.y < b.y; }
    if a.z != b.z { return a.z < b.z; }
    return a.x < b.x;
}

// `Tracer::aim_density`: the density per solid angle with which an aimed ray from `point` (in
// `region`) would have gone along the direction to the emitter in `cell`, which it meets at distance
// `dist` on a face with cosine `cos_e`; 0 when the emitter is not a candidate.
fn aim_density(point: vec3<f32>, region: vec3<i32>, cell: vec3<i32>, dist: f32, cos_e: f32) -> f32 {
    let range = candidate_range(region);
    let want = vec3<u32>(cell);
    var lo = range.x;
    var hi = range.y;
    var at = 0u;
    var found = false;
    // Ends: `lo..hi` gets shorter every pass (`mid` is inside it and is cut off), or the loop breaks.
    while lo < hi {
        let mid = (lo + hi) / 2u;
        let e = list_emitter(mid);
        let c = vec3<u32>(words[e], words[e + 1u], words[e + 2u]);
        if cell_before(c, want) {
            lo = mid + 1u;
        } else if cell_before(want, c) {
            hi = mid;
        } else {
            at = mid;
            found = true;
            break;
        }
    }
    if !found || cos_e <= 0.0 {
        return 0.0;
    }
    var total = 0.0;
    // Ends: `k` counts up to `range.y`, a list end from our tables.
    for (var k = range.x; k < range.y; k++) {
        total += candidate_weight(list_emitter(k), point);
    }
    if total <= 0.0 {
        return 0.0;
    }
    let e = list_emitter(at);
    let area = pf(o_edata, 1u + 4u * words[e + 3u] + 2u);
    return candidate_weight(e, point) / total * dist * dist / (area * cos_e);
}

// `Tracer::aim`: the grey radiance factor of one aimed ray from `point` (shading normal `shade`, in
// `region`) to a candidate emitter, for the light of the emitter chosen with `u`. The ray ignores the
// part `skip_cell`, `skip_part` when `skip_on`.
fn aim(point: vec3<f32>, region: vec3<i32>, shade: vec3<f32>, skip_on: bool, skip_cell: vec3<i32>, skip_part: u32, u: vec4<f32>) -> f32 {
    let range = candidate_range(region);
    if range.x == range.y {
        return 0.0;
    }
    var total = 0.0;
    // Ends: `k` counts up to `range.y`, a list end from our tables.
    for (var k = range.x; k < range.y; k++) {
        total += candidate_weight(list_emitter(k), point);
    }
    if total <= 0.0 {
        return 0.0;
    }
    // The emitter: the first whose running weight passes `u.x * total`, else the last.
    let target_w = u.x * total;
    var acc = 0.0;
    var chosen = list_emitter(range.y - 1u);
    var chosen_w = candidate_weight(chosen, point);
    // Ends: `k` counts up to `range.y`, a list end from our tables.
    for (var k = range.x; k < range.y; k++) {
        let e = list_emitter(k);
        let w = candidate_weight(e, point);
        acc += w;
        if target_w < acc {
            chosen = e;
            chosen_w = w;
            break;
        }
    }
    let p_j = chosen_w / total;
    let cell = vec3<i32>(i32(words[chosen]), i32(words[chosen + 1u]), i32(words[chosen + 2u]));
    let model = words[chosen + 3u];
    let rec = o_edata + 1u + 4u * model;
    let first_face = words[rec];
    let face_count = words[rec + 1u];
    let emit_area = pf(rec, 2u);
    if face_count == 0u {
        return 0.0;
    }
    // A face in proportion to its area, then a uniform point on it.
    var left = u.y * emit_area;
    var ef = o_edata + 1u + 4u * n_models + 3u * (first_face + face_count - 1u);
    // Ends: `i` counts up to `face_count`, the emitter's face count from our tables.
    for (var i = 0u; i < face_count; i++) {
        let f = o_edata + 1u + 4u * n_models + 3u * (first_face + i);
        let area = pf(f, 2u);
        if left < area {
            ef = f;
            break;
        }
        left -= area;
    }
    let part = o_parts + (words[o_models + 2u * model] + words[ef]) * PART_WORDS;
    let face = words[ef + 1u];
    let a = u.z;
    let b = u.w;
    // The point in cell coordinates (1/16 block), the unit normal and the face of the texture.
    var local = vec3<f32>(0.0);
    var n_e = vec3<f32>(0.0);
    var cface = 0u;
    let shape = words[part];
    if shape == 0u && face < 6u {
        var fr = vec3<f32>(a, 1.0 - b, 1.0);
        if face == 2u { fr = vec3<f32>(1.0 - a, 1.0 - b, 0.0); }
        else if face == 4u { fr = vec3<f32>(1.0, 1.0 - b, 1.0 - a); }
        else if face == 5u { fr = vec3<f32>(0.0, 1.0 - b, a); }
        else if face == 0u { fr = vec3<f32>(a, 1.0, b); }
        else if face == 1u { fr = vec3<f32>(1.0 - a, 0.0, b); }
        let mn = pv(part, 9u);
        let mx = pv(part, 12u);
        local = mn + fr * (mx - mn);
        if !has_face(part, face) {
            return 0.0;
        }
        n_e = face_normal(face);
        cface = face_base(part, face);
    } else if shape == 1u && face == 6u {
        let c0 = pv(part, 9u);
        let right = pv(part, 12u) - c0;
        let down = pv(part, 18u) - c0;
        local = c0 + a * right + b * down;
        let n = cross(right, down);
        n_e = n / max(sqrt(dot(n, n)), 1e-12);
        cface = o_faces + words[part + 7u] * FACE_WORDS;
    } else {
        // A liquid part has no emitting faces.
        return 0.0;
    }
    let world = vec3<f32>(cell) + local / 16.0;
    let v = world - point;
    let dist2 = dot(v, v);
    if dist2 < 1e-12 {
        return 0.0;
    }
    let dist = sqrt(dist2);
    let dir = v / dist;
    let cos_x = dot(shade, dir);
    if cos_x <= 0.0 {
        return 0.0;
    }
    var cos_e = -dot(n_e, dir);
    if shape == 1u {
        cos_e = abs(cos_e);
    }
    if cos_e <= 0.0 {
        return 0.0;
    }
    let surface = colour(cface, part, vec2<f32>(a, b), cell);
    if !surface.ok {
        return 0.0;
    }
    let cast_k = pf(part, 6u) * surface.lum;
    if cast_k <= 0.0 {
        return 0.0;
    }
    // The shadow ray must meet the emitter's cell at the chosen point first. Partial surfaces on the
    // way let part of the light through.
    var origin = point;
    var sk_on = skip_on;
    var sk_cell = skip_cell;
    var sk_part = skip_part;
    var travelled = 0.0;
    var crossed = 0u;
    var through = 1.0;
    // Only distances, coverages and spots are read.
    g_want_linear = false;
    // Ends: every pass breaks, returns or adds 1 to `crossed`, which it does only below `MAX_PARTIAL`.
    loop {
        g_skip_on = sk_on;
        g_skip_cell = sk_cell;
        g_skip_part = sk_part;
        let h = trace_counting(origin, dir);
        if h.found && (words[h.pword + 3u] & 2u) != 0u && all(h.cell == cell) && abs(h.t + travelled - dist) < AIM_TOLERANCE {
            break;
        }
        if h.found && h.coverage < 1.0 && crossed < MAX_PARTIAL {
            through *= 1.0 - h.coverage;
            travelled += h.t;
            origin = point + dir * travelled;
            sk_on = true;
            sk_cell = h.cell;
            sk_part = h.part;
            crossed += 1u;
        } else {
            g_want_linear = true;
            return 0.0;
        }
    }
    g_want_linear = true;
    // Balance heuristic against the cosine-weighted bounce ray, which can meet the same point.
    let p_a = p_j * dist2 / (emit_area * cos_e);
    let p_b = cos_x / PI;
    return cast_k * p_b / (p_a + p_b) * through;
}

// What a ray met, see `Stop` in path.rs: kind 0 is `Miss` (`d` is the direction), 1 is `Hit` (the
// hit, and the origin `o` and direction `d` of the last segment) and 2 is `Mirror` (the new origin
// `o`, direction `d` and the surface left, `cell` and `part`).
struct Stop {
    kind: u32,
    hit: Hit,
    o: vec3<f32>,
    d: vec3<f32>,
    cell: vec3<i32>,
    part: u32,
}

// `first_stop`: the first surface a ray stops at. `see` is set when the ray met a partial surface
// or skipped a same-medium face.
fn first_stop(origin: vec3<f32>, dir: vec3<f32>, skip_on: bool, skip_cell: vec3<i32>, skip_part: u32, key: u32, bounce: u32, see: ptr<function, bool>) -> Stop {
    var base = origin;
    var d = dir;
    var sk_on = skip_on;
    var sk_cell = skip_cell;
    var sk_part = skip_part;
    var travelled = 0.0;
    var start = origin;
    var crossed = 0u;
    // Ends: every pass returns or adds 1 to `crossed`; only that way, below `MAX_PARTIAL`, does it go on.
    loop {
        g_skip_on = sk_on;
        g_skip_cell = sk_cell;
        g_skip_part = sk_part;
        skipped = 0u;
        var hit = trace_counting(start, d);
        if skipped > 0u {
            *see = true;
        }
        if !hit.found {
            return Stop(0u, hit, base, d, vec3<i32>(0), 0u);
        }
        if hit.coverage < 1.0 {
            *see = true;
            let n = hit.normal;
            let ior = pf(hit.pword, 5u);
            let b0 = base;
            let d0 = d;
            if ior > 0.0 {
                let cos_i = clamp(-dot(d, n), 0.0, 1.0);
                if random(key, bounce, 32u + crossed).x < schlick(ior, cos_i) {
                    let p = b0 + d0 * (travelled + hit.t);
                    return Stop(2u, hit, p + n * OFFSET, reflect_dir(d, n), hit.cell, hit.part);
                }
            }
            if crossed < MAX_PARTIAL && random(key, bounce, 16u + crossed).x >= hit.coverage {
                crossed += 1u;
                travelled += hit.t;
                sk_on = true;
                sk_cell = hit.cell;
                sk_part = hit.part;
                start = b0 + d0 * travelled;
                if words[hit.pword + 2u] == 1u && ior > 0.0 {
                    // Into the water: a new segment from the hit point, bent.
                    base = start;
                    d = refract_dir(d, n, ior);
                    travelled = 0.0;
                }
                continue;
            }
        }
        hit.t += travelled;
        return Stop(1u, hit, base, d, hit.cell, hit.part);
    }
    // Not reached: the loop returns.
    return Stop(0u, no_hit(), base, d, vec3<i32>(0), 0u);
}

struct Radiance {
    sum: vec3<f32>,
    fallback: bool,
    see: bool,
}

// `Camera::ray_from` at (`px`, `py`): the eye and the unit direction.
fn camera_ray(px: f32, py: f32) -> array<vec3<f32>, 2> {
    let w = f32(cam.size.x);
    let h = f32(cam.size.y);
    // (px / w * 2 - 1) * extent, with the scale computed on the CPU so that nice numbers stay exact.
    let x = (px - 0.5 * w) * cam.step.x;
    let y = (0.5 * h - py) * cam.step.y;
    var o = cam.eye.xyz;
    var d = cam.forward.xyz;
    if cam.ortho == 0u {
        d = normalize(cam.forward.xyz + cam.right.xyz * x + cam.up.xyz * y);
    } else {
        o = o + cam.right.xyz * x + cam.up.xyz * y;
    }
    return array<vec3<f32>, 2>(o, d);
}

// `radiance`: light arriving along one camera ray, in linear RGB, whether its first hit was a
// fallback and whether the ray met a see-through surface.
fn radiance(px: f32, py: f32, key: u32) -> Radiance {
    var see = false;
    let ray = camera_ray(px, py);
    var origin = ray[0];
    var dir = ray[1];
    var skip_on = false;
    var skip_cell = vec3<i32>(0);
    var skip_part = 0u;
    var throughput = vec3<f32>(1.0);
    var sum = vec3<f32>(0.0);
    var fallback = false;
    // True while the path has only been mirrored since the camera or a diffuse bounce.
    var specular = false;
    // The point, region and shading normal of the last diffuse bounce, when aimed rays are on
    // (`from` in path.rs).
    var from_on = false;
    var from_region = vec3<i32>(0);
    var from_point = vec3<f32>(0.0);
    var from_shade = vec3<f32>(0.0);
    let aims = light.aim != 0u;
    let sun = light.sun.xyz;
    let sun_up = light.sun_up != 0u;
    // Ends: `bounce` counts up to `light.depth`, kept below the u32 maximum by the CPU; `continue` still steps it.
    for (var bounce = 0u; bounce <= light.depth; bounce++) {
        // Only the camera ray (bounce 0) counts for the see-through statistic.
        var seen = false;
        let found = first_stop(origin, dir, skip_on, skip_cell, skip_part, key, bounce, &seen);
        if seen && bounce == 0u {
            see = true;
        }
        if found.kind == 2u {
            // A white mirror: no light is gathered here, the path just turns.
            origin = found.o;
            dir = found.d;
            skip_on = true;
            skip_cell = found.cell;
            skip_part = found.part;
            specular = true;
            from_on = false;
            continue;
        }
        if found.kind == 0u {
            let md = found.d;
            if bounce == 0u || specular {
                // The sky as seen, and the sun's disc, white; a mirrored ray sees the same as a
                // camera ray.
                var s = sky_radiance(md.y) * light.consts.w;
                if sun_up && dot(md, sun) >= light.consts.x {
                    s = vec3<f32>(1.0);
                }
                if bounce == 0u {
                    sum = s;
                } else {
                    sum += throughput * s;
                }
            } else {
                // Light from the sky is grey: the seen gradient's luminance.
                let s = light.consts.z * sky_luminance(md.y) * light.consts.w;
                sum += throughput * s;
            }
            break;
        }
        let hit = found.hit;
        if bounce == 0u {
            fallback = hit.fallback;
        }
        let part_flags = words[hit.pword + 3u];
        if (part_flags & 2u) != 0u {
            // Seen: the texel as it is, nothing else. Cast: what a bounce ray from a surface
            // receives from this texel.
            if bounce == 0u {
                sum = hit.albedo;
            } else {
                // Weighted against the aimed ray from the last hit, which can reach the same point
                // (the weights of the two sum to 1).
                var w = 1.0;
                if from_on {
                    let cos_e = -dot(hit.normal, found.d);
                    let p_a = aim_density(from_point, from_region, hit.cell, hit.t, cos_e);
                    let p_b = max(dot(from_shade, found.d), 0.0) / PI;
                    if p_a > 0.0 {
                        w = p_b / (p_a + p_b);
                    }
                }
                sum += throughput * (pf(hit.pword, 6u) * hit.lum * w);
            }
            break;
        }
        let n = hit.normal;
        var shade = n;
        if (part_flags & 1u) != 0u {
            shade = vec3<f32>(0.0, 1.0, 0.0);
        }
        let up_plant = any(shade != n);
        let point = found.o + found.d * hit.t + n * OFFSET;

        // The sun: one shadow ray to a point of the disc, uniform in solid angle.
        if sun_up && dot(shade, sun) > 0.0 {
            let u = random(key, bounce, 0u);
            let cos_t = 1.0 - u.x * light.consts.y;
            let sin_t = sqrt(max(1.0 - cos_t * cos_t, 0.0));
            let a = u.y * TAU;
            let s = sin(a);
            let c = cos(a);
            let l = sun * cos_t + (frame_t(sun) * c + frame_b(sun) * s) * sin_t;
            let cos_l = dot(shade, l);
            var lit = 0.0;
            if cos_l > 0.0 {
                lit = transmittance(point, l, up_plant, hit.cell, hit.part);
            }
            if lit > 0.0 {
                let w = SUN_OVER_PI * cos_l * lit;
                sum += throughput * hit.albedo * w;
            }
        }
        if bounce == light.depth {
            break;
        }
        if aims {
            // One ray at a nearby emitter; it takes the place of the bounce ray's chance of meeting
            // one, so it is not sent where no bounce ray follows.
            let region = region_of(point);
            from_on = true;
            from_region = region;
            from_point = point;
            from_shade = shade;
            let c12 = random(key, bounce, 2u);
            let c34 = random(key, bounce, 3u);
            let w = aim(point, region, shade, up_plant, hit.cell, hit.part, vec4<f32>(c12, c34));
            if w > 0.0 {
                sum += throughput * hit.albedo * w;
            }
        }
        throughput *= hit.albedo;
        // A cosine-weighted bounce about the shading normal.
        let u = random(key, bounce, 1u);
        let r = sqrt(u.x);
        let a = u.y * TAU;
        let s = sin(a);
        let c = cos(a);
        let z = sqrt(max(1.0 - u.x, 0.0));
        dir = frame_t(shade) * r * c + frame_b(shade) * r * s + shade * z;
        origin = point;
        skip_on = up_plant;
        skip_cell = hit.cell;
        skip_part = hit.part;
        specular = false;
    }
    return Radiance(sum, fallback, see);
}

// `pixel` (and `render_path`'s loop): samples `s0` to `s1` of one pixel are added to its sum in
// order; sample 0 goes through the pixel centre and sets the flags, the others are jittered.
@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let gid = vec2<u32>(id.x, id.y + light.row0);
    if gid.x >= cam.size.x || gid.y >= cam.size.y {
        return;
    }
    init_tables();
    init_aim();
    g_want_linear = true;
    let index = gid.y * cam.size.x + gid.x;
    var sum = vec3<f32>(sums[index * 3u], sums[index * 3u + 1u], sums[index * 3u + 2u]);
    // Ends: `s` counts up to `light.s1`, fixed for the dispatch.
    for (var s = light.s0; s < light.s1; s++) {
        let key = make_key(index, s);
        var px = f32(gid.x) + 0.5;
        var py = f32(gid.y) + 0.5;
        if s != 0u {
            let j = random(key, 0xffffu, 255u);
            px = f32(gid.x) + j.x;
            py = f32(gid.y) + j.y;
        }
        let r = radiance(px, py, key);
        if s == 0u {
            flags[index] = u32(r.fallback) | (u32(r.see) << 1u);
        }
        sum += r.sum;
    }
    sums[index * 3u] = sum.x;
    sums[index * 3u + 1u] = sum.y;
    sums[index * 3u + 2u] = sum.z;
}
