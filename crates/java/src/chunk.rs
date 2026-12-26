//! From the whole data of a chunk to what is drawn.

use std::collections::HashMap;

use world::{BlockState, Chunk, ChunkPos, Dimension, PropValue, Section, SectionLayer};

use crate::around::in_data;
use crate::attach::block_entities;
use crate::biomes::{ChunkBiomes, SectionBiomes, name_of_number};
use crate::entities::Thing;
use crate::nbt::Tag;
use crate::packed::{bits_for, long_count, unpack};
use crate::reach;
use crate::stored;

/// From this data version on (1.16) a packed value never crosses a long.
const UNSPLIT_FROM: i32 = 2529;

/// A section or a part of it that does not follow the format.
struct Damaged;

/// The part of a chunk that holds its data, when the game shows it; `None` for any other.
pub(crate) fn finished(root: &Tag) -> Option<&Tag> {
    // Up to 1.17 everything lies in `Level`.
    let level = root.get("Level").unwrap_or(root);
    let full = |status: &Tag| {
        status.as_str().is_some_and(|status| {
            let status = status.strip_prefix("minecraft:").unwrap_or(status);
            matches!(status, "full" | "fullchunk" | "postprocessed")
        })
    };
    // A chunk that an upgrade converted and the game has not finished again holds all its
    // blocks when it is to become a full one, whatever its status says until then.
    let upgrading = level
        .get("retrogen")
        .or_else(|| level.get("below_zero_retrogen"));
    let shown = match upgrading {
        Some(upgrading) => upgrading.get("target_status").is_some_and(full),
        None => level
            .get("status")
            .or_else(|| level.get("Status"))
            .is_some_and(full),
    };
    shown.then_some(level)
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

/// The sections and biomes of a finished chunk as stored; `None` for any other.
///
/// A damaged section is left out.
pub(crate) fn stored_parts(root: &Tag) -> Option<(Vec<Section>, ChunkBiomes)> {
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
    Some((sections, biomes))
}

/// Converts a finished chunk, without what shows in its cells; `None` for any other.
///
/// A damaged section is left out. `Chunk.biomes` holds, for every column, the biomes of the
/// lowest stored cells; nobody draws from it, the full set is the [`ChunkBiomes`].
pub(crate) fn convert(root: &Tag, dim: Dimension, pos: ChunkPos) -> Option<Converted> {
    let version = root.get("DataVersion").and_then(Tag::as_int).unwrap_or(0);
    let level = finished(root)?;
    let (sections, biomes) = stored_parts(root)?;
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
        entities: in_data(level, version),
    };
    converted.reaching = block_entities(&mut converted.chunk.sections, level, pos, version);
    // After the data, which the shown blocks carry with them.
    converted.spill = reach::things(&converted.chunk.sections, pos);
    Some(converted)
}

fn section_y(section: &Tag) -> Option<i8> {
    i8::try_from(section.get("Y")?.as_int()?).ok()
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
        let (state, is_wet) = stored::state(entry, version).ok_or(Damaged)?;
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

/// The biomes of one section from 1.18 on: 64 cells, or from 26.3 on one for every block.
///
/// A chunk an upgrade converted has both, and then the 64 cells of `noise_biomes` are right.
fn biomes_of(tag: &Tag, names: &mut Vec<String>) -> Option<SectionBiomes> {
    let biomes = tag.get("noise_biomes").or_else(|| tag.get("biomes"))?;
    let palette = biomes.get("palette")?.as_list()?;
    if palette.is_empty() || palette.len() > 4096 {
        return None;
    }
    let palette: Vec<u16> = palette
        .iter()
        .map(|p| p.as_str().map(|name| intern(names, name)))
        .collect::<Option<_>>()?;
    let bits = bits_for(palette.len() - 1);
    let data = biomes.get("data").and_then(Tag::as_long_array);
    let Some(longs) = data.filter(|_| bits > 0) else {
        return Some(SectionBiomes::One(palette[0]));
    };
    // The number of longs tells the two forms apart.
    let count = [64, 4096]
        .into_iter()
        .find(|&count| longs.len() == long_count(count, bits, false))?;
    let cells: Box<[u16]> = unpack(longs, bits, count, false)
        .into_iter()
        .map(|i| palette.get(usize::from(i)).copied())
        .collect::<Option<_>>()?;
    Some(match cells.iter().all(|c| *c == cells[0]) {
        true => SectionBiomes::One(cells[0]),
        false => SectionBiomes::Many(cells),
    })
}

fn section_biomes(sections: &[Tag]) -> ChunkBiomes {
    let mut names = Vec::new();
    let stored: Vec<(i32, SectionBiomes)> = sections
        .iter()
        .filter_map(|s| Some((i32::from(section_y(s)?), biomes_of(s, &mut names)?)))
        .collect();
    if stored.is_empty() {
        return ChunkBiomes::none();
    }
    ChunkBiomes::sections(names, stored)
}
