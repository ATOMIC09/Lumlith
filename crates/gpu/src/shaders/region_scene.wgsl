// The questions of the walk for many regions; the words layout is at the top of
// `crates/gpu/src/regions.rs`. Cells are counted from the corner of the region table, and y from
// the lowest block of the dimension.

// The place table, its side in regions and the scene's lowest cell.
var<private> o_table: u32;
var<private> t_side: u32;
var<private> g_lo: vec3<i32>;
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
    g_size = vec3<i32>(i32(words[8u]), i32(words[9u]), i32(words[10u]));
    g_grid = (g_size + vec3<i32>(7)) >> vec3<u32>(3u);
    t_side = words[11u];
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
    if block == 0u {
        return 0u;
    }
    return words[block + 2u + u32((b.y * 64 + (b.z & 63)) * 64 + (b.x & 63))];
}

// The word of the 5 tint words of the column of `cell`; 0 when there are none.
fn column_tint_word(cell: vec3<i32>) -> u32 {
    let block = region_block(vec2<u32>(u32(cell.x) >> 9u, u32(cell.z) >> 9u));
    if block == 0u {
        return 0u;
    }
    let head = words[block];
    let bricks_high = head >> 1u;
    let indices = block + 2u + bricks_high * 4096u;
    let i = u32(((cell.z & 511) << 9u) | (cell.x & 511));
    var index = 0u;
    if (head & 1u) == 0u {
        index = (words[indices + (i >> 1u)] >> (16u * (i & 1u))) & 0xffffu;
    } else {
        index = words[indices + i];
    }
    return block + words[block + 1u] + index * 5u;
}

// ---- The emitters around a point, for the aimed rays of the path shader: there are none yet. A
// render of regions has aimed rays off (`light.aim` is 0), and these are not asked. The candidates of
// a region's own emitters belong here.

var<private> o_edata: u32 = 0u;

fn init_aim() {
}

fn region_of(point: vec3<f32>) -> vec3<i32> {
    return vec3<i32>(0);
}

fn candidate_range(region: vec3<i32>) -> vec2<u32> {
    return vec2<u32>(0u);
}

fn list_emitter(k: u32) -> u32 {
    return 0u;
}
