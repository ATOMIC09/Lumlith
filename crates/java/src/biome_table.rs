//! What is drawn of every biome, for games that have no file for one: games before 1.19.4 have
//! none at all, and a newer biome has none in an older game. The numbers have been the same in
//! every release that has the files, and were measured there.

/// What a biome changes in the colour of a block besides what its climate says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Rule {
    #[default]
    Plain,
    /// The grass is darkened.
    DarkForest,
    /// The grass is the swamps' own.
    Swamp,
}

/// The values of a biome that its colours come from; a colour it does not name is that of its
/// climate on the game's colour map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Biome {
    pub temperature: f32,
    pub downfall: f32,
    pub grass: Option<[u8; 3]>,
    pub foliage: Option<[u8; 3]>,
    pub dry_foliage: Option<[u8; 3]>,
    pub water: [u8; 3],
    pub rule: Rule,
}

/// Biomes that share a value, written after it with spaces between.
type Shared = &'static [(u32, &'static str)];

/// Temperature, downfall and the biomes that have them.
const CLIMATES: &[(f32, f32, &str)] = &[
    (-0.7, 0.9, "frozen_peaks jagged_peaks"),
    (-0.5, 0.4, "snowy_taiga"),
    (-0.3, 0.9, "snowy_slopes"),
    (-0.2, 0.8, "grove"),
    (0.0, 0.0, "ice_caves"),
    (
        0.0,
        0.5,
        "frozen_ocean frozen_river ice_spikes snowy_plains",
    ),
    (0.05, 0.3, "snowy_beach"),
    (
        0.2,
        0.3,
        "stony_shore windswept_forest windswept_gravelly_hills windswept_hills",
    ),
    (0.25, 0.8, "old_growth_spruce_taiga taiga"),
    (0.3, 0.8, "old_growth_pine_taiga"),
    (
        0.5,
        0.5,
        "cold_ocean deep_cold_ocean deep_frozen_ocean deep_lukewarm_ocean deep_ocean end_barrens \
         end_highlands end_midlands lukewarm_ocean lush_caves ocean river small_end_islands \
         the_end the_void warm_ocean",
    ),
    (0.5, 0.8, "cherry_grove meadow"),
    (
        0.6,
        0.6,
        "birch_forest dappled_forest old_growth_birch_forest",
    ),
    (0.7, 0.8, "dark_forest flower_forest forest pale_garden"),
    (
        0.8,
        0.4,
        "beach deep_dark dripstone_caves plains sulfur_caves sunflower_plains",
    ),
    (0.8, 0.9, "mangrove_swamp swamp"),
    (0.9, 1.0, "mushroom_fields"),
    (0.95, 0.8, "sparse_jungle"),
    (0.95, 0.9, "bamboo_jungle jungle"),
    (1.0, 0.3, "stony_peaks"),
    (
        2.0,
        0.0,
        "badlands basalt_deltas crimson_forest desert eroded_badlands nether_wastes savanna \
         savanna_plateau soul_sand_valley warped_forest windswept_savanna wooded_badlands",
    ),
];

/// The water of every biome not in `WATER`.
const USUAL_WATER: u32 = 0x3F76E4;

const WATER: Shared = &[
    (0x0E4ECF, "meadow"),
    (0x14559B, "ice_caves"),
    (0x34BF89, "sulfur_caves"),
    (0x375154, "dappled_forest"),
    (0x3938C9, "deep_frozen_ocean frozen_ocean frozen_river"),
    (0x3A7A6A, "mangrove_swamp"),
    (
        0x3D57D6,
        "cold_ocean deep_cold_ocean snowy_beach snowy_taiga",
    ),
    (0x43D5EE, "warm_ocean"),
    (0x45ADF2, "deep_lukewarm_ocean lukewarm_ocean"),
    (0x5DB7EF, "cherry_grove"),
    (0x617B64, "swamp"),
    (0x76889D, "pale_garden"),
];

const GRASS: Shared = &[
    (0x778272, "pale_garden"),
    (0x90814D, "badlands eroded_badlands wooded_badlands"),
    (0xABA64F, "sulfur_caves"),
    (0xB6DB61, "cherry_grove"),
    (0xDF6827, "dappled_forest"),
];

const FOLIAGE: Shared = &[
    (0x6A7039, "swamp"),
    (0x878D76, "pale_garden"),
    (0x8DB127, "mangrove_swamp"),
    (0x9E814D, "badlands eroded_badlands wooded_badlands"),
    (0xB6DB61, "cherry_grove"),
    (0xE68E30, "dappled_forest"),
];

const DRY_FOLIAGE: Shared = &[
    (0x7B5334, "dark_forest mangrove_swamp swamp"),
    (0x8C3A04, "dappled_forest"),
    (0xA0A69C, "pale_garden"),
];

/// The fog of each biome of the Nether.
pub(crate) const NETHER_FOGS: [(&str, [u8; 3]); 5] = [
    ("nether_wastes", [0x33, 0x08, 0x08]),
    ("soul_sand_valley", [0x1B, 0x47, 0x45]),
    ("crimson_forest", [0x33, 0x03, 0x03]),
    ("warped_forest", [0x1A, 0x05, 0x1A]),
    ("basalt_deltas", [0x68, 0x5F, 0x70]),
];

fn has(names: &str, name: &str) -> bool {
    names.split_ascii_whitespace().any(|n| n == name)
}

fn rgb(number: u32) -> [u8; 3] {
    let [_, r, g, b] = number.to_be_bytes();
    [r, g, b]
}

fn own(table: Shared, name: &str) -> Option<[u8; 3]> {
    let found = table.iter().find(|(_, names)| has(names, name));
    found.map(|&(colour, _)| rgb(colour))
}

/// The names (without `minecraft:`) of all biomes of the table.
pub(crate) fn names() -> impl Iterator<Item = &'static str> {
    CLIMATES
        .iter()
        .flat_map(|(_, _, names)| names.split_ascii_whitespace())
}

/// The values of the biome of this name (without `minecraft:`).
pub(crate) fn biome(name: &str) -> Option<Biome> {
    let &(temperature, downfall, _) = CLIMATES.iter().find(|(_, _, names)| has(names, name))?;
    let rule = match name {
        "dark_forest" => Rule::DarkForest,
        "swamp" | "mangrove_swamp" => Rule::Swamp,
        _ => Rule::Plain,
    };
    Some(Biome {
        temperature,
        downfall,
        grass: own(GRASS, name),
        foliage: own(FOLIAGE, name),
        dry_foliage: own(DRY_FOLIAGE, name),
        water: own(WATER, name).unwrap_or(rgb(USUAL_WATER)),
        rule,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GameFiles;
    use crate::sky::fog;
    use crate::tints::{BIOME_DIR, file_biome};
    use crate::versions::newest;

    #[test]
    fn every_name_once_and_no_colour_for_an_unknown_one() {
        let all: Vec<&str> = names().collect();
        let distinct: std::collections::HashSet<&str> = all.iter().copied().collect();
        assert_eq!((all.len(), distinct.len()), (68, 68));
        for table in [WATER, GRASS, FOLIAGE, DRY_FOLIAGE] {
            for (_, named) in table {
                for name in named.split_ascii_whitespace() {
                    assert!(distinct.contains(name), "{name}");
                }
            }
        }
        assert!(biome("nowhere").is_none());
    }

    #[test]
    #[ignore = "needs an installed game"]
    fn the_table_matches_the_installed_game() {
        let folder = std::env::var_os("LUMLITH_JAVA").expect("LUMLITH_JAVA is set");
        let version = newest(folder.as_ref()).expect("an installed release");
        let game = GameFiles::open(&version.jar).unwrap();
        let mut wrong: Vec<String> = Vec::new();
        let mut seen = 0;
        for path in game.names(BIOME_DIR) {
            let file = path.strip_prefix(BIOME_DIR).unwrap();
            let Some(name) = file.strip_suffix(".json") else {
                continue;
            };
            seen += 1;
            let json = game.json(path).unwrap();
            let found = file_biome(&json);
            if found.is_none() || found != biome(name) {
                wrong.push(format!("{name}: {found:?}, not {:?}", biome(name)));
            }
            let expected = NETHER_FOGS.iter().find(|f| f.0 == name);
            if expected.is_some_and(|f| fog(&json) != Some(f.1)) {
                wrong.push(format!("{name}: fog {:?}", fog(&json)));
            }
        }
        for name in names() {
            if game.json(&format!("{BIOME_DIR}{name}.json")).is_err() {
                wrong.push(format!("{name} has no file"));
            }
        }
        println!(
            "{}: biomes {seen}, differences: {}",
            version.id,
            wrong.len()
        );
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
