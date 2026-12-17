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
    // The sun (x east, y up, z south) as f32, and 1 / p.
    sun: vec4<f32>,
    // The shadow ray (map::shadow_ray): ux, uz, rise, and 1 when there is a shadow to test.
    ray: vec4<f32>,
    // x: 1 when shading; y: 1 when water is darkened by depth; z: map::SHADOW (f32 bits).
    shade: vec4<u32>,
    // map::water_colour_factor of depth 1 to 8.
    water: array<vec4<f32>, 2>,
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
// Per region of the batch, in the table's order: the largest height of its grid, then the
// 578 x 578 heights of the region and its 33 columns around it (map::HeightGrid), x fastest.
@group(0) @binding(8) var<storage, read> heights: array<f32>;
// The slope factors the CPU made in f64 for the pairs of steps (west, north) the map has that are
// not both 0: word 0 is the number of slots (a power of two; 0 when there are too many pairs),
// then per slot the bits of the west step, of the north step and of the factor. An empty slot
// has 0xFFFFFFFF for the west step.
@group(0) @binding(9) var<storage, read> slopes: array<u32>;

const SKY: vec3<f32> = vec3<f32>(135.0, 206.0, 235.0);
const REGION: i32 = 512;
const REGION_COLUMNS: u32 = 262144u;
// The grid of a region: its side in columns, the columns around the region, words per region.
const GRID: i32 = 578;
const HALO: i32 = 33;
const GRID_WORDS: u32 = 334085u;
// shade.rs: NO_HEIGHT.
const NO_HEIGHT: f32 = -1.0e9;
// Bit of a layer's look word that says the look is water.
const WATER_BIT: u32 = 0x80000000u;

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

// water_texel (shade.rs): the water texel (acc weighted by its coverage, left what it does not
// cover) seen through d blocks of water, d from 1 to 8: x y z the colour, w the share left.
fn water_texel(acc: vec3<f32>, left: f32, d: u32) -> vec4<f32> {
    let a = 1.0 - left;
    if (a <= 0.0 || d <= 1u) {
        return vec4<f32>(acc, left);
    }
    // left.powi(d), as compiler-rt makes it: squarings and products in this order.
    var r = 1.0;
    var b = left;
    var e = d;
    loop {
        if ((e & 1u) == 1u) {
            r = product(r, b);
        }
        e = e / 2u;
        if (e == 0u) {
            break;
        }
        b = product(b, b);
    }
    let new_a = 1.0 - r;
    let w = params.water[(d - 1u) >> 2u][(d - 1u) & 3u];
    let k = product(w, new_a) / a;
    return vec4<f32>(acc.x * k, acc.y * k, acc.z * k, 1.0 - new_a);
}

// column_texels and column_colour (draw.rs), and composite_texel when shading: the layers of a
// column composited top down at texel t, then over the sky, not yet rounded.
fn composite(col: u32, layer_base: u32, t: u32) -> vec3<f32> {
    let count = col & 15u;
    let start = layer_base + (col >> 5u);
    let texels = params.mode.y * params.mode.y;
    var acc = vec3<f32>(0.0);
    var left = 1.0;
    for (var i = 0u; i < count; i++) {
        let layer = layers[start + i];
        var texel = looks[(layer.x & ~WATER_BIT) * texels + t];
        if (params.shade.y == 1u && (layer.x & WATER_BIT) != 0u) {
            // The depth: the y distance to the next layer, 1 to 8; 8 for the last layer.
            var d = 8;
            if (i + 1u < count) {
                d = clamp(bitcast<i32>(layer.y) - bitcast<i32>(layers[start + i + 1u].y), 1, 8);
            }
            texel = water_texel(texel.xyz, texel.w, u32(d));
        }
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

// HeightGrid::get (shade.rs) for the region `reg` whose grid starts at word `base`.
fn height_at(base: u32, reg: vec4<i32>, x: i32, z: i32) -> f32 {
    let gx = x - (reg.x * REGION - HALO);
    let gz = z - (reg.y * REGION - HALO);
    if (gx < 0 || gz < 0 || gx >= GRID || gz >= GRID) {
        return NO_HEIGHT;
    }
    return heights[base + 1u + u32(gz * GRID + gx)];
}

// The slope step of the column against a neighbour: HeightGrid::slope's `diff` (shade.rs).
fn height_step(h: f32, other: f32) -> f32 {
    let d = h - other;
    if (abs(d) > 1.0) {
        return 0.0;
    }
    return d;
}

// The slot of the pair (a, b) in a table of `slots` slots; slope_slot in map_draw.rs.
fn slope_slot(a: u32, b: u32, slots: u32) -> u32 {
    var h = (a * 0x9E3779B1u) ^ (b * 0x85EBCA6Bu);
    h = h ^ (h >> 15u);
    h = h * 0x2C1B3C6Du;
    h = h ^ (h >> 12u);
    return h & (slots - 1u);
}

// HeightGrid::slope (shade.rs). The CPU computes it in f64 and the factor depends on the two
// steps only, so it is read from the CPU's table; a flat column is 1; a pair the table lacks (or
// no table) is computed here in f32, which can differ from the CPU in the last bit.
fn slope(base: u32, reg: vec4<i32>, x: i32, z: i32, h: f32) -> f32 {
    let dx = height_step(h, height_at(base, reg, x - 1, z));
    let dz = height_step(h, height_at(base, reg, x, z - 1));
    if (dx == 0.0 && dz == 0.0) {
        return 1.0;
    }
    let slots = slopes[0];
    if (slots > 0u) {
        let a = bitcast<u32>(dx);
        let b = bitcast<u32>(dz);
        var at = slope_slot(a, b, slots);
        loop {
            let w = slopes[1u + at * 3u];
            if (w == 0xFFFFFFFFu) {
                break;
            }
            if (w == a && slopes[2u + at * 3u] == b) {
                return bitcast<f32>(slopes[3u + at * 3u]);
            }
            at = (at + 1u) & (slots - 1u);
        }
    }
    let len = sqrt(product(dx, dx) + 1.0 + product(dz, dz));
    let s = params.sun;
    let dot = (product(-dx, s.x) + s.y - product(dz, s.z)) / len;
    return clamp(1.0 + product(0.6, dot / s.y - 1.0), 0.75, 1.25);
}

// HeightGrid::shadowed (shade.rs): the same f32 steps; the ray constants come from the CPU.
fn shadowed(base: u32, reg: vec4<i32>, px: f32, pz: f32, h: f32) -> bool {
    if (params.ray.w == 0.0) {
        return false;
    }
    let start = h + 0.01;
    let top = heights[base];
    for (var k = 1u; k <= 64u; k++) {
        let d = f32(k) * 0.5;
        let ray = start + product(params.ray.z, d);
        if (ray > top) {
            return false;
        }
        let c = height_at(
            base,
            reg,
            i32(floor(px + product(params.ray.x, d))),
            i32(floor(pz + product(params.ray.y, d))),
        );
        if (c > ray) {
            return true;
        }
    }
    return false;
}

// HeightGrid::factor (shade.rs) for the column (x, z) at the world point (px, pz).
fn factor(base: u32, reg: vec4<i32>, x: i32, z: i32, px: f32, pz: f32) -> f32 {
    let h = height_at(base, reg, x, z);
    if (!(h > NO_HEIGHT / 2.0)) {
        return 1.0;
    }
    let s = slope(base, reg, x, z, h);
    if (shadowed(base, reg, px, pz, h)) {
        return s * bitcast<f32>(params.shade.z);
    }
    return s;
}

fn bytes_of(c: vec3<f32>) -> vec3<u32> {
    return vec3<u32>(to_byte(c.x), to_byte(c.y), to_byte(c.z));
}

// lit (draw.rs): the colour as bytes and, when the factor is not 1, multiplied by it in linear
// light.
fn lit(c: vec3<f32>, f: f32) -> vec3<u32> {
    let b = bytes_of(c);
    if (f == 1.0) {
        return b;
    }
    return vec3<u32>(
        from_linear(to_linear(b.x) * f),
        from_linear(to_linear(b.y) * f),
        from_linear(to_linear(b.z) * f),
    );
}

// The bytes of a texel: shaded by the light factor at the world point (px, pz) of the column
// (x, z) of region slot `r` when shading (column_texels_shaded), else rounded.
fn texel_bytes(c: vec3<f32>, r: u32, reg: vec4<i32>, x: i32, z: i32, px: f32, pz: f32) -> vec3<u32> {
    if (params.shade.x == 0u) {
        return bytes_of(c);
    }
    return lit(c, factor(r * GRID_WORDS, reg, x, z, px, pz));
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
            // The texel's centre, as column_texels_shaded has it.
            let fx = f32(wx) + (f32(id.x % p) + 0.5) * params.sun.w;
            let fz = f32(wz) + (f32(gz % p) + 0.5) * params.sun.w;
            px = pack(texel_bytes(composite(col, u32(reg.w), t), r, reg, wx, wz, fx, fz), 255u);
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
                // region_shaded_colours: the column's centre.
                let b = texel_bytes(
                    composite(col, u32(reg.w), 0u),
                    r,
                    reg,
                    x,
                    z,
                    f32(x) + 0.5,
                    f32(z) + 0.5,
                );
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
