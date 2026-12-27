// The walk: a port of the CPU tracer in `crates/trace/src/walk.rs` (and the shape and texel rules of
// `crates/blocks/src/surface.rs`); every function names its CPU original. Shared by the albedo and path
// shaders, which place this file and one scene file before their own. All maths is f32; coordinates
// are relative to the scene's corner. Bindings 0 and 7 onwards belong to the shader that follows.
//
// What depends on the kind of scene is asked through functions of the scene file (`box_scene.wgsl`
// for one box, with the words layout at the top of `crates/trace/src/pack.rs`, or
// `region_scene.wgsl` for regions, with the layout at the top of `crates/gpu/src/regions.rs`):
// `init_tables`, `scene_lo`, `grid_lo`, `brick_entry`, `brick_hi`, `hidden_cell`, `column_tint_word` and, for the path shader,
// `init_aim`, `region_of`, `candidate_range` and `list_emitter`.

@group(0) @binding(1) var<storage, read> words: array<u32>;
@group(0) @binding(2) var<storage, read> pool0: array<u32>;
@group(0) @binding(3) var<storage, read> pool1: array<u32>;
@group(0) @binding(4) var<storage, read> pool2: array<u32>;
@group(0) @binding(5) var<storage, read> pool3: array<u32>;
@group(0) @binding(6) var atlas: texture_2d<f32>;

// False in a path pipeline of a scene without stained surfaces, which leaves their code out: it
// costs time even where none is met.
override STAINS: bool = true;

// A page of the pool holds `1 << PAGE_SHIFT` bricks (`Packed::page_shift`).
override PAGE_SHIFT: u32 = 17u;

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
// In a model's part count word: group records follow its parts (`GROUPED` in pack.rs).
const GROUPED: u32 = 0x80000000u;

// Where the shared tables are, and the scene's upper bounds in cells and bricks; set by
// `init_tables`.
var<private> o_models: u32;
var<private> n_models: u32;
var<private> o_parts: u32;
var<private> o_faces: u32;
var<private> g_size: vec3<i32>;
var<private> g_grid: vec3<i32>;
// The part the ray ignores (`Ray::skip`), when `g_skip_on`.
var<private> g_skip_on: bool = false;
var<private> g_skip_cell: vec3<i32>;
var<private> g_skip_part: u32;
// The lowest cell of a region not yet loaded that the rays since it was last reset went through;
// `NONE_MISSING` when none. Only drafts have such regions (`region_scene.wgsl`).
const NONE_MISSING: i32 = 0x7fffffff;
var<private> g_missing_y: i32 = 0x7fffffff;
// How many faces the same-medium rule has skipped (Ray::skipped).
var<private> skipped: u32 = 0u;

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
    let w = pool_word(brick >> PAGE_SHIFT, (brick & ((1u << PAGE_SHIFT) - 1u)) * 256u + (cell >> 1u));
    return (w >> (16u * (cell & 1u))) & 0xffffu;
}

// `Scene::cell` in box coordinates; 0 outside the box.
fn scene_cell(c: vec3<i32>) -> u32 {
    if any(c < scene_lo()) || any(c >= g_size) {
        return 0u;
    }
    let entry = brick_entry(c >> vec3<u32>(3u));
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
    // Ends: `k` counts up to the fixed 3.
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
    // The unit normal of a sloped liquid top; zero for the other surfaces.
    normal: vec3<f32>,
}

var<private> g_after_t: f32;
var<private> g_after_i: u32;
var<private> g_length: f32;

// The `consider` closure of `nearest`.
fn consider(best: ptr<function, Candidate>, t: f32, index: u32, face: u32, part: u32, box_face: i32, position: vec2<f32>, normal: vec3<f32>) {
    let later = t > g_after_t || (t == g_after_t && index > g_after_i);
    let sooner = !(*best).found || t < (*best).t || (t == (*best).t && index < (*best).index);
    if later && sooner && t >= -SEGMENT_SLACK && t <= g_length + SEGMENT_SLACK {
        *best = Candidate(true, t, index, face, part, box_face, position, normal);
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

// `meets_box`, for the box of the group record at word `group`; `inv` is one over the direction.
fn meets_box(group: u32, o: vec3<f32>, inv: vec3<f32>, far: f32) -> bool {
    let a = (pv(group, 9u) - o) * inv;
    let b = (pv(group, 12u) - o) * inv;
    let lo = min(a, b);
    let hi = max(a, b);
    return max(max(lo.x, lo.y), max(lo.z, -SEGMENT_SLACK)) <= min(min(hi.x, hi.y), min(hi.z, far));
}

// `nearest`: the nearest surface of the model whose parts start at `first` and whose part count
// word is `word`, strictly after (`after_t`, `after_i`) and within the segment of `length`.
fn nearest(first: u32, word: u32, o: vec3<f32>, d: vec3<f32>, length: f32, after_t: f32, after_i: u32, skip_part: u32) -> Candidate {
    var best = Candidate(false, 0.0, 0u, 0u, 0u, -1, vec2<f32>(0.0), vec3<f32>(0.0));
    g_after_t = after_t;
    g_after_i = after_i;
    g_length = length;
    let count = word & ~GROUPED;
    // Only for the group boxes; a direction of 0 along an axis is taken as a tiny one.
    var inv = vec3<f32>(0.0);
    // The first part of the next group (never reached without groups) and that group's record.
    var next = count;
    var group = o_parts + (first + count) * PART_WORDS;
    if (word & GROUPED) != 0u {
        inv = select(1.0 / d, vec3<f32>(1e9), abs(d) < vec3<f32>(1e-9));
        next = 0u;
    }
    // A skipped group only raises `pi` (`max`), so the loop still ends.
    // Ends: `pi` counts up to `count`, the model's part count from our tables; `continue` still steps it.
    for (var pi = 0u; pi < count; pi++) {
        if pi == next {
            next += words[group + 1u];
            // Nothing behind the best surface so far can take its place.
            var far = length + SEGMENT_SLACK;
            if best.found {
                far = best.t;
            }
            let hit = meets_box(group, o, inv, far);
            group += PART_WORDS;
            if !hit {
                pi = max(next, pi + 1u) - 1u;
                continue;
            }
        }
        if pi == skip_part { continue; }
        let part = o_parts + (first + pi) * PART_WORDS;
        let base = pi * 6u;
        let shape = words[part];
        if shape == 0u {
            // CShape::Box
            let mn = pv(part, 9u);
            let mx = pv(part, 12u);
            // Ends: `f` counts up to the fixed 6; `continue` still steps it.
            for (var f = 0u; f < 6u; f++) {
                if !has_face(part, f) { continue; }
                // A face seen from behind is not drawn.
                if dot(face_normal(f), d) >= 0.0 { continue; }
                let axis = face_axis(f);
                let at = select(mn[axis], mx[axis], face_high(f));
                let t = (at - o[axis]) / d[axis];
                let point = o + d * t;
                var inside = true;
                // Ends: `k` counts up to the fixed 3.
                for (var k = 0u; k < 3u; k++) {
                    inside = inside && (k == axis || (point[k] >= mn[k] - EDGE_SLACK && point[k] <= mx[k] + EDGE_SLACK));
                }
                if inside {
                    consider(&best, t, base + f, face_base(part, f), part, i32(f), face_position(f, mn, mx, point), vec3<f32>(0.0));
                }
            }
        } else if shape == 1u {
            // CShape::Quad
            let h = quad_hit(part, o, d);
            if h.ok {
                consider(&best, h.t, base, o_faces + words[part + 7u] * FACE_WORDS, part, -1, vec2<f32>(h.s, clamp(h.v, 0.0, 1.0)), vec3<f32>(0.0));
            }
        } else {
            // CShape::Liquid, `liquid_hits`
            let heights = vec4<f32>(pf(part, 9u), pf(part, 10u), pf(part, 11u), pf(part, 12u));
            let has_flow = words[part + 13u] != 0u;
            let flow = vec2<f32>(pf(part, 14u), pf(part, 15u));
            let lo = vec3<f32>(0.0);
            let hi = vec3<f32>(16.0);
            // The bottom and the four sides.
            // Ends: `f` counts up to the fixed 6; `continue` still steps it.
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
                    consider(&best, t, base + f, face_base(part, f), part, i32(f), face_position(f, lo, hi, p), vec3<f32>(0.0));
                }
            }
            // The two top triangles.
            let nw = heights.x;
            let ne = heights.y;
            let se = heights.z;
            let sw = heights.w;
            // Ends: `tri` counts up to the fixed 2; `continue` still steps it.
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
                    consider(&best, t, base, face_base(part, 0u), part, -1, pos, n / sqrt(dot(n, n)));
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
    // Only when `g_want_linear`: the colour in linear light (`Surface::albedo`), the luminance of the
    // texel without the tint, and whether this is a fallback face.
    albedo: vec3<f32>,
    lum: f32,
    fallback: bool,
}

// Set by the path shader, which needs the linear colour; the albedo shader leaves it off.
var<private> g_want_linear: bool = false;

// `to_linear` in colour.rs: an sRGB byte to linear light.
fn to_linear(v: vec3<u32>) -> vec3<f32> {
    let c = vec3<f32>(v) / 255.0;
    let lo = c / 12.92;
    let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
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
        return Surface(true, MAGENTA, 1.0, vec3<f32>(1.0, 0.0, 1.0), 0.0, true);
    }
    let opacity = words[part + 1u];
    var coverage_k = pf(part, 4u);
    let tw = words[face + 2u];
    let th = words[face + 3u];
    let uv = vec4<f32>(pf(face, 4u), pf(face, 5u), pf(face, 6u), pf(face, 7u));
    let overlay = words[face + 9u] != 0u;
    var tint_word = words[face + 10u];
    // With column tints the tint and the water coverage come from the cell's column
    // (`ColumnTints::at` and `ColumnTint::colour`); elsewhere the compiled colour stays.
    let col = column_tint_word(cell);
    if col != 0u {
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
        return Surface(false, 0u, 0.0, vec3<f32>(0.0), 0.0, false);
    }
    var rgb = texel.rgb;
    if !(overlay && texel.a == 0u) {
        let tint = vec3<u32>(tint_word & 255u, (tint_word >> 8u) & 255u, (tint_word >> 16u) & 255u);
        rgb = (texel.rgb * tint + vec3<u32>(127u)) / vec3<u32>(255u);
    }
    var albedo = vec3<f32>(0.0);
    var lum = 0.0;
    // A surface that blends and holds no liquid takes its colour from the light that gets through
    // (`stain` in path.wgsl), so shadow rays need it too.
    if g_want_linear || (STAINS && opacity == 2u && words[part + 2u] == 0u) {
        let plain = to_linear(texel.rgb);
        albedo = plain;
        if !(overlay && texel.a == 0u) {
            albedo = plain * to_linear(vec3<u32>(tint_word & 255u, (tint_word >> 8u) & 255u, (tint_word >> 16u) & 255u));
        }
        lum = 0.2126 * plain.x + 0.7152 * plain.y + 0.0722 * plain.z;
    }
    return Surface(true, rgb.x | (rgb.y << 8u) | (rgb.z << 16u), coverage, albedo, lum, false);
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
    if any(next < scene_lo()) || any(next >= g_size) {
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
    // Ends: `i` counts up to `count`, the model's part count from our tables; `continue` still steps it.
    for (var i = 0u; i < (count & ~GROUPED); i++) {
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
            // Ends: `k` counts up to the fixed 3.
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

// ---- Water: water.rs and `Tracer::water_length`

const WATER_LOSS: vec3<f32> = vec3<f32>(0.187, 0.099, 0.063);
const WATER_DEEP: vec3<f32> = vec3<f32>(0.0044, 0.0578, 0.133);
const MAX_WATER_CELLS: u32 = 96u;

// `Tracer::holds_water`, for the scene id of a cell.
fn holds_water(id: u32) -> bool {
    if id == 0u || id - 1u >= n_models {
        return false;
    }
    let first = words[o_models + 2u * (id - 1u)];
    let count = words[o_models + 2u * (id - 1u) + 1u];
    // Ends: `i` counts up to `count`, the model's part count from our tables.
    for (var i = 0u; i < (count & ~GROUPED); i++) {
        if words[o_parts + (first + i) * PART_WORDS + 2u] == 1u {
            return true;
        }
    }
    return false;
}

// `Tracer::water_length`: the length of the way through water from `point` on its surface with
// normal `n` along `d`, at most `most`.
fn water_length(point: vec3<f32>, n: vec3<f32>, d: vec3<f32>, most: f32) -> f32 {
    var cell = vec3<i32>(floor(point - n * 1e-3));
    var length = 0.0;
    // Open water is one id over and over, which is looked up once.
    var last = 0u;
    var wet = false;
    // Ends: `i` counts up to the fixed cap `MAX_WATER_CELLS`.
    for (var i = 0u; i < MAX_WATER_CELLS; i++) {
        let id = scene_cell(cell);
        if id != last {
            last = id;
            wet = holds_water(id);
        }
        if !wet {
            break;
        }
        var exit = FAR;
        var axis = 0u;
        // Ends: `a` counts up to the fixed 3.
        for (var a = 0u; a < 3u; a++) {
            if d[a] != 0.0 {
                let border = f32(cell[a] + select(0, 1, d[a] > 0.0));
                let at = (border - point[a]) / d[a];
                if at < exit {
                    exit = at;
                    axis = a;
                }
            }
        }
        if exit >= most {
            return most;
        }
        length = max(length, exit);
        cell[axis] += select(-1, 1, d[axis] > 0.0);
    }
    return length;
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
    // The word of the part in the parts table, and the unit normal on the side the ray came from
    // (`Hit::normal`).
    pword: u32,
    normal: vec3<f32>,
    // With `g_want_linear`: `Hit::albedo`, the luminance of the plain texel and `Hit::fallback`.
    albedo: vec3<f32>,
    lum: f32,
    fallback: bool,
}

fn no_hit() -> Hit {
    return Hit(false, 0u, 0.0, 0.0, vec3<i32>(0), 0u, 0u, vec3<f32>(0.0), vec3<f32>(0.0), 0.0, false);
}

// The normal of the surface `cand` of the part at word `part`, facing the ray direction `d`
// (the normal rules in `hit_cell` of walk.rs).
fn hit_normal(cand: Candidate, d: vec3<f32>) -> vec3<f32> {
    let shape = words[cand.part];
    var n = vec3<f32>(0.0, 1.0, 0.0);
    if shape == 2u && cand.box_face < 0 {
        n = cand.normal;
    } else if cand.box_face >= 0 {
        n = face_normal(u32(cand.box_face));
    } else if shape == 1u {
        let c0 = pv(cand.part, 9u);
        let q = cross(pv(cand.part, 12u) - c0, pv(cand.part, 18u) - c0);
        n = q / max(sqrt(dot(q, q)), 1e-12);
    }
    if dot(n, d) > 0.0 {
        n = -n;
    }
    return n;
}

// `Tracer::hit_cell`: the ray's segment from `t_in` to `t_out` inside `cell` against the model
// `m` (index into the model table). `axis` is the axis of the cell border the ray enters by at
// `t_in`, or -1 when the ray starts here.
fn hit_cell(m: u32, id: u32, cell: vec3<i32>, o: vec3<f32>, d: vec3<f32>, t_in: f32, t_out: f32, axis: i32) -> Hit {
    let first = words[o_models + 2u * m];
    let count = words[o_models + 2u * m + 1u];
    // The segment in cell coordinates; its start is the local origin.
    var local_o = (o + d * t_in - vec3<f32>(cell)) * 16.0;
    // On the axis the ray enters by, the start lies on the border: say so exactly. Computed, it is
    // off by the rounding of `o + d * t_in`, which far from the origin can be more than
    // `SEGMENT_SLACK`, and then the face of a block on that border counts as behind the ray.
    if axis >= 0 {
        local_o[axis] = select(16.0, 0.0, d[axis] > 0.0);
    }
    let length = (t_out - t_in) * 16.0;
    var after_t = -FAR;
    var after_i = 0u;
    var skip_part = NO_PART;
    if g_skip_on && all(g_skip_cell == cell) {
        skip_part = g_skip_part;
    }
    // Take the nearest surface after the last skipped one, until one is solid.
    // Ends: `guard` counts up to the fixed cap `MAX_SURFACES`; `continue` still steps it.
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
            var n = vec3<f32>(0.0);
            if g_want_linear {
                n = hit_normal(cand, d);
            }
            return Hit(true, s.rgb, s.coverage, t_in + cand.t / 16.0, cell, cand.index / 6u, part, n, s.albedo, s.lum, s.fallback);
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
    // The coordinate of the border each axis leaves by, and the side length of a cell.
    border: vec3<f32>,
    size: f32,
    // The axis of the border the walk entered its cell by; -1 in a cell it started in.
    axis: i32,
    lo: vec3<i32>,
    hi: vec3<i32>,
}

// `Dda::new`; `axis` is that of the border at `t0`, if any.
fn dda_new(o: vec3<f32>, d: vec3<f32>, t0: f32, size: f32, lo: vec3<i32>, hi: vec3<i32>, axis: i32) -> Dda {
    var dda = Dda(vec3<i32>(0), vec3<i32>(0), vec3<f32>(FAR), vec3<f32>(0.0), size, axis, lo, hi);
    // Ends: `a` counts up to the fixed 3.
    for (var a = 0u; a < 3u; a++) {
        let p = o[a] + d[a] * t0;
        let c = clamp(i32(clamp(floor(p / size), -1e9, 1e9)), lo[a], hi[a] - 1);
        dda.cell[a] = c;
        if d[a] > 0.0 {
            dda.step[a] = 1;
            dda.border[a] = f32(c + 1) * size;
            dda.t_max[a] = (dda.border[a] - o[a]) / d[a];
        } else if d[a] < 0.0 {
            dda.step[a] = -1;
            dda.border[a] = f32(c) * size;
            dda.t_max[a] = (dda.border[a] - o[a]) / d[a];
        }
    }
    return dda;
}

// `Dda::t_exit`.
fn dda_t_exit(dda: ptr<function, Dda>) -> f32 {
    let t = (*dda).t_max;
    return min(min(t.x, t.y), t.z);
}

// `Dda::advance`. The CPU adds the same step to `t_max` each time; in f32 that sum drifts over a
// long way, so `t_max` is worked out from the border's coordinate, which is exact.
fn dda_advance(dda: ptr<function, Dda>, o: vec3<f32>, d: vec3<f32>) -> bool {
    let t = (*dda).t_max;
    var axis = 2u;
    if t.x <= t.y && t.x <= t.z {
        axis = 0u;
    } else if t.y <= t.z {
        axis = 1u;
    }
    (*dda).cell[axis] = (*dda).cell[axis] + (*dda).step[axis];
    (*dda).border[axis] = (*dda).border[axis] + f32((*dda).step[axis]) * (*dda).size;
    (*dda).t_max[axis] = ((*dda).border[axis] - o[axis]) / d[axis];
    (*dda).axis = i32(axis);
    let c = (*dda).cell;
    return all(c >= (*dda).lo) && all(c < (*dda).hi);
}

// `Tracer::walk_brick`: cell by cell through the brick `at` (top grid entry `entry`), entered at
// `t_in` through a border of `axis` (-1: the ray starts inside).
fn walk_brick(entry: u32, at: vec3<i32>, o: vec3<f32>, d: vec3<f32>, t_in: f32, t_out: f32, axis: i32) -> Hit {
    let lo = at * 8;
    var cells = dda_new(o, d, t_in, 1.0, lo, brick_hi(lo), axis);
    var c_in = t_in;
    // Ends: `iter` counts up to the fixed cap `MAX_CELL_STEPS`.
    for (var iter = 0u; iter < MAX_CELL_STEPS; iter++) {
        let c = cells.cell;
        let id = brick_cell(entry, c - lo);
        let c_out = max(min(dda_t_exit(&cells), t_out), c_in);
        if id != 0u && id - 1u < n_models {
            let h = hit_cell(id - 1u, id, c, o, d, c_in, c_out, cells.axis);
            if h.found { return h; }
        }
        if c_out >= t_out || !dda_advance(&cells, o, d) {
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
    // The axis of the box side the ray enters by at `t0`; -1 when it starts inside.
    axis: i32,
}

fn clip(o: vec3<f32>, d: vec3<f32>, size: vec3<f32>) -> Clip {
    var t0 = 0.0;
    var t1 = FAR;
    var axis = -1;
    let lo = vec3<f32>(scene_lo());
    // Ends: `a` counts up to the fixed 3; `continue` still steps it.
    for (var a = 0u; a < 3u; a++) {
        if d[a] == 0.0 {
            if o[a] < lo[a] || o[a] > size[a] {
                return Clip(false, 0.0, 0.0, -1);
            }
            continue;
        }
        var tn = (lo[a] - o[a]) / d[a];
        var tf = (size[a] - o[a]) / d[a];
        if tn > tf {
            let s = tn;
            tn = tf;
            tf = s;
        }
        if tn > t0 {
            t0 = tn;
            axis = i32(a);
        }
        t1 = min(t1, tf);
        if t0 > t1 {
            return Clip(false, 0.0, 0.0, -1);
        }
    }
    return Clip(true, t0, t1, axis);
}

// `Tracer::trace_counting`: the first surface met by the ray (`d` is a unit vector).
fn trace_counting(o: vec3<f32>, d: vec3<f32>) -> Hit {
    let cl = clip(o, d, vec3<f32>(g_size));
    if !cl.ok {
        return no_hit();
    }
    var bricks = dda_new(o, d, cl.t0, 8.0, grid_lo(), g_grid, cl.axis);
    var t_in = cl.t0;
    // Ends: `iter` counts up to the fixed cap `MAX_BRICK_STEPS`.
    for (var iter = 0u; iter < MAX_BRICK_STEPS; iter++) {
        let c = bricks.cell;
        let t_out = max(min(dda_t_exit(&bricks), cl.t1), t_in);
        let entry = brick_entry(c);
        if entry != 0u {
            let h = walk_brick(entry, c, o, d, t_in, t_out, bricks.axis);
            if h.found { return h; }
        }
        if t_out >= cl.t1 || !dda_advance(&bricks, o, d) {
            break;
        }
        t_in = t_out;
    }
    return no_hit();
}
