//! The biomes of a chunk and the numbers they are known by.

/// Marks a cell without a known biome.
const NONE: u16 = u16::MAX;

/// Today's names of the biome numbers that worlds before 1.18 hold.
const NUMBERED: &[(i32, &str)] = &[
    (0, "ocean"),
    (1, "plains"),
    (2, "desert"),
    (3, "windswept_hills"),
    (4, "forest"),
    (5, "taiga"),
    (6, "swamp"),
    (7, "river"),
    (8, "nether_wastes"),
    (9, "the_end"),
    (10, "frozen_ocean"),
    (11, "frozen_river"),
    (12, "snowy_plains"),
    (13, "snowy_plains"),
    (14, "mushroom_fields"),
    (15, "mushroom_fields"),
    (16, "beach"),
    (17, "desert"),
    (18, "forest"),
    (19, "taiga"),
    (20, "windswept_hills"),
    (21, "jungle"),
    (22, "jungle"),
    (23, "sparse_jungle"),
    (24, "deep_ocean"),
    (25, "stony_shore"),
    (26, "snowy_beach"),
    (27, "birch_forest"),
    (28, "birch_forest"),
    (29, "dark_forest"),
    (30, "snowy_taiga"),
    (31, "snowy_taiga"),
    (32, "old_growth_pine_taiga"),
    (33, "old_growth_pine_taiga"),
    (34, "windswept_forest"),
    (35, "savanna"),
    (36, "savanna_plateau"),
    (37, "badlands"),
    (38, "wooded_badlands"),
    (39, "badlands"),
    (40, "small_end_islands"),
    (41, "end_midlands"),
    (42, "end_highlands"),
    (43, "end_barrens"),
    (44, "warm_ocean"),
    (45, "lukewarm_ocean"),
    (46, "cold_ocean"),
    (47, "warm_ocean"),
    (48, "deep_lukewarm_ocean"),
    (49, "deep_cold_ocean"),
    (50, "deep_frozen_ocean"),
    (127, "the_void"),
    (129, "sunflower_plains"),
    (130, "desert"),
    (131, "windswept_gravelly_hills"),
    (132, "flower_forest"),
    (133, "taiga"),
    (134, "swamp"),
    (140, "ice_spikes"),
    (149, "jungle"),
    (151, "sparse_jungle"),
    (155, "old_growth_birch_forest"),
    (156, "old_growth_birch_forest"),
    (157, "dark_forest"),
    (158, "snowy_taiga"),
    (160, "old_growth_spruce_taiga"),
    (161, "old_growth_spruce_taiga"),
    (162, "windswept_gravelly_hills"),
    (163, "windswept_savanna"),
    (164, "windswept_savanna"),
    (165, "eroded_badlands"),
    (166, "wooded_badlands"),
    (167, "badlands"),
    (168, "bamboo_jungle"),
    (169, "bamboo_jungle"),
    (170, "soul_sand_valley"),
    (171, "crimson_forest"),
    (172, "warped_forest"),
    (173, "basalt_deltas"),
    (174, "dripstone_caves"),
    (175, "lush_caves"),
];

/// Today's name (without `minecraft:`) of a biome number of a world before 1.18.
pub(crate) fn name_of_number(number: i32) -> Option<&'static str> {
    let at = NUMBERED.binary_search_by_key(&number, |(n, _)| *n).ok()?;
    Some(NUMBERED[at].1)
}

/// The id of a biome: a hash of its name, so that it stays the same when the game gets new
/// biomes and caches stay right. Never 0xFFFF.
pub fn id_of(name: &str) -> u16 {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    let hash = name.bytes().fold(0x811C_9DC5u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    (((hash >> 16) ^ hash) as u16).min(NONE - 1)
}

/// How the cells are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    /// 256 columns, index `(z << 4) | x`.
    Columns,
    /// Layers of 4 x 4 cells of 4 blocks a side, index `(z << 2) | x`; `bottom` is the height
    /// of the lowest layer in cells.
    Cells { bottom: i32 },
    /// The sections of `ChunkBiomes::sections`; `cells` is empty.
    Sections,
}

/// The biomes of one section: indices into the names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SectionBiomes {
    One(u16),
    /// 64 cells of 4 blocks a side, index `(y << 4) | (z << 2) | x`, or one for every block,
    /// index `(y << 8) | (z << 4) | x`.
    Many(Box<[u16]>),
}

impl SectionBiomes {
    /// The index at a block of the section.
    fn at(&self, x: usize, y: usize, z: usize) -> u16 {
        match self {
            SectionBiomes::One(index) => *index,
            SectionBiomes::Many(cells) if cells.len() == 64 => {
                cells[(y / 4) << 4 | (z / 4) << 2 | (x / 4)]
            }
            SectionBiomes::Many(cells) => cells[y << 8 | z << 4 | x],
        }
    }
}

/// The biomes of one chunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChunkBiomes {
    names: Vec<String>,
    form: Form,
    /// Indices into `names`, or `NONE`.
    cells: Vec<u16>,
    /// The stored sections by their height, lowest first.
    sections: Vec<(i32, SectionBiomes)>,
}

impl ChunkBiomes {
    pub(crate) fn none() -> ChunkBiomes {
        ChunkBiomes {
            names: Vec::new(),
            form: Form::Columns,
            cells: Vec::new(),
            sections: Vec::new(),
        }
    }

    /// `cells` has 256 entries.
    pub(crate) fn columns(names: Vec<String>, cells: Vec<u16>) -> ChunkBiomes {
        ChunkBiomes {
            names,
            form: Form::Columns,
            cells,
            sections: Vec::new(),
        }
    }

    /// `cells` has 16 entries for every layer, lowest first.
    pub(crate) fn cells(names: Vec<String>, bottom: i32, cells: Vec<u16>) -> ChunkBiomes {
        ChunkBiomes {
            names,
            form: Form::Cells { bottom },
            cells,
            sections: Vec::new(),
        }
    }

    /// The sections from 1.18 on; `sections` must not be empty.
    pub(crate) fn sections(
        names: Vec<String>,
        mut sections: Vec<(i32, SectionBiomes)>,
    ) -> ChunkBiomes {
        sections.sort_by_key(|(y, _)| *y);
        sections.dedup_by_key(|(y, _)| *y);
        ChunkBiomes {
            names,
            form: Form::Sections,
            cells: Vec::new(),
            sections,
        }
    }

    /// The distinct biome names the chunk stores.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    fn name_at(&self, x: usize, y: i32, z: usize) -> Option<&str> {
        let (x, z) = (x & 15, z & 15);
        let at = match self.form {
            Form::Sections => return self.names.get(self.index_at(x, y, z)).map(String::as_str),
            Form::Columns => (z << 4) | x,
            Form::Cells { bottom } => {
                let layers = (self.cells.len() / 16) as i32;
                let layer = (y.div_euclid(4) - bottom).clamp(0, (layers - 1).max(0));
                layer as usize * 16 + ((z / 4) << 2 | (x / 4))
            }
        };
        let index = usize::from(*self.cells.get(at)?);
        self.names.get(index).map(String::as_str)
    }

    /// The index of the name at a block, from the stored sections.
    fn index_at(&self, x: usize, y: i32, z: usize) -> usize {
        let target = y.div_euclid(16);
        let sections = &self.sections;
        // A section that is not stored takes the nearest stored blocks, the lower when two are
        // as near.
        let at = match sections.binary_search_by_key(&target, |(y, _)| *y) {
            Ok(at) => at,
            Err(0) => 0,
            Err(above) if above == sections.len() => above - 1,
            Err(above) if target - sections[above - 1].0 <= sections[above].0 - target => above - 1,
            Err(above) => above,
        };
        let Some((stored, biomes)) = sections.get(at) else {
            return usize::from(NONE);
        };
        let local = match stored.cmp(&target) {
            std::cmp::Ordering::Less => 15,
            std::cmp::Ordering::Equal => y.rem_euclid(16) as usize,
            std::cmp::Ordering::Greater => 0,
        };
        usize::from(biomes.at(x, local, z))
    }

    /// The id of the biome at local column (x, z) and world height y; outside the stored range
    /// the nearest stored cell answers.
    pub fn id_at(&self, x: usize, y: i32, z: usize) -> Option<i32> {
        self.name_at(x, y, z).map(|n| i32::from(id_of(n)))
    }

    /// The biomes of the lowest stored cells for every column; columns without a known biome
    /// are plains.
    pub(crate) fn lowest(&self) -> world::Biomes {
        let mut palette: Vec<String> = Vec::new();
        let columns = (0..256)
            .map(|i| {
                let name = self
                    .name_at(i & 15, i32::MIN / 2, i >> 4)
                    .unwrap_or("minecraft:plains");
                let at = palette.iter().position(|p| p == name).unwrap_or_else(|| {
                    palette.push(name.to_owned());
                    palette.len() - 1
                });
                at as u16
            })
            .collect();
        world::Biomes { palette, columns }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn ids_of_the_known_names_differ() {
        let mut seen = HashMap::new();
        for (number, name) in NUMBERED {
            assert_eq!(name_of_number(*number), Some(*name));
            let id = id_of(name);
            assert_ne!(id, NONE);
            if let Some(other) = seen.insert(id, *name) {
                assert_eq!(other, *name, "both have id {id}");
            }
        }
        assert_eq!(id_of("minecraft:plains"), id_of("plains"));
    }
}
