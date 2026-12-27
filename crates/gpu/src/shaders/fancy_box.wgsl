// The levels of a box for the game's own light: the flags of the scene ids, then the levels in
// bricks (`Levels` in levels.rs), in `levels` of `fancy.wgsl`.

fn cell_flags(c: vec3<i32>) -> u32 {
    return levels[scene_cell(c)];
}

// The sky and the block level of a cell; open air outside the box.
fn cell_levels(c: vec3<i32>) -> vec2<f32> {
    var byte = fancy.outside;
    if all(c >= vec3<i32>(0)) && all(c < g_size) {
        let b = c >> vec3<u32>(3u);
        let entry = levels[fancy.top_at + u32((b.y * g_grid.z + b.z) * g_grid.x + b.x)];
        if (entry & 0x80000000u) != 0u {
            byte = entry & 0xffu;
        } else {
            let l = c & vec3<i32>(7);
            let at = entry * 512u + u32((l.y << 6u) | (l.z << 3u) | l.x);
            byte = (levels[fancy.pool_at + (at >> 2u)] >> (8u * (at & 3u))) & 0xffu;
        }
    }
    return vec2<f32>(f32(byte >> 4u), f32(byte & 15u));
}

// A box has no ceiling: its levels are those of what is drawn.
fn under_ceiling() -> bool {
    return false;
}
