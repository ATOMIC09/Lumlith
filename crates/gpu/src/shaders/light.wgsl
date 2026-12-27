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
    // For a part of a larger picture: the place of its first pixel there, and 1 in `placed`.
    place_x: i32,
    place_y: i32,
    placed: u32,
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
    // The clouds' colour; then 1 when the clouds are shown.
    cloud: vec4<f32>,
}

// What a path render adds, fixed for the render (`Light` in path.rs), and the batch.
struct LightU {
    // The unit vector towards the sun, or the moon with the sun below the horizon (`SkyLight` in
    // sky.rs). `seen.sun` is the sun itself.
    sun: vec4<f32>,
    // The sky colour at the horizon and at the zenith, linear.
    sky_h: vec4<f32>,
    sky_z: vec4<f32>,
    // x: cosine of the sun's angular radius, y: 1 minus it (from f64), z: `k`, w: `day`.
    consts: vec4<f32>,
    // The colour of the sunlight or the moonlight, and the word where the sky's pictures begin
    // (0: none).
    sun_colour: vec3<f32>,
    sky_at: u32,
    seen: SeenSky,
    // The box minimum in block coordinates, which the positions here are relative to.
    box_min: vec4<i32>,
    // The linear light of the fog, then the distance of the full fog (0: none).
    fog: vec4<f32>,
    // The sky as light, per channel.
    sky_light: vec4<f32>,
    // Outside the overworld: the linear colour of the sky and the fog; `w` is 1 in the Nether, 2 in
    // the End and 3 in the End with its purple glow.
    plain: vec4<f32>,
    // The factors of the even light outside the overworld.
    even_up: vec4<f32>,
    even_side: vec4<f32>,
    even_down: vec4<f32>,
    // The light at the surface of water (`water_level` in water.rs).
    water: vec4<f32>,
    // The seed (low and high word), and the samples `s0` to `s1` of this batch.
    seed_lo: u32,
    seed_hi: u32,
    s0: u32,
    s1: u32,
    // The bounces after the first hit, and what stands at `sun`: 0 nothing, 1 the sun, 2 the
    // moon.
    depth: u32,
    sun_up: u32,
    // 1 when aimed emitter rays are on and the scene has emitters (`Tracer::aims`).
    aim: u32,
    // `PathSettings::sunbeams`.
    sunbeams: f32,
    // The first image row of the batch.
    row0: u32,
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

// What the length of a camera ray's way for the fog begins with: in the Nether the way counts from
// where the ray enters the box, so that a box seen from outside is not lost in its fog.
fn way_start(o: vec3<f32>, d: vec3<f32>) -> f32 {
    if light.plain.w != 1.0 {
        return 0.0;
    }
    let cl = clip(o, d, vec3<f32>(g_size));
    return select(0.0, -cl.t0, cl.ok);
}

// `Place::even_light`: the factor on the albedo for the unit shading normal `n`.
fn even_light(n: vec3<f32>) -> vec3<f32> {
    let square = n * n;
    let y = select(light.even_down.xyz, light.even_up.xyz, n.y > 0.0);
    return (square.x + square.z) * light.even_side.xyz + square.y * y;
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

// The clouds' numbers, see sky.rs.
// The under side's height is the scene's, `seen.turn.w`.
const CLOUD_THICKNESS: f32 = 4.0;
const CLOUD_CELL: f32 = 16.0;
const CLOUD_UNDER: f32 = 0.75;
const CLOUD_OVER: f32 = 1.0;
const CLOUD_SIDE_Z: f32 = 1.0;
const CLOUD_SIDE_X: f32 = 0.92;
const CLOUD_COVER: f32 = 0.70;
const CLOUD_BEFORE: f32 = 0.60;
const CLOUD_NEAR: f32 = 340.0;
const CLOUD_FAR: f32 = 890.0;
// More cells than a ray can cross within `CLOUD_FAR`.
const CLOUD_STEPS: u32 = 128u;

// `cloud_at` of sky.rs: whether the cell of column `cell.x` and row `cell.y` of the clouds' picture,
// which repeats, is a cloud; its bits begin at the word `first` and it is `side` cells wide.
fn cloud_at(cell: vec2<i32>, first: u32, side: i32) -> bool {
    let at = (cell % side + side) % side;
    let bit = u32(at.y * side + at.x);
    let word = words[first + bit / 32u];
    return ((word >> (bit % 32u)) & 1u) != 0u;
}

// `SeenSky::cloud_shadow`: the share of the sun's or the moon's light that gets past the clouds to
// `point` from the unit vector `dir`. Only perspective cameras see it.
fn cloud_shadow(point: vec3<f32>, dir: vec3<f32>) -> f32 {
    let base = light.seen.turn.w - f32(light.box_min.y);
    let top = base + CLOUD_THICKNESS;
    if light.seen.cloud.w == 0.0 || light.sky_at == 0u || cam.ortho != 0u || dir.y <= 0.0 || point.y >= top {
        return 1.0;
    }
    let first = words[light.sky_at + 4u];
    if first == 0u {
        return 1.0;
    }
    let side = i32(words[light.sky_at + 5u]);
    let cells = light.box_min.xz >> vec2<u32>(4u);
    let o = point.xz + vec2<f32>(light.box_min.xz & vec2<i32>(15));
    let level = dir.xz / dir.y;
    // Where the ray crosses the under side and the top side.
    let under = cells + vec2<i32>(floor((o + level * (base - point.y)) / CLOUD_CELL));
    let over = cells + vec2<i32>(floor((o + level * (top - point.y)) / CLOUD_CELL));
    let met = point.y < base && cloud_at(under, light.sky_at + first, side);
    if met || cloud_at(over, light.sky_at + first, side) {
        return 1.0 - CLOUD_COVER;
    }
    return 1.0;
}

// A cloud a ray meets: how far on (below 0: none), the share of a near cloud's cover it has there,
// and the factor on the clouds' colour of the side it is met on.
struct CloudHit {
    t: f32,
    far: f32,
    shade: f32,
}

// `SeenSky::cloud`: the first cloud met from `origin` along `dir` within `reach` blocks. A ray
// that starts within the layer passes the cell it starts in.
fn cloud_hit(origin: vec3<f32>, dir: vec3<f32>, reach: f32) -> CloudHit {
    let none = CloudHit(-1.0, 0.0, 0.0);
    if light.seen.cloud.w == 0.0 || light.sky_at == 0u {
        return none;
    }
    let first = words[light.sky_at + 4u];
    let side = i32(words[light.sky_at + 5u]);
    if first == 0u || side == 0 {
        return none;
    }
    // The part of the ray between the heights of the two sides.
    let base = light.seen.turn.w - f32(light.box_min.y);
    let top = base + CLOUD_THICKNESS;
    var enter = 0.0;
    var leave = 1e30;
    if dir.y == 0.0 {
        if origin.y < base || origin.y >= top {
            return none;
        }
    } else {
        let a = (base - origin.y) / dir.y;
        let b = (top - origin.y) / dir.y;
        enter = min(a, b);
        leave = max(a, b);
    }
    if leave <= 0.0 {
        return none;
    }
    let within = enter <= 0.0;
    enter = max(enter, 0.0);
    let level = length(dir.xz);
    leave = min(leave, reach);
    if level > 0.0 {
        leave = min(leave, CLOUD_FAR / level);
    }
    if enter > leave {
        return none;
    }
    // The box minimum is taken as whole cells and a rest, so that the numbers stay small. Along x
    // and z: the cell, the way it goes, where the ray leaves it and how far apart two borders lie.
    let cells = light.box_min.xz >> vec2<u32>(4u);
    let o = origin.xz + vec2<f32>(light.box_min.xz & vec2<i32>(15));
    let d = dir.xz;
    var cell = vec2<i32>(floor((o + d * enter) / CLOUD_CELL));
    let step = select(vec2<i32>(1), vec2<i32>(-1), d < vec2<f32>(0.0));
    var next = vec2<f32>(1e30);
    var delta = vec2<f32>(1e30);
    // Ends: after the two axes.
    for (var k = 0u; k < 2u; k++) {
        if d[k] != 0.0 {
            next[k] = (f32(cell[k] + i32(d[k] > 0.0)) * CLOUD_CELL - o[k]) / d[k];
            delta[k] = CLOUD_CELL / abs(d[k]);
        }
    }
    var t = enter;
    var shade = select(CLOUD_OVER, CLOUD_UNDER, dir.y > 0.0);
    var own = within;
    // Ends: at the fixed `CLOUD_STEPS`.
    for (var n = 0u; n < CLOUD_STEPS; n++) {
        if !own && cloud_at(cell + cells, light.sky_at + first, side) {
            let far = clamp((CLOUD_FAR - level * t) / (CLOUD_FAR - CLOUD_NEAR), 0.0, 1.0);
            return CloudHit(t, far, shade);
        }
        own = false;
        var k = 0u;
        if next.y <= next.x {
            k = 1u;
        }
        t = next[k];
        if t > leave {
            break;
        }
        cell[k] += step[k];
        next[k] += delta[k];
        shade = select(CLOUD_SIDE_X, CLOUD_SIDE_Z, k == 1u);
    }
    return none;
}

// `SeenSky::cloud_before`: the cloud that covers what lies `reach` blocks on along a perspective
// camera's direct way: its light (linear) and in `w` the share it covers; all 0 without one.
fn cloud_before(origin: vec3<f32>, dir: vec3<f32>, reach: f32) -> vec4<f32> {
    if cam.ortho != 0u || light.plain.w != 0.0 {
        return vec4<f32>(0.0);
    }
    let met = cloud_hit(origin, dir, reach);
    if met.t < 0.0 {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(decode(light.seen.cloud.xyz * met.shade), CLOUD_BEFORE * met.far);
}

// `SeenSky::seen`: the linear light seen from `origin` towards the unit vector `dir`.
fn seen_sky(origin: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    var colour = min(behind_clouds(dir), vec3<f32>(1.0));
    // The clouds are mixed over the sky in display values.
    let met = cloud_hit(origin, dir, 1e30);
    if met.t >= 0.0 {
        let cover = CLOUD_COVER * met.far;
        colour = colour * (1.0 - cover) + light.seen.cloud.xyz * met.shade * cover;
    }
    return decode(colour);
}

// `SeenSky::behind_clouds`.
fn behind_clouds(dir: vec3<f32>) -> vec3<f32> {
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
    return colour;
}

// The End's sky and its glow, see sky.rs.
const END_SKY: vec3<f32> = vec3<f32>(11.0, 8.0, 12.0) / 255.0;
const END_REPEATS: f32 = 16.0;
const END_GAIN: vec3<f32> = vec3<f32>(10.49, 7.6, 11.46) / 121.26;
const GLOW_GAIN: f32 = 0.57;
const GLOW_SIDE: f32 = 2.0;
const GLOW_AT: vec3<f32> = vec3<f32>(-0.3830222, 0.42261827, -0.8213938);
const GLOW_ACROSS: vec3<f32> = vec3<f32>(0.9063078, 0.0, -0.42261827);
const GLOW_DOWN: vec3<f32> = vec3<f32>(-0.1786062, -0.9063078, -0.3830222);

// The colour of the texel at `at` of the sky's pictures, 0 to 1.
fn sky_texel(at: u32) -> vec3<f32> {
    let word = words[light.sky_at + at];
    return vec3<f32>(vec3<u32>(word & 255u, (word >> 8u) & 255u, (word >> 16u) & 255u)) / 255.0;
}

// `end_sky` of sky.rs.
fn end_sky(dir: vec3<f32>, glow: bool) -> vec3<f32> {
    var colour = END_SKY;
    var pattern = 0u;
    var flash = 0u;
    if light.sky_at != 0u {
        pattern = words[light.sky_at];
        flash = words[light.sky_at + 2u];
    }
    if pattern != 0u {
        let side = words[light.sky_at + 1u];
        let a = abs(dir);
        var axis = 2u;
        if a.x >= a.y && a.x >= a.z {
            axis = 0u;
        } else if a.y >= a.z {
            axis = 1u;
        }
        let face = vec2<f32>(dir[(axis + 1u) % 3u], dir[(axis + 2u) % 3u]) / a[axis];
        let t = vec2<u32>((face + 1.0) * 0.5 * END_REPEATS * f32(side)) % side;
        colour = sky_texel(pattern + t.y * side + t.x) * END_GAIN;
    }
    let c = dot(dir, GLOW_AT);
    if glow && flash != 0u && c > 0.0 {
        let p = dir / c - GLOW_AT;
        let at = vec2<f32>(dot(p, GLOW_ACROSS), dot(p, GLOW_DOWN)) / GLOW_SIDE;
        if all(at >= vec2<f32>(-0.5)) && all(at < vec2<f32>(0.5)) {
            // Between the four nearest texels, those of the border held outwards.
            let side = words[light.sky_at + 3u];
            let x = (at + 0.5) * f32(side) - 0.5;
            let low = floor(x);
            let f = x - low;
            let last = vec2<i32>(i32(side) - 1);
            let a = vec2<u32>(clamp(vec2<i32>(low), vec2<i32>(0), last));
            let b = vec2<u32>(clamp(vec2<i32>(low) + 1, vec2<i32>(0), last));
            let top = mix(sky_texel(flash + a.y * side + a.x), sky_texel(flash + a.y * side + b.x), f.x);
            let bottom = mix(sky_texel(flash + b.y * side + a.x), sky_texel(flash + b.y * side + b.x), f.x);
            colour += mix(top, bottom, f.y) * GLOW_GAIN;
        }
    }
    return decode(min(colour, vec3<f32>(1.0)));
}

// The sky outside the overworld as camera and mirrored rays meet it along `dir`: parallel rays
// see the plain colour.
fn other_sky(dir: vec3<f32>) -> vec3<f32> {
    if light.plain.w < 1.5 || cam.ortho != 0u {
        return light.plain.xyz;
    }
    return end_sky(dir, light.plain.w > 2.5);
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
    if cam.right.w != 0.0 {
        // A panorama: `x` and `y` are the angles.
        d = (cam.forward.xyz * cos(x) + cam.right.xyz * sin(x)) * cos(y) + cam.up.xyz * sin(y);
    } else if cam.ortho == 0u {
        d = normalize(cam.forward.xyz + cam.right.xyz * x + cam.up.xyz * y);
    } else {
        o = o + cam.right.xyz * x + cam.up.xyz * y;
    }
    return array<vec3<f32>, 2>(o, d);
}

// `Camera::lens_ray`: the pinhole's `ray` moved to the point of the lens that `u` says, to meet it
// on the sharp plane. `eye.w` is the radius of the lens, `forward.w` the distance of the plane.
fn lens_ray(ray: array<vec3<f32>, 2>, u: vec2<f32>) -> array<vec3<f32>, 2> {
    let r = cam.eye.w * sqrt(u.x);
    let turn = 6.283185307179586 * u.y;
    let o = ray[0] + cam.right.xyz * (r * cos(turn)) + cam.up.xyz * (r * sin(turn));
    let to = ray[0] + ray[1] * (cam.forward.w / dot(ray[1], cam.forward.xyz));
    return array<vec3<f32>, 2>(o, normalize(to - o));
}
