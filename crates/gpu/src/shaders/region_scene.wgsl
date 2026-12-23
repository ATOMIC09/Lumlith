// The questions of the walk for many regions; the words layout is at the top of
// `crates/gpu/src/regions.rs`. Cells are counted from the corner of the region table, and y from
// the lowest block of the dimension.

// The place table, its side in regions and the scene's lowest cell.
var<private> o_table: u32;
var<private> t_side: u32;
var<private> g_lo: vec3<i32>;
// The word of a place whose region exists but is not loaded yet (`RegionScene::show_draft`).
const NOT_LOADED: u32 = 0xffffffffu;
// Under a ceiling, the scene id of the cover of hidden bricks; else 0.
var<private> g_hidden: u32 = 0u;
// The place asked last and its region's block (0 when there is no region there).
var<private> cur_place: u32 = 0xffffffffu;
var<private> cur_block: u32 = 0u;

fn init_tables() {
    o_table = words[0u];
    o_models = words[1u];
    n_models = words[2u];
    o_parts = words[3u];
    o_faces = words[4u];
    g_lo = vec3<i32>(i32(words[5u]), i32(words[6u]), i32(words[7u]));
    // Under a ceiling the scene ends there.
    g_size = vec3<i32>(i32(words[8u]), i32(min(words[9u], words[15u])), i32(words[10u]));
    g_hidden = words[16u];
    g_grid = (g_size + vec3<i32>(7)) >> vec3<u32>(3u);
    t_side = words[11u];
}

// The cell just past the cells of the brick from `lo`: the ceiling may lie inside it.
fn brick_hi(lo: vec3<i32>) -> vec3<i32> {
    return vec3<i32>(lo.x + 8, min(lo.y + 8, g_size.y), lo.z + 8);
}

// True for a cell of a brick that was not read, which a ceiling lays open.
fn hidden_cell(cell: vec3<i32>) -> bool {
    return g_hidden != 0u && scene_cell(cell) == g_hidden;
}

// The lowest cell and brick of the scene.
fn scene_lo() -> vec3<i32> {
    return g_lo;
}

fn grid_lo() -> vec3<i32> {
    return g_lo >> vec3<u32>(3u);
}

// The block of the region at `place`, which lies in the table; asked anew only for another place.
fn region_block(place: vec2<u32>) -> u32 {
    let p = place.y * t_side + place.x;
    if p != cur_place {
        cur_place = p;
        cur_block = words[o_table + p];
    }
    return cur_block;
}

// The top grid entry of brick `b`, which lies in the scene.
fn brick_entry(b: vec3<i32>) -> u32 {
    let block = region_block(vec2<u32>(u32(b.x) >> 6u, u32(b.z) >> 6u));
    if block == NOT_LOADED {
        g_missing_y = min(g_missing_y, b.y * 8);
        return 0u;
    }
    if block == 0u {
        return 0u;
    }
    return words[block + 3u + u32((b.y * 64 + (b.z & 63)) * 64 + (b.x & 63))];
}

// The word of the 5 tint words of the column of `cell`; 0 when there are none.
fn column_tint_word(cell: vec3<i32>) -> u32 {
    let block = region_block(vec2<u32>(u32(cell.x) >> 9u, u32(cell.z) >> 9u));
    if block == 0u || block == NOT_LOADED {
        return 0u;
    }
    let head = words[block];
    let bricks_high = head >> 1u;
    let indices = block + 3u + bricks_high * 4096u;
    let i = u32(((cell.z & 511) << 9u) | (cell.x & 511));
    var index = 0u;
    if (head & 1u) == 0u {
        index = (words[indices + (i >> 1u)] >> (16u * (i & 1u))) & 0xffffu;
    } else {
        index = words[indices + i];
    }
    return block + words[block + 1u] + index * 5u;
}

// ---- The emitters around a point, for the aimed rays of the path shader: per cube of 16 cells the
// emitters of the 3 x 3 x 3 cubes around it, in cell order, as `aim.rs` has them for a box. The
// lists of the cubes inside a region are in its block, those along a place's border in the block of
// the place (`region_lamps.rs`).

// The list and the emitter records of the place last asked for, and its corner in cells.
var<private> cur_list: u32;
var<private> cur_records: u32;
var<private> cur_corner: vec3<i32>;

fn init_aim() {
}

// The cube of 16 cells of a point, kept inside the cubes of the scene's bounds.
fn region_of(point: vec3<f32>) -> vec3<i32> {
    let r = vec3<i32>(floor(clamp(point / 16.0, vec3<f32>(-1e6), vec3<f32>(1e6))));
    let lo = g_lo >> vec3<u32>(4u);
    let hi = max((g_size - vec3<i32>(1)) >> vec3<u32>(4u), lo);
    return clamp(r, lo, hi);
}

// The candidates of `cube` are the entries `x` to `y` of the list of its block.
fn candidate_range(cube: vec3<i32>) -> vec2<u32> {
    let place = vec2<u32>(u32(cube.x) >> 5u, u32(cube.z) >> 5u);
    let inside = cube.xz & vec2<i32>(31);
    var block = 0u;
    if all(inside > vec2<i32>(0)) && all(inside < vec2<i32>(31)) {
        let region = region_block(place);
        if region != 0u && region != NOT_LOADED && words[region + 2u] != 0u {
            block = region + words[region + 2u];
        }
    } else {
        block = words[words[14u] + place.y * t_side + place.x];
    }
    if block == 0u {
        return vec2<u32>(0u);
    }
    let y = cube.y - i32(words[block]);
    let layers = words[block + 1u];
    if y < 0 || y >= i32(layers) {
        return vec2<u32>(0u);
    }
    let at = block + 3u + u32((y * 32 + (cube.z & 31)) * 32 + (cube.x & 31));
    cur_list = block + 3u + layers * 1024u + 1u;
    cur_records = cur_list + words[block + 2u];
    cur_corner = vec3<i32>(i32(place.x) * 512, 0, i32(place.y) * 512);
    return vec2<u32>(words[at], words[at + 1u]);
}

// The path shader's two questions: the place of a point and the range of its list. Regions have no
// lists by reach: the path takes all emitters of the cubes around, as quick light does.
fn path_place(point: vec3<f32>, shade: vec3<f32>) -> vec3<i32> {
    return region_of(point);
}

fn path_range(cube: vec3<i32>) -> vec2<u32> {
    return candidate_range(cube);
}

// The word of the emitter of list entry `k`: 4 words, its cell x, y, z (from the place's corner)
// and its model.
fn list_emitter(k: u32) -> u32 {
    return cur_records + 4u * words[cur_list + k];
}

fn emitter_cell(e: u32) -> vec3<i32> {
    return cur_corner + vec3<i32>(bitcast<i32>(words[e]), bitcast<i32>(words[e + 1u]), bitcast<i32>(words[e + 2u]));
}

// The 4 words of the emit data of model `m`, and the 3 words of emit face `i`.
fn emit_record(m: u32) -> u32 {
    return words[12u] + 4u * m;
}

fn emit_face(i: u32) -> u32 {
    return words[13u] + 3u * i;
}
