// The block under one pixel: the ray through its centre, and the first surface it meets. The walk
// is in `walk.wgsl`, which is placed before this file with a scene file.

struct CameraU {
    eye: vec4<f32>,
    forward: vec4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    // The step of the image plane per pixel, as in `albedo.wgsl`.
    step: vec2<f32>,
    size: vec2<u32>,
    ortho: u32,
}

@group(0) @binding(0) var<uniform> cam: CameraU;
// Found, the cell relative to the box minimum (x, y, z) and the distance.
@group(0) @binding(7) var<storage, read_write> answer: array<u32, 5>;
// The pixel asked about; the last two are unused.
@group(0) @binding(8) var<uniform> pixel: vec4<u32>;

@compute @workgroup_size(1)
fn main() {
    init_tables();
    let x = (f32(pixel.x) + 0.5 - 0.5 * f32(cam.size.x)) * cam.step.x;
    let y = (0.5 * f32(cam.size.y) - f32(pixel.y) - 0.5) * cam.step.y;
    var o = cam.eye.xyz;
    var d = cam.forward.xyz;
    if cam.right.w != 0.0 {
        d = (cam.forward.xyz * cos(x) + cam.right.xyz * sin(x)) * cos(y) + cam.up.xyz * sin(y);
    } else if cam.ortho == 0u {
        d = normalize(cam.forward.xyz + cam.right.xyz * x + cam.up.xyz * y);
    } else {
        o = o + cam.right.xyz * x + cam.up.xyz * y;
    }
    let hit = trace_counting(o, d);
    answer[0] = select(0u, 1u, hit.found);
    answer[1] = bitcast<u32>(hit.cell.x);
    answer[2] = bitcast<u32>(hit.cell.y);
    answer[3] = bitcast<u32>(hit.cell.z);
    answer[4] = bitcast<u32>(hit.t);
}
