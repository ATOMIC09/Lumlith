// Path mode: samples of lit paths added to a sum per pixel. A port of `crates/trace/src/path.rs`
// (`pixel`, `radiance`, `first_stop`) with the sky of `sky.rs`, `day_factor` of `emitter.rs` and
// `transmittance` of `walk.rs`; every function names its CPU original. The walk is in `walk.wgsl`,
// which is placed before this file with a scene file. The aimed emitter rays are a port of `aim.rs`
// (`aim`, `aim_density`, `candidate_weight`); the scene file says where the emitters are, the place
// of a point and its shading normal (`path_place`) and the range of the list of that place (`path_range`). The camera,
// the light of the render and the seen sky are in `light.wgsl`, placed before this file.
// All maths is f32.

@group(0) @binding(7) var<storage, read_write> sums: array<f32>;
// Per pixel a word of flags; behind them the sums of the squared luminances; with sunbeams,
// behind those three sums per pixel of the light the air added, which the noise filter leaves out.
@group(0) @binding(8) var<storage, read_write> flags: array<u32>;

// False in the path pipeline of a render without sunbeams, which leaves their code out.
override BEAMS: bool = true;

const TAU: f32 = 6.283185307179586;

// ---- Random numbers: a counter-based 32-bit hash, in place of `random` and `mix` of the CPU, and
// the even numbers of `even.wgsl` where they spare the most noise.

// The sample in hand, and the seed of its pixel's even numbers.
var<private> g_sample: u32;
var<private> g_even_seed: u32;

// The number that the noise of the pixel `gid` follows: `index`, its index in the image, or in a
// part of a larger picture one of its place there.
fn noise_index(index: u32, gid: vec2<u32>) -> u32 {
    if cam.placed == 0u {
        return index;
    }
    let at = vec2<u32>(vec2<i32>(cam.place_x, cam.place_y) + vec2<i32>(gid));
    return at.y * 0x9e3779b9u + at.x;
}

// The seed of the even numbers of the pixel `index`: a function of the seed of the render too.
fn pixel_seed(index: u32) -> u32 {
    let h = hash32(hash32(light.seed_lo ^ 0x6a09e667u) ^ light.seed_hi);
    return hash32(h + index);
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

// The two values of one use at one bounce of the sample in hand: at the first two bounces they
// cover their range evenly over the samples of the pixel (`even.wgsl`), later they are `random`'s.
fn draw(key: u32, bounce: u32, usage: u32) -> vec2<f32> {
    if bounce < 2u {
        return even_point(g_sample, hash32(g_even_seed + hash32((bounce << 8u) | usage)));
    }
    return random(key, bounce, usage);
}

// ---- Light: sky.rs, emitter.rs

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

// `Hit::stain`: the light that gets through a partial surface of stained stuff, with `w` 1; all
// 0 for other surfaces and for grey glass, which let `1 - coverage` of every channel pass.
fn stain(hit: Hit) -> vec4<f32> {
    let c = hit.albedo;
    let most = max(c.x, max(c.y, c.z));
    // Blend, and no liquid.
    if !STAINS || words[hit.pword + 1u] != 2u || words[hit.pword + 2u] != 0u || most <= 0.0 || (c.x == c.y && c.y == c.z) {
        return vec4<f32>(0.0);
    }
    let hue = c / most;
    let k = min((1.0 - hit.coverage) / dot(hue, vec3<f32>(0.2126, 0.7152, 0.0722)), 1.0);
    return vec4<f32>(hue * k, 1.0);
}

// `Hit::through`.
fn through_share(hit: Hit) -> vec3<f32> {
    let s = stain(hit);
    return select(vec3<f32>(1.0 - vib_coverage(hit)), s.xyz, s.w != 0.0);
}

// What the stained surfaces the last `first_stop` went on through change of the light.
var<private> g_stain: vec3<f32>;

// `Tracer::transmittance`: the fraction of light that gets along a ray through see-through
// surfaces; the ray starts out ignoring the part (`skip_cell`, `skip_part`) when `skip_on`.
fn transmittance(origin: vec3<f32>, dir: vec3<f32>, skip_on: bool, skip_cell: vec3<i32>, skip_part: u32) -> vec3<f32> {
    var o = origin;
    var left = vec3<f32>(1.0);
    // The same where no surface is stained: one number, which is faster.
    var grey = 1.0;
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
            return select(vec3<f32>(grey), left, STAINS);
        }
        if hit.coverage >= 1.0 {
            g_want_linear = true;
            return vec3<f32>(0.0);
        }
        if STAINS {
            left *= through_share(hit);
        } else {
            grey *= 1.0 - vib_coverage(hit);
        }
        o = o + dir * hit.t;
        g_skip_on = true;
        g_skip_cell = hit.cell;
        g_skip_part = hit.part;
    }
    g_want_linear = true;
    return vec3<f32>(0.0);
}

// ---- Aimed rays: aim.rs

// How far (in blocks) the shadow ray's hit may lie from the chosen point (`TOLERANCE`).
const AIM_TOLERANCE: f32 = 2e-3;
const PI: f32 = 3.141592653589793;

// How far (in blocks) a lamp's middle may lie behind a surface before its weight is 0 (`BEHIND`).
const AIM_BEHIND: f32 = 0.87;

// `Tracer::candidate_weight`: the power of the emitter record at word `e` over the squared distance
// to its cell centre (at least 1) from `rel`, times the share of the cosine towards that centre from
// the shading normal `shade`; 0 behind the surface.
fn candidate_weight(e: u32, rel: vec3<f32>, shade: vec3<f32>) -> f32 {
    let c = vec3<f32>(emitter_cell(e)) + vec3<f32>(0.5);
    let d = c - rel;
    let d2 = dot(d, d);
    let facing = clamp((dot(shade, d) + AIM_BEHIND) / max(sqrt(d2), AIM_BEHIND), 0.0, 1.0);
    return pf(emit_record(words[e + 3u]), 3u) / max(d2, 1.0) * facing;
}

// `a` before `b` in cell order: y, then z, then x.
fn cell_before(a: vec3<i32>, b: vec3<i32>) -> bool {
    if a.y != b.y { return a.y < b.y; }
    if a.z != b.z { return a.z < b.z; }
    return a.x < b.x;
}

// `Tracer::aim_density`: the density per solid angle with which an aimed ray from `point` (shading
// normal `shade`, in `place`) would have gone along the direction to the emitter in `cell`, which it meets at distance
// `dist` on a face with cosine `cos_e`; 0 when the emitter is not a candidate.
fn aim_density(point: vec3<f32>, place: vec3<i32>, shade: vec3<f32>, cell: vec3<i32>, dist: f32, cos_e: f32) -> f32 {
    let range = path_range(place);
    let want = cell;
    var lo = range.x;
    var hi = range.y;
    var at = 0u;
    var found = false;
    // Ends: `lo..hi` gets shorter every pass (`mid` is inside it and is cut off), or the loop breaks.
    while lo < hi {
        let mid = (lo + hi) / 2u;
        let e = list_emitter(mid);
        let c = emitter_cell(e);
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
        total += candidate_weight(list_emitter(k), point, shade);
    }
    if total <= 0.0 {
        return 0.0;
    }
    let e = list_emitter(at);
    let area = pf(emit_record(words[e + 3u]), 2u);
    return candidate_weight(e, point, shade) / total * dist * dist / (area * cos_e);
}

// `Tracer::aim`: the grey radiance factor of one aimed ray from `point` (shading normal `shade`, in
// `place`) to a candidate emitter, for the light of the emitter chosen with `u`. The ray ignores the
// part `skip_cell`, `skip_part` when `skip_on`.
fn aim(point: vec3<f32>, place: vec3<i32>, shade: vec3<f32>, skip_on: bool, skip_cell: vec3<i32>, skip_part: u32, u: vec4<f32>) -> vec3<f32> {
    let range = path_range(place);
    if range.x == range.y {
        return vec3<f32>(0.0);
    }
    var total = 0.0;
    // Ends: `k` counts up to `range.y`, a list end from our tables.
    for (var k = range.x; k < range.y; k++) {
        total += candidate_weight(list_emitter(k), point, shade);
    }
    if total <= 0.0 {
        return vec3<f32>(0.0);
    }
    // The emitter: the first whose running weight passes `u.x * total`, else the last.
    let target_w = u.x * total;
    var acc = 0.0;
    var chosen = list_emitter(range.y - 1u);
    var chosen_w = candidate_weight(chosen, point, shade);
    // Ends: `k` counts up to `range.y`, a list end from our tables.
    for (var k = range.x; k < range.y; k++) {
        let e = list_emitter(k);
        let w = candidate_weight(e, point, shade);
        acc += w;
        if target_w < acc {
            chosen = e;
            chosen_w = w;
            break;
        }
    }
    // Rounding alone can leave the last one, which may have no weight.
    if chosen_w <= 0.0 {
        return vec3<f32>(0.0);
    }
    let p_j = chosen_w / total;
    let cell = emitter_cell(chosen);
    let model = words[chosen + 3u];
    let rec = emit_record(model);
    let first_face = words[rec];
    let face_count = words[rec + 1u];
    let emit_area = pf(rec, 2u);
    if face_count == 0u {
        return vec3<f32>(0.0);
    }
    // A face in proportion to its area, then a uniform point on it.
    var left = u.y * emit_area;
    var ef = emit_face(first_face + face_count - 1u);
    // Ends: `i` counts up to `face_count`, the emitter's face count from our tables.
    for (var i = 0u; i < face_count; i++) {
        let f = emit_face(first_face + i);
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
    var pos = vec2<f32>(a, b);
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
            return vec3<f32>(0.0);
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
    } else if shape == 2u && face < 6u {
        // `liquid_face_point`
        if !has_face(part, face) {
            return vec3<f32>(0.0);
        }
        let h = vec4<f32>(pf(part, 9u), pf(part, 10u), pf(part, 11u), pf(part, 12u));
        n_e = face_normal(face);
        if face == 1u {
            local = vec3<f32>(16.0 * a, 0.0, 16.0 * b);
        } else if face == 0u {
            // The two top triangles: `a` picks one and is then used again within it.
            let s0 = vec2<f32>(h.y - h.x, h.z - h.y);
            let s1 = vec2<f32>(h.z - h.w, h.w - h.x);
            let area0 = 128.0 * sqrt(1.0 + dot(s0, s0) / 256.0);
            let area1 = 128.0 * sqrt(1.0 + dot(s1, s1) / 256.0);
            let pick = a * (area0 + area1);
            var u1 = pick / area0;
            var cx = vec3<f32>(16.0, h.y, 0.0);
            var cy = vec3<f32>(16.0, h.z, 16.0);
            var slope = s0;
            if pick >= area0 {
                u1 = (pick - area0) / area1;
                cx = vec3<f32>(16.0, h.z, 16.0);
                cy = vec3<f32>(0.0, h.w, 16.0);
                slope = s1;
            }
            var v1 = b;
            if u1 + v1 > 1.0 {
                u1 = 1.0 - u1;
                v1 = 1.0 - v1;
            }
            let corner = vec3<f32>(0.0, h.x, 0.0);
            local = corner + u1 * (cx - corner) + v1 * (cy - corner);
            let n = vec3<f32>(-slope.x / 16.0, 1.0, -slope.y / 16.0);
            n_e = n / sqrt(dot(n, n));
        } else {
            let h0 = liquid_edge_height(h, face, 0.0);
            let h1 = liquid_edge_height(h, face, 16.0);
            var t = a;
            if abs(h1 - h0) >= 0.01 {
                t = (sqrt(h0 * h0 + a * (h1 * h1 - h0 * h0)) - h0) / (h1 - h0);
            }
            let along = 16.0 * t;
            local = vec3<f32>(along, b * (h0 + (h1 - h0) * t), 0.0);
            if face == 3u { local.z = 16.0; }
            else if face == 4u { local = vec3<f32>(16.0, local.y, along); }
            else if face == 5u { local = vec3<f32>(0.0, local.y, along); }
        }
        if face == 0u && words[part + 13u] != 0u {
            pos = flow_position(vec2<f32>(pf(part, 14u), pf(part, 15u)), local.x, local.z);
        } else {
            pos = face_position(face, vec3<f32>(0.0), vec3<f32>(16.0), local);
        }
        cface = face_base(part, face);
    } else {
        return vec3<f32>(0.0);
    }
    let world = vec3<f32>(cell) + local / 16.0;
    let v = world - point;
    let dist2 = dot(v, v);
    if dist2 < 1e-12 {
        return vec3<f32>(0.0);
    }
    let dist = sqrt(dist2);
    let dir = v / dist;
    let cos_x = dot(shade, dir);
    if cos_x <= 0.0 {
        return vec3<f32>(0.0);
    }
    var cos_e = -dot(n_e, dir);
    if shape == 1u {
        cos_e = abs(cos_e);
    }
    if cos_e <= 0.0 {
        return vec3<f32>(0.0);
    }
    let surface = colour(cface, part, pos, cell);
    if !surface.ok {
        return vec3<f32>(0.0);
    }
    let cast_k = pf(part, 6u) * surface.lum;
    if cast_k <= 0.0 {
        return vec3<f32>(0.0);
    }
    // The shadow ray must meet the emitter's cell at the chosen point first. Partial surfaces on the
    // way let part of the light through.
    var origin = point;
    var sk_on = skip_on;
    var sk_cell = skip_cell;
    var sk_part = skip_part;
    var travelled = 0.0;
    var crossed = 0u;
    var through = vec3<f32>(1.0);
    var grey = 1.0;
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
            if STAINS {
                through *= through_share(h);
            } else {
                grey *= 1.0 - vib_coverage(h);
            }
            travelled += h.t;
            origin = point + dir * travelled;
            sk_on = true;
            sk_cell = h.cell;
            sk_part = h.part;
            crossed += 1u;
        } else {
            g_want_linear = true;
            return vec3<f32>(0.0);
        }
    }
    g_want_linear = true;
    // Balance heuristic against the cosine-weighted bounce ray, which can meet the same point.
    let p_a = p_j * dist2 / (emit_area * cos_e);
    let p_b = cos_x / PI;
    return cast_k * p_b / (p_a + p_b) * select(vec3<f32>(grey), through, STAINS);
}

// What a ray met, see `Stop` in path.rs: kind 0 is `Miss` (`d` is the direction), 1 is `Hit` (the
// hit, and the origin `o` and direction `d` of the last segment) and 2 is `Mirror` (the new origin
// `o`, direction `d` and the surface left, `cell` and `part`). `way` is the length of the whole
// way from the ray's origin to the hit or the mirror.
struct Stop {
    kind: u32,
    hit: Hit,
    o: vec3<f32>,
    d: vec3<f32>,
    cell: vec3<i32>,
    part: u32,
    way: f32,
}

// `Wet` in water.rs: with `g_wet_on`, `first_stop` notes the stretches of its way that go into
// water, and `radiance` then walks them, in one place so that the shader stays small. More than
// `MAX_STRETCHES` on one way are not counted. `g_wet_way` is the length of the way up to the
// first.
const MAX_STRETCHES: u32 = 2u;
struct Stretch {
    base: vec3<f32>,
    n: vec3<f32>,
    d: vec3<f32>,
    most: f32,
}
var<private> g_wet_on: bool = false;
var<private> g_wet_count: u32;
var<private> g_wet: array<Stretch, MAX_STRETCHES>;
var<private> g_wet_way: f32;

// The water from `base` along `d` is at most `most` blocks of it.
fn keep_water(base: vec3<f32>, n: vec3<f32>, d: vec3<f32>, most: f32) {
    if g_wet_count < MAX_STRETCHES {
        g_wet[g_wet_count] = Stretch(base, n, d, most);
        g_wet_count += 1u;
    }
}

// ---- Sunbeams: `sunbeam` in path.rs

const BEAM_STRENGTH: f32 = 0.05;
const OPEN: f32 = 0.05;
const BEAM_DEPTH: f32 = 12.0;
const BEAM_REACH: f32 = 256.0;
const BEAM_EVEN: f32 = 0.2;
const BEAM_FORWARD: f32 = 0.5;

// `beam_phase`.
fn beam_phase(cos_angle: f32) -> f32 {
    let g = BEAM_FORWARD;
    let x = 1.0 + g * g - 2.0 * g * cos_angle;
    let forward = (1.0 - g * g) / (x * sqrt(x));
    return BEAM_EVEN + (1.0 - BEAM_EVEN) * forward;
}

// The light the air adds on the camera's way from `origin` along `dir`, `reach` blocks long, by
// one shadow ray from the point of the way that `u` (0 to 1) says; a second ray straight up says
// whether the point is under the open sky.
fn sunbeam(origin: vec3<f32>, dir: vec3<f32>, reach: f32, u: f32) -> vec3<f32> {
    // Parallel rays may start far outside the box; the way is then counted from where they enter.
    var start = 0.0;
    if cam.ortho != 0u {
        let cl = clip(origin, dir, vec3<f32>(g_size));
        start = select(0.0, cl.t0, cl.ok);
    }
    let len = min(reach - start, BEAM_REACH);
    if len <= 0.0 || holds_water(scene_cell(vec3<i32>(floor(origin)))) {
        return vec3<f32>(0.0);
    }
    let share = 1.0 - exp(-len / BEAM_DEPTH);
    let point = origin + dir * (start - BEAM_DEPTH * log(1.0 - u * share));
    let sun = light.sun.xyz;
    let lit = transmittance(point, sun, false, vec3<i32>(0), 0u);
    if all(lit == vec3<f32>(0.0)) {
        return vec3<f32>(0.0);
    }
    let sky = transmittance(point, vec3<f32>(0.0, 1.0, 0.0), false, vec3<i32>(0), 0u);
    let open = select(1.0, OPEN, any(sky > vec3<f32>(0.0)));
    let w = open * BEAM_STRENGTH * light.sunbeams * beam_phase(dot(dir, sun)) * BEAM_DEPTH * share * cloud_shadow(point, sun);
    var colour = light.sun_colour;
    if VIBRANT {
        colour = vib_sun();
    }
    return w * lit * colour;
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
    // The length of the segments before the one in hand.
    var before = 0.0;
    // The normal of the water surface the segment in hand starts on, when it goes into water.
    var water = false;
    var water_n = vec3<f32>(0.0);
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
            if water {
                keep_water(base, water_n, d, FAR);
            }
            return Stop(0u, hit, base, d, vec3<i32>(0), 0u, 0.0);
        }
        if hit.coverage < 1.0 {
            *see = true;
            var n = hit.normal;
            let ior = pf(hit.pword, 5u);
            // The look Vibrant tilts the top of water by its ripples.
            if VIBRANT && ior > 0.0 && n.y > 0.7 && words[hit.pword + 2u] == 1u {
                // Parallel rays have no distance, and their start differs from tile to tile.
                let dist = select(before + travelled + hit.t, 0.0, cam.ortho != 0u);
                n = vib_ripple(base + d * (travelled + hit.t), dist);
            }
            let b0 = base;
            let d0 = d;
            if ior > 0.0 {
                let cos_i = clamp(-dot(d, n), 0.0, 1.0);
                var mirror = schlick(ior, cos_i);
                if VIBRANT {
                    mirror = min(mirror * VIB_MIRROR, 1.0);
                }
                if random(key, bounce, 32u + crossed).x < mirror {
                    let p = b0 + d0 * (travelled + hit.t);
                    let way = before + travelled + hit.t;
                    if water {
                        keep_water(b0, water_n, d0, travelled + hit.t);
                    }
                    var back = reflect_dir(d, n);
                    if VIBRANT && hit.normal.y > 0.7 && back.y < 0.002 {
                        // A tilted mirror must not look into the water.
                        back = normalize(vec3<f32>(back.x, 0.002 - back.y, back.z));
                    }
                    return Stop(2u, hit, p + hit.normal * OFFSET, back, hit.cell, hit.part, way);
                }
            }
            if crossed < MAX_PARTIAL && random(key, bounce, 16u + crossed).x >= vib_coverage(hit) {
                crossed += 1u;
                if STAINS {
                    let s = stain(hit);
                    if s.w != 0.0 {
                        g_stain *= s.xyz / (1.0 - hit.coverage);
                    }
                }
                travelled += hit.t;
                sk_on = true;
                sk_cell = hit.cell;
                sk_part = hit.part;
                start = b0 + d0 * travelled;
                if words[hit.pword + 2u] == 1u && ior > 0.0 {
                    // Into the water: a new segment from the hit point, bent.
                    if water {
                        keep_water(b0, water_n, d0, travelled);
                    }
                    if g_wet_on {
                        water = true;
                        water_n = n;
                        if g_wet_count == 0u {
                            g_wet_way = before + travelled;
                        }
                    }
                    base = start;
                    d = refract_dir(d, n, ior);
                    before += travelled;
                    travelled = 0.0;
                }
                continue;
            }
        }
        hit.t += travelled;
        if water {
            keep_water(base, water_n, d, hit.t);
        }
        return Stop(1u, hit, base, d, hit.cell, hit.part, before + hit.t);
    }
    // Not reached: the loop returns.
    return Stop(0u, no_hit(), base, d, vec3<i32>(0), 0u, 0.0);
}

// The sky as a camera ray or a mirrored ray meets it, from `origin` (where the camera is or the
// ray was mirrored) along `dir`; both see the same. Parallel rays see the plain sky and the sun's
// disc, white.
fn met_sky(origin: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    if light.plain.w != 0.0 {
        return other_sky(dir);
    }
    if cam.ortho == 0u {
        return seen_sky(origin, dir);
    }
    if light.sun_up == 1u && dot(dir, light.sun.xyz) >= light.consts.x {
        return vec3<f32>(1.0);
    }
    return sky_radiance(dir.y) * light.consts.w;
}

struct Radiance {
    sum: vec3<f32>,
    fallback: bool,
    see: bool,
}

// The light the air added to the last `radiance`, not part of its `sum`. A field of `Radiance`
// would cost time where there are no sunbeams.
var<private> g_beam: vec3<f32>;

// The camera ray of sample `s` through (`px`, `py`); with a lens it goes through a point of it,
// even over the samples.
fn sample_ray(px: f32, py: f32, s: u32) -> array<vec3<f32>, 2> {
    let ray = camera_ray(px, py);
    if cam.eye.w == 0.0 {
        return ray;
    }
    return lens_ray(ray, even_point(s, hash32(g_even_seed + hash32(4u))));
}

// `radiance`: light arriving along one camera ray, in linear RGB, whether its first hit was a
// fallback and whether the ray met a see-through surface.
fn radiance(px: f32, py: f32, key: u32) -> Radiance {
    var see = false;
    let ray = sample_ray(px, py, g_sample);
    var origin = ray[0];
    var dir = ray[1];
    var skip_on = false;
    var skip_cell = vec3<i32>(0);
    var skip_part = 0u;
    var throughput = vec3<f32>(1.0);
    var sum = vec3<f32>(0.0);
    if BEAMS {
        g_beam = vec3<f32>(0.0);
    }
    if STAINS {
        g_stain = vec3<f32>(1.0);
    }
    var fallback = false;
    // True while the path has only been mirrored since the camera or a diffuse bounce.
    var specular = false;
    // True when the last mirror was water.
    var water_mirror = false;
    // True until a surface has scattered the path, and the length of its way up to then.
    var direct = true;
    var way = way_start(origin, dir);
    // The point, place and shading normal of the last diffuse bounce, when aimed rays are on
    // (`from` in path.rs).
    var from_on = false;
    var from_place = vec3<i32>(0);
    var from_point = vec3<f32>(0.0);
    var from_shade = vec3<f32>(0.0);
    // The even light of the first surface that scatters, waiting for the length of its bounce ray.
    var even = vec3<f32>(0.0);
    var even_waits = false;
    let aims = light.aim != 0u;
    let sun = light.sun.xyz;
    let sun_up = light.sun_up != 0u;
    // Ends: `bounce` counts up to `light.depth`, kept below the u32 maximum by the CPU; `continue` still steps it.
    for (var bounce = 0u; bounce <= light.depth; bounce++) {
        // Only the camera ray (bounce 0) counts for the see-through statistic.
        var seen = false;
        // Water darkens only the camera's direct way.
        g_wet_on = direct;
        g_wet_count = 0u;
        let found = first_stop(origin, dir, skip_on, skip_cell, skip_part, key, bounce, &seen);
        if seen && bounce == 0u {
            see = true;
        }
        if even_waits {
            even_waits = false;
            var open = 1.0;
            if found.kind != 0u {
                open = 0.1 + 0.9 * min(found.way / 2.5, 1.0);
            }
            sum += even * open;
        }
        // `through_water`: the deep colour is seen when a ray upward from where the path went
        // into the water leaves the box, so that water in a cave stays dark.
        var wet_light = vec3<f32>(0.0);
        var wet_through = vec3<f32>(1.0);
        // The look Vibrant: the water seen into lies under the open sky.
        var wet_open = false;
        if g_wet_count > 0u {
            var glow = vec3<f32>(0.0);
            // Ends: `i` counts up to `g_wet_count`, at most `MAX_STRETCHES`.
            for (var i = 0u; i < g_wet_count; i++) {
                let w = g_wet[i];
                var loss = WATER_LOSS;
                if VIBRANT {
                    loss = VIB_LOSS;
                }
                let t = exp(-water_length(w.base, w.n, w.d, w.most) * loss);
                glow += wet_through * (vec3<f32>(1.0) - t);
                wet_through *= t;
            }
            let u = draw(key, bounce, 48u);
            let r = sqrt(u.x);
            let a = u.y * TAU;
            let up = vec3<f32>(r * cos(a), sqrt(max(1.0 - u.x, 0.0)), r * sin(a));
            let entry = g_wet[0].base + g_wet[0].n * OFFSET;
            if any(transmittance(entry, up, false, vec3<i32>(0), 0u) > vec3<f32>(0.0)) {
                var deep = WATER_DEEP;
                if VIBRANT {
                    deep = VIB_DEEP * (1.0 - 0.5 * vib_parts().y);
                    wet_open = true;
                }
                wet_light = deep * light.water.xyz * glow;
            }
        }
        // A cloud on the camera's direct way covers what is behind it, at its own distance: before
        // the fog and the water of what it covers. Against the sky it is part of the sky.
        if BEAMS && bounce == 0u && light.sunbeams > 0.0 && sun_up {
            var reach = FAR;
            if g_wet_count > 0u {
                reach = g_wet_way;
            } else if found.kind != 0u {
                reach = found.way;
            }
            g_beam = sunbeam(origin, dir, reach, draw(key, 0u, 5u).x);
        }
        if direct && (found.kind != 0u || g_wet_count > 0u) {
            var reach = found.way;
            if g_wet_count > 0u {
                reach = g_wet_way;
            }
            let cloud = cloud_before(origin, dir, reach);
            sum += throughput * cloud.xyz * cloud.w;
            throughput *= 1.0 - cloud.w;
        }
        if found.kind == 2u {
            // A white mirror: no light is gathered here, the path just turns.
            sum += throughput * wet_light;
            throughput *= wet_through;
            way += found.way;
            origin = found.o;
            dir = found.d;
            skip_on = true;
            skip_cell = found.cell;
            skip_part = found.part;
            specular = true;
            water_mirror = words[found.hit.pword + 2u] == 1u;
            from_on = false;
            continue;
        }
        if found.kind == 0u {
            let md = found.d;
            // Water with nothing behind it is as far as its surface.
            if direct && g_wet_count > 0u {
                let f = fog_share(way + g_wet_way);
                if f > 0.0 {
                    sum += throughput * light.fog.xyz * f;
                    throughput *= 1.0 - f;
                }
            }
            if STAINS {
                throughput *= g_stain;
            }
            sum += throughput * wet_light;
            throughput *= wet_through;
            // Behind the land parallel rays keep the flat sky; water mirrors the look's sky there too.
            if VIBRANT && light.plain.w == 0.0 && (specular || bounce == 0u && cam.ortho == 0u) {
                sum += throughput * vib_seen(origin, md, specular, specular && water_mirror);
            } else if bounce == 0u || specular {
                let s = met_sky(origin, md);
                // At the camera ray `sum` is 0 and `throughput` 1 but for water.
                sum += throughput * s;
            } else {
                // Light from the sky has the plain sky's luminance: grey by day, tinted by the
                // moon at night.
                var s = light.consts.z * sky_luminance(md.y) * light.sky_light.xyz;
                if VIBRANT && light.plain.w == 0.0 {
                    s *= vib_sky_tint();
                }
                sum += throughput * s;
            }
            break;
        }
        let hit = found.hit;
        if bounce == 0u {
            fallback = hit.fallback;
        }
        // The first surface that scatters: what it and all behind it give is dimmed, and the
        // fog's light stands for the rest.
        let first = direct;
        if direct {
            direct = false;
            let f = fog_share(way + found.way);
            if f > 0.0 {
                sum += throughput * light.fog.xyz * f;
                throughput *= 1.0 - f;
            }
        }
        // The stained glass on the way here; after the fog, which is as grey behind it as beside
        // it.
        if STAINS {
            throughput *= g_stain;
            g_stain = vec3<f32>(1.0);
        }
        sum += throughput * wet_light;
        throughput *= wet_through;
        // No haze for parallel rays: they have no distance.
        if VIBRANT && first && light.plain.w == 0.0 && cam.ortho == 0u {
            var distance = way + found.way;
            if g_wet_count > 0u {
                distance = way + g_wet_way;
            }
            let haze = vib_haze(distance, dir);
            sum += throughput * haze.xyz * haze.w;
            throughput *= 1.0 - haze.w;
        }
        let part_flags = words[hit.pword + 3u];
        if (part_flags & 2u) != 0u {
            // Seen: the texel as it is, nothing else. Cast: what a bounce ray from a surface
            // receives from this texel.
            if bounce == 0u {
                sum += throughput * hit.albedo;
            } else {
                // Weighted against the aimed ray from the last hit, which can reach the same point
                // (the weights of the two sum to 1).
                var w = 1.0;
                if from_on {
                    let cos_e = -dot(hit.normal, found.d);
                    let p_a = aim_density(from_point, from_place, from_shade, hit.cell, hit.t, cos_e);
                    let p_b = max(dot(from_shade, found.d), 0.0) / PI;
                    if p_a > 0.0 {
                        w = p_b / (p_a + p_b);
                    }
                }
                var cast_light = vec3<f32>(pf(hit.pword, 6u) * hit.lum * w);
                if VIBRANT {
                    cast_light *= vib_lamp();
                }
                sum += throughput * cast_light;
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
        if first && light.plain.w != 0.0 {
            even = throughput * hit.albedo * even_light(shade);
            even_waits = true;
        } else if VIBRANT && first {
            even = throughput * hit.albedo * vib_floor();
            // Under water the light is even on every side, so nothing near takes from it.
            if wet_open {
                sum += throughput * hit.albedo * vib_under(g_wet[0].base.y - point.y);
            }
            even_waits = true;
        }

        // The sun or the moon: one shadow ray to a point of the disc, uniform in solid angle.
        if sun_up && dot(shade, sun) > 0.0 {
            let u = draw(key, bounce, 0u);
            let cos_t = 1.0 - u.x * light.consts.y;
            let sin_t = sqrt(max(1.0 - cos_t * cos_t, 0.0));
            let a = u.y * TAU;
            let s = sin(a);
            let c = cos(a);
            let l = sun * cos_t + (frame_t(sun) * c + frame_b(sun) * s) * sin_t;
            let cos_l = dot(shade, l);
            var lit = vec3<f32>(0.0);
            if cos_l > 0.0 {
                lit = transmittance(point, l, up_plant, hit.cell, hit.part);
            }
            if any(lit > vec3<f32>(0.0)) {
                let w = SUN_OVER_PI * cos_l * lit * cloud_shadow(point, l);
                var colour = light.sun_colour;
                if VIBRANT {
                    colour = vib_sun();
                }
                sum += throughput * hit.albedo * w * colour;
            }
        }
        if bounce == light.depth {
            break;
        }
        if aims {
            // One ray at a nearby emitter; it takes the place of the bounce ray's chance of meeting
            // one, so it is not sent where no bounce ray follows.
            let place = path_place(point, shade);
            from_on = true;
            from_place = place;
            from_point = point;
            from_shade = shade;
            let c12 = draw(key, bounce, 2u);
            let c34 = draw(key, bounce, 3u);
            let w = aim(point, place, shade, up_plant, hit.cell, hit.part, vec4<f32>(c12, c34));
            if any(w > vec3<f32>(0.0)) {
                var cast_light = w;
                if VIBRANT {
                    cast_light *= vib_lamp();
                }
                sum += throughput * hit.albedo * cast_light;
            }
        }
        throughput *= hit.albedo;
        // A cosine-weighted bounce about the shading normal.
        let u = draw(key, bounce, 1u);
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
    // No bounce ray followed, so nothing says how open the place is.
    if even_waits {
        sum += even;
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
    let noise = noise_index(index, gid);
    g_even_seed = pixel_seed(noise);
    var sum = vec3<f32>(sums[index * 3u], sums[index * 3u + 1u], sums[index * 3u + 2u]);
    // For the noise filter: the sum of the squared luminances of the samples, behind the flags.
    let m = cam.size.x * cam.size.y + index;
    var squares = bitcast<f32>(flags[m]);
    let beams = BEAMS && light.sunbeams > 0.0;
    let b = 2u * cam.size.x * cam.size.y + index * 3u;
    var air = vec3<f32>(0.0);
    if beams {
        air = vec3<f32>(bitcast<f32>(flags[b]), bitcast<f32>(flags[b + 1u]), bitcast<f32>(flags[b + 2u]));
    }
    // Ends: `s` counts up to `light.s1`, fixed for the dispatch.
    for (var s = light.s0; s < light.s1; s++) {
        let key = make_key(noise, s);
        g_sample = s;
        var px = f32(gid.x) + 0.5;
        var py = f32(gid.y) + 0.5;
        if s != 0u {
            // The jitter in the pixel, even over the samples too.
            let j = even_point(s, hash32(g_even_seed + hash32((0xffffu << 8u) | 255u)));
            px = f32(gid.x) + j.x;
            py = f32(gid.y) + j.y;
        }
        let r = radiance(px, py, key);
        if s == 0u {
            flags[index] = u32(r.fallback) | (u32(r.see) << 1u);
        }
        sum += r.sum;
        if beams {
            sum += g_beam;
            air += g_beam;
        }
        let lum = dot(r.sum, vec3<f32>(0.2126, 0.7152, 0.0722));
        squares += lum * lum;
    }
    flags[m] = bitcast<u32>(squares);
    if beams {
        flags[b] = bitcast<u32>(air.x);
        flags[b + 1u] = bitcast<u32>(air.y);
        flags[b + 2u] = bitcast<u32>(air.z);
    }
    sums[index * 3u] = sum.x;
    sums[index * 3u + 1u] = sum.y;
    sums[index * 3u + 2u] = sum.z;
}
