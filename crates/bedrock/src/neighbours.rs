//! The neighbour pass over a world: for stairs, the corner the rules compute from the
//! neighbouring cells against the corner the game stored; for water and lava, how many cells the
//! rules raise to full height; for fences, panes and bars, the connections the rules compute
//! against the ones the game stored; for fence gates, which sides have a fence or wall.
//!
//! Only cells inside a chunk are checked (as in `attach`): a cell at the edge of its chunk, or
//! next to a section that is not stored, would need the neighbouring chunk, so it is counted as
//! not checked.

use std::collections::{BTreeMap, HashMap};
use std::ops::AddAssign;

use rayon::prelude::*;
use world::{BlockState, Chunk, Dimension, WorldError};

use crate::BedrockWorld;
use crate::models::{
    Cell, Corner, computed_connections, computed_corner, context_of, gate_direction, rule_family,
    stored_connections, stored_corner,
};
use blocks::Family;

/// What a palette entry is, for this pass.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Other,
    Stairs,
    Water,
    Lava,
    Fence,
    Pane,
    Gate,
}

fn kind_of(state: &BlockState) -> Kind {
    match rule_family(&state.name) {
        Some(Family::Stairs) => Kind::Stairs,
        Some(Family::Fence) => Kind::Fence,
        Some(Family::PaneBars) => Kind::Pane,
        Some(Family::FenceGate) => Kind::Gate,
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

/// The sides of a connection check, in the order of the stored properties.
const SIDES: [(i32, i32); 4] = [(0, -1), (0, 1), (1, 0), (-1, 0)];

/// The names of [`SIDES`].
const SIDE_NAMES: [&str; 4] = ["north", "south", "east", "west"];

/// The counts for fences, or for panes and bars.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConnectionCounts {
    /// Cells that store their connections and were checked.
    pub cells: u64,
    /// Sides (four per cell) where the computed connection is the stored one.
    pub sides_agreeing: u64,
    /// Cells where all four sides agree.
    pub cells_agreeing: u64,
    /// Sides that disagree, by neighbour name (without `minecraft:`), stored and computed value.
    pub disagreements: HashMap<(String, bool, bool), u64>,
    /// Cells that store no connections: cells per number of computed connections (0 to 4).
    pub unstored: [u64; 5],
    /// Cells not checked (at the edge of their chunk).
    pub skipped: u64,
}

impl AddAssign<&ConnectionCounts> for ConnectionCounts {
    fn add_assign(&mut self, other: &ConnectionCounts) {
        self.cells += other.cells;
        self.sides_agreeing += other.sides_agreeing;
        self.cells_agreeing += other.cells_agreeing;
        for (key, n) in &other.disagreements {
            *self.disagreements.entry(key.clone()).or_insert(0) += n;
        }
        for i in 0..5 {
            self.unstored[i] += other.unstored[i];
        }
        self.skipped += other.skipped;
    }
}

impl ConnectionCounts {
    /// The percentage of checked sides where the computed connection is the stored one.
    pub fn side_agreement(&self) -> f64 {
        match self.cells {
            0 => 0.0,
            n => self.sides_agreeing as f64 * 100.0 / (4 * n) as f64,
        }
    }

    /// The percentage of checked cells where all four sides agree.
    pub fn cell_agreement(&self) -> f64 {
        match self.cells {
            0 => 0.0,
            n => self.cells_agreeing as f64 * 100.0 / n as f64,
        }
    }

    /// Cells without stored connections that were checked.
    pub fn unstored_checked(&self) -> u64 {
        self.unstored.iter().sum()
    }

    /// The `n` neighbour names with most disagreeing sides: name, all its disagreeing sides, those
    /// stored connected but computed not, and those stored not connected but computed connected.
    /// Most first; ties by name.
    pub fn top_disagreements(&self, n: usize) -> Vec<(String, u64, u64, u64)> {
        let mut by_name: HashMap<&str, (u64, u64)> = HashMap::new();
        for ((name, stored, _), count) in &self.disagreements {
            let entry = by_name.entry(name).or_insert((0, 0));
            if *stored {
                entry.0 += count;
            } else {
                entry.1 += count;
            }
        }
        let mut list: Vec<(String, u64, u64, u64)> = by_name
            .into_iter()
            .map(|(name, (missed, extra))| (name.to_string(), missed + extra, missed, extra))
            .collect();
        list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        list.truncate(n);
        list
    }

    /// Records one checked cell with stored connections.
    fn add_stored(&mut self, stored: [bool; 4], computed: [bool; 4], names: [&str; 4]) {
        self.cells += 1;
        let mut all = true;
        for i in 0..4 {
            if stored[i] == computed[i] {
                self.sides_agreeing += 1;
            } else {
                all = false;
                *self
                    .disagreements
                    .entry((names[i].to_string(), stored[i], computed[i]))
                    .or_insert(0) += 1;
            }
        }
        self.cells_agreeing += u64::from(all);
    }
}

/// The counts for the fence gates of one `direction` value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GateCounts {
    /// Gates checked.
    pub cells: u64,
    /// Per side (north, south, east, west): gates with a fence or wall on that side.
    pub with_fence_or_wall: [u64; 4],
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
    /// Fences.
    pub fences: ConnectionCounts,
    /// Panes and bars.
    pub panes: ConnectionCounts,
    /// Fence gates by `direction` value.
    pub gates: BTreeMap<i32, GateCounts>,
    /// Fence gates not checked.
    pub gates_skipped: u64,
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
        self.fences += &other.fences;
        self.panes += &other.panes;
        for (direction, counts) in &other.gates {
            let mine = self.gates.entry(*direction).or_default();
            mine.cells += counts.cells;
            for i in 0..4 {
                mine.with_fence_or_wall[i] += counts.with_fence_or_wall[i];
            }
        }
        self.gates_skipped += other.gates_skipped;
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

/// The name of a block without `minecraft:`.
fn short(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// Counts one fence, pane, bars or fence gate cell. `inside` is false at the edge of the chunk.
fn count_connections<'a>(
    result: &mut NeighbourResult,
    kind: Kind,
    state: &BlockState,
    inside: bool,
    lookup: &dyn Fn(i32, i32, i32) -> Cell<'a>,
) {
    if !inside {
        match kind {
            Kind::Fence => result.fences.skipped += 1,
            Kind::Pane => result.panes.skipped += 1,
            _ => result.gates_skipped += 1,
        }
        return;
    }
    let neighbours = SIDES.map(|(dx, dz)| lookup(dx, 0, dz)[0]);
    if kind == Kind::Gate {
        let counts = result.gates.entry(gate_direction(state)).or_default();
        counts.cells += 1;
        for (i, other) in neighbours.iter().enumerate() {
            let near = other.is_some_and(|s| {
                matches!(rule_family(&s.name), Some(Family::Fence | Family::Wall))
            });
            counts.with_fence_or_wall[i] += u64::from(near);
        }
        return;
    }
    let counts = if kind == Kind::Fence {
        &mut result.fences
    } else {
        &mut result.panes
    };
    let computed = computed_connections(state, lookup);
    match stored_connections(state) {
        Some(stored) => {
            let names = neighbours.map(|s| s.map_or("air", |s| short(&s.name)));
            counts.add_stored(stored, computed, names);
        }
        None => {
            let n = computed.iter().filter(|c| **c).count();
            counts.unstored[n] += 1;
        }
    }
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
                    let inside_xz = (1..=14).contains(&x) && (1..=14).contains(&z);
                    let lookup = |dx: i32, dy: i32, dz: i32| -> Cell<'_> {
                        let (cx, cz) = ((x as i32 + dx) as usize, (z as i32 + dz) as usize);
                        [
                            chunk.block(0, cx, y + dy, cz),
                            chunk.block(1, cx, y + dy, cz),
                        ]
                    };
                    // Fences and gates only look at the four sides in the same section.
                    if matches!(kind0, Kind::Fence | Kind::Pane | Kind::Gate) {
                        let state = &layer0.palette[index0];
                        count_connections(&mut result, kind0, state, inside_xz, &lookup);
                    }
                    let inside =
                        inside_xz && has_section(chunk, y + 1) && has_section(chunk, y - 1);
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
    for (label, counts) in [
        ("fences", &result.fences),
        ("panes and bars", &result.panes),
    ] {
        push_connections(&mut out, label, counts);
    }
    push_gates(&mut out, result);
    out
}

/// The share of `part` in `whole`, as a percentage (0 for an empty whole).
fn percent(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 * 100.0 / whole as f64
    }
}

/// The lines for one of fences, or panes and bars.
fn push_connections(out: &mut String, label: &str, counts: &ConnectionCounts) {
    out.push_str(&format!(
        "{label} with stored connections\t{} cells checked\n",
        counts.cells
    ));
    out.push_str(&format!(
        "sides agreeing\t{:.2}% ({} of {} sides)\n",
        counts.side_agreement(),
        counts.sides_agreeing,
        4 * counts.cells
    ));
    out.push_str(&format!(
        "cells agreeing on all four sides\t{:.2}% ({} of {} cells)\n",
        counts.cell_agreement(),
        counts.cells_agreeing,
        counts.cells
    ));
    out.push_str(
        "neighbour names in disagreements\tsides\tstored but not computed\tcomputed but not stored\n",
    );
    for (name, total, missed, extra) in counts.top_disagreements(10) {
        out.push_str(&format!("{name}\t{total}\t{missed}\t{extra}\n"));
    }
    out.push_str(&format!(
        "{label} without stored connections\t{} cells checked\n",
        counts.unstored_checked()
    ));
    out.push_str("computed connections, cells\n");
    for (n, cells) in counts.unstored.iter().enumerate() {
        out.push_str(&format!("{n}\t{cells}\n"));
    }
    out.push_str(&format!("{label} not checked\t{} cells\n", counts.skipped));
}

/// The lines for the fence gates.
fn push_gates(out: &mut String, result: &NeighbourResult) {
    let checked: u64 = result.gates.values().map(|c| c.cells).sum();
    out.push_str(&format!("fence gates\t{checked} cells checked\n"));
    out.push_str("direction\tcells\tshare of cells with a fence or wall on each side\n");
    for (direction, counts) in &result.gates {
        out.push_str(&format!("{direction}\t{}", counts.cells));
        for (name, n) in SIDE_NAMES.iter().zip(counts.with_fence_or_wall) {
            out.push_str(&format!("\t{name} {:.2}%", percent(n, counts.cells)));
        }
        out.push('\n');
    }
    out.push_str(&format!(
        "fence gates not checked\t{} cells\n",
        result.gates_skipped
    ));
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

    fn connections(fence: &str, sides: [bool; 4]) -> BlockState {
        let keys = [
            "minecraft:connection_north",
            "minecraft:connection_south",
            "minecraft:connection_east",
            "minecraft:connection_west",
        ];
        state(
            fence,
            keys.into_iter()
                .zip(sides)
                .map(|(k, on)| (k, PropValue::Bool(on)))
                .collect(),
        )
    }

    fn gate(direction: i32) -> BlockState {
        state(
            "minecraft:oak_fence_gate",
            vec![("direction", PropValue::Int(direction))],
        )
    }

    #[test]
    fn counts_fence_pane_and_gate_connections() {
        let fence = state("minecraft:oak_fence", vec![]);
        let stone = state("minecraft:stone", vec![]);
        let put = vec![
            // Stored north connection, stone to the north: agrees.
            (
                5,
                5,
                5,
                0,
                connections("minecraft:oak_fence", [true, false, false, false]),
            ),
            (5, 5, 4, 0, stone.clone()),
            // Stored east connection, but stairs to the east: stored and not computed.
            (
                10,
                5,
                10,
                0,
                connections("minecraft:oak_fence", [false, false, true, false]),
            ),
            (11, 5, 10, 0, state("minecraft:quartz_stairs", vec![])),
            // Nothing stored on any side, stone to the south: computed and not stored.
            (3, 5, 10, 0, connections("minecraft:oak_fence", [false; 4])),
            (3, 5, 11, 0, stone),
            // Two fences without stored connections, side by side: one connection each.
            (7, 5, 7, 0, fence.clone()),
            (8, 5, 7, 0, fence.clone()),
            // A fence at the edge of the chunk is not checked.
            (0, 5, 5, 0, fence),
            // Panes without stored connections: pane beside bars, one connection each.
            (12, 8, 3, 0, state("minecraft:glass_pane", vec![])),
            (13, 8, 3, 0, state("minecraft:iron_bars", vec![])),
            // A pane with stored connections that agree (all four absent), and one that does not.
            (3, 8, 3, 0, connections("minecraft:glass_pane", [false; 4])),
            (
                12,
                8,
                12,
                0,
                connections("minecraft:glass_pane", [false, true, false, false]),
            ),
            // A gate facing west with a fence to the north and a wall to the south; one with
            // nothing around it; one at the edge.
            (5, 5, 12, 0, gate(1)),
            (5, 5, 11, 0, state("minecraft:birch_fence", vec![])),
            (5, 5, 13, 0, state("minecraft:cobblestone_wall", vec![])),
            (9, 12, 12, 0, gate(0)),
            (15, 12, 12, 0, gate(0)),
        ];
        let chunk = chunk_with(&put);
        let r = count_chunk(&chunk);

        let f = &r.fences;
        // Stored: the first two fences and the third, whose stone to the south (3,5,11) is a
        // fence-joining neighbour; (5,5,4) and (3,5,11) are blocks, not fences.
        assert_eq!(f.cells, 3);
        assert_eq!(f.sides_agreeing, 12 - 2);
        assert_eq!(f.cells_agreeing, 1);
        let top = f.top_disagreements(10);
        assert_eq!(
            top,
            vec![
                ("quartz_stairs".to_string(), 1, 1, 0),
                ("stone".to_string(), 1, 0, 1),
            ]
        );
        // Unstored fences: the two side by side have one connection each, and the fence (5,5,11)
        // has the gate to the south, which runs along z (facing west): it joins on that side.
        assert_eq!(f.unstored[1], 3);
        assert_eq!(f.unstored_checked(), 3);
        assert_eq!(f.skipped, 1);
        assert!((f.side_agreement() - 10.0 * 100.0 / 12.0).abs() < 1e-9);

        let p = &r.panes;
        assert_eq!(p.cells, 2);
        assert_eq!(p.cells_agreeing, 1);
        assert_eq!(p.sides_agreeing, 7);
        assert_eq!(p.unstored[1], 2);
        assert_eq!(p.skipped, 0);

        // Gates: facing west the gate runs along z, with the fence north and the wall south.
        let west = r.gates[&1];
        assert_eq!(west.cells, 1);
        assert_eq!(west.with_fence_or_wall, [1, 1, 0, 0]);
        let south = r.gates[&0];
        assert_eq!(south.cells, 1);
        assert_eq!(south.with_fence_or_wall, [0; 4]);
        assert_eq!(r.gates_skipped, 1);
    }

    #[test]
    fn connection_counts_add_and_the_report_lists_them() {
        let mut a = NeighbourResult::default();
        a.fences.cells = 4;
        a.fences.sides_agreeing = 15;
        a.fences.cells_agreeing = 3;
        a.fences
            .disagreements
            .insert(("stone".to_string(), false, true), 1);
        a.fences.unstored = [1, 2, 3, 4, 5];
        a.panes.cells = 2;
        a.gates.insert(
            2,
            GateCounts {
                cells: 8,
                with_fence_or_wall: [0, 0, 8, 4],
            },
        );
        a.gates_skipped = 3;
        let mut total = NeighbourResult::default();
        total += &a;
        total += &a;
        assert_eq!(total.fences.cells, 8);
        assert_eq!(
            total.fences.disagreements[&("stone".to_string(), false, true)],
            2
        );
        assert_eq!(total.fences.unstored, [2, 4, 6, 8, 10]);
        assert_eq!(total.gates[&2].with_fence_or_wall, [0, 0, 16, 8]);
        assert_eq!(total.gates_skipped, 6);
        let text = table_text(&a);
        assert!(text.contains("fences with stored connections\t4 cells checked\n"));
        assert!(text.contains("sides agreeing\t93.75% (15 of 16 sides)\n"));
        assert!(text.contains("cells agreeing on all four sides\t75.00% (3 of 4 cells)\n"));
        assert!(text.contains("stone\t1\t0\t1\n"));
        assert!(text.contains("fences without stored connections\t15 cells checked\n"));
        assert!(text.contains("4\t5\n"));
        assert!(text.contains("panes and bars with stored connections\t2 cells checked\n"));
        assert!(text.contains("fence gates\t8 cells checked\n"));
        assert!(text.contains("2\t8\tnorth 0.00%\tsouth 0.00%\teast 100.00%\twest 50.00%\n"));
        assert!(text.contains("fence gates not checked\t3 cells\n"));
    }
}
