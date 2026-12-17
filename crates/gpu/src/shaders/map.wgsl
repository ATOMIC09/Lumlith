// The 2D map on the GPU: flat (n blocks per pixel) and textured (p pixels per block), one tint.
// The CPU twin is in crates/map/src/draw.rs; each function names its original.
// Every colour byte is made as the CPU makes it: the same f32 order of operations, the CPU's
// own tables for the sRGB curves (no pow here) and a rounding that is Rust's f32::round.

struct Params {
    // x0, z0, x1, z1 of the block area, max exclusive.
    area: vec4<i32>,
    // image width, rows of this band, image row of the band's first row, regions in this batch.
    size: vec4<u32>,
    // n (blocks per pixel), p (pixels per block), empty mode (0 sky, 1 black, 2 grey,
    // 3 transparent), the byte value of the empty colour.
    mode: vec4<u32>,
    // x is always 0; the shader cannot know that (see `product`).
    zero: vec4<u32>,
}

// (region x, region z, first column in `cols`, first layer in `layers`), in the CPU's paint order.
struct Regions {
    items: array<vec4<i32>, 64>,
}

// Entries 0 to 63: to_linear of byte 4 * i + k; entries 64 to 127: the thresholds (255 used).
struct Tables {
    items: array<vec4<f32>, 128>,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<uniform> regions: Regions;
@group(0) @binding(2) var<uniform> tables: Tables;
// Per column: start in the region's layers << 5 | missing << 4 | layer count.
@group(0) @binding(3) var<storage, read> cols: array<u32>;
// Per layer: global look index, block y.
@group(0) @binding(4) var<storage, read> layers: array<vec2<u32>>;
// Per look: its texels of the one level used (acc rgb, left), p * p of them.
@group(0) @binding(5) var<storage, read> looks: array<vec4<f32>>;
// n > 1: per pixel the linear sums and, in w, the count of columns.
@group(0) @binding(6) var<storage, read_write> sums: array<vec4<f32>>;
// Per pixel of the band: r | g << 8 | b << 16 | alpha << 24.
@group(0) @binding(7) var<storage, read_write> out: array<u32>;

const SKY: vec3<f32> = vec3<f32>(135.0, 206.0, 235.0);
const REGION: i32 = 512;
const REGION_COLUMNS: u32 = 262144u;

// f32::round of Rust for a value of 0 or more: halves go up. x - floor(x) is exact.
fn round_up(x: f32) -> f32 {
    let f = floor(x);
    if (x - f >= 0.5) {
        return f + 1.0;
    }
    return f;
}

// `c.round().clamp(0.0, 255.0) as u8` in column_texels and column_colour (draw.rs).
fn to_byte(c: f32) -> u32 {
    return u32(round_up(clamp(c, 0.0, 255.0)));
}

// a * b rounded to f32 before it is used. A GPU compiler may fuse `acc += a * b` into one fused
// multiply-add, which rounds once and gives other bytes than the CPU's two roundings. Or-ing the
// bits with a zero that only the host knows keeps the product apart.
fn product(a: f32, b: f32) -> f32 {
    return bitcast<f32>(bitcast<u32>(a * b) | params.zero.x);
}

// to_linear (draw.rs), from the CPU's own values.
fn to_linear(b: u32) -> f32 {
    return tables.items[b >> 2u][b & 3u];
}

// from_linear (draw.rs): the byte is the number of thresholds at or below v. The thresholds
// were found on the CPU by bisection on from_linear itself.
fn from_linear(v: f32) -> u32 {
    var lo = 0u;
    var hi = 255u;
    while (lo < hi) {
        let mid = (lo + hi) / 2u;
        let k = mid + 256u;
        if (tables.items[k >> 2u][k & 3u] <= v) {
            lo = mid + 1u;
        } else {
            hi = mid;
        }
    }
    return lo;
}

// column_texels and column_colour (draw.rs): the layers of a column composited top down at
// texel t, then over the sky, not yet rounded.
fn composite(col: u32, layer_base: u32, t: u32) -> vec3<f32> {
    let count = col & 15u;
    let start = layer_base + (col >> 5u);
    let texels = params.mode.y * params.mode.y;
    var acc = vec3<f32>(0.0);
    var left = 1.0;
    for (var i = 0u; i < count; i++) {
        let texel = looks[layers[start + i].x * texels + t];
        acc += vec3<f32>(
            product(left, texel.x),
            product(left, texel.y),
            product(left, texel.z),
        );
        left *= texel.w;
    }
    acc += vec3<f32>(product(left, SKY.x), product(left, SKY.y), product(left, SKY.z));
    return acc;
}

fn bytes_of(c: vec3<f32>) -> vec3<u32> {
    return vec3<u32>(to_byte(c.x), to_byte(c.y), to_byte(c.z));
}

fn pack(b: vec3<u32>, alpha: u32) -> u32 {
    return b.x | (b.y << 8u) | (b.z << 16u) | (alpha << 24u);
}

// with_empty and Canvas::new (draw.rs): the start of a band. n = 1: every pixel is the empty
// colour with alpha 0; n > 1: sums and counts are zero.
@compute @workgroup_size(8, 8)
fn init(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= params.size.x || id.y >= params.size.y) {
        return;
    }
    let i = id.y * params.size.x + id.x;
    if (params.mode.x == 1u) {
        let e = params.mode.w;
        out[i] = pack(vec3<u32>(e, e, e), 0u);
    } else {
        sums[i] = vec4<f32>(0.0);
    }
}

// Canvas::paint_texels (draw.rs), also paint_colours with n = 1: one pixel of the band.
@compute @workgroup_size(8, 8)
fn paint(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= params.size.x || id.y >= params.size.y) {
        return;
    }
    let p = params.mode.y;
    let gz = params.size.z + id.y;
    let wx = params.area.x + i32(id.x / p);
    let wz = params.area.y + i32(gz / p);
    for (var r = 0u; r < params.size.w; r++) {
        let reg = regions.items[r];
        let lx = wx - reg.x * REGION;
        let lz = wz - reg.y * REGION;
        if (lx < 0 || lx >= REGION || lz < 0 || lz >= REGION) {
            continue;
        }
        let col = cols[u32(reg.z) + u32(lz * REGION + lx)];
        let missing = ((col >> 4u) & 1u) == 1u;
        let none = missing || (col & 15u) == 0u;
        var px: u32;
        if (params.mode.z != 0u && none) {
            // column_is_empty: drawn as the empty colour, alpha 0.
            let e = params.mode.w;
            px = pack(vec3<u32>(e, e, e), 0u);
        } else if (missing) {
            // A missing chunk with Empty::Sky is black.
            px = 0u;
        } else {
            let t = (gz % p) * p + id.x % p;
            px = pack(bytes_of(composite(col, u32(reg.w), t)), 255u);
        }
        out[id.y * params.size.x + id.x] = px;
        return;
    }
}

// Canvas::paint_colours with n > 1 (draw.rs): adds the columns of the batch's regions that fall
// in this pixel to its linear sum, region by region, then row by row, then along x.
@compute @workgroup_size(8, 8)
fn accumulate(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= params.size.x || id.y >= params.size.y) {
        return;
    }
    let n = i32(params.mode.x);
    let i = id.y * params.size.x + id.x;
    let gz = i32(params.size.z + id.y);
    let width = params.area.z - params.area.x;
    let height = params.area.w - params.area.y;
    // The blocks of the area this pixel covers, as world coordinates.
    let x0 = params.area.x + i32(id.x) * n;
    let x1 = params.area.x + min(i32(id.x) * n + n, width);
    let z0 = params.area.y + gz * n;
    let z1 = params.area.y + min(gz * n + n, height);
    var s = sums[i];
    for (var r = 0u; r < params.size.w; r++) {
        let reg = regions.items[r];
        let ox = reg.x * REGION;
        let oz = reg.y * REGION;
        for (var z = max(z0, oz); z < min(z1, oz + REGION); z++) {
            for (var x = max(x0, ox); x < min(x1, ox + REGION); x++) {
                let col = cols[u32(reg.z) + u32((z - oz) * REGION + (x - ox))];
                let missing = ((col >> 4u) & 1u) == 1u;
                // Canvas::skips: with Sky only a missing chunk is left out, else every empty column.
                var skip = missing;
                if (params.mode.z != 0u) {
                    skip = missing || (col & 15u) == 0u;
                }
                if (skip) {
                    continue;
                }
                let b = bytes_of(composite(col, u32(reg.w), 0u));
                s.x += to_linear(b.x);
                s.y += to_linear(b.y);
                s.z += to_linear(b.z);
                s.w += 1.0;
            }
        }
    }
    sums[i] = s;
}

// Canvas::finish_alpha with n > 1 (draw.rs): the mean of the linear sums as bytes; a pixel with no
// column gets the empty colour and alpha 0.
@compute @workgroup_size(8, 8)
fn finish(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= params.size.x || id.y >= params.size.y) {
        return;
    }
    let i = id.y * params.size.x + id.x;
    let s = sums[i];
    if (s.w == 0.0) {
        let e = params.mode.w;
        out[i] = pack(vec3<u32>(e, e, e), 0u);
    } else {
        out[i] = pack(
            vec3<u32>(from_linear(s.x / s.w), from_linear(s.y / s.w), from_linear(s.z / s.w)),
            255u,
        );
    }
}
