// The look Vibrant, path tracing only: still ripples on water, clear water, a sky and light that
// follow the sun's height, haze and warm lamps. All of it is behind `VIBRANT`. Placed after
// `light.wgsl` and before `path.wgsl`. Sky colours are display values of 0 to 255.

override VIBRANT: bool = false;

// ---- Water

// The loss of light per block of water: red goes much faster than green, blue slowest, so that a
// shallow bed looks cyan and a deep one blue. In place of `WATER_LOSS`.
const VIB_LOSS: vec3<f32> = vec3<f32>(0.40, 0.11, 0.075);

// The deep colour of water, in place of `WATER_DEEP`.
const VIB_DEEP: vec3<f32> = vec3<f32>(0.038, 0.030, 0.095);

// 1 while the sun is just below the horizon, 0 by day and deep in the night.
fn vib_twilight() -> f32 {
    return smoothstep(-0.5, -0.15, light.seen.sun.y) * vib_parts().z;
}

// The even light under water by day and dusk, as a factor on the albedo, `depth` blocks down. At
// a low sun it follows the light of the sky above, and so goes out with it.
fn vib_under(depth: f32) -> vec3<f32> {
    let parts = vib_parts();
    let sky = dot(decode(vib_clear(vec3<f32>(0.0, 0.64, 0.768))), vec3<f32>(0.2126, 0.7152, 0.0722));
    // Stronger while the sun is at the horizon and lights nothing under the water itself.
    let y = light.seen.sun.y;
    let at_horizon = (1.0 - smoothstep(0.0, 0.08, y)) * smoothstep(-0.08, 0.0, y);
    let low = sky * (1.0 - parts.x) * (2.8 + 12.0 * at_horizon) * vec3<f32>(0.85, 1.20, 0.80);
    return exp(-max(depth, 0.0) * VIB_LOSS) * (vec3<f32>(0.025 * parts.x) + low);
}

// The share of a water surface's own colour that is kept: less, so that what is under it shows.
const VIB_SKIN: f32 = 0.35;

// The factor on how much a surface mirrors: the game's water mirrors more than real water.
const VIB_MIRROR: f32 = 2.8;

// The coverage of the surface `hit` in this look.
fn vib_coverage(hit: Hit) -> f32 {
    if VIBRANT && hit.coverage < 1.0 && words[hit.pword + 2u] == 1u && pf(hit.pword, 5u) > 0.0 {
        return hit.coverage * VIB_SKIN;
    }
    return hit.coverage;
}

// Wave lengths in blocks and the way each runs, in radians.
var<private> VIB_LENGTH: array<f32, 7> = array<f32, 7>(0.57, 0.83, 1.27, 1.93, 2.83, 4.13, 5.87);
var<private> VIB_TURN: array<f32, 7> = array<f32, 7>(0.3, 2.7, 5.1, 1.2, 3.6, 6.0, 2.1);

// The normal of a top face of water at `point` (from the box minimum), seen `dist` blocks away.
fn vib_ripple(point: vec3<f32>, dist: f32) -> vec3<f32> {
    let world = point.xz + vec2<f32>(light.box_min.xz);
    // Squares of 1/16 block.
    var q = (floor(world * 16.0) + 0.5) / 16.0;
    // Bent by two slow waves, so that the short ones do not repeat to the eye.
    q += 0.8 * vec2<f32>(sin(q.y * 0.37 + q.x * 0.11), sin(q.x * 0.29 - q.y * 0.17));
    var slope = vec2<f32>(0.0);
    // Ends: after the seven waves.
    for (var i = 0u; i < 7u; i++) {
        let len = VIB_LENGTH[i];
        let way = vec2<f32>(cos(VIB_TURN[i]), sin(VIB_TURN[i]));
        let keep = clamp(1.0 - (dist - 30.0 * len) / (120.0 * len), 0.2, 1.0);
        slope += way * (keep * cos(dot(way, q) * 6.2831853 / len + f32(i) * 1.7));
    }
    slope *= 0.022 / (1.0 + dist / 200.0);
    return normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
}

// ---- Sky

// How much of the noon, the sunset and the night the sun's height gives.
fn vib_parts() -> vec3<f32> {
    let y = light.seen.sun.y;
    let noon = smoothstep(0.22, 0.65, y);
    let night = 1.0 - smoothstep(-0.25, 0.1, y);
    return vec3<f32>(noon, max(1.0 - noon - night, 0.0), night);
}

// Heights in degrees of the rows below.
var<private> VIB_ROW: array<f32, 8> = array<f32, 8>(1.0, 4.0, 7.0, 10.0, 13.0, 19.0, 25.0, 37.0);
var<private> VIB_NOON: array<vec3<f32>, 8> = array<vec3<f32>, 8>(
    vec3<f32>(174., 186., 222.), vec3<f32>(162., 178., 219.), vec3<f32>(152., 173., 219.), vec3<f32>(145., 170., 219.),
    vec3<f32>(140., 167., 220.), vec3<f32>(134., 163., 222.), vec3<f32>(133., 163., 224.), vec3<f32>(135., 166., 228.));
// At sunset, per height the colours at 0, 20, 40, 60, 80 and 100 degrees of azimuth from the sun.
var<private> VIB_DUSK: array<vec3<f32>, 48> = array<vec3<f32>, 48>(
    vec3<f32>(219.,156.,130.), vec3<f32>(193.,143.,137.), vec3<f32>(175.,135.,139.), vec3<f32>(162.,129.,137.), vec3<f32>(147.,118.,125.), vec3<f32>(121.,109.,112.),
    vec3<f32>(214.,162.,137.), vec3<f32>(183.,144.,149.), vec3<f32>(153.,135.,152.), vec3<f32>(146.,127.,145.), vec3<f32>(127.,112.,132.), vec3<f32>(118.,108.,126.),
    vec3<f32>(220.,166.,131.), vec3<f32>(166.,146.,152.), vec3<f32>(139.,133.,156.), vec3<f32>(131.,121.,147.), vec3<f32>(109.,106.,132.), vec3<f32>(100.,101.,127.),
    vec3<f32>(211.,164.,136.), vec3<f32>(162.,144.,153.), vec3<f32>(126.,124.,156.), vec3<f32>(116.,117.,148.), vec3<f32>(106.,109.,136.), vec3<f32>(96.,101.,130.),
    vec3<f32>(195.,161.,157.), vec3<f32>(145.,137.,162.), vec3<f32>(115.,120.,156.), vec3<f32>(103.,113.,148.), vec3<f32>(92.,104.,137.), vec3<f32>(88.,100.,132.),
    vec3<f32>(175.,156.,168.), vec3<f32>(132.,133.,163.), vec3<f32>(103.,117.,155.), vec3<f32>(95.,111.,150.), vec3<f32>(80.,96.,129.), vec3<f32>(80.,96.,132.),
    vec3<f32>(149.,143.,168.), vec3<f32>(122.,130.,161.), vec3<f32>(100.,116.,156.), vec3<f32>(92.,111.,152.), vec3<f32>(79.,96.,131.), vec3<f32>(80.,96.,131.),
    vec3<f32>(118.,128.,162.), vec3<f32>(109.,122.,161.), vec3<f32>(93.,108.,144.), vec3<f32>(85.,102.,138.), vec3<f32>(80.,96.,131.), vec3<f32>(80.,96.,131.));

// The clear sky's display colour towards `dir`.
fn vib_clear(dir: vec3<f32>) -> vec3<f32> {
    let height = degrees(asin(clamp(dir.y, -1.0, 1.0)));
    var row = 0u;
    // Ends: at the last row but one.
    while row < 6u && height > VIB_ROW[row + 1u] {
        row += 1u;
    }
    let f = clamp((height - VIB_ROW[row]) / (VIB_ROW[row + 1u] - VIB_ROW[row]), 0.0, 1.0);
    let parts = vib_parts();
    let noon = mix(VIB_NOON[row], VIB_NOON[row + 1u], f);
    let sun = light.seen.sun.xyz;
    let flat_len = length(dir.xz) * length(sun.xz);
    var from_sun = 100.0;
    if flat_len > 1e-6 {
        from_sun = degrees(acos(clamp(dot(dir.xz, sun.xz) / flat_len, -1.0, 1.0)));
    }
    let a = min(from_sun / 20.0, 4.999);
    let col = u32(a);
    let g = a - f32(col);
    let low = mix(VIB_DUSK[row * 6u + col], VIB_DUSK[row * 6u + col + 1u], g);
    let high = mix(VIB_DUSK[row * 6u + col + 6u], VIB_DUSK[row * 6u + col + 7u], g);
    let dusk = mix(low, high, f);
    let night = mix(vec3<f32>(11., 11., 13.), vec3<f32>(14., 14., 17.), smoothstep(0.0, 25.0, height));
    return (noon * parts.x + dusk * parts.y + night * parts.z) / 255.0;
}

// Contrast and saturation of the finished picture, set from `vibrant.rs` when the pipeline is built.
override VIB_CONTRAST: f32 = 1.0;
override VIB_SATURATION: f32 = 1.0;

// The linear light that shows as the display colour `c` after contrast and saturation.
fn vib_linear(c: vec3<f32>) -> vec3<f32> {
    // The contrast curve is undone by repeating: its bend is well below 1, so this closes in.
    let bend = 2.0 * (VIB_CONTRAST - 1.0);
    var v = c;
    // Ends: after six rounds.
    for (var i = 0u; i < 6u; i++) {
        v = c - bend * v * (vec3<f32>(1.0) - v) * (2.0 * v - vec3<f32>(1.0));
    }
    let grey = dot(v, vec3<f32>(0.2126, 0.7152, 0.0722));
    return decode(clamp(vec3<f32>(grey) + (v - vec3<f32>(grey)) / VIB_SATURATION, vec3<f32>(0.0), vec3<f32>(1.0)));
}

// What water mirrors of the sky colour `c`: darker and greyer than the sky itself, at sunset more
// so, and the same
// again at the horizon, where it meets the haze.
fn vib_on_water(c: vec3<f32>, up: f32) -> vec3<f32> {
    let parts = vib_parts();
    let k = smoothstep(0.0, 0.06, up) * min(parts.x + parts.y, 1.0);
    let grey = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    let dull = mix(c, vec3<f32>(grey), 0.45) * vec3<f32>(1.02, 0.95, 0.99);
    return mix(c, dull * (0.93 - 0.17 * parts.y), k);
}

// The sky a camera ray or a mirrored ray (`mirrored`; `wet`: off water) meets.
fn vib_seen(origin: vec3<f32>, dir: vec3<f32>, mirrored: bool, wet: bool) -> vec3<f32> {
    let parts = vib_parts();
    var colour = vib_clear(dir);
    let sun = light.seen.sun.xyz;
    let near = max(dot(dir, sun), 0.0);
    // The glare close round a low sun.
    colour += vec3<f32>(1.0, 0.62, 0.30) * (parts.y * (0.05 * pow(near, 90.0) + 0.10 * pow(near, 1500.0)));
    let low = clamp(1.0 + dir.y / light.seen.rest.w, 0.0, 1.0);
    let fade = low * low * (3.0 - 2.0 * low);
    var sun_at = 0u;
    var moon_at = 0u;
    if light.sky_at != 0u {
        sun_at = words[light.sky_at];
        moon_at = words[light.sky_at + 2u];
    }
    if fade > 0.0 {
        let down = light.seen.down.xyz;
        var hidden = false;
        if sun_at != 0u && !mirrored {
            var disc = vec3<f32>(0.0);
            let drawn = sky_square(dir, sun, down, light.seen.sun.w * (1.0 - 0.35 * parts.y), light.seen.across.w * fade, 0u, &disc);
            colour += disc * mix(vec3<f32>(1.0), vec3<f32>(0.72, 0.45, 0.22), parts.y);
        }
        if moon_at != 0u {
            hidden = sky_square(dir, -sun, -down, light.seen.down.w, light.seen.turn.z * fade, 2u, &colour);
        }
        if light.seen.zenith.w > 0.0 && !hidden {
            colour += vec3<f32>(light.seen.zenith.w * fade * sky_star(dir) * 0.6);
        }
    }
    colour = min(colour, vec3<f32>(1.0));
    var clear = 1.0;
    let met = cloud_hit(origin, dir, 1e30);
    if met.t >= 0.0 {
        let cover = CLOUD_COVER * met.far;
        // Warmer towards the sun at sunset, and lit up close to it.
        let cloud = light.seen.cloud.xyz * vec3<f32>(0.86, 0.87, 0.95) * parts.x
            + mix(vec3<f32>(205., 205., 232.), vec3<f32>(248., 205., 182.), pow(near, 3.0)) / 255.0 * parts.y
            + vec3<f32>(22., 22., 28.) / 255.0 * parts.z
            + vec3<f32>(0.22, 0.13, 0.04) * (parts.y * pow(near, 24.0));
        colour = colour * (1.0 - cover) + cloud * met.shade * cover;
        clear = 1.0 - cover;
    }
    if wet {
        colour = vib_on_water(colour, dir.y);
    }
    var lin = vib_linear(colour);
    // In a mirror the sun is far brighter than a white square: a path of light on the ripples.
    if mirrored && light.sun_up == 1u {
        let spot = smoothstep(0.99900, 0.99975, dot(dir, light.sun.xyz));
        lin += vib_sun() * (spot * clear * (4.0 + 5.0 * parts.y));
    }
    return lin;
}

// ---- Light

fn vib_tint(c: vec3<f32>) -> vec3<f32> {
    return c / dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// The colour and strength of the sunlight or the moonlight.
fn vib_sun() -> vec3<f32> {
    let parts = vib_parts();
    let strength = dot(light.sun_colour, vec3<f32>(0.2126, 0.7152, 0.0722));
    if light.sun_up != 1u {
        return light.sun_colour * 0.5;
    }
    let tint = vib_tint(decode(vec3<f32>(1.0, 0.87, 0.71))) * parts.x
        + vib_tint(decode(vec3<f32>(1.0, 0.61, 0.33))) * (parts.y + parts.z);
    return tint * (strength * (2.0 * parts.x + 0.28 * parts.y + 0.45 * parts.z));
}

// The factor on the sky's light: the colour of the sky above, and less of it by night.
fn vib_sky_tint() -> vec3<f32> {
    let parts = vib_parts();
    let above = vib_tint(decode(vib_clear(vec3<f32>(0.0, 0.64, 0.768))));
    let tint = mix(vec3<f32>(1.0), above, 0.5 * (1.0 - parts.z));
    return tint * (1.8 * parts.x + 1.05 * parts.y + 0.6 * parts.z);
}

// The even light that lifts the shadows, as a factor on the albedo. Called once a way, at the
// first surface that scatters.
fn vib_floor() -> vec3<f32> {
    let parts = vib_parts();
    let above = vib_tint(decode(vib_clear(vec3<f32>(0.0, 0.64, 0.768))));
    return mix(vec3<f32>(1.0), above, 0.5) * (0.012 * parts.z) + vec3<f32>(0.26, 0.34, 0.49) * parts.x
        + vec3<f32>(0.075, 0.080, 0.125) * parts.y
        + vec3<f32>(0.130, 0.170, 0.260) * vib_twilight();
}

// Lamps: warmer, and stronger against the night than by day. The same at every time where there
// is no day.
fn vib_lamp() -> vec3<f32> {
    let warm = vec3<f32>(1.2, 1.0, 0.82);
    if light.plain.w != 0.0 {
        return warm * 0.8;
    }
    let parts = vib_parts();
    return warm * (0.15 * parts.x + 0.42 * parts.y + 0.66 * parts.z);
}

// ---- Haze

// The share of haze `distance` blocks away, and the light it has towards `dir`: the sky's at
// the horizon behind.
fn vib_haze(distance: f32, dir: vec3<f32>) -> vec4<f32> {
    // A thin veil over everything by day, which mutes the colours as in the game, and on top of
    // it haze that shows only several hundred blocks away.
    // Towards a low sun the mist shows nearer: there it glows in the game.
    let parts = vib_parts();
    let glow = parts.y * pow(max(dot(dir, light.seen.sun.xyz), 0.0), 6.0);
    let far = distance / 700.0 * (1.0 + 1.0 * glow);
    let veil = 0.09 * parts.x + 0.02 * parts.y;
    let share = 1.0 - (1.0 - veil) * exp(-far * far);
    let level = normalize(vec3<f32>(dir.x, 0.02 * length(dir.xz) + 1e-4, dir.z));
    return vec4<f32>(vib_linear(vib_clear(level)), share);
}
