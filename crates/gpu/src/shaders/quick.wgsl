// Quick light: one ray per pixel centre, followed through see-through surfaces as `shoot` in
// `albedo.wgsl` does, each surface lit without chance: the sun by one shadow ray to its centre, the
// sky as an ambient that depends on the way the face looks, and lamps showing their own glow. The
// walk is in `walk.wgsl` and the camera and light in `light.wgsl`, placed before this file.

@group(0) @binding(7) var<storage, read_write> linear: array<f32>;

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
// The see-through surfaces a shadow ray passes; the next one blocks it.
const SHADOW_CROSSINGS: u32 = 4u;

// The share of the sun that gets to `point`; the ray starts out ignoring the part (`cell`, `part`)
// when `skip`.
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

// The light a surface met from `origin` along `dir` sends back.
fn surface_light(hit: Hit, origin: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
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
    var lit = sky * light.consts.w;
    let cos_sun = dot(shade, light.sun.xyz);
    if light.sun_up != 0u && cos_sun > 0.0 {
        let point = origin + dir * hit.t + hit.normal * OFFSET;
        lit += SUN_OVER_PI * cos_sun * shadow(point, any(shade != hit.normal), hit.cell, hit.part);
    }
    return hit.albedo * lit;
}

// The light along a camera ray: the surfaces front to back, each adding its coverage of what is
// left, until a full-coverage surface, `MAX_PARTIAL` partial ones or the sky.
fn quick_light(start: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    var origin = start;
    var sum = vec3<f32>(0.0);
    var left = 1.0;
    var skip = false;
    var skip_cell = vec3<i32>(0);
    var skip_part = 0u;
    // Ends: `crossed` counts up to the fixed `MAX_PARTIAL`.
    for (var crossed = 0u; crossed < MAX_PARTIAL; crossed++) {
        g_skip_on = skip;
        g_skip_cell = skip_cell;
        g_skip_part = skip_part;
        let hit = trace_counting(origin, dir);
        if !hit.found {
            break;
        }
        let colour = surface_light(hit, origin, dir);
        if hit.coverage >= 1.0 {
            return sum + left * colour;
        }
        let w = hit.coverage * left;
        sum += w * colour;
        left -= w;
        origin = origin + dir * hit.t;
        skip = true;
        skip_cell = hit.cell;
        skip_part = hit.part;
    }
    var sky = sky_radiance(dir.y) * light.consts.w;
    if light.sun_up != 0u && dot(dir, light.sun.xyz) >= light.consts.x {
        sky = vec3<f32>(1.0);
    }
    return sum + left * sky;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= cam.size.x || gid.y >= cam.size.y {
        return;
    }
    init_tables();
    g_want_linear = true;
    let ray = camera_ray(f32(gid.x) + 0.5, f32(gid.y) + 0.5);
    let c = quick_light(ray[0], ray[1]);
    let i = (gid.y * cam.size.x + gid.x) * 3u;
    linear[i] = c.x;
    linear[i + 1u] = c.y;
    linear[i + 2u] = c.z;
}
