// The guides of the noise filter (`clean.rs`): per pixel, what the first surface that scatters
// light is, as the mean over rays jittered as the path's first samples are. Placed after
// `path.wgsl`, whose `first_stop` it uses, so that see-through surfaces and mirrors are met as a
// path meets them. In `light`, `s0` is the first image row of the window, `s1` its number of rows
// and `row0` the first window row of the dispatch.

// Two values per pixel of the window: the light seen without noise (sky, lamp texels and fog) with
// the distance of the surface, and the albedo of the surface (all 0 when every ray saw such light)
// with its normal.
@group(0) @binding(10) var<storage, read_write> guides: array<vec4<f32>>;

const GUIDE_RAYS: u32 = 16u;

// A unit vector as two numbers in [-1, 1], folded from an octahedron (`clean.wgsl` unfolds it).
fn fold(n: vec3<f32>) -> vec2<f32> {
    let p = n.xy / max(abs(n.x) + abs(n.y) + abs(n.z), 1e-6);
    if n.z >= 0.0 {
        return p;
    }
    return (vec2<f32>(1.0) - abs(p.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0));
}

@compute @workgroup_size(8, 8)
fn guides_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let row = id.y + light.row0;
    let gid = vec2<u32>(id.x, row + light.s0);
    if id.x >= cam.size.x || row >= light.s1 {
        return;
    }
    init_tables();
    g_want_linear = true;
    let noise = noise_index(gid.y * cam.size.x + gid.x, gid);
    g_even_seed = pixel_seed(noise);
    var own = vec3<f32>(0.0);
    var albedo = vec3<f32>(0.0);
    var normal = vec3<f32>(0.0);
    var dist = 0.0;
    var surfaces = 0.0;
    // The sum of the fog's shares of the rays that met something.
    var veil = 0.0;
    // The same of the clouds in front: the share they cover and their light.
    var clouded = 0.0;
    var cloud_light = vec3<f32>(0.0);
    var through = false;
    // Ends: `s` counts up to `GUIDE_RAYS`.
    for (var s = 0u; s < GUIDE_RAYS; s++) {
        let key = make_key(noise, s);
        var at = vec2<f32>(gid) + vec2<f32>(0.5);
        if s != 0u {
            at = vec2<f32>(gid) + even_point(s, hash32(g_even_seed + hash32((0xffffu << 8u) | 255u)));
        }
        let ray = sample_ray(at.x, at.y, s);
        var origin = ray[0];
        var dir = ray[1];
        var skip_on = false;
        var skip_cell = vec3<i32>(0);
        var skip_part = 0u;
        var travelled = 0.0;
        // The length of the way for the fog, as the path counts it.
        var way = way_start(origin, dir);
        // What the clouds passed leave of the way, and their light on it.
        var clear = 1.0;
        var clouds = vec3<f32>(0.0);
        // The colour of the stained glass seen through, on light seen without noise.
        g_stain = vec3<f32>(1.0);
        // Ends: `bounce` counts up to `light.depth`, kept below the u32 maximum by the CPU.
        for (var bounce = 0u; bounce <= light.depth; bounce++) {
            let found = first_stop(origin, dir, skip_on, skip_cell, skip_part, key, bounce, &through);
            if found.kind != 0u {
                let cloud = cloud_before(origin, dir, found.way);
                clouds += clear * cloud.w * cloud.xyz;
                clear *= 1.0 - cloud.w;
            }
            if found.kind == 2u {
                travelled += distance(origin, found.o);
                way += found.way;
                origin = found.o;
                dir = found.d;
                skip_on = true;
                skip_cell = found.cell;
                skip_part = found.part;
                continue;
            }
            if found.kind == 0u {
                own += clouds + clear * g_stain * met_sky(origin, found.d);
                break;
            }
            let hit = found.hit;
            let part_flags = words[hit.pword + 3u];
            let f = fog_share(way + found.way);
            veil += clear * f;
            clouded += 1.0 - clear;
            cloud_light += clouds;
            own += clouds;
            if (part_flags & 2u) != 0u {
                var glow = hit.albedo;
                if bounce != 0u {
                    glow = vec3<f32>(pf(hit.pword, 6u) * hit.lum);
                }
                own += clear * (g_stain * glow * (1.0 - f) + light.fog.xyz * f);
                break;
            }
            var n = hit.normal;
            if (part_flags & 1u) != 0u {
                n = vec3<f32>(0.0, 1.0, 0.0);
            }
            own += clear * light.fog.xyz * f;
            albedo += clear * hit.albedo * (1.0 - f);
            normal += n;
            dist += travelled + distance(origin, found.o) + hit.t;
            surfaces += 1.0;
            break;
        }
    }
    let count = f32(GUIDE_RAYS);
    // Behind a see-through surface chance decides what a ray meets, so that the own light and
    // the albedo of these few rays are noisy themselves: such a pixel's light is filtered as it
    // is. The fog and the clouds stay apart, as they have no noise: so these pixels keep the units of the others.
    if through && surfaces > 0.0 {
        own = light.fog.xyz * veil + cloud_light;
        albedo = vec3<f32>(count - veil - clouded);
    }
    let long = length(normal);
    var unit = vec3<f32>(0.0, 1.0, 0.0);
    if long > 1e-3 {
        unit = normal / long;
    }
    let p = (row * cam.size.x + id.x) * 2u;
    guides[p] = vec4<f32>(own / count, dist / max(surfaces, 1.0));
    guides[p + 1u] = vec4<f32>(albedo / count, bitcast<f32>(pack2x16snorm(fold(unit))));
}
