// Smoke test: writes a gradient, one packed RGBA8 u32 per pixel, with integer maths only.
// r = x * 255 / (w - 1), g = y * 255 / (h - 1), b = (x ^ y) & 255, a = 255.
// CPU twin: `smoke_cpu` in lib.rs.

struct Params {
    width: u32,
    height: u32,
    pad0: u32,
    pad1: u32,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read_write> pixels: array<u32>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= params.width || id.y >= params.height) {
        return;
    }
    let r = id.x * 255u / max(params.width - 1u, 1u);
    let g = id.y * 255u / max(params.height - 1u, 1u);
    let b = (id.x ^ id.y) & 255u;
    pixels[id.y * params.width + id.x] = r | (g << 8u) | (b << 16u) | (255u << 24u);
}
