//! Attachment check: on which side of its cell a flat cover (vine, lichen, ladder) has a solid
//! block, counted per block state. This is the proof for the side mappings of the models.

use std::collections::HashMap;

use rayon::prelude::*;
use world::{BlockState, Chunk, Dimension, WorldError, WorldSource};

use crate::BedrockWorld;
use crate::census::state_text;
use blocks::{Face, Family};

/// The offset (x, y, z) of the neighbour on each face, in [`Face::ALL`] order.
const OFFSETS: [(i32, i32, i32); 6] = [
    (0, 1, 0),  // Up
    (0, -1, 0), // Down
    (0, 0, -1), // North
    (0, 0, 1),  // South
    (1, 0, 0),  // East
    (-1, 0, 0), // West
];

/// The counts of one state of the checked block.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AttachRow {
    /// The state as text.
    pub state: String,
    /// Cells of this state that were checked.
    pub cells: u64,
    /// For each face in [`Face::ALL`] order, the cells whose neighbour there is solid.
    pub solid: [u64; 6],
}

impl AttachRow {
    /// The percentage of checked cells with a solid neighbour on `face`.
    pub fn percent(&self, face: Face) -> f64 {
        if self.cells == 0 {
            0.0
        } else {
            self.solid[face.index()] as f64 * 100.0 / self.cells as f64
        }
    }
}

/// The result of [`attach`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AttachResult {
    /// Chunks read.
    pub chunks: usize,
    /// Cells of the block that were checked.
    pub checked: u64,
    /// Cells of the block left out because a neighbour is outside the chunk or its sections.
    pub skipped: u64,
    /// One row per state, most cells first, ties by state text.
    pub rows: Vec<AttachRow>,
}

/// True when a block counts as solid: its layer-0 name is in family Cube or Leaves.
///
/// Names no rule matches count as Cube (the packs are not needed for this check). Air is not solid.
fn is_solid(state: Option<&BlockState>) -> bool {
    state.is_some_and(|s| {
        matches!(
            crate::models::rule_family(&s.name),
            None | Some(Family::Cube | Family::Leaves)
        )
    })
}

/// True when the chunk stores the section that holds block y.
fn has_section(chunk: &Chunk, y: i32) -> bool {
    let section = y.div_euclid(16);
    chunk.sections.iter().any(|s| i32::from(s.y) == section)
}

/// Adds the cells of `name` (with `minecraft:`) in one chunk to `rows`.
///
/// Returns the number of cells left out. A cell is checked when x and z are 1 to 14 and the
/// sections above and below are stored.
fn count_chunk(chunk: &Chunk, name: &str, rows: &mut HashMap<String, AttachRow>) -> u64 {
    let mut skipped = 0;
    for section in &chunk.sections {
        let Some(layer) = section.layers.first() else {
            continue;
        };
        if !layer.palette.iter().any(|s| s.name == name) {
            continue;
        }
        for ly in 0..16usize {
            let y = 16 * i32::from(section.y) + ly as i32;
            for z in 0..16usize {
                for x in 0..16usize {
                    let state = layer.get(x, ly, z);
                    if state.name != name {
                        continue;
                    }
                    let inside = (1..=14).contains(&x)
                        && (1..=14).contains(&z)
                        && has_section(chunk, y + 1)
                        && has_section(chunk, y - 1);
                    if !inside {
                        skipped += 1;
                        continue;
                    }
                    let row = rows.entry(state_text(state)).or_insert_with(|| AttachRow {
                        state: state_text(state),
                        ..AttachRow::default()
                    });
                    row.cells += 1;
                    for (i, (dx, dy, dz)) in OFFSETS.into_iter().enumerate() {
                        let neighbour = chunk.block(
                            0,
                            (x as i32 + dx) as usize,
                            y + dy,
                            (z as i32 + dz) as usize,
                        );
                        if is_solid(neighbour) {
                            row.solid[i] += 1;
                        }
                    }
                }
            }
        }
    }
    skipped
}

/// Checks every cell of the block `name` (with or without `minecraft:`) in `dim`, in parallel.
pub fn attach(
    world: &BedrockWorld,
    dim: Dimension,
    name: &str,
) -> Result<AttachResult, WorldError> {
    let mut results = attach_many(world, dim, &[name])?;
    Ok(results.remove(0))
}

/// Like [`attach`] for several blocks at once, reading every chunk once; one result per name, in
/// the order given.
pub fn attach_many(
    world: &BedrockWorld,
    dim: Dimension,
    names: &[&str],
) -> Result<Vec<AttachResult>, WorldError> {
    let full: Vec<String> = names
        .iter()
        .map(|name| {
            if name.contains(':') {
                name.to_string()
            } else {
                format!("minecraft:{name}")
            }
        })
        .collect();
    let positions = world.chunks(dim)?;
    type Part = (HashMap<String, AttachRow>, u64);
    let parts: Vec<Vec<Part>> = positions
        .par_iter()
        .map(|&pos| {
            let mut parts: Vec<Part> = full.iter().map(|_| (HashMap::new(), 0)).collect();
            if let Some(chunk) = world.read_chunk(dim, pos)? {
                for (name, part) in full.iter().zip(parts.iter_mut()) {
                    part.1 = count_chunk(&chunk, name, &mut part.0);
                }
            }
            Ok(parts)
        })
        .collect::<Result<_, WorldError>>()?;

    let mut results = Vec::with_capacity(full.len());
    for (k, _) in full.iter().enumerate() {
        let mut result = AttachResult {
            chunks: positions.len(),
            ..AttachResult::default()
        };
        let mut total: HashMap<String, AttachRow> = HashMap::new();
        for chunk_parts in &parts {
            let (rows, skipped) = &chunk_parts[k];
            result.skipped += skipped;
            for (key, row) in rows {
                let entry = total.entry(key.clone()).or_insert_with(|| AttachRow {
                    state: row.state.clone(),
                    ..AttachRow::default()
                });
                entry.cells += row.cells;
                for i in 0..6 {
                    entry.solid[i] += row.solid[i];
                }
            }
        }
        result.rows = total.into_values().collect();
        result
            .rows
            .sort_by(|a, b| b.cells.cmp(&a.cells).then_with(|| a.state.cmp(&b.state)));
        result.checked = result.rows.iter().map(|r| r.cells).sum();
        results.push(result);
    }
    Ok(results)
}

/// The report: a summary, a header and one tab-separated line per state with the share of cells
/// (in percent) that have a solid neighbour on each side.
pub fn table_text(name: &str, result: &AttachResult) -> String {
    let mut out = format!(
        "block  {name}\nchunks  {}\nchecked  {} cells, left out {} cells\n",
        result.chunks, result.checked, result.skipped
    );
    out.push_str("state\tcells");
    for face in Face::ALL {
        out.push('\t');
        out.push_str(face.name());
    }
    out.push('\n');
    for row in &result.rows {
        out.push_str(&format!("{}\t{}", row.state, row.cells));
        for face in Face::ALL {
            out.push_str(&format!("\t{:.1}", row.percent(face)));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use world::{Biomes, ChunkPos, PropValue, Section, SectionLayer};

    fn state(name: &str) -> BlockState {
        BlockState::new(name, vec![])
    }

    /// A chunk of sections -1 and 0 and 1 with `put` blocks (x, world y, z, state) over air.
    fn chunk_with(put: &[(usize, i32, usize, BlockState)]) -> Chunk {
        let sections = (-1..=1i8)
            .map(|sy| {
                let mut palette = vec![state("minecraft:air")];
                let mut indices = vec![0u16; 4096];
                for (x, y, z, s) in put {
                    if y.div_euclid(16) != i32::from(sy) {
                        continue;
                    }
                    let at = palette.iter().position(|p| p == s).unwrap_or_else(|| {
                        palette.push(s.clone());
                        palette.len() - 1
                    });
                    let ly = y.rem_euclid(16) as usize;
                    indices[(ly << 8) | (z << 4) | x] = at as u16;
                }
                Section {
                    y: sy,
                    layers: vec![SectionLayer { palette, indices }],
                }
            })
            .collect();
        Chunk {
            pos: ChunkPos { x: 0, z: 0 },
            dimension: Dimension::Overworld,
            sections,
            biomes: Biomes {
                palette: vec!["unknown".into()],
                columns: vec![0; 256],
            },
        }
    }

    #[test]
    fn counts_solid_sides_per_state() {
        let vine = BlockState::new(
            "minecraft:vine",
            vec![("vine_direction_bits".to_string(), PropValue::Int(1))],
        );
        let stone = state("minecraft:stone");
        let leaves = state("minecraft:oak_leaves");
        let torch = state("minecraft:torch");
        let put = vec![
            (5, 5, 5, vine.clone()),
            // South of the vine: stone; above: leaves; west: a torch (family Torch, not solid).
            (5, 5, 6, stone),
            (5, 6, 5, leaves),
            (4, 5, 5, torch),
            // An edge cell (x = 0) is left out.
            (0, 5, 5, vine),
        ];
        let chunk = chunk_with(&put);
        let mut rows = HashMap::new();
        let skipped = count_chunk(&chunk, "minecraft:vine", &mut rows);
        assert_eq!(skipped, 1);
        assert_eq!(rows.len(), 1);
        let row = &rows["minecraft:vine[vine_direction_bits=1]"];
        assert_eq!(row.cells, 1);
        // Up, Down, North, South, East, West.
        assert_eq!(row.solid, [1, 0, 0, 1, 0, 0]);
        assert_eq!(row.percent(Face::South), 100.0);
    }

    #[test]
    fn a_cell_without_stored_sections_around_it_is_left_out() {
        // The top stored section is 1 (y 16 to 31): a block at y 31 has no stored section above.
        let top = chunk_with(&[(5, 31, 5, state("minecraft:vine"))]);
        let mut rows = HashMap::new();
        assert_eq!(count_chunk(&top, "minecraft:vine", &mut rows), 1);
        assert!(rows.is_empty());
        // Across a section boundary inside the stored range the cell counts.
        let middle = chunk_with(&[(5, 15, 5, state("minecraft:vine"))]);
        assert_eq!(count_chunk(&middle, "minecraft:vine", &mut rows), 0);
        assert_eq!(rows.len(), 1);
    }

    #[test]
    fn table_has_a_header_and_percentages() {
        let result = AttachResult {
            chunks: 2,
            checked: 4,
            skipped: 1,
            rows: vec![AttachRow {
                state: "minecraft:ladder[facing_direction=2]".into(),
                cells: 4,
                solid: [0, 0, 0, 3, 0, 1],
            }],
        };
        assert_eq!(
            table_text("minecraft:ladder", &result),
            "block  minecraft:ladder\nchunks  2\nchecked  4 cells, left out 1 cells\n\
             state\tcells\tup\tdown\tnorth\tsouth\teast\twest\n\
             minecraft:ladder[facing_direction=2]\t4\t0.0\t0.0\t0.0\t75.0\t0.0\t25.0\n"
        );
    }
}
