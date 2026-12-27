// The way of a camera ray, front to back, that quick light and the game's own light share, with
// what both need around it. Placed after `light.wgsl`; the file after this one says how a surface
// is lit (`surface_light`, `hidden_light`), in what values the ray mixes (`in_mix`,
// `water_loss`, `deep_colour`), from where water fades it (`fade_from`) and what a finished ray
// gives (`finish_surface`, `finish_ray`).

// The sum of the linear light of the sub-pictures of each pixel, three values per pixel.
@group(0) @binding(7) var<storage, read_write> linear: array<f32>;
// Where in its pixel each sub-picture of this dispatch sends its rays (`quick.rs`). The dispatch
// adds the sub-pictures `light.s0` to `light.s1`, at most 16, to the sum, which starts anew at 0,
// for the rows from `light.row0` on. `places[0].z` is the linear light of a cell that was not read
// (`hidden_cell`), which finishes to a plain grey. `places[0].w` is 1 when the picture has more
// than one ray per pixel, which a lens needs.
@group(0) @binding(8) var<uniform> places: array<vec4<f32>, 16>;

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

// The light along a camera ray: the surfaces front to back, each adding its coverage of what is
// left, until a full-coverage surface, `MAX_PARTIAL` partial ones or the sky. In flat light all of
// this is in display values, as the map mixes see-through blocks. Behind a water surface the light
// may fade along the straight ray and the deep colour take its place; not so in flat light.
fn ray_light(start: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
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
    // Where along that way it was gone into.
    var wet_from = 0.0;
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
                sum += left * in_mix(cloud.xyz) * cloud.w;
                left *= 1.0 - cloud.w;
                covered = true;
            }
        }
        var wet = 0.0;
        if met_water {
            wet = min(reach, wet_to) - fade_from(hit.found, way, wet_from);
        }
        if wet > 0.0 {
            let t = exp(-wet * water_loss());
            var deep = deep_colour();
            var far = wet_fog;
            if hit.found {
                far = fog_share(reach);
            }
            deep = deep * (1.0 - far) + in_mix(light.fog.xyz) * far;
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
            colour = colour * (1.0 - f) + in_mix(light.fog.xyz) * f;
        }
        if hit.coverage >= 1.0 {
            return finish_surface(sum + left * colour, way);
        }
        let w = hit.coverage * left;
        sum += w * colour;
        left -= w;
        origin = origin + dir * hit.t;
        if light.seed_lo == 0u && words[hit.pword + 2u] == 1u && pf(hit.pword, 5u) > 0.0 {
            met_water = true;
            wet_to = way + water_length(origin, hit.normal, dir, FAR);
            wet_from = way;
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
    return finish_ray(sum, left, sky);
}

// The point of the lens of sub-picture `k` in the pixel `gid`: points that fill the disc evenly
// for any number of them, turned by a chance of the pixel so that no ghost pictures show.
fn lens_point(k: u32, gid: vec2<u32>) -> vec2<f32> {
    var h = (gid.x * 0x9e3779b9u) ^ (gid.y * 0x85ebca6bu);
    h = (h ^ (h >> 16u)) * 0x7feb352du;
    let turn = f32(h >> 8u) * (1.0 / 16777216.0);
    return fract(vec2<f32>(0.5) + f32(k) * vec2<f32>(0.7548776662, 0.5698402909) + vec2<f32>(0.0, turn));
}

// The camera ray through `at` of sub-picture `k` in the pixel `gid`, through the lens if there is one.
fn pixel_ray(at: vec2<f32>, k: u32, gid: vec2<u32>) -> array<vec3<f32>, 2> {
    let ray = camera_ray(at.x, at.y);
    if cam.eye.w > 0.0 && places[0].w != 0.0 {
        return lens_ray(ray, lens_point(k, gid));
    }
    return ray;
}
