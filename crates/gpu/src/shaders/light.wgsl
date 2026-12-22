// What the path shader and the quick light shader share: the camera, the sun and sky of a render,
// and the sky as it is seen. Placed after the walk and the scene file.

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
    // 1 when aimed emitter rays are on and the scene has emitters (`Tracer::aims`).
    aim: u32,
    // The first image row of the batch.
    row0: u32,
}

@group(0) @binding(0) var<uniform> cam: CameraU;
@group(0) @binding(9) var<uniform> light: LightU;

// How far (in blocks) a ray starts from the surface it leaves, along the surface normal (`OFFSET`).
const OFFSET: f32 = 1e-3;
// `SUN_IRRADIANCE / PI`.
const SUN_OVER_PI: f32 = 0.75;

// `sky_radiance`: the seen radiance of the sky in the direction with vertical component `y`.
fn sky_radiance(y: f32) -> vec3<f32> {
    let elevation = degrees(asin(clamp(y, -1.0, 1.0)));
    let t = clamp(elevation / 70.0, 0.0, 1.0);
    let s = t * t * (3.0 - 2.0 * t);
    return light.sky_h.xyz + (light.sky_z.xyz - light.sky_h.xyz) * s;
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
