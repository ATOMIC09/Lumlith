//! The names the installed game gives blocks and biomes, written as the window writes names.

use std::collections::HashMap;

use serde_json::Value;
use world::BlockState;

use crate::biome_table;
use crate::biomes::id_of;
use crate::files::GameFiles;
use crate::renamed::older_name;
use crate::tints::BIOME_DIR;

/// The words of names that keep their capital after the first word.
const PROPER: [&str; 2] = ["End", "Nether"];

/// The names of blocks and biomes for people.
pub struct Names {
    /// Keyed by the id without `minecraft:`.
    blocks: HashMap<String, String>,
    /// Keyed by biome id.
    biomes: HashMap<i32, String>,
    /// The name of each biome file, keyed by biome id.
    identifiers: HashMap<i32, String>,
}

impl Names {
    /// Reads the English names; without them every name is made from the id.
    pub fn load(game: &GameFiles) -> Names {
        let lang = game.json("assets/minecraft/lang/en_us.json").ok();
        let mut blocks = HashMap::new();
        let mut biomes = HashMap::new();
        let mut identifiers = HashMap::new();
        // Biomes of the table or with a file, but no entry, are named by their id.
        let files = game.names(BIOME_DIR).filter_map(|path| {
            let file = path.strip_prefix(BIOME_DIR)?;
            file.strip_suffix(".json")
        });
        let mut all: Vec<&str> = biome_table::names().collect();
        all.extend(files);
        for name in all {
            biomes.insert(i32::from(id_of(name)), words(name));
            identifiers.insert(i32::from(id_of(name)), name.to_string());
        }
        for (key, value) in lang.iter().filter_map(Value::as_object).flatten() {
            let Some(text) = value.as_str() else {
                continue;
            };
            if let Some(id) = key.strip_prefix("block.minecraft.") {
                blocks.insert(id.to_string(), sentence(text));
            } else if let Some(id) = key.strip_prefix("biome.minecraft.") {
                biomes.insert(i32::from(id_of(id)), sentence(text));
            }
        }
        Names {
            blocks,
            biomes,
            identifiers,
        }
    }

    /// The name of a block: the game's, or the words of its id.
    pub fn block(&self, state: &BlockState) -> String {
        let id = state.name.strip_prefix("minecraft:").unwrap_or(&state.name);
        // An older game's entry is under the older name, and says what that game calls it.
        let find = |id: &str| {
            let older = || older_name(id).and_then(|id| self.blocks.get(id));
            self.blocks.get(id).or_else(older)
        };
        find(id)
            // Wall banners, for one, share the name of the standing block.
            .or_else(|| find(&id.replacen("wall_", "", 1)))
            .cloned()
            .unwrap_or_else(|| words(id))
    }

    /// The name of the biome with this id, `None` for an id of no known biome.
    pub fn biome(&self, id: i32) -> Option<String> {
        self.biomes.get(&id).cloned()
    }

    /// The identifier, without `minecraft:`, of the biome with this id.
    pub fn biome_identifier(&self, id: i32) -> Option<&str> {
        self.identifiers.get(&id).map(String::as_str)
    }
}

/// A name of the game with a capital only at the start and in proper names.
fn sentence(name: &str) -> String {
    let words: Vec<String> = name
        .split(' ')
        .enumerate()
        .map(|(i, word)| {
            // A word with more capitals than one is written so on purpose.
            let capitals = word.chars().filter(|c| c.is_uppercase()).count();
            if i == 0 || capitals > 1 || PROPER.contains(&word) {
                return word.to_string();
            }
            let mut letters = word.chars();
            match letters.next() {
                Some(first) => first.to_lowercase().chain(letters).collect(),
                None => String::new(),
            }
        })
        .collect();
    words.join(" ")
}

/// An id in words: "oak_log" is "Oak log".
fn words(id: &str) -> String {
    let words = id.replace('_', " ");
    let mut letters = words.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => words,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Entry, TempDir, archive, version_json};

    fn names(dir: &TempDir) -> Names {
        let lang = br#"{
            "block.minecraft.oak_planks": "Oak Planks",
            "block.minecraft.torch": "Torch",
            "block.minecraft.wall_torch": "Wall Torch",
            "block.minecraft.red_banner": "Red Banner",
            "block.minecraft.jack_o_lantern": "Jack o'Lantern",
            "block.minecraft.chiseled_nether_bricks": "Chiseled Nether Bricks",
            "biome.minecraft.the_end": "The End",
            "biome.minecraft.small_end_islands": "Small End Islands"
        }"#;
        let entries = [
            Entry::stored("version.json", &version_json("9.9", 9999, true)),
            Entry::stored("assets/minecraft/lang/en_us.json", lang),
            Entry::stored(&format!("{BIOME_DIR}new_place.json"), b"{}"),
        ];
        let jar = dir.path().join("game.jar");
        std::fs::write(&jar, archive(&entries)).unwrap();
        Names::load(&GameFiles::open(&jar).unwrap())
    }

    #[test]
    fn blocks_with_and_without_an_entry() {
        let dir = TempDir::new("block-names");
        let names = names(&dir);
        let block = |id: &str| names.block(&BlockState::new(id, vec![]));
        assert_eq!(block("minecraft:oak_planks"), "Oak planks");
        assert_eq!(block("minecraft:jack_o_lantern"), "Jack o'Lantern");
        assert_eq!(
            block("minecraft:chiseled_nether_bricks"),
            "Chiseled Nether bricks"
        );
        // An entry of its own comes before the one without `wall_`.
        assert_eq!(block("minecraft:wall_torch"), "Wall torch");
        assert_eq!(block("minecraft:red_wall_banner"), "Red banner");
        assert_eq!(block("minecraft:oak_log"), "Oak log");
        assert_eq!(block("made:oak_planks"), "Made:oak planks");
        assert_eq!(block(""), "");
    }

    #[test]
    fn biomes_with_and_without_an_entry() {
        let dir = TempDir::new("biome-names");
        let names = names(&dir);
        let biome = |name: &str| names.biome(i32::from(id_of(name)));
        assert_eq!(biome("the_end").as_deref(), Some("The End"));
        assert_eq!(
            biome("small_end_islands").as_deref(),
            Some("Small End islands")
        );
        assert_eq!(biome("new_place").as_deref(), Some("New place"));
        assert_eq!(biome("nowhere"), None);
        // Without a file, as in a game before 1.19.4.
        assert_eq!(biome("lush_caves").as_deref(), Some("Lush caves"));
        let caves = i32::from(id_of("lush_caves"));
        assert_eq!(names.biome_identifier(caves), Some("lush_caves"));
        let id = i32::from(id_of("new_place"));
        assert_eq!(names.biome_identifier(id), Some("new_place"));
    }
}
