// Albedo image: one ray per pixel centre, followed through see-through surfaces. The walk is in `walk.wgsl`, which
// is placed before this file; this part is `crates/trace/src/render.rs` (`accumulate`, `shoot`).

struct CameraU {
    eye: vec4<f32>,
    forward: vec4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    // The step of the image plane per pixel: 2 * half extent / size, at distance 1 (perspective) or
    // in blocks (orthographic). Computed in f64 on the CPU: GPU division is not exact.
    step: vec2<f32>,
    size: vec2<u32>,
    ortho: u32,
}

@group(0) @binding(0) var<uniform> cam: CameraU;
@group(0) @binding(7) var<storage, read_write> pixels: array<u32>;

// `add` in render.rs: `weight` times the colour `rgb` added to `acc`.
fn add(acc: ptr<function, vec3<f32>>, weight: f32, rgb: u32) {
    let c = vec3<f32>(f32(rgb & 255u), f32((rgb >> 8u) & 255u), f32((rgb >> 16u) & 255u));
    *acc = *acc + weight * c;
}

// Rust's `f32::round` (halves away from zero), which WGSL's `round` is not (it goes to even).
fn round_half_up(c: f32) -> f32 {
    let f = floor(c);
    return f + select(0.0, 1.0, c - f >= 0.5);
}

// `sky_rounded` in render.rs: an accumulated colour rounded to bytes, packed.
fn sky_rounded(acc: vec3<f32>) -> u32 {
    let r = vec3<u32>(clamp(vec3<f32>(round_half_up(acc.x), round_half_up(acc.y), round_half_up(acc.z)), vec3<f32>(0.0), vec3<f32>(255.0)));
    return r.x | (r.y << 8u) | (r.z << 16u);
}

struct Shot {
    rgb: u32,
    // The ray met a partial surface or skipped a same-medium face (`Shot::see_through`).
    see: bool,
}

// `accumulate` and `shoot` in render.rs: the surfaces a ray meets front to back, each adding its
// coverage of what is left, until a full-coverage surface, `MAX_PARTIAL` partial ones or the end of
// the box; what is left is `SKY`.
fn shoot(start: vec3<f32>, dir: vec3<f32>) -> Shot {
    g_skip_on = false;
    let first = trace_counting(start, dir);
    var acc = vec3<f32>(0.0);
    var left = 1.0;
    var partial = false;
    if first.found && first.coverage >= 1.0 {
        // The ordinary case, with no see-through surface: the first surface's colour.
        add(&acc, 1.0, first.rgb);
        left = 0.0;
    } else if first.found {
        partial = true;
        var origin = start;
        var hit = first;
        var crossed = 0u;
        // Ends: every pass breaks or adds 1 to `crossed`, and breaks when it reaches `MAX_PARTIAL`.
        loop {
            if !hit.found { break; }
            if hit.coverage >= 1.0 {
                add(&acc, left, hit.rgb);
                left = 0.0;
                break;
            }
            let w = hit.coverage * left;
            add(&acc, w, hit.rgb);
            left -= w;
            crossed += 1u;
            if crossed == MAX_PARTIAL { break; }
            // The restart: a new origin at the hit, ignoring the part that was hit.
            origin = origin + dir * hit.t;
            g_skip_on = true;
            g_skip_cell = hit.cell;
            g_skip_part = hit.part;
            hit = trace_counting(origin, dir);
        }
    }
    add(&acc, left, SKY);
    return Shot(sky_rounded(acc), partial || skipped > 0u);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= cam.size.x || gid.y >= cam.size.y {
        return;
    }
    init_tables();
    // `Camera::ray_from` at the pixel centre.
    let w = f32(cam.size.x);
    let h = f32(cam.size.y);
    let px = f32(gid.x) + 0.5;
    let py = f32(gid.y) + 0.5;
    // (px / w * 2 - 1) * extent, with the scale computed on the CPU so that nice numbers stay exact.
    let x = (px - 0.5 * w) * cam.step.x;
    let y = (0.5 * h - py) * cam.step.y;
    var o = cam.eye.xyz;
    var d = cam.forward.xyz;
    if cam.right.w != 0.0 {
        d = (cam.forward.xyz * cos(x) + cam.right.xyz * sin(x)) * cos(y) + cam.up.xyz * sin(y);
    } else if cam.ortho == 0u {
        d = normalize(cam.forward.xyz + cam.right.xyz * x + cam.up.xyz * y);
    } else {
        o = o + cam.right.xyz * x + cam.up.xyz * y;
    }
    let c = shoot(o, d);
    pixels[gid.y * cam.size.x + gid.x] = c.rgb | select(0u, 1u << 24u, c.see);
}
