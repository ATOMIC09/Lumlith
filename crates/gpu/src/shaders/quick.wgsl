// Quick light: rays through fixed places of each pixel (the centre when there is only one), followed through see-through surfaces as `shoot` in
// `albedo.wgsl` does, each surface lit without chance: the sun or the moon by one shadow ray to its
// centre, the sky as an ambient that depends on the way the face looks, and lamps showing their own
// glow. Where the sky is dark, the ambient does not fall below a least value and the lamps near a
// surface light it, without shadows. With flat light (`light.seed_lo` not 0; quick light reads no
// seed) there is no sun, sky or lamp: each surface shows its texel times a fixed factor for the way
// it looks. The walk is in `walk.wgsl` and the camera and light in `light.wgsl`, placed before this
// file with a scene file, which also says where the lamps are.

// The sum of the linear light of the sub-pictures of each pixel, three values per pixel.
@group(0) @binding(7) var<storage, read_write> linear: array<f32>;
// Where in its pixel each sub-picture of this dispatch sends its rays (`quick.rs`). The dispatch
// adds the sub-pictures `light.s0` to `light.s1`, at most 16, to the sum, which starts anew at 0,
// for the rows from `light.row0` on. `places[0].z` is the linear light of a cell that was not read
// (`hidden_cell`), which finishes to a plain grey.
@group(0) @binding(8) var<uniform> places: array<vec4<f32>, 16>;

// The sky's light by day on a face that looks up, to the side and down, as the factor on its albedo.
// An open upward face gets 0.25 from the sky in the path tracer (`SKY_IRRADIANCE`); faces also get
// light back from their surroundings and lose sky to them. The numbers were found by measuring a
// town at 9000 against 256 path samples, from the isometric angle (4 pixels per block) and in
// perspective: the mean linear light over open ground, walls and roofs. Quick light is linear in
// these numbers, so pictures made with 0 and with 0.2 give the number that makes two means equal:
// isometric ground 0.26, walls 0.26, roofs 0.22; perspective ground 0.16, walls 0.30, roofs 0.17.
// Walls want as much as the ground, having its light back; they keep a little less, so that the
// shape of a block still shows. Downward faces were not measured (half of the side).
const AMBIENT_UP: f32 = 0.24;
const AMBIENT_SIDE: f32 = 0.23;
const AMBIENT_DOWN: f32 = 0.12;
// The least sky light the ambient has, per colour, a little blue: the path tracer's night sky is
// too dark to find a way by without the noise and the light of bounces. It is below the day's 1,
// so the day is not changed.
const NIGHT_FLOOR: vec3<f32> = vec3<f32>(0.10, 0.11, 0.20);
// Lamps light surfaces only below this day factor, more the lower it is.
const LAMP_DAY: f32 = 0.5;
// The light of a lamp of level 15 on a face turned to it at distance 1: 1.5 (a cube's area seen
// from afar) times `EMITTER_C` of the path tracer over pi.
const LAMP: f32 = 2.5;
// A lamp's light fades to nothing here. Every lamp this near is in the list of the point's cube of
// 16, so no step shows between cubes.
const LAMP_REACH: f32 = 16.0;
// The most that lamps together add (a white face at noon is about 1), for lava and lamp clusters.
const LAMP_MOST: f32 = 1.0;
// The most candidates looked at per surface; a longer list is thinned evenly to bound the time.
const LAMP_LOOKS: u32 = 1024u;
// The see-through surfaces a shadow ray passes; the next one blocks it.
const SHADOW_CROSSINGS: u32 = 4u;
// Flat light: the factor on the display values of a face that looks up, north or south, west or
// east and down, so that the shape of a block can be read.
const FLAT_UP: f32 = 1.0;
const FLAT_NORTH: f32 = 0.8;
const FLAT_WEST: f32 = 0.65;
const FLAT_DOWN: f32 = 0.5;

// A region not loaded leaves a hole when a ray passes it less than this many blocks above what it
// meets behind: something there could hide that. Higher up, nearly nothing could.
const HOLE_ABOVE: f32 = 32.0;
// Set when a ray of this pixel went through a region not loaded: the pixel is left transparent.
var<private> g_hole: bool = false;

// The sRGB curve of `colour.rs`, from linear light to a value of 0 to 1.
fn encode(l: vec3<f32>) -> vec3<f32> {
    let hi = 1.055 * pow(l, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(hi, l * 12.92, l <= vec3<f32>(0.0031308));
}

// The display (sRGB) value a surface has in flat light; a lamp and a fallback face as they are.
fn flat_surface(hit: Hit) -> vec3<f32> {
    let flags = words[hit.pword + 3u];
    let rgb = vec3<f32>(vec3<u32>(hit.rgb & 255u, (hit.rgb >> 8u) & 255u, (hit.rgb >> 16u) & 255u)) / 255.0;
    if (flags & 2u) != 0u {
        return rgb;
    }
    var n = hit.normal;
    if (flags & 1u) != 0u {
        n = vec3<f32>(0.0, 1.0, 0.0);
    }
    let s = n * n;
    let y = select(FLAT_DOWN, FLAT_UP, n.y > 0.0);
    return rgb * (s.x * FLAT_WEST + s.y * y + s.z * FLAT_NORTH);
}

// The share of the sun or the moon that gets to `point`; the ray starts out ignoring the part
// (`cell`, `part`) when `skip`.
fn shadow(point: vec3<f32>, skip: bool, cell: vec3<i32>, part: u32) -> f32 {
    var o = point;
    var left = 1.0;
    let d = light.sun.xyz;
    g_skip_on = skip;
    g_skip_cell = cell;
    g_skip_part = part;
    // Only the distance, the coverage and the spot are read here.
    g_want_linear = false;
    var through = 0.0;
    // Ends: `i` counts up to the fixed `SHADOW_CROSSINGS`.
    for (var i = 0u; i <= SHADOW_CROSSINGS; i++) {
        let hit = trace_counting(o, d);
        if !hit.found {
            through = left;
            break;
        }
        if hit.coverage >= 1.0 {
            break;
        }
        left *= 1.0 - hit.coverage;
        o = o + d * hit.t;
        g_skip_on = true;
        g_skip_cell = hit.cell;
        g_skip_part = hit.part;
    }
    g_want_linear = true;
    return through;
}

// The light of the lamps around `point` on a face with normal `shade`, as if nothing were between.
fn lamp_light(point: vec3<f32>, shade: vec3<f32>) -> f32 {
    let range = candidate_range(region_of(point));
    let step = max((range.y - range.x + LAMP_LOOKS - 1u) / LAMP_LOOKS, 1u);
    var sum = 0.0;
    // Ends: `k` grows by `step`, at least 1, up to `range.y`, a list end from our tables.
    for (var k = range.x; k < range.y; k += step) {
        let e = list_emitter(k);
        // A lamp above a ceiling is not there.
        if emitter_cell(e).y >= g_size.y {
            continue;
        }
        let v = vec3<f32>(emitter_cell(e)) + vec3<f32>(0.5) - point;
        let d2 = dot(v, v);
        let q = d2 / (LAMP_REACH * LAMP_REACH);
        let facing = dot(shade, v);
        if q >= 1.0 || facing <= 0.0 {
            continue;
        }
        let fade = 1.0 - q * q;
        // The emit power of a model is its light level over 15.
        let power = pf(emit_record(words[e + 3u]), 3u);
        sum += power * facing / sqrt(max(d2, 1e-6)) * fade * fade / max(d2, 1.0);
    }
    return min(sum * f32(step) * LAMP, LAMP_MOST);
}

// The light a surface met from `origin` along `dir` sends back; in flat light, its display value.
fn surface_light(hit: Hit, origin: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    if light.seed_lo != 0u {
        return flat_surface(hit);
    }
    let flags = words[hit.pword + 3u];
    if (flags & 2u) != 0u {
        // A lamp: its texel as it is, as the path tracer sees it.
        return hit.albedo;
    }
    var shade = hit.normal;
    if (flags & 1u) != 0u {
        shade = vec3<f32>(0.0, 1.0, 0.0);
    }
    var sky = mix(AMBIENT_SIDE, AMBIENT_UP, shade.y);
    if shade.y < 0.0 {
        sky = mix(AMBIENT_SIDE, AMBIENT_DOWN, -shade.y);
    }
    var lit = sky * max(light.sky_light.xyz, NIGHT_FLOOR);
    var dusk = 1.0 - light.consts.w / LAMP_DAY;
    if light.plain.w != 0.0 {
        // The Nether and the End: their even light, without corners, and lamps at full.
        lit = even_light(shade);
        dusk = 1.0;
    }
    let point = origin + dir * hit.t + hit.normal * OFFSET;
    if light.aim == 1u && dusk > 0.0 {
        lit += vec3<f32>(dusk * lamp_light(point, shade));
    }
    let cos_sun = dot(shade, light.sun.xyz);
    if light.sun_up != 0u && cos_sun > 0.0 {
        let through = shadow(point, any(shade != hit.normal), hit.cell, hit.part) * cloud_shadow(point, light.sun.xyz);
        lit += SUN_OVER_PI * cos_sun * through * light.sun_colour;
    }
    return hit.albedo * lit;
}

// What a cell that was not read shows, in the values `quick_light` sums.
fn hidden_light() -> vec3<f32> {
    let grey = vec3<f32>(places[0].z);
    if light.seed_lo != 0u {
        return encode(grey);
    }
    return grey;
}

// The light along a camera ray: the surfaces front to back, each adding its coverage of what is
// left, until a full-coverage surface, `MAX_PARTIAL` partial ones or the sky. In flat light all of
// this is in display values, as the map mixes see-through blocks. Behind a water surface the light
// fades along the straight ray and the deep colour takes its place; not so in flat light.
fn quick_light(start: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    var origin = start;
    var sum = vec3<f32>(0.0);
    var left = vec3<f32>(1.0);
    var skip = false;
    var skip_cell = vec3<i32>(0);
    var skip_part = 0u;
    // The length of the way from the camera, see `way_start`; in the Nether it can be below 0.
    var way = way_start(start, dir);
    // Set when the ray went into water, and how far along that way the water last gone into
    // reaches.
    var met_water = false;
    var wet_to = 0.0;
    // The fog's share at the water's surface, for water with nothing behind it.
    var wet_fog = 0.0;
    // Set when a cloud lies in front of a surface: the sky behind has no second one.
    var covered = false;
    // Ends: `crossed` counts up to the fixed `MAX_PARTIAL`.
    for (var crossed = 0u; crossed < MAX_PARTIAL; crossed++) {
        g_skip_on = skip;
        g_skip_cell = skip_cell;
        g_skip_part = skip_part;
        g_missing_y = NONE_MISSING;
        let hit = trace_counting(origin, dir);
        if g_missing_y != NONE_MISSING && (!hit.found || f32(g_missing_y) < origin.y + dir.y * hit.t + HOLE_ABOVE) {
            g_hole = true;
        }
        // The water up to this surface or the sky, and its deep colour in the fog of that far end.
        var reach = FAR;
        if hit.found {
            reach = way + hit.t;
        }
        if !covered && hit.found && light.seed_lo == 0u {
            let cloud = cloud_before(start, dir, reach);
            if cloud.w > 0.0 {
                sum += left * cloud.xyz * cloud.w;
                left *= 1.0 - cloud.w;
                covered = true;
            }
        }
        var wet = 0.0;
        if met_water {
            wet = min(reach, wet_to) - way;
        }
        if wet > 0.0 {
            let t = exp(-wet * WATER_LOSS);
            var deep = WATER_DEEP * light.water.xyz;
            var far = wet_fog;
            if hit.found {
                far = fog_share(reach);
            }
            deep = deep * (1.0 - far) + light.fog.xyz * far;
            sum += left * (vec3<f32>(1.0) - t) * deep;
            left *= t;
        }
        if !hit.found {
            break;
        }
        var colour = vec3<f32>(0.0);
        if hidden_cell(hit.cell) {
            colour = hidden_light();
        } else {
            colour = surface_light(hit, origin, dir);
        }
        way += hit.t;
        let f = fog_share(way);
        if f > 0.0 {
            colour = colour * (1.0 - f) + light.fog.xyz * f;
        }
        if hit.coverage >= 1.0 {
            return sum + left * colour;
        }
        let w = hit.coverage * left;
        sum += w * colour;
        left -= w;
        origin = origin + dir * hit.t;
        if light.seed_lo == 0u && words[hit.pword + 2u] == 1u && pf(hit.pword, 5u) > 0.0 {
            met_water = true;
            wet_to = way + water_length(origin, hit.normal, dir, FAR);
            wet_fog = fog_share(way);
        }
        skip = true;
        skip_cell = hit.cell;
        skip_part = hit.part;
    }
    // Flat light and parallel rays show the plain sky; parallel rays also the sun's white disc.
    var sky: vec3<f32>;
    if light.seed_lo != 0u {
        sky = encode(sky_radiance(dir.y) * light.consts.w);
    } else if light.plain.w != 0.0 {
        sky = other_sky(dir);
    } else if cam.ortho == 0u {
        if covered {
            sky = decode(min(behind_clouds(dir), vec3<f32>(1.0)));
        } else {
            sky = seen_sky(start, dir);
        }
    } else if light.sun_up == 1u && dot(dir, light.sun.xyz) >= light.consts.x {
        sky = vec3<f32>(1.0);
    } else {
        sky = sky_radiance(dir.y) * light.consts.w;
    }
    if met_water {
        sky = sky * (1.0 - wet_fog) + light.fog.xyz * wet_fog;
    }
    return sum + left * sky;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let gid = vec2<u32>(id.x, id.y + light.row0);
    if gid.x >= cam.size.x || gid.y >= cam.size.y {
        return;
    }
    init_tables();
    if light.aim == 1u {
        init_aim();
    }
    g_want_linear = true;
    let i = (gid.y * cam.size.x + gid.x) * 3u;
    var sum = vec3<f32>(0.0);
    if light.s0 != 0u {
        sum = vec3<f32>(linear[i], linear[i + 1u], linear[i + 2u]);
    }
    // Ends: `k` counts up to `light.s1 - light.s0`, fixed for the dispatch.
    for (var k = 0u; k < light.s1 - light.s0; k++) {
        let at = vec2<f32>(gid) + places[k].xy;
        let ray = camera_ray(at.x, at.y);
        var seen = quick_light(ray[0], ray[1]);
        if light.seed_lo != 0u {
            // The sum is of linear light in every light.
            seen = decode(seen);
        }
        sum += seen;
    }
    if g_hole {
        // No light is below 0: `view.wgsl` draws this as transparent.
        sum = vec3<f32>(-1.0);
    }
    linear[i] = sum.x;
    linear[i + 1u] = sum.y;
    linear[i + 2u] = sum.z;
}
