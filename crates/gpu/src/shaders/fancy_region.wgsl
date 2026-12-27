// The levels of many regions for the game's own light (`region_levels.rs`): `levels` of
// `fancy.wgsl` begins with a place table like that of the regions, with the block of a region's
// levels or 0. A block is a top grid, 64 x bricks high x 64 as that of the region, whose entries
// are a level byte of the whole brick or where its 128 words begin, counted from the block.

fn cell_flags(c: vec3<i32>) -> u32 {
    return levels[fancy.top_at + scene_cell(c)];
}

// The sky and the block level of a cell; open air, with the sky only in the Overworld, where
// there is no region or its levels are not there yet. A ceiling does not cut them off.
fn cell_levels(c: vec3<i32>) -> vec2<f32> {
    var byte = select(0xf0u, 0u, light.plain.w != 0.0);
    let height = i32(words[9u]);
    let side = i32(t_side) * 512;
    if all(c >= vec3<i32>(0)) && c.y < height && c.x < side && c.z < side {
        let block = levels[(u32(c.z) >> 9u) * t_side + (u32(c.x) >> 9u)];
        if block != 0u {
            let b = c >> vec3<u32>(3u);
            let entry = levels[block + u32((b.y * 64 + (b.z & 63)) * 64 + (b.x & 63))];
            if (entry & 0x80000000u) != 0u {
                byte = entry & 0xffu;
            } else {
                let l = c & vec3<i32>(7);
                let at = u32((l.y << 6u) | (l.z << 3u) | l.x);
                byte = (levels[block + entry + (at >> 2u)] >> (8u * (at & 3u))) & 0xffu;
            }
        }
    }
    return vec2<f32>(f32(byte >> 4u), f32(byte & 15u));
}

fn under_ceiling() -> bool {
    return words[15u] < words[9u];
}
