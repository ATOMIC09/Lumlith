// The questions of the walk for one box (`crates/trace/src/pack.rs` says how the words are laid
// out).

// Section offsets and the rest of the scene header, read once per invocation.
var<private> o_top: u32;
// The box minimum in blocks, and the offset of the column tints section.
var<private> g_min: vec3<i32>;
var<private> o_cols: u32;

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

// The lowest cell and brick of the scene.
fn brick_hi(lo: vec3<i32>) -> vec3<i32> {
    return lo + vec3<i32>(8);
}

// A box has no ceiling and no hidden bricks.
fn hidden_cell(cell: vec3<i32>) -> bool {
    return false;
}

fn scene_lo() -> vec3<i32> {
    return vec3<i32>(0);
}

fn grid_lo() -> vec3<i32> {
    return vec3<i32>(0);
}

// The top grid entry of brick `b`, which lies in the grid.
fn brick_entry(b: vec3<i32>) -> u32 {
    return words[o_top + u32((b.y * g_grid.z + b.z) * g_grid.x + b.x)];
}

// The word of the 5 tint words of the column of `cell`; 0 when there are none.
fn column_tint_word(cell: vec3<i32>) -> u32 {
    if words[o_cols] != 0u {
        let dx = g_min.x + cell.x - bitcast<i32>(words[o_cols + 1u]);
        let dz = g_min.z + cell.z - bitcast<i32>(words[o_cols + 2u]);
        let cw = i32(words[o_cols + 3u]);
        let cd = i32(words[o_cols + 4u]);
        if dx >= 0 && dz >= 0 && dx < cw && dz < cd {
            return o_cols + 5u + u32(dz * cw + dx) * 5u;
        }
    }
    return 0u;
}

// ---- The emitters around a point, for the aimed rays of the path shader: aim.rs

// The emitter sections (6 and 7 of the words): their offsets, the emitter count, the region grid and
// the offsets of the per-region offsets and of the candidate list.
var<private> o_emit: u32;
var<private> o_edata: u32;
var<private> a_grid: vec3<i32>;
var<private> o_near: u32;
var<private> o_list: u32;
// The reach lists of the path shader (section 8): the offsets per brick, and where the list after
// them starts, counted from `o_list`; `has_reach` is false when the section is empty.
var<private> o_reach: u32;
var<private> o_reach_list: u32;
var<private> has_reach: bool;

fn init_aim() {
    o_emit = words[14u];
    o_edata = words[16u];
    let n = words[o_emit];
    a_grid = vec3<i32>(i32(words[o_emit + 1u]), i32(words[o_emit + 2u]), i32(words[o_emit + 3u]));
    o_near = o_emit + 5u + 4u * n;
    o_list = o_near + u32(a_grid.x * a_grid.y * a_grid.z) + 1u;
    o_reach = words[18u];
    has_reach = words[19u] != 0u;
    o_reach_list = o_reach + u32(g_grid.x * g_grid.y * g_grid.z) + 1u - o_list;
}

// `Tracer::place_of`: the brick of a point, the path shader's place of it.
fn path_place(point: vec3<f32>) -> vec3<i32> {
    let b = vec3<i32>(floor(clamp(point / 8.0, vec3<f32>(-1e6), vec3<f32>(1e6))));
    return clamp(b, vec3<i32>(0), g_grid - vec3<i32>(1));
}

// `Reach::candidates`: the emitters whose light reaches brick `b` are the entries `x` to `y` of the
// list, as `list_emitter` numbers them.
fn path_range(b: vec3<i32>) -> vec2<u32> {
    if !has_reach {
        return vec2<u32>(0u);
    }
    let r = o_reach + u32((b.y * g_grid.z + b.z) * g_grid.x + b.x);
    return vec2<u32>(o_reach_list + words[r], o_reach_list + words[r + 1u]);
}

// `Tracer::region_of` (and `EmitterIndex::region_of`): the region of a point, given relative to the
// box minimum as all points here are.
fn region_of(point: vec3<f32>) -> vec3<i32> {
    let r = vec3<i32>(floor(clamp(point / 16.0, vec3<f32>(-1e6), vec3<f32>(1e6))));
    return clamp(r, vec3<i32>(0), max(a_grid - vec3<i32>(1), vec3<i32>(0)));
}

// The candidates of `region` are the entries `x` to `y` of the list (`EmitterIndex::candidates`).
fn candidate_range(region: vec3<i32>) -> vec2<u32> {
    let r = o_near + u32((region.y * a_grid.z + region.z) * a_grid.x + region.x);
    return vec2<u32>(words[r], words[r + 1u]);
}

// The word of the emitter of list entry `k`: 4 words, its cell x, y, z and its model.
fn list_emitter(k: u32) -> u32 {
    return o_emit + 5u + 4u * words[o_list + k];
}

// The cell of the emitter at word `e`, counted from the box minimum.
fn emitter_cell(e: u32) -> vec3<i32> {
    return vec3<i32>(i32(words[e]), i32(words[e + 1u]), i32(words[e + 2u]));
}

// The 4 words of the emit data of model `m`, and the 3 words of emit face `i`.
fn emit_record(m: u32) -> u32 {
    return o_edata + 1u + 4u * m;
}

fn emit_face(i: u32) -> u32 {
    return o_edata + 1u + 4u * n_models + 3u * i;
}
