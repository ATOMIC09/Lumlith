// Path mode: samples of lit paths added to a sum per pixel. A port of `crates/trace/src/path.rs`
// (`pixel`, `radiance`, `first_stop`) with the sky of `sky.rs`, `day_factor` of `emitter.rs` and
// `transmittance` of `walk.rs`; every function names its CPU original. The walk is in `walk.wgsl`,
// which is placed before this file. Aimed emitter rays are not ported: `from` stays `None`, so an
// emitter hit at a bounce counts with weight 1. All maths is f32.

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
    let sun = light.sun.xyz;
    let sun_up = light.sun_up != 0u;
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
            // receives from this texel (weight 1: no aimed ray).
            if bounce == 0u {
                sum = hit.albedo;
            } else {
                sum += throughput * (pf(hit.pword, 6u) * hit.lum);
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
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= cam.size.x || gid.y >= cam.size.y {
        return;
    }
    init_tables();
    g_want_linear = true;
    let index = gid.y * cam.size.x + gid.x;
    var sum = vec3<f32>(sums[index * 3u], sums[index * 3u + 1u], sums[index * 3u + 2u]);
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
