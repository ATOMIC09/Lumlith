//! The neighbour pass over a world: for stairs, the corner the rules compute from the
//! neighbouring cells against the corner the game stored; for water and lava, how many cells the
//! rules raise to full height.
//!
//! Only cells inside a chunk are checked (as in `attach`): a cell at the edge of its chunk, or
//! next to a section that is not stored, would need the neighbouring chunk, so it is counted as
//! not checked.

use std::ops::AddAssign;

use rayon::prelude::*;
use world::{BlockState, Chunk, Dimension, WorldError};

use crate::BedrockWorld;
use crate::models::{Cell, Corner, computed_corner, context_of, rule_family, stored_corner};
use blocks::Family;

/// What a palette entry is, for this pass.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Other,
    Stairs,
    Water,
    Lava,
}

fn kind_of(state: &BlockState) -> Kind {
    match rule_family(&state.name) {
        Some(Family::Stairs) => Kind::Stairs,
        Some(Family::Liquid) => {
            if state.name.contains("lava") {
                Kind::Lava
            } else {
                Kind::Water
            }
        }
        _ => Kind::Other,
    }
}

/// The counts of the pass.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NeighbourResult {
    /// Chunks read.
    pub chunks: usize,
    /// Stairs with a stored corner: `stored[stored corner][computed corner]` cells, in
    /// [`Corner::ALL`] order.
    pub stored: [[u64; 5]; 5],
    /// Stairs without a stored corner: cells per computed corner.
    pub unstored: [u64; 5],
    /// Stair cells not checked.
    pub stairs_skipped: u64,
    /// Water cells checked, and raised to full height by the rules.
    pub water: (u64, u64),
    /// Lava cells checked, and raised to full height by the rules.
    pub lava: (u64, u64),
    /// Water and lava cells not checked.
    pub liquid_skipped: u64,
}

impl AddAssign<&NeighbourResult> for NeighbourResult {
    fn add_assign(&mut self, other: &NeighbourResult) {
        self.chunks += other.chunks;
        for i in 0..5 {
            for j in 0..5 {
                self.stored[i][j] += other.stored[i][j];
            }
            self.unstored[i] += other.unstored[i];
        }
        self.stairs_skipped += other.stairs_skipped;
        self.water.0 += other.water.0;
        self.water.1 += other.water.1;
        self.lava.0 += other.lava.0;
        self.lava.1 += other.lava.1;
        self.liquid_skipped += other.liquid_skipped;
    }
}

impl NeighbourResult {
    /// Stairs with a stored corner that were checked.
    pub fn stored_checked(&self) -> u64 {
        self.stored.iter().flatten().sum()
    }

    /// Stairs with a stored corner where the computed corner is the stored one.
    pub fn stored_agreeing(&self) -> u64 {
        (0..5).map(|i| self.stored[i][i]).sum()
    }

    /// The percentage of checked stairs with a stored corner whose computed corner agrees.
    pub fn agreement(&self) -> f64 {
        match self.stored_checked() {
            0 => 0.0,
            n => self.stored_agreeing() as f64 * 100.0 / n as f64,
        }
    }

    /// Stairs without a stored corner that were checked.
    pub fn unstored_checked(&self) -> u64 {
        self.unstored.iter().sum()
    }
}

/// True when the chunk stores the section that holds block y.
fn has_section(chunk: &Chunk, y: i32) -> bool {
    let section = y.div_euclid(16);
    chunk.sections.iter().any(|s| i32::from(s.y) == section)
}

/// The kind of each palette entry.
fn palette_kinds(palette: &[BlockState]) -> Vec<Kind> {
    palette.iter().map(kind_of).collect()
}

/// Counts the stairs and liquids of one chunk.
fn count_chunk(chunk: &Chunk) -> NeighbourResult {
    let mut result = NeighbourResult {
        chunks: 1,
        ..NeighbourResult::default()
    };
    for section in &chunk.sections {
        let Some(layer0) = section.layers.first() else {
            continue;
        };
        let layer1 = section.layers.get(1);
        let kinds0 = palette_kinds(&layer0.palette);
        let kinds1 = layer1.map(|l| palette_kinds(&l.palette));
        let any0 = kinds0.iter().any(|k| *k != Kind::Other);
        let any1 = kinds1
            .as_ref()
            .is_some_and(|k| k.iter().any(|k| matches!(k, Kind::Water | Kind::Lava)));
        if !any0 && !any1 {
            continue;
        }
        for ly in 0..16usize {
            let y = 16 * i32::from(section.y) + ly as i32;
            for z in 0..16usize {
                for x in 0..16usize {
                    let at = (ly << 8) | (z << 4) | x;
                    let index0 = if layer0.indices.is_empty() {
                        0
                    } else {
                        layer0.indices[at] as usize
                    };
                    let kind0 = kinds0[index0];
                    let (kind1, index1) = match (layer1, &kinds1) {
                        (Some(l), Some(k)) => {
                            let i = if l.indices.is_empty() {
                                0
                            } else {
                                l.indices[at] as usize
                            };
                            (k[i], i)
                        }
                        _ => (Kind::Other, 0),
                    };
                    let liquid1 = matches!(kind1, Kind::Water | Kind::Lava);
                    if kind0 == Kind::Other && !liquid1 {
                        continue;
                    }
                    let inside = (1..=14).contains(&x)
                        && (1..=14).contains(&z)
                        && has_section(chunk, y + 1)
                        && has_section(chunk, y - 1);
                    // Layer 0 holds the liquid of the cell, else layer 1.
                    let liquid = match kind0 {
                        Kind::Water | Kind::Lava => Some((kind0, &layer0.palette[index0])),
                        _ if liquid1 => layer1.map(|l| (kind1, &l.palette[index1])),
                        _ => None,
                    };
                    if !inside {
                        result.stairs_skipped += u64::from(kind0 == Kind::Stairs);
                        result.liquid_skipped += u64::from(liquid.is_some());
                        continue;
                    }
                    let lookup = |dx: i32, dy: i32, dz: i32| -> Cell<'_> {
                        let (cx, cz) = ((x as i32 + dx) as usize, (z as i32 + dz) as usize);
                        [
                            chunk.block(0, cx, y + dy, cz),
                            chunk.block(1, cx, y + dy, cz),
                        ]
                    };
                    if kind0 == Kind::Stairs {
                        let state = &layer0.palette[index0];
                        let computed = computed_corner(state, &lookup).index();
                        match stored_corner(state) {
                            Some(stored) => result.stored[stored.index()][computed] += 1,
                            None => result.unstored[computed] += 1,
                        }
                    }
                    if let Some((kind, state)) = liquid {
                        let raised = u64::from(context_of(state, &lookup) != 0);
                        let counts = if kind == Kind::Lava {
                            &mut result.lava
                        } else {
                            &mut result.water
                        };
                        counts.0 += 1;
                        counts.1 += raised;
                    }
                }
            }
        }
    }
    result
}

/// Runs the pass over every chunk of `dim`, in parallel.
pub fn run(world: &BedrockWorld, dim: Dimension) -> Result<NeighbourResult, WorldError> {
    use world::WorldSource;
    let positions = world.chunks(dim)?;
    let parts: Vec<NeighbourResult> = positions
        .par_iter()
        .map(|&pos| {
            Ok(match world.read_chunk(dim, pos)? {
                Some(chunk) => count_chunk(&chunk),
                None => NeighbourResult::default(),
            })
        })
        .collect::<Result<_, WorldError>>()?;
    let mut total = NeighbourResult {
        chunks: positions.len(),
        ..NeighbourResult::default()
    };
    for part in &parts {
        let mut part = part.clone();
        part.chunks = 0;
        total += &part;
    }
    Ok(total)
}

/// The report, as tab-separated lines.
pub fn table_text(result: &NeighbourResult) -> String {
    let corners = || Corner::ALL.iter().map(|c| c.name());
    let mut out = format!("chunks\t{}\n", result.chunks);
    out.push_str(&format!(
        "stairs with a stored corner\t{} cells checked\n",
        result.stored_checked()
    ));
    out.push_str("stored (rows) by computed (columns), cells\n");
    out.push_str("stored");
    for name in corners() {
        out.push_str(&format!("\t{name}"));
    }
    out.push('\n');
    for (corner, row) in Corner::ALL.iter().zip(&result.stored) {
        out.push_str(corner.name());
        for n in row {
            out.push_str(&format!("\t{n}"));
        }
        out.push('\n');
    }
    out.push_str(&format!(
        "agreement\t{:.2}% ({} of {} cells)\n",
        result.agreement(),
        result.stored_agreeing(),
        result.stored_checked()
    ));
    out.push_str(&format!(
        "stairs without a stored corner\t{} cells checked\n",
        result.unstored_checked()
    ));
    out.push_str("computed corner, cells\n");
    for (corner, n) in Corner::ALL.iter().zip(&result.unstored) {
        out.push_str(&format!("{}\t{n}\n", corner.name()));
    }
    out.push_str(&format!(
        "stairs not checked\t{} cells\n",
        result.stairs_skipped
    ));
    for (name, (checked, raised)) in [("water", result.water), ("lava", result.lava)] {
        out.push_str(&format!(
            "{name}\t{checked} cells checked, {raised} raised to full height\n"
        ));
    }
    out.push_str(&format!(
        "water and lava not checked\t{} cells\n",
        result.liquid_skipped
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use world::{Biomes, ChunkPos, PropValue, Section, SectionLayer};

    fn state(name: &str, props: Vec<(&str, PropValue)>) -> BlockState {
        BlockState::new(
            name,
            props.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        )
    }

    fn stairs(direction: i32, corner: Option<&str>) -> BlockState {
        let mut props = vec![
            ("weirdo_direction", PropValue::Int(direction)),
            ("upside_down_bit", PropValue::Bool(false)),
        ];
        if let Some(c) = corner {
            props.push(("minecraft:corner", PropValue::Str(c.to_string())));
        }
        state("minecraft:oak_stairs", props)
    }

    /// A chunk of sections -1, 0 and 1 with `put` blocks (x, world y, z, layer, state) over air.
    fn chunk_with(put: &[(usize, i32, usize, usize, BlockState)]) -> Chunk {
        let sections = (-1..=1i8)
            .map(|sy| {
                let layers = (0..2usize)
                    .map(|layer| {
                        let mut palette = vec![state("minecraft:air", vec![])];
                        let mut indices = vec![0u16; 4096];
                        for (x, y, z, l, s) in put {
                            if *l != layer || y.div_euclid(16) != i32::from(sy) {
                                continue;
                            }
                            let at = palette.iter().position(|p| p == s).unwrap_or_else(|| {
                                palette.push(s.clone());
                                palette.len() - 1
                            });
                            let ly = y.rem_euclid(16) as usize;
                            indices[(ly << 8) | (z << 4) | x] = at as u16;
                        }
                        SectionLayer { palette, indices }
                    })
                    .collect();
                Section { y: sy, layers }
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
    fn counts_stair_corners_and_raised_liquids() {
        let water = state("minecraft:water", vec![]);
        let lava = state("minecraft:flowing_lava", vec![]);
        let put = vec![
            // Ours rises east; the cell to the east rises north: outer left. Stored: none.
            (5, 5, 5, 0, stairs(0, Some("none"))),
            (6, 5, 5, 0, stairs(3, None)),
            // A stored corner that agrees with the computed one (nothing around it).
            (10, 5, 10, 0, stairs(1, Some("none"))),
            // An edge cell is not checked.
            (0, 5, 5, 0, stairs(0, None)),
            // Water under water (layer 0), water under water in layer 1 of a slab, lava under lava.
            (3, 3, 3, 0, water.clone()),
            (3, 4, 3, 0, water.clone()),
            (8, 3, 8, 0, water.clone()),
            (8, 4, 8, 0, state("minecraft:oak_slab", vec![])),
            (8, 4, 8, 1, water.clone()),
            (12, 3, 12, 0, lava.clone()),
            (12, 4, 12, 0, lava),
            // Water in layer 1 of the cell with water in layer 0: one liquid, counted once.
            (14, 9, 14, 0, water.clone()),
            (14, 9, 14, 1, water.clone()),
            // A liquid at the edge is not checked.
            (0, 9, 9, 0, water),
        ];
        let chunk = chunk_with(&put);
        let r = count_chunk(&chunk);
        // Stored corners: the first stair computes outer_left, the second none.
        let mut stored = [[0u64; 5]; 5];
        stored[Corner::None.index()][Corner::OuterLeft.index()] = 1;
        stored[Corner::None.index()][Corner::None.index()] = 1;
        assert_eq!(r.stored, stored);
        let mut unstored = [0u64; 5];
        // The stair at x 6 rises north; the stair to its west rises east, which is not across.
        unstored[Corner::None.index()] = 1;
        assert_eq!(r.unstored, unstored);
        assert_eq!(r.stairs_skipped, 1);
        assert_eq!(r.stored_checked(), 2);
        assert_eq!(r.agreement(), 50.0);
        // Water: the cell (3,3,3) has water above and is raised; (3,4,3) has air above; (8,3,8)
        // has a slab above with water in its layer 1 and is raised; (8,4,8) holds water in
        // layer 1 with air above; (14,9,14) is one liquid with air above.
        assert_eq!(r.water, (5, 2));
        assert_eq!(r.lava, (2, 1));
        assert_eq!(r.liquid_skipped, 1);
    }

    #[test]
    fn results_add_and_the_report_has_every_number() {
        let mut a = NeighbourResult {
            chunks: 1,
            ..NeighbourResult::default()
        };
        a.stored[1][2] = 3;
        a.stored[0][0] = 7;
        a.unstored[4] = 2;
        a.water = (10, 4);
        a.liquid_skipped = 5;
        let mut total = NeighbourResult::default();
        total += &a;
        total += &a;
        assert_eq!(total.chunks, 2);
        assert_eq!(total.stored[1][2], 6);
        assert_eq!(total.water, (20, 8));
        assert_eq!(total.stored_checked(), 20);
        assert_eq!(total.stored_agreeing(), 14);
        let text = table_text(&a);
        assert!(text.contains("stored\tnone\touter_left\touter_right\tinner_left\tinner_right\n"));
        assert!(text.contains("none\t7\t0\t0\t0\t0\n"));
        assert!(text.contains("outer_left\t0\t0\t3\t0\t0\n"));
        assert!(text.contains("agreement\t70.00% (7 of 10 cells)\n"));
        assert!(text.contains("inner_right\t2\n"));
        assert!(text.contains("water\t10 cells checked, 4 raised to full height\n"));
        assert!(text.contains("water and lava not checked\t5 cells\n"));
    }
}
