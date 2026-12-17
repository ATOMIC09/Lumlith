// Albedo image: one ray per pixel centre, followed through see-through surfaces. A port of the CPU tracer in
// `crates/trace/src/walk.rs` (and the shape and texel rules of `crates/blocks/src/surface.rs`);
// and of `crates/trace/src/render.rs` (`accumulate`, `shoot`); every function names its CPU original. The words layout is documented at the top of
// `crates/trace/src/pack.rs`. All maths is f32; coordinates are relative to the scene box minimum.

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
@group(0) @binding(1) var<storage, read> words: array<u32>;
@group(0) @binding(2) var<storage, read> pool0: array<u32>;
@group(0) @binding(3) var<storage, read> pool1: array<u32>;
@group(0) @binding(4) var<storage, read> pool2: array<u32>;
@group(0) @binding(5) var<storage, read> pool3: array<u32>;
@group(0) @binding(6) var atlas: texture_2d<f32>;
@group(0) @binding(7) var<storage, read_write> pixels: array<u32>;

// A stand-in for infinity: WGSL does not promise inf.
const FAR: f32 = 1e30;
const MAGENTA: u32 = 0x00ff00ffu;
const SKY: u32 = 0x00ebce87u;
const ALPHA_CUT: u32 = 128u;
const SEGMENT_SLACK: f32 = 1e-3;
const EDGE_SLACK: f32 = 1e-4;
const LIQUID_SLACK: f32 = 1e-4;
const NO_TEXTURE: u32 = 0xffffffffu;
const PART_WORDS: u32 = 21u;
const FACE_WORDS: u32 = 12u;
const MAX_BRICK_STEPS: u32 = 8192u;
const MAX_CELL_STEPS: u32 = 64u;
const MAX_SURFACES: u32 = 256u;
// `MAX_PARTIAL` in walk.rs.
const MAX_PARTIAL: u32 = 16u;
const NO_PART: u32 = 0xffffffffu;

// Section offsets and scene header, read once per invocation.
var<private> o_top: u32;
var<private> o_models: u32;
var<private> n_models: u32;
var<private> o_parts: u32;
var<private> o_faces: u32;
var<private> g_size: vec3<i32>;
var<private> g_grid: vec3<i32>;
// The box minimum in blocks, and the offset of the column tints section.
var<private> g_min: vec3<i32>;
var<private> o_cols: u32;
// The part the ray ignores (`Ray::skip`), when `g_skip_on`.
var<private> g_skip_on: bool = false;
var<private> g_skip_cell: vec3<i32>;
var<private> g_skip_part: u32;
// How many faces the same-medium rule has skipped (Ray::skipped).
var<private> skipped: u32 = 0u;

fn init_tables() {
    let o_scene = words[2u];
    o_top = words[4u];
    o_models = words[6u];
    n_models = words[7u] / 2u;
    o_parts = words[8u];
    o_faces = words[10u];
    o_cols = words[12u];
    g_size = vec3<i32>(i32(words[o_scene]), i32(words[o_scene + 1u]), i32(words[o_scene + 2u]));
    g_grid = vec3<i32>(i32(words[o_scene + 3u]), i32(words[o_scene + 4u]), i32(words[o_scene + 5u]));
    g_min = vec3<i32>(bitcast<i32>(words[o_scene + 6u]), bitcast<i32>(words[o_scene + 7u]), bitcast<i32>(words[o_scene + 8u]));
}

fn pf(base: u32, k: u32) -> f32 {
    return bitcast<f32>(words[base + k]);
}

fn pv(base: u32, k: u32) -> vec3<f32> {
    return vec3<f32>(pf(base, k), pf(base, k + 1u), pf(base, k + 2u));
}

fn pool_word(page: u32, i: u32) -> u32 {
    if page == 0u { return pool0[i]; }
    if page == 1u { return pool1[i]; }
    if page == 2u { return pool2[i]; }
    return pool3[i];
}

// The scene id of cell `local` (0 to 7 each) of the brick with top grid entry `entry`
// (Brick::Uniform and Brick::Stored in `Scene::brick`).
fn brick_cell(entry: u32, local: vec3<i32>) -> u32 {
    if (entry & 0x80000000u) != 0u {
        return entry & 0xffffu;
    }
    let brick = entry - 1u;
    let cell = u32((local.y << 6u) | (local.z << 3u) | local.x);
    let w = pool_word(brick >> 17u, (brick & 0x1ffffu) * 256u + (cell >> 1u));
    return (w >> (16u * (cell & 1u))) & 0xffffu;
}

// `Scene::cell` in box coordinates; 0 outside the box.
fn scene_cell(c: vec3<i32>) -> u32 {
    if any(c < vec3<i32>(0)) || any(c >= g_size) {
        return 0u;
    }
    let b = c >> vec3<u32>(3u);
    let entry = words[o_top + u32((b.y * g_grid.z + b.z) * g_grid.x + b.x)];
    if entry == 0u {
        return 0u;
    }
    return brick_cell(entry, c & vec3<i32>(7));
}

// ---- Faces: the order of Face::ALL is up, down, north, south, east, west.

// `plane` (axis).
fn face_axis(f: u32) -> u32 {
    if f < 2u { return 1u; }
    if f < 4u { return 2u; }
    return 0u;
}

// `plane` (high side).
fn face_high(f: u32) -> bool {
    return f == 0u || f == 3u || f == 4u;
}

// `normal`.
fn face_normal(f: u32) -> vec3<f32> {
    var n = vec3<f32>(0.0);
    n[face_axis(f)] = select(-1.0, 1.0, face_high(f));
    return n;
}

// `face_position`.
fn face_position(f: u32, mn: vec3<f32>, mx: vec3<f32>, point: vec3<f32>) -> vec2<f32> {
    var fr = vec3<f32>(0.5);
    for (var k = 0u; k < 3u; k++) {
        let size = mx[k] - mn[k];
        if size > 0.0 {
            fr[k] = clamp((point[k] - mn[k]) / size, 0.0, 1.0);
        }
    }
    if f == 3u { return vec2<f32>(fr.x, 1.0 - fr.y); }
    if f == 2u { return vec2<f32>(1.0 - fr.x, 1.0 - fr.y); }
    if f == 4u { return vec2<f32>(1.0 - fr.z, 1.0 - fr.y); }
    if f == 5u { return vec2<f32>(fr.z, 1.0 - fr.y); }
    if f == 0u { return vec2<f32>(fr.x, fr.z); }
    return vec2<f32>(1.0 - fr.x, fr.z);
}

// The words of face `f` of the part at word `part` (a box or liquid part).
fn face_base(part: u32, f: u32) -> u32 {
    let mask = words[part + 8u];
    return o_faces + (words[part + 7u] + countOneBits(mask & ((1u << f) - 1u))) * FACE_WORDS;
}

fn has_face(part: u32, f: u32) -> bool {
    return ((words[part + 8u] >> f) & 1u) != 0u;
}

// ---- Liquids

// `liquid_edge_height`.
fn liquid_edge_height(h: vec4<f32>, face: u32, along: f32) -> f32 {
    let f = clamp(along / 16.0, 0.0, 1.0);
    if face == 2u { return h.x + (h.y - h.x) * f; }
    if face == 4u { return h.y + (h.z - h.y) * f; }
    if face == 3u { return h.w + (h.z - h.w) * f; }
    if face == 5u { return h.x + (h.w - h.x) * f; }
    return max(max(max(0.0, h.x), h.y), max(h.z, h.w));
}

// `liquid_top_height`.
fn liquid_top_height(h: vec4<f32>, x: f32, z: f32) -> f32 {
    if x >= z {
        return h.x + (h.y - h.x) * x / 16.0 + (h.z - h.y) * z / 16.0;
    }
    return h.x + (h.w - h.x) * z / 16.0 + (h.z - h.w) * x / 16.0;
}

// `flow_position` (the image turn is 0 degrees).
fn flow_position(flow: vec2<f32>, x: f32, z: f32) -> vec2<f32> {
    let px = x - 8.0;
    let pz = z - 8.0;
    let v = 0.5 + (px * flow.x + pz * flow.y) / 32.0;
    let u = 0.5 + (-px * flow.y + pz * flow.x) / 32.0;
    return vec2<f32>(u - floor(u), v - floor(v));
}

// ---- Candidates: `Candidate` and `nearest` in walk.rs

struct Candidate {
    found: bool,
    // Distance from the segment start, in 1/16 block.
    t: f32,
    index: u32,
    // Word of the face and of the part.
    face: u32,
    part: u32,
    // The face of a box or liquid side that was hit; -1 for others.
    box_face: i32,
    position: vec2<f32>,
}

var<private> g_after_t: f32;
var<private> g_after_i: u32;
var<private> g_length: f32;

// The `consider` closure of `nearest`.
fn consider(best: ptr<function, Candidate>, t: f32, index: u32, face: u32, part: u32, box_face: i32, position: vec2<f32>) {
    let later = t > g_after_t || (t == g_after_t && index > g_after_i);
    let sooner = !(*best).found || t < (*best).t || (t == (*best).t && index < (*best).index);
    if later && sooner && t >= -SEGMENT_SLACK && t <= g_length + SEGMENT_SLACK {
        *best = Candidate(true, t, index, face, part, box_face, position);
    }
}

struct QuadHit {
    ok: bool,
    t: f32,
    s: f32,
    v: f32,
}

// `quad_hit` (the position is then `quad_position`: (s, clamp(v, 0, 1))).
fn quad_hit(part: u32, o: vec3<f32>, d: vec3<f32>) -> QuadHit {
    let c0 = pv(part, 9u);
    let c1 = pv(part, 12u);
    let c3 = pv(part, 18u);
    let right = c1 - c0;
    let down = c3 - c0;
    let n = cross(right, down);
    let den = dot(n, d);
    if abs(den) < 1e-6 * sqrt(dot(n, n)) {
        return QuadHit(false, 0.0, 0.0, 0.0);
    }
    let t = dot(n, c0 - o) / den;
    let point = o + d * t;
    let w = point - c0;
    let a = dot(right, right);
    let b = dot(right, down);
    let c = dot(down, down);
    let e = dot(w, right);
    let f = dot(w, down);
    let det = a * c - b * b;
    if abs(det) < 1e-9 {
        return QuadHit(false, 0.0, 0.0, 0.0);
    }
    let s = (e * c - b * f) / det;
    let v = (a * f - b * e) / det;
    let ok = s >= -1e-4 && s <= 1.0 + 1e-4 && v >= -1e-4 && v <= 1.0 + 1e-4;
    return QuadHit(ok, t, s, v);
}

fn within(v: f32) -> bool {
    return v >= -LIQUID_SLACK && v <= 16.0 + LIQUID_SLACK;
}

// `nearest`: the nearest surface of the model with parts `first` to `first + count`, strictly
// after (`after_t`, `after_i`) and within the segment of `length`.
fn nearest(first: u32, count: u32, o: vec3<f32>, d: vec3<f32>, length: f32, after_t: f32, after_i: u32, skip_part: u32) -> Candidate {
    var best = Candidate(false, 0.0, 0u, 0u, 0u, -1, vec2<f32>(0.0));
    g_after_t = after_t;
    g_after_i = after_i;
    g_length = length;
    for (var pi = 0u; pi < count; pi++) {
        if pi == skip_part { continue; }
        let part = o_parts + (first + pi) * PART_WORDS;
        let base = pi * 6u;
        let shape = words[part];
        if shape == 0u {
            // CShape::Box
            let mn = pv(part, 9u);
            let mx = pv(part, 12u);
            for (var f = 0u; f < 6u; f++) {
                if !has_face(part, f) { continue; }
                // A face seen from behind is not drawn.
                if dot(face_normal(f), d) >= 0.0 { continue; }
                let axis = face_axis(f);
                let at = select(mn[axis], mx[axis], face_high(f));
                let t = (at - o[axis]) / d[axis];
                let point = o + d * t;
                var inside = true;
                for (var k = 0u; k < 3u; k++) {
                    inside = inside && (k == axis || (point[k] >= mn[k] - EDGE_SLACK && point[k] <= mx[k] + EDGE_SLACK));
                }
                if inside {
                    consider(&best, t, base + f, face_base(part, f), part, i32(f), face_position(f, mn, mx, point));
                }
            }
        } else if shape == 1u {
            // CShape::Quad
            let h = quad_hit(part, o, d);
            if h.ok {
                consider(&best, h.t, base, o_faces + words[part + 7u] * FACE_WORDS, part, -1, vec2<f32>(h.s, clamp(h.v, 0.0, 1.0)));
            }
        } else {
            // CShape::Liquid, `liquid_hits`
            let heights = vec4<f32>(pf(part, 9u), pf(part, 10u), pf(part, 11u), pf(part, 12u));
            let has_flow = words[part + 13u] != 0u;
            let flow = vec2<f32>(pf(part, 14u), pf(part, 15u));
            let lo = vec3<f32>(0.0);
            let hi = vec3<f32>(16.0);
            // The bottom and the four sides.
            for (var f = 1u; f < 6u; f++) {
                if dot(face_normal(f), d) >= 0.0 { continue; }
                let axis = face_axis(f);
                let t = (select(0.0, 16.0, face_high(f)) - o[axis]) / d[axis];
                let p = o + d * t;
                var inside = false;
                if f == 1u {
                    inside = within(p.x) && within(p.z);
                } else {
                    let along = select(p.z, p.x, axis == 2u);
                    inside = within(along) && p.y >= -LIQUID_SLACK && p.y <= liquid_edge_height(heights, f, along) + LIQUID_SLACK;
                }
                if inside && has_face(part, f) {
                    consider(&best, t, base + f, face_base(part, f), part, i32(f), face_position(f, lo, hi, p));
                }
            }
            // The two top triangles.
            let nw = heights.x;
            let ne = heights.y;
            let se = heights.z;
            let sw = heights.w;
            for (var tri = 0u; tri < 2u; tri++) {
                let first_tri = tri == 0u;
                let a = select((se - sw) / 16.0, (ne - nw) / 16.0, first_tri);
                let b = select((sw - nw) / 16.0, (se - ne) / 16.0, first_tri);
                let n = vec3<f32>(-a, 1.0, -b);
                let den = dot(n, d);
                if den >= 0.0 { continue; }
                let t = (nw + a * o.x + b * o.z - o.y) / den;
                let p = o + d * t;
                let in_tri = select(p.z >= p.x - LIQUID_SLACK, p.x >= p.z - LIQUID_SLACK, first_tri);
                if in_tri && within(p.x) && within(p.z) && has_face(part, 0u) {
                    var pos = face_position(0u, lo, hi, p);
                    if has_flow {
                        pos = flow_position(flow, p.x, p.z);
                    }
                    consider(&best, t, base, face_base(part, 0u), part, -1, pos);
                }
            }
        }
    }
    return best;
}

// ---- Colour: `Tracer::colour` and `colour_of`

struct Surface {
    ok: bool,
    rgb: u32,
    coverage: f32,
}

// `unrotate`.
fn unrotate(a: f32, b: f32, rotation: u32) -> vec2<f32> {
    let r = rotation % 360u;
    if r == 90u { return vec2<f32>(b, 1.0 - a); }
    if r == 180u { return vec2<f32>(1.0 - a, 1.0 - b); }
    if r == 270u { return vec2<f32>(1.0 - b, a); }
    return vec2<f32>(a, b);
}

// `texel_index`.
fn texel_index(uv: vec4<f32>, u: f32, v: f32, width: u32, height: u32) -> vec2<u32> {
    let side_h = max(min(height, width), 1u);
    let iu = uv.x + u * (uv.z - uv.x);
    let iv = uv.y + v * (uv.w - uv.y);
    let fx = clamp(floor(iu / 16.0 * f32(width)), 0.0, 1e9);
    let fy = clamp(floor(iv / 16.0 * f32(side_h)), 0.0, 1e9);
    return vec2<u32>(min(u32(fx), width - 1u), min(u32(fy), side_h - 1u));
}

// `Tracer::colour` and `colour_of`, `texel_alpha` and `texel_colour`; `cell` is relative to the box.
fn colour(face: u32, part: u32, position: vec2<f32>, cell: vec3<i32>) -> Surface {
    if words[face] == NO_TEXTURE {
        return Surface(true, MAGENTA, 1.0);
    }
    let opacity = words[part + 1u];
    var coverage_k = pf(part, 4u);
    let tw = words[face + 2u];
    let th = words[face + 3u];
    let uv = vec4<f32>(pf(face, 4u), pf(face, 5u), pf(face, 6u), pf(face, 7u));
    let overlay = words[face + 9u] != 0u;
    var tint_word = words[face + 10u];
    // With a column grid the tint and the water coverage come from the cell's column
    // (`ColumnTints::at` and `ColumnTint::colour`); outside the grid the compiled colour stays.
    if words[o_cols] != 0u {
        let dx = g_min.x + cell.x - bitcast<i32>(words[o_cols + 1u]);
        let dz = g_min.z + cell.z - bitcast<i32>(words[o_cols + 2u]);
        let cw = i32(words[o_cols + 3u]);
        let cd = i32(words[o_cols + 4u]);
        if dx >= 0 && dz >= 0 && dx < cw && dz < cd {
            let col = o_cols + 5u + u32(dz * cw + dx) * 5u;
            // The tint kinds that vary: 1 grass, 2 foliage, 5 dry foliage, 6 water.
            let kind = words[face + 11u];
            if kind == 1u { tint_word = words[col]; }
            else if kind == 2u { tint_word = words[col + 1u]; }
            else if kind == 5u { tint_word = words[col + 2u]; }
            else if kind == 6u { tint_word = words[col + 3u]; }
            if words[part + 2u] == 1u {
                coverage_k = clamp(pf(col, 4u), 0.0, 1.0);
            }
        }
    }
    let r = unrotate(position.x, position.y, words[face + 8u]);
    let xy = texel_index(uv, r.x, r.y, tw, th);
    let texel = vec4<u32>(round(textureLoad(atlas, vec2<i32>(i32(words[face] + xy.x), i32(words[face + 1u] + xy.y)), 0) * 255.0));
    var alpha = 255u;
    if !overlay {
        if opacity == 1u {
            alpha = select(255u, 0u, texel.a < 128u);
        } else if opacity == 2u {
            alpha = texel.a;
        }
    }
    var coverage = 1.0;
    if opacity == 2u {
        // Alpha 255 is exactly 1: GPU division is not exact, and the walk tests coverage >= 1.
        coverage = select(f32(alpha) / 255.0, 1.0, alpha == 255u) * coverage_k;
    } else if alpha < ALPHA_CUT {
        coverage = 0.0;
    }
    if coverage <= 0.0 {
        return Surface(false, 0u, 0.0);
    }
    var rgb = texel.rgb;
    if !(overlay && texel.a == 0u) {
        let tint = vec3<u32>(tint_word & 255u, (tint_word >> 8u) & 255u, (tint_word >> 16u) & 255u);
        rgb = (texel.rgb * tint + vec3<u32>(127u)) / vec3<u32>(255u);
    }
    return Surface(true, rgb.x | (rgb.y << 8u) | (rgb.z << 16u), coverage);
}

// ---- Same-medium rule: `Tracer::same_across`

fn same_across(id: u32, part: u32, face: u32, pmin: vec3<f32>, pmax: vec3<f32>, cell: vec3<i32>, point: vec3<f32>) -> bool {
    let axis = face_axis(face);
    let high = face_high(face);
    let border = select(0.0, 16.0, high);
    if select(pmin[axis], pmax[axis], high) != border {
        return false;
    }
    var next = cell;
    next[axis] = next[axis] + select(-1, 1, high);
    // Cells outside the render box are never neighbours.
    if any(next < vec3<i32>(0)) || any(next >= g_size) {
        return false;
    }
    let nid = scene_cell(next);
    if nid == 0u {
        return false;
    }
    let medium = words[part + 2u];
    if medium == 0u {
        return nid == id;
    }
    if nid - 1u >= n_models {
        return false;
    }
    let first = words[o_models + 2u * (nid - 1u)];
    let count = words[o_models + 2u * (nid - 1u) + 1u];
    for (var i = 0u; i < count; i++) {
        let p = o_parts + (first + i) * PART_WORDS;
        if words[p + 2u] != medium { continue; }
        let shape = words[p];
        if shape == 0u {
            // The box touches the shared border and covers the point on it.
            let nmin = pv(p, 9u);
            let nmax = pv(p, 12u);
            var touches = nmax[axis] == 16.0;
            if high { touches = nmin[axis] == 0.0; }
            var covers = touches;
            for (var k = 0u; k < 3u; k++) {
                covers = covers && (k == axis || (point[k] >= nmin[k] - EDGE_SLACK && point[k] <= nmax[k] + EDGE_SLACK));
            }
            if covers { return true; }
        } else if shape == 2u {
            let heights = vec4<f32>(pf(p, 9u), pf(p, 10u), pf(p, 11u), pf(p, 12u));
            if face >= 2u {
                // The neighbour's edge facing us: the surface must reach the point.
                var edge = 4u;
                if face == 2u { edge = 3u; }
                else if face == 3u { edge = 2u; }
                else if face == 4u { edge = 5u; }
                let along = select(point.z, point.x, axis == 2u);
                if point.y <= liquid_edge_height(heights, edge, along) + EDGE_SLACK { return true; }
            } else {
                // Above, the column starts at the floor of its cell; below, its top must reach
                // this cell's floor at the point.
                if high || liquid_top_height(heights, point.x, point.z) >= 16.0 - EDGE_SLACK { return true; }
            }
        }
    }
    return false;
}

// ---- The walk: `Dda`, `walk_brick`, `hit_cell`, `trace_counting`

struct Hit {
    found: bool,
    rgb: u32,
    coverage: f32,
    // The distance from the ray origin, in blocks (`Hit::t`).
    t: f32,
    // The cell and the part within its model (`Hit::spot`).
    cell: vec3<i32>,
    part: u32,
}

fn no_hit() -> Hit {
    return Hit(false, 0u, 0.0, 0.0, vec3<i32>(0), 0u);
}

// `Tracer::hit_cell`: the ray's segment from `t_in` to `t_out` inside `cell` against the model
// `m` (index into the model table).
fn hit_cell(m: u32, id: u32, cell: vec3<i32>, o: vec3<f32>, d: vec3<f32>, t_in: f32, t_out: f32) -> Hit {
    let first = words[o_models + 2u * m];
    let count = words[o_models + 2u * m + 1u];
    // The segment in cell coordinates; its start is the local origin.
    let local_o = (o + d * t_in - vec3<f32>(cell)) * 16.0;
    let length = (t_out - t_in) * 16.0;
    var after_t = -FAR;
    var after_i = 0u;
    var skip_part = NO_PART;
    if g_skip_on && all(g_skip_cell == cell) {
        skip_part = g_skip_part;
    }
    // Take the nearest surface after the last skipped one, until one is solid.
    for (var guard = 0u; guard < MAX_SURFACES; guard++) {
        let cand = nearest(first, count, local_o, d, length, after_t, after_i, skip_part);
        if !cand.found { break; }
        let part = cand.part;
        if cand.box_face >= 0 && words[part + 1u] == 2u {
            let shape = words[part];
            let have = shape == 0u || shape == 2u;
            var pmin = vec3<f32>(0.0);
            var pmax = vec3<f32>(16.0);
            if shape == 0u {
                pmin = pv(part, 9u);
                pmax = pv(part, 12u);
            }
            if have {
                let point = local_o + d * cand.t;
                if same_across(id, part, u32(cand.box_face), pmin, pmax, cell, point) {
                    skipped += 1u;
                    after_t = cand.t;
                    after_i = cand.index;
                    continue;
                }
            }
        }
        let s = colour(cand.face, part, cand.position, cell);
        if s.ok {
            return Hit(true, s.rgb, s.coverage, t_in + cand.t / 16.0, cell, cand.index / 6u);
        }
        after_t = cand.t;
        after_i = cand.index;
    }
    return no_hit();
}

struct Dda {
    cell: vec3<i32>,
    step: vec3<i32>,
    // The ray distance at which each axis leaves its cell.
    t_max: vec3<f32>,
    t_delta: vec3<f32>,
    lo: vec3<i32>,
    hi: vec3<i32>,
}

// `Dda::new`.
fn dda_new(o: vec3<f32>, d: vec3<f32>, t0: f32, size: f32, lo: vec3<i32>, hi: vec3<i32>) -> Dda {
    var dda = Dda(vec3<i32>(0), vec3<i32>(0), vec3<f32>(FAR), vec3<f32>(FAR), lo, hi);
    for (var a = 0u; a < 3u; a++) {
        let p = o[a] + d[a] * t0;
        let c = clamp(i32(clamp(floor(p / size), -1e9, 1e9)), lo[a], hi[a] - 1);
        dda.cell[a] = c;
        if d[a] > 0.0 {
            dda.step[a] = 1;
            dda.t_max[a] = (f32(c + 1) * size - o[a]) / d[a];
            dda.t_delta[a] = size / d[a];
        } else if d[a] < 0.0 {
            dda.step[a] = -1;
            dda.t_max[a] = (f32(c) * size - o[a]) / d[a];
            dda.t_delta[a] = -size / d[a];
        }
    }
    return dda;
}

// `Dda::t_exit`.
fn dda_t_exit(dda: ptr<function, Dda>) -> f32 {
    let t = (*dda).t_max;
    return min(min(t.x, t.y), t.z);
}

// `Dda::advance`.
fn dda_advance(dda: ptr<function, Dda>) -> bool {
    let t = (*dda).t_max;
    var axis = 2u;
    if t.x <= t.y && t.x <= t.z {
        axis = 0u;
    } else if t.y <= t.z {
        axis = 1u;
    }
    (*dda).cell[axis] = (*dda).cell[axis] + (*dda).step[axis];
    (*dda).t_max[axis] = (*dda).t_max[axis] + (*dda).t_delta[axis];
    let c = (*dda).cell;
    return all(c >= (*dda).lo) && all(c < (*dda).hi);
}

// `Tracer::walk_brick`: cell by cell through the brick `at` (top grid entry `entry`).
fn walk_brick(entry: u32, at: vec3<i32>, o: vec3<f32>, d: vec3<f32>, t_in: f32, t_out: f32) -> Hit {
    let lo = at * 8;
    var cells = dda_new(o, d, t_in, 1.0, lo, lo + vec3<i32>(8));
    var c_in = t_in;
    for (var iter = 0u; iter < MAX_CELL_STEPS; iter++) {
        let c = cells.cell;
        let id = brick_cell(entry, c - lo);
        let c_out = max(min(dda_t_exit(&cells), t_out), c_in);
        if id != 0u && id - 1u < n_models {
            let h = hit_cell(id - 1u, id, c, o, d, c_in, c_out);
            if h.found { return h; }
        }
        if c_out >= t_out || !dda_advance(&cells) {
            break;
        }
        c_in = c_out;
    }
    return no_hit();
}

// `clip`: the part of the ray inside the box; ok is false when it misses.
struct Clip {
    ok: bool,
    t0: f32,
    t1: f32,
}

fn clip(o: vec3<f32>, d: vec3<f32>, size: vec3<f32>) -> Clip {
    var t0 = 0.0;
    var t1 = FAR;
    for (var a = 0u; a < 3u; a++) {
        if d[a] == 0.0 {
            if o[a] < 0.0 || o[a] > size[a] {
                return Clip(false, 0.0, 0.0);
            }
            continue;
        }
        var tn = (0.0 - o[a]) / d[a];
        var tf = (size[a] - o[a]) / d[a];
        if tn > tf {
            let s = tn;
            tn = tf;
            tf = s;
        }
        t0 = max(t0, tn);
        t1 = min(t1, tf);
        if t0 > t1 {
            return Clip(false, 0.0, 0.0);
        }
    }
    return Clip(true, t0, t1);
}

// `Tracer::trace_counting`: the first surface met by the ray (`d` is a unit vector).
fn trace_counting(o: vec3<f32>, d: vec3<f32>) -> Hit {
    let cl = clip(o, d, vec3<f32>(g_size));
    if !cl.ok {
        return no_hit();
    }
    var bricks = dda_new(o, d, cl.t0, 8.0, vec3<i32>(0), g_grid);
    var t_in = cl.t0;
    for (var iter = 0u; iter < MAX_BRICK_STEPS; iter++) {
        let c = bricks.cell;
        let t_out = max(min(dda_t_exit(&bricks), cl.t1), t_in);
        let entry = words[o_top + u32((c.y * g_grid.z + c.z) * g_grid.x + c.x)];
        if entry != 0u {
            let h = walk_brick(entry, c, o, d, t_in, t_out);
            if h.found { return h; }
        }
        if t_out >= cl.t1 || !dda_advance(&bricks) {
            break;
        }
        t_in = t_out;
    }
    return no_hit();
}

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
    if cam.ortho == 0u {
        d = normalize(cam.forward.xyz + cam.right.xyz * x + cam.up.xyz * y);
    } else {
        o = o + cam.right.xyz * x + cam.up.xyz * y;
    }
    let c = shoot(o, d);
    pixels[gid.y * cam.size.x + gid.x] = c.rgb | select(0u, 1u << 24u, c.see);
}
