//! Blocks whose shape leaves their cell, and the cells that have to list them to show it.

use world::{BlockState, ChunkPos, PropValue, Section};

use crate::entities::{MAX_THINGS, Thing};
use crate::special;
use crate::state::{is_true, property, short_name};

/// How far, in 1/16 block, a shape must go past its cell to count.
const PAST: f32 = 0.5;

/// Full cubes by name: nothing that reaches into one of them can be seen there. A block that
/// is not listed is written to.
const FULL: [&str; 27] = [
    "stone",
    "granite",
    "diorite",
    "andesite",
    "deepslate",
    "tuff",
    "calcite",
    "dirt",
    "coarse_dirt",
    "podzol",
    "grass_block",
    "sand",
    "red_sand",
    "gravel",
    "sandstone",
    "cobblestone",
    "mossy_cobblestone",
    "bedrock",
    "netherrack",
    "soul_sand",
    "soul_soil",
    "basalt",
    "blackstone",
    "glowstone",
    "end_stone",
    "obsidian",
    "purpur_block",
];

/// The endings of the names of kinds of full cubes.
const FULL_KINDS: [&str; 7] = [
    "_planks",
    "_log",
    "_bricks",
    "_concrete",
    "_terracotta",
    "_wool",
    "_ore",
];

fn is_full(name: &str) -> bool {
    FULL.contains(&name) || FULL_KINDS.iter().any(|end| name.ends_with(end))
}

/// Plants that stand on farmland, which is lower than their cell: their lowest row of pixels
/// hangs below it.
fn on_farmland(name: &str) -> bool {
    matches!(
        name,
        "wheat"
            | "carrots"
            | "potatoes"
            | "beetroots"
            | "melon_stem"
            | "pumpkin_stem"
            | "attached_melon_stem"
            | "attached_pumpkin_stem"
    )
}

/// Blocks on the floor or the ceiling that spread past all four sides of their cell. Those
/// that are new here must be known to [`mentions`] too.
fn spreads(name: &str) -> bool {
    // The tube corals' fans are the only ones narrow enough to stay inside.
    name.ends_with("_coral_fan") && !name.ends_with("tube_coral_fan")
        || matches!(name, "spore_blossom" | "straw_bed")
}

/// Blocks whose shape is ours and goes past its cell by a pose or a turn.
fn measured(name: &str) -> bool {
    matches!(name, "dragon_head" | "dragon_wall_head") || name.ends_with("copper_golem_statue")
}

/// True for the names of blocks of which some state may leave its cell.
fn may_reach(name: &str) -> bool {
    on_farmland(name)
        || spreads(name)
        || measured(name)
        || matches!(
            name,
            "fire"
                | "soul_fire"
                | "campfire"
                | "soul_campfire"
                | "piston_head"
                | "decorated_pot"
                | "rail"
                | "powered_rail"
                | "detector_rail"
                | "activator_rail"
                | "lectern"
                | "enchanting_table"
                | "calibrated_sculk_sensor"
                | "potted_bamboo"
                | "pitcher_crop"
                | "pitcher_plant"
        )
        || (name.ends_with("_sign")
            && !name.ends_with("wall_sign")
            && !name.ends_with("hanging_sign"))
}

fn step(facing: &str) -> Option<[i32; 3]> {
    Some(match facing {
        "up" => [0, 1, 0],
        "down" => [0, -1, 0],
        "north" => [0, 0, -1],
        "south" => [0, 0, 1],
        "west" => [-1, 0, 0],
        "east" => [1, 0, 0],
        _ => return None,
    })
}

/// The cells beside its own that the shape of the corners has a part in.
fn cells_of(sides: &[[[f32; 3]; 4]]) -> Vec<[i32; 3]> {
    let mut found = Vec::new();
    for corners in sides {
        // The cells the box around this side overlaps by more than a hair.
        let range: [_; 3] = std::array::from_fn(|k| {
            let low = corners.iter().map(|c| c[k]).fold(f32::MAX, f32::min);
            let high = corners.iter().map(|c| c[k]).fold(f32::MIN, f32::max);
            let cell = |v: f32| (v / 16.0).floor() as i32;
            cell(low + PAST)..=cell(high - PAST)
        });
        for x in range[0].clone() {
            for y in range[1].clone() {
                for z in range[2].clone() {
                    if [x, y, z] != [0; 3] && !found.contains(&[x, y, z]) {
                        found.push([x, y, z]);
                    }
                }
            }
        }
    }
    found
}

/// The cells, seen from its own, that a state reaches into.
pub(crate) fn offsets(state: &BlockState) -> Vec<[i32; 3]> {
    const UP: [i32; 3] = [0, 1, 0];
    const DOWN: [i32; 3] = [0, -1, 0];
    let name = short_name(state);
    if !may_reach(name) {
        return Vec::new();
    }
    if measured(name) {
        return cells_of(&special::sides(state));
    }
    if on_farmland(name) {
        return vec![DOWN];
    }
    if name == "straw_bed" {
        // Past both long sides, and at the foot past its end too.
        let Some([x, _, z]) = property(state, "facing").and_then(|f| step(&f)) else {
            return Vec::new();
        };
        let mut cells = vec![[z, 0, x], [-z, 0, -x]];
        if property(state, "part").is_some_and(|p| p == "foot") {
            cells.push([-x, 0, -z]);
        }
        return cells;
    }
    if spreads(name) {
        return vec![[-1, 0, 0], [1, 0, 0], [0, 0, -1], [0, 0, 1]];
    }
    let is = |key, value: &str| property(state, key).is_some_and(|v| v == value);
    let up = |reaches: bool| if reaches { vec![UP] } else { Vec::new() };
    match name {
        // Fire on a ceiling alone stays under it.
        "fire" => up(!is_true(state, "up")
            || ["north", "east", "south", "west"]
                .iter()
                .any(|side| is_true(state, side))),
        "campfire" | "soul_campfire" => up(is_true(state, "lit")),
        "rail" | "powered_rail" | "detector_rail" | "activator_rail" => {
            up(property(state, "shape").is_some_and(|s| s.starts_with("ascending")))
        }
        // The lower half is rooted in farmland; grown once, its leaves stand above it.
        "pitcher_crop" if is("half", "lower") => {
            let mut cells = vec![DOWN];
            cells.extend(up(is("age", "2")));
            cells
        }
        "pitcher_crop" => Vec::new(),
        // The flower hangs into the stem below.
        "pitcher_plant" if is("half", "upper") => vec![DOWN],
        "pitcher_plant" => Vec::new(),
        "piston_head" if is("short", "false") => property(state, "facing")
            .and_then(|f| step(&f))
            .map(|s| s.map(|v| -v))
            .into_iter()
            .collect(),
        "piston_head" => Vec::new(),
        _ => vec![UP],
    }
}

/// The blocks of the chunk at `pos` that reach out of their cells, one thing for each cell
/// reached; some of those cells lie in the chunks beside.
pub(crate) fn things(sections: &[Section], pos: ChunkPos) -> Vec<Thing> {
    let (west, north) = (pos.x.saturating_mul(16), pos.z.saturating_mul(16));
    let mut found = Vec::new();
    for section in sections {
        let Some(layer) = section.layers.first() else {
            continue;
        };
        let reached: Vec<Vec<[i32; 3]>> = layer.palette.iter().map(offsets).collect();
        if reached.iter().all(Vec::is_empty) {
            continue;
        }
        for i in 0..4096usize {
            let at = usize::from(layer.indices.get(i).copied().unwrap_or(0));
            if reached.get(at).is_none_or(Vec::is_empty) {
                continue;
            }
            let state = &layer.palette[at];
            let own = [
                west.saturating_add((i & 15) as i32),
                i32::from(section.y) * 16 + (i >> 8) as i32,
                north.saturating_add((i >> 4 & 15) as i32),
            ];
            let mut properties: Vec<(String, String)> = state
                .properties
                .iter()
                .filter_map(|(k, v)| match v {
                    PropValue::Str(v) => Some((k.clone(), v.clone())),
                    _ => None,
                })
                .collect();
            properties.sort();
            for offset in &reached[at] {
                if found.len() >= MAX_THINGS {
                    return found;
                }
                let cell: [i32; 3] = std::array::from_fn(|k| own[k].saturating_add(offset[k]));
                found.push(Thing {
                    own,
                    name: state.name.clone(),
                    properties: properties.clone(),
                    low: cell,
                    high: cell,
                });
            }
        }
    }
    found
}

/// True when the thing's cell lies outside the chunk at `pos`.
pub(crate) fn leaves(thing: &Thing, pos: ChunkPos) -> bool {
    (thing.low[0] >> 4, thing.low[2] >> 4) != (pos.x, pos.z)
}

/// True when the thing's cell is one of the chunk at `pos` that holds no full block.
pub(crate) fn takes(sections: &[Section], pos: ChunkPos, thing: &Thing) -> bool {
    if leaves(thing, pos) {
        return false;
    }
    let [x, y, z] = thing.low;
    let state = sections
        .iter()
        .find(|s| i32::from(s.y) == y >> 4)
        .and_then(|s| s.layers.first())
        .and_then(|layer| {
            let i = ((y & 15) << 8 | (z & 15) << 4 | (x & 15)) as usize;
            let at = layer.indices.get(i).copied().unwrap_or(0);
            layer.palette.get(usize::from(at))
        });
    state.is_none_or(|s| !is_full(short_name(s)))
}

/// True when the stored data of a chunk names a block that can reach across its side. A quick
/// look at the bytes, so that most chunks beside need no parsing.
pub(crate) fn mentions(bytes: &[u8]) -> bool {
    // `piston_head` and `dragon_head` both end in `on_head`; every floor coral fan has
    // `_coral_fan` in its name.
    const SPLIT: [(&[u8], &[u8]); 5] = [
        (b"on", b"_head"),
        (b"dragon", b"_wall_head"),
        (b"", b"_coral_fan"),
        (b"spore", b"_blossom"),
        (b"straw", b"_bed"),
    ];
    bytes.iter().enumerate().any(|(i, &b)| {
        b == b'_'
            && SPLIT.iter().any(|(before, after)| {
                bytes[i..].starts_with(after) && bytes[..i].ends_with(before)
            })
    })
}

#[cfg(test)]
#[path = "reach_tests.rs"]
mod tests;
