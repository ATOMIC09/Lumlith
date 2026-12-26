//! From the whole data of a chunk to what is drawn.

use std::collections::HashMap;

use world::{BlockState, Chunk, ChunkPos, Dimension, PropValue, Section, SectionLayer};

use crate::around::in_data;
use crate::attach::block_entities;
use crate::biomes::{ChunkBiomes, name_of_number};
use crate::entities::Thing;
use crate::nbt::Tag;
use crate::packed::{bits_for, long_count, unpack};
use crate::reach;

/// From this data version on (1.16) a packed value never crosses a long.
const UNSPLIT_FROM: i32 = 2529;

/// Blocks that always stand in water.
const ALWAYS_WET: [&str; 5] = [
    "minecraft:seagrass",
    "minecraft:tall_seagrass",
    "minecraft:kelp",
    "minecraft:kelp_plant",
    "minecraft:bubble_column",
];

/// A section or a part of it that does not follow the format.
struct Damaged;

/// The part of a finished chunk that holds its data; `None` for any other, which the game does
/// not show.
pub(crate) fn finished(root: &Tag) -> Option<&Tag> {
    // Up to 1.17 everything lies in `Level`.
    let level = root.get("Level").unwrap_or(root);
    let status = level.get("Status").and_then(Tag::as_str)?;
    let status = status.strip_prefix("minecraft:").unwrap_or(status);
    matches!(status, "full" | "fullchunk" | "postprocessed").then_some(level)
}

/// A converted chunk.
pub(crate) struct Converted {
    pub chunk: Chunk,
    pub biomes: ChunkBiomes,
    /// Banners, which show in a cell above or below their own.
    pub reaching: Vec<Thing>,
    /// Blocks that reach out of their cells, some into the chunks beside.
    pub spill: Vec<Thing>,
    /// The things among the entities the chunk's data holds.
    pub entities: Vec<Thing>,
}

/// Converts a finished chunk, without what shows in its cells; `None` for any other.
///
/// A damaged section is left out. `Chunk.biomes` holds, for every column, the biomes of the
/// lowest stored cells; nobody draws from it, the full set is the [`ChunkBiomes`].
pub(crate) fn convert(root: &Tag, dim: Dimension, pos: ChunkPos) -> Option<Converted> {
    let version = root.get("DataVersion").and_then(Tag::as_int).unwrap_or(0);
    let level = finished(root)?;
    let list = level
        .get("sections")
        .or_else(|| level.get("Sections"))
        .and_then(Tag::as_list)
        .unwrap_or_default();
    let mut sections: Vec<Section> = list
        .iter()
        .filter_map(|s| section(s, version).ok().flatten())
        .collect();
    sections.sort_by_key(|s| s.y);
    sections.dedup_by_key(|s| s.y);

    let biomes = match level.get("Biomes").and_then(Tag::as_int_array) {
        Some(numbers) => numbered_biomes(numbers),
        None => section_biomes(list),
    };
    let chunk = Chunk {
        pos,
        dimension: dim,
        sections,
        biomes: biomes.lowest(),
    };
    let mut converted = Converted {
        chunk,
        biomes,
        reaching: Vec::new(),
        spill: Vec::new(),
        entities: in_data(level),
    };
    converted.reaching = block_entities(&mut converted.chunk.sections, level, pos, version);
    // After the data, which the shown blocks carry with them.
    converted.spill = reach::things(&converted.chunk.sections, pos);
    Some(converted)
}

fn section_y(section: &Tag) -> Option<i8> {
    i8::try_from(section.get("Y")?.as_int()?).ok()
}

/// A palette entry as a state of today, and whether water stands in its cell.
fn state(entry: &Tag) -> Result<(BlockState, bool), Damaged> {
    let name = entry.get("Name").and_then(Tag::as_str).ok_or(Damaged)?;
    let name = match name {
        "minecraft:grass" => "minecraft:short_grass",
        "minecraft:grass_path" => "minecraft:dirt_path",
        "minecraft:chain" => "minecraft:iron_chain",
        "minecraft:cave_air" | "minecraft:void_air" => "minecraft:air",
        other => other,
    };
    let mut wet = ALWAYS_WET.contains(&name);
    let mut properties = Vec::new();
    if let Some(stored) = entry.get("Properties") {
        for (key, value) in stored.as_compound().ok_or(Damaged)? {
            let value = value.as_str().ok_or(Damaged)?;
            if key == "waterlogged" {
                wet |= value == "true";
            } else {
                properties.push((key.clone(), PropValue::Str(value.to_owned())));
            }
        }
    }
    Ok((BlockState::new(name, properties), wet))
}

/// The 4096 palette indices of a section; empty when `data` is missing.
fn block_indices(data: Option<&Tag>, palette: usize, version: i32) -> Result<Vec<u16>, Damaged> {
    let Some(data) = data else {
        return Ok(Vec::new());
    };
    let longs = data.as_long_array().ok_or(Damaged)?;
    let bits = bits_for(palette - 1).max(4);
    let usual = version < UNSPLIT_FROM;
    // Where the number of longs fits only the other form, that one was written.
    let spanning = [usual, !usual]
        .into_iter()
        .find(|s| longs.len() == long_count(4096, bits, *s))
        .ok_or(Damaged)?;
    let indices = unpack(longs, bits, 4096, spanning);
    if indices.iter().any(|i| usize::from(*i) >= palette) {
        return Err(Damaged);
    }
    Ok(indices)
}

/// One section; `None` when it holds only air.
fn section(tag: &Tag, version: i32) -> Result<Option<Section>, Damaged> {
    let (palette, data) = match tag.get("block_states") {
        Some(states) => (states.get("palette"), states.get("data")),
        None => (tag.get("Palette"), tag.get("BlockStates")),
    };
    // A section kept for its light only.
    let Some(palette) = palette else {
        return Ok(None);
    };
    let y = section_y(tag).ok_or(Damaged)?;
    let palette = palette.as_list().ok_or(Damaged)?;
    if palette.is_empty() || palette.len() > 4096 {
        return Err(Damaged);
    }
    let indices = block_indices(data, palette.len(), version)?;

    // States that became equal share one entry.
    let mut states: Vec<BlockState> = Vec::new();
    let mut seen: HashMap<BlockState, u16> = HashMap::new();
    let mut to_new = Vec::with_capacity(palette.len());
    let mut wet = Vec::with_capacity(palette.len());
    for entry in palette {
        let (state, is_wet) = state(entry)?;
        let at = *seen.entry(state).or_insert_with_key(|s| {
            states.push(s.clone());
            (states.len() - 1) as u16
        });
        to_new.push(at);
        wet.push(is_wet);
    }

    let used = |check: &dyn Fn(usize) -> bool| {
        if indices.is_empty() {
            check(0)
        } else {
            indices.iter().any(|i| check(usize::from(*i)))
        }
    };
    let any_wet = used(&|i| wet[i]);
    if !any_wet && !used(&|i| !states[usize::from(to_new[i])].is_air()) {
        return Ok(None);
    }
    let water = any_wet.then(|| water_layer(&indices, &wet));
    let indices = if states.len() == 1 {
        Vec::new()
    } else {
        indices.iter().map(|i| to_new[usize::from(*i)]).collect()
    };
    let mut layers = vec![SectionLayer {
        palette: states,
        indices,
    }];
    layers.extend(water);
    Ok(Some(Section { y, layers }))
}

/// Layer 1 of a section in which some cell holds water.
fn water_layer(indices: &[u16], wet: &[bool]) -> SectionLayer {
    let water = BlockState::new(
        "minecraft:water",
        vec![("level".to_owned(), PropValue::Str("0".to_owned()))],
    );
    let everywhere = indices.iter().all(|i| wet[usize::from(*i)]);
    if everywhere {
        return SectionLayer {
            palette: vec![water],
            indices: Vec::new(),
        };
    }
    SectionLayer {
        palette: vec![BlockState::new("minecraft:air", Vec::new()), water],
        indices: indices
            .iter()
            .map(|i| u16::from(wet[usize::from(*i)]))
            .collect(),
    }
}

/// The index of `name` in `names`, added when new.
fn intern(names: &mut Vec<String>, name: &str) -> u16 {
    let at = names.iter().position(|n| n == name).unwrap_or_else(|| {
        names.push(name.to_owned());
        names.len() - 1
    });
    at.min(usize::from(u16::MAX)) as u16
}

/// Biomes before 1.18: 256 columns, or 1024 cells from height 0.
fn numbered_biomes(numbers: &[i32]) -> ChunkBiomes {
    if numbers.len() != 256 && numbers.len() != 1024 {
        return ChunkBiomes::none();
    }
    let mut names = Vec::new();
    let cells = numbers
        .iter()
        .map(|n| match name_of_number(*n) {
            Some(name) => intern(&mut names, &format!("minecraft:{name}")),
            None => u16::MAX,
        })
        .collect();
    if numbers.len() == 256 {
        ChunkBiomes::columns(names, cells)
    } else {
        ChunkBiomes::cells(names, 0, cells)
    }
}

/// The 64 cells of one section from 1.18 on.
fn cells_of(tag: &Tag, names: &mut Vec<String>) -> Option<Vec<u16>> {
    let biomes = tag.get("biomes")?;
    let palette = biomes.get("palette")?.as_list()?;
    if palette.is_empty() || palette.len() > 64 {
        return None;
    }
    let palette: Vec<u16> = palette
        .iter()
        .map(|p| p.as_str().map(|name| intern(names, name)))
        .collect::<Option<_>>()?;
    let bits = bits_for(palette.len() - 1);
    let data = biomes.get("data").and_then(Tag::as_long_array);
    let Some(longs) = data.filter(|_| bits > 0) else {
        return Some(vec![palette[0]; 64]);
    };
    if longs.len() != long_count(64, bits, false) {
        return None;
    }
    unpack(longs, bits, 64, false)
        .into_iter()
        .map(|i| palette.get(usize::from(i)).copied())
        .collect()
}

fn section_biomes(sections: &[Tag]) -> ChunkBiomes {
    let mut names = Vec::new();
    let mut stored: Vec<(i8, Vec<u16>)> = sections
        .iter()
        .filter_map(|s| Some((section_y(s)?, cells_of(s, &mut names)?)))
        .collect();
    stored.sort_by_key(|(y, _)| *y);
    let (Some(low), Some(high)) = (stored.first(), stored.last()) else {
        return ChunkBiomes::none();
    };
    let (low, high) = (i32::from(low.0), i32::from(high.0));
    let mut cells = Vec::new();
    for y in low..=high {
        // A section missing in between takes the nearest stored cells.
        let (at, found) = stored
            .iter()
            .map(|(at, found)| (i32::from(*at), found))
            .min_by_key(|(at, _)| (at - y).abs())
            .expect("not empty");
        for layer in 0..4 {
            let from = match at.cmp(&y) {
                std::cmp::Ordering::Less => 3,
                std::cmp::Ordering::Equal => layer,
                std::cmp::Ordering::Greater => 0,
            };
            // Stored index `(y << 4) | (z << 2) | x`.
            cells.extend_from_slice(&found[from * 16..from * 16 + 16]);
        }
    }
    ChunkBiomes::cells(names, low * 4, cells)
}
