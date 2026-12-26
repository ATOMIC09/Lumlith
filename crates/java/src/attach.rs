//! Puts what blocks carry and what shows in cells into the states of a chunk.

use std::collections::HashMap;

use world::{AIR, BlockState, ChunkPos, PropValue, Section, SectionLayer};

use crate::carried::{Kind, short};
use crate::entities::{MAX_THINGS, Thing};
use crate::nbt::Tag;
use crate::things::{DATA, SHOWS, Shown, shown_to_text};

/// The most things in one cell and in one chunk.
const MAX_IN_CELL: usize = 64;
const MAX_IN_CHUNK: usize = 4096;

/// A property to add to the state of a cell: x and z within the chunk, y in the world.
struct Addition {
    cell: [i32; 3],
    key: &'static str,
    value: String,
}

fn index(cell: [i32; 3]) -> usize {
    let [x, y, z] = cell.map(|v| v.rem_euclid(16) as usize);
    (y << 8) | (z << 4) | x
}

/// The state of a cell; `None` where no section is stored.
fn state_at(sections: &[Section], cell: [i32; 3]) -> Option<&BlockState> {
    let y = cell[1].div_euclid(16);
    let section = sections.iter().find(|s| i32::from(s.y) == y)?;
    let layer = section.layers.first()?;
    let i = index(cell);
    let at = layer.indices.get(i).copied().unwrap_or(0);
    layer.palette.get(usize::from(at))
}

/// Adds the properties to layer 0, making the sections that are not stored. An air cell
/// becomes a cell of [`AIR`].
fn add(sections: &mut Vec<Section>, mut additions: Vec<Addition>) {
    additions.sort_by_key(|a| a.cell[1].div_euclid(16));
    for group in additions.chunk_by(|a, b| a.cell[1].div_euclid(16) == b.cell[1].div_euclid(16)) {
        let Ok(y) = i8::try_from(group[0].cell[1].div_euclid(16)) else {
            continue;
        };
        let at = match sections.binary_search_by_key(&y, |s| s.y) {
            Ok(at) => at,
            Err(at) => {
                let air = BlockState::new("minecraft:air", Vec::new());
                let layer = SectionLayer {
                    palette: vec![air],
                    indices: Vec::new(),
                };
                sections.insert(
                    at,
                    Section {
                        y,
                        layers: vec![layer],
                    },
                );
                at
            }
        };
        if let Some(layer) = sections[at].layers.first_mut() {
            change(layer, group);
        }
    }
}

fn change(layer: &mut SectionLayer, additions: &[Addition]) {
    if layer.indices.is_empty() {
        layer.indices = vec![0; 4096];
    }
    let mut seen: HashMap<BlockState, u16> = layer
        .palette
        .iter()
        .enumerate()
        .map(|(i, s)| (s.clone(), i as u16))
        .collect();
    for addition in additions {
        let i = index(addition.cell);
        let old = &layer.palette[usize::from(layer.indices[i])];
        let name = if old.is_air() { AIR } else { &old.name };
        let mut properties = old.properties.clone();
        properties.push((
            addition.key.to_owned(),
            PropValue::Str(addition.value.clone()),
        ));
        let state = BlockState::new(name, properties);
        // At most 4096 cells and a palette of 4096 before, so this stays small.
        layer.indices[i] = *seen.entry(state).or_insert_with_key(|s| {
            layer.palette.push(s.clone());
            (layer.palette.len() - 1) as u16
        });
    }
    drop_unused(layer);
}

/// Removes palette entries no cell has any more.
fn drop_unused(layer: &mut SectionLayer) {
    let mut used = vec![false; layer.palette.len()];
    layer
        .indices
        .iter()
        .for_each(|i| used[usize::from(*i)] = true);
    let mut new = vec![0u16; used.len()];
    let mut palette = Vec::new();
    for (i, state) in std::mem::take(&mut layer.palette).into_iter().enumerate() {
        if used[i] {
            new[i] = palette.len() as u16;
            palette.push(state);
        }
    }
    layer
        .indices
        .iter_mut()
        .for_each(|i| *i = new[usize::from(*i)]);
    if palette.len() == 1 {
        layer.indices = Vec::new();
    }
    layer.palette = palette;
}

/// The cell, up or down from its own, in which [`block_entities`] has a banner shown.
pub(crate) fn banner_step(name: &str) -> Option<i32> {
    // A wall banner hangs down, a standing one reaches up.
    if name.ends_with("_wall_banner") {
        Some(-1)
    } else {
        name.ends_with("_banner").then_some(1)
    }
}

/// Gives the blocks of the chunk at `pos` their data and returns the things that reach out of
/// their cells: the banners.
pub(crate) fn block_entities(
    sections: &mut Vec<Section>,
    level: &Tag,
    pos: ChunkPos,
    version: i32,
) -> Vec<Thing> {
    let list = level
        .get("block_entities")
        .or_else(|| level.get("TileEntities"))
        .and_then(Tag::as_list)
        .unwrap_or_default();
    let mut additions = Vec::new();
    let mut reaching = Vec::new();
    let mut done = std::collections::HashSet::new();
    for tag in list {
        let Some(kind) = tag.get("id").and_then(Tag::as_str).and_then(Kind::of_id) else {
            continue;
        };
        let number = |key| tag.get(key).and_then(Tag::as_int);
        let (Some(x), Some(y), Some(z)) = (number("x"), number("y"), number("z")) else {
            continue;
        };
        if (x >> 4, z >> 4) != (pos.x, pos.z) || !done.insert([x, y, z]) {
            continue;
        }
        let Some(state) = state_at(sections, [x, y, z]).filter(|s| kind.fits(&s.name)) else {
            continue;
        };
        let data = kind.data(tag, version).map(|d| d.to_text());
        if kind == Kind::Banner && reaching.len() < MAX_THINGS {
            let mut properties: Vec<(String, String)> = state
                .properties
                .iter()
                .filter_map(|(k, v)| match v {
                    PropValue::Str(v) => Some((k.clone(), v.clone())),
                    _ => None,
                })
                .collect();
            properties.extend(data.iter().map(|d| (DATA.to_owned(), d.clone())));
            properties.sort();
            let step = banner_step(short(&state.name)).unwrap_or(1);
            let cell = [x, y + step, z];
            reaching.push(Thing {
                own: [x, y, z],
                name: state.name.clone(),
                properties,
                low: cell,
                high: cell,
            });
        }
        if let Some(value) = data {
            additions.push(Addition {
                cell: [x, y, z],
                key: DATA,
                value,
            });
        }
    }
    add(sections, additions);
    reaching
}

/// Lists in the cells of the chunk at `pos` what of `things` shows in them, between the
/// heights of `heights`.
pub(crate) fn shown<'a>(
    sections: &mut Vec<Section>,
    pos: ChunkPos,
    heights: (i32, i32),
    things: impl IntoIterator<Item = &'a Thing>,
) {
    let (west, north) = (pos.x.saturating_mul(16), pos.z.saturating_mul(16));
    let mut found: Vec<([i32; 3], Shown)> = Vec::new();
    for thing in things {
        let range =
            |axis: usize, from: i32, to: i32| thing.low[axis].max(from)..=thing.high[axis].min(to);
        for y in range(1, heights.0, heights.1 - 1) {
            for z in range(2, north, north.saturating_add(15)) {
                for x in range(0, west, west.saturating_add(15)) {
                    let at = [thing.own[0] - x, thing.own[1] - y, thing.own[2] - z];
                    found.push((
                        [x - west, y, z - north],
                        Shown {
                            at,
                            name: thing.name.clone(),
                            properties: thing.properties.clone(),
                        },
                    ));
                }
            }
        }
    }
    if found.is_empty() {
        return;
    }
    // The order of the cells and of the things in one, whatever chunk they came from.
    found.sort();
    let mut left = MAX_IN_CHUNK;
    let mut additions = Vec::new();
    for group in found.chunk_by(|a, b| a.0 == b.0) {
        let count = group.len().min(MAX_IN_CELL).min(left);
        if count == 0 {
            break;
        }
        left -= count;
        let listed: Vec<Shown> = group[..count].iter().map(|(_, s)| s.clone()).collect();
        additions.push(Addition {
            cell: group[0].0,
            key: SHOWS,
            value: shown_to_text(&listed),
        });
    }
    add(sections, additions);
}
