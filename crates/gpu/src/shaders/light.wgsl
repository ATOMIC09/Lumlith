// What the path shader and the quick light shader share: the camera, the sun and sky of a render,
// and the sky as it is seen (`SeenSky` in sky.rs, with its pictures in `words`). Placed after the
// walk and the scene file.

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

// The numbers of the seen sky, see `SeenSky` in sky.rs.
struct SeenSky {
    horizon: vec4<f32>,
    zenith: vec4<f32>,
    sun: vec4<f32>,
    across: vec4<f32>,
    down: vec4<f32>,
    turn: vec4<f32>,
    grid: vec4<f32>,
    // The least and most grey of a star, the cotangent of the elevation up from which the sky
    // has its zenith colour (`ZENITH_COT`), and the sine of `FADE_DEGREES`.
    rest: vec4<f32>,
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
    // The colour of the sunlight, and the word where the sky's pictures begin (0: none).
    sun_colour: vec3<f32>,
    sky_at: u32,
    seen: SeenSky,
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
    // The linear light of the fog, then the distance of the full fog (0: none).
    fog: vec4<f32>,
}

@group(0) @binding(0) var<uniform> cam: CameraU;
@group(0) @binding(9) var<uniform> light: LightU;

// How far (in blocks) a ray starts from the surface it leaves, along the surface normal (`OFFSET`).
const OFFSET: f32 = 1e-3;
// `SUN_IRRADIANCE / PI`.
const SUN_OVER_PI: f32 = 0.75;

// `fog_share`: the share of fog of a point `distance` blocks from the camera.
fn fog_share(distance: f32) -> f32 {
    let end = light.fog.w;
    if end <= 0.0 {
        return 0.0;
    }
    let s = clamp((distance - 0.2 * end) / (0.8 * end), 0.0, 1.0);
    return s * s * (3.0 - 2.0 * s);
}

// `sky_radiance`: the seen radiance of the sky in the direction with vertical component `y`.
fn sky_radiance(y: f32) -> vec3<f32> {
    let elevation = degrees(asin(clamp(y, -1.0, 1.0)));
    let t = clamp(elevation / 70.0, 0.0, 1.0);
    let s = t * t * (3.0 - 2.0 * t);
    return light.sky_h.xyz + (light.sky_z.xyz - light.sky_h.xyz) * s;
}

// The sRGB curve of `colour.rs`, from values of 0 to 1 to linear light.
fn decode(c: vec3<f32>) -> vec3<f32> {
    let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, c / 12.92, c <= vec3<f32>(0.04045));
}

// `hash` of sky.rs.
fn sky_hash(v: u32) -> u32 {
    var h = v * 0x9e3779b1u;
    h ^= h >> 16u;
    h *= 0x85ebca6bu;
    h ^= h >> 13u;
    h *= 0xc2b2ae35u;
    return h ^ (h >> 16u);
}

fn sky_random(key: u32, k: u32) -> f32 {
    return f32(sky_hash(key * 8u + k) >> 8u) * (1.0 / 16777216.0);
}

// `SeenSky::star`: the grey a star adds towards `dir`; 0 where there is none.
fn sky_star(dir: vec3<f32>) -> f32 {
    let turn = light.seen.turn;
    let d = vec3<f32>(dir.x * turn.x + dir.y * turn.y, -dir.x * turn.y + dir.y * turn.x, dir.z);
    let a = abs(d);
    var axis = 2u;
    if a.x >= a.y && a.x >= a.z {
        axis = 0u;
    } else if a.y >= a.z {
        axis = 1u;
    }
    let a1 = (axis + 1u) % 3u;
    let a2 = (axis + 2u) % 3u;
    let cells = u32(light.seen.grid.x);
    let step = 2.0 / light.seen.grid.x;
    let i = min(u32((d[a1] / a[axis] + 1.0) / step), cells - 1u);
    let j = min(u32((d[a2] / a[axis] + 1.0) / step), cells - 1u);
    var face = 2u * axis;
    if d[axis] < 0.0 {
        face += 1u;
    }
    let key = (face * cells + i) * cells + j;
    let low_i = -1.0 + f32(i) * step;
    let low_j = -1.0 + f32(j) * step;
    let mu = low_i + 0.5 * step;
    let mv = low_j + 0.5 * step;
    let stretch = 1.0 + mu * mu + mv * mv;
    if sky_random(key, 0u) >= light.seen.grid.y / (stretch * sqrt(stretch)) {
        return 0.0;
    }
    let wide = light.seen.grid.w;
    let width = light.seen.grid.z + (wide - light.seen.grid.z) * sky_random(key, 1u);
    // The star stays inside its cell, however it is turned.
    let margin = wide * 0.70710678 * stretch;
    var centre = vec3<f32>(0.0);
    centre[axis] = select(1.0, -1.0, d[axis] < 0.0);
    centre[a1] = low_i + margin + sky_random(key, 2u) * (step - 2.0 * margin);
    centre[a2] = low_j + margin + sky_random(key, 3u) * (step - 2.0 * margin);
    centre = normalize(centre);
    let near = dot(d, centre);
    if near <= 0.0 {
        return 0.0;
    }
    let p = d / near - centre;
    var along = vec3<f32>(0.0);
    along[a1] = 1.0;
    let e1 = normalize(cross(centre, along));
    let e2 = cross(centre, e1);
    let angle = sky_random(key, 4u) * 1.5707963;
    let s = sin(angle);
    let c = cos(angle);
    let x = dot(p, e1);
    let y = dot(p, e2);
    if abs(x * c + y * s) < 0.5 * width && abs(y * c - x * s) < 0.5 * width {
        return light.seen.rest.x + (light.seen.rest.y - light.seen.rest.x) * sky_random(key, 5u);
    }
    return 0.0;
}

// `SeenSky::square`: adds the texel of the picture whose first word and side are at `head` of the
// block, which stands towards `at`, a square facing the eye of side `side` at distance 1; true
// when `dir` meets its bright core.
fn sky_square(dir: vec3<f32>, at: vec3<f32>, down: vec3<f32>, side: f32, gain: f32, head: u32, colour: ptr<function, vec3<f32>>) -> bool {
    let c = dot(dir, at);
    if c <= 0.0 {
        return false;
    }
    let p = dir / c - at;
    let u = dot(p, light.seen.across.xyz) / side;
    let v = dot(p, down) / side;
    if u < -0.5 || u >= 0.5 || v < -0.5 || v >= 0.5 {
        return false;
    }
    let first = light.sky_at + words[light.sky_at + head];
    let width = words[light.sky_at + head + 1u];
    let tx = min(u32((u + 0.5) * f32(width)), width - 1u);
    let ty = min(u32((v + 0.5) * f32(width)), width - 1u);
    let word = words[first + ty * width + tx];
    let rgb = vec3<f32>(vec3<u32>(word & 255u, (word >> 8u) & 255u, (word >> 16u) & 255u));
    *colour += rgb / 255.0 * gain;
    return abs(u) < 0.125 && abs(v) < 0.125;
}

// `SeenSky::seen`: the linear light seen towards the unit vector `dir`.
fn seen_sky(dir: vec3<f32>) -> vec3<f32> {
    var sun_at = 0u;
    var moon_at = 0u;
    if light.sky_at != 0u {
        sun_at = words[light.sky_at];
        moon_at = words[light.sky_at + 2u];
    }
    let sun = light.seen.sun.xyz;
    // Without the sun's picture it is a white disc of the size of its light.
    if sun_at == 0u && sun.y >= 0.0 && dot(dir, sun) >= light.consts.x {
        return vec3<f32>(1.0);
    }
    let y = dir.y;
    var t = 1.0;
    if y > 0.0 {
        let cot = sqrt(max(1.0 - y * y, 0.0)) / y;
        let zenith_cot = light.seen.rest.z;
        t = clamp((cot - zenith_cot) / (light.seen.horizon.w - zenith_cot), 0.0, 1.0);
    }
    var colour = light.seen.zenith.xyz + (light.seen.horizon.xyz - light.seen.zenith.xyz) * t;
    // What stands in the sky fades out below the horizon.
    let low = clamp(1.0 + y / light.seen.rest.w, 0.0, 1.0);
    let fade = low * low * (3.0 - 2.0 * low);
    if fade > 0.0 {
        let down = light.seen.down.xyz;
        var hidden = false;
        if sun_at != 0u {
            let drawn = sky_square(dir, sun, down, light.seen.sun.w, light.seen.across.w * fade, 0u, &colour);
        }
        if moon_at != 0u {
            hidden = sky_square(dir, -sun, -down, light.seen.down.w, light.seen.turn.z * fade, 2u, &colour);
        }
        if light.seen.zenith.w > 0.0 && !hidden {
            colour += vec3<f32>(light.seen.zenith.w * fade * sky_star(dir));
        }
    }
    return decode(min(colour, vec3<f32>(1.0)));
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
