//! The colours of grass, leaves and water in every biome of the installed game.

use std::collections::{BTreeMap, HashMap};

use blocks::image::RgbaImage;
use blocks::surface::TintColours;
use serde_json::Value;

use crate::biome_table::{self, Biome, Rule};
use crate::biomes::id_of;
use crate::files::GameFiles;

/// The folder of the biome files.
pub(crate) const BIOME_DIR: &str = "data/minecraft/worldgen/biome/";

/// Birch and spruce leaves have these colours in every biome.
const BIRCH: [u8; 3] = [0x80, 0xA7, 0x55];
const EVERGREEN: [u8; 3] = [0x61, 0x99, 0x61];
/// The grass of swamps; the game also has a second green in patches.
const SWAMP_GRASS: [u8; 3] = [0x6A, 0x70, 0x39];
/// Dark forests mix their grass with this colour.
const DARK_FOREST: [u8; 3] = [0x28, 0x34, 0x0A];
/// The side of the colour maps.
const MAP_SIDE: u32 = 256;

/// A colour of a biome file: a number in older versions, a text `#rrggbb` in newer ones.
pub(crate) fn colour(value: &Value) -> Option<[u8; 3]> {
    let number = match value {
        Value::Number(n) => n.as_i64()? as u32,
        Value::String(text) => {
            let digits = text.strip_prefix('#')?;
            // Eight digits would have the alpha first, which is cut off below.
            if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            u32::from_str_radix(digits, 16).ok()?
        }
        _ => return None,
    };
    let [_, r, g, b] = number.to_be_bytes();
    Some([r, g, b])
}

/// A picture that gives a colour for a temperature and a downfall.
struct Map(RgbaImage);

impl Map {
    fn load(game: &GameFiles, name: &str) -> Result<Map, String> {
        let image = game.image(&format!("colormap/{name}"))?;
        if (image.width, image.height) != (MAP_SIDE, MAP_SIDE) {
            return Err(format!("the colour map {name} is not 256 x 256"));
        }
        Ok(Map(image))
    }

    fn at(&self, temperature: f32, downfall: f32) -> [u8; 3] {
        // The order of these steps decides which pixel a value on an edge takes.
        let t = temperature.clamp(0.0, 1.0);
        let d = downfall.clamp(0.0, 1.0) * t;
        let x = ((1.0 - f64::from(t)) * 255.0) as usize;
        let y = ((1.0 - f64::from(d)) * 255.0) as usize;
        let at = (y * MAP_SIDE as usize + x) * 4;
        [
            self.0.pixels[at],
            self.0.pixels[at + 1],
            self.0.pixels[at + 2],
        ]
    }
}

/// The three colour maps; dry foliage came with 1.21.5.
struct Maps {
    grass: Map,
    foliage: Map,
    dry_foliage: Option<Map>,
}

/// The values of a biome file, or `None` if it lacks one or one is damaged.
pub(crate) fn file_biome(json: &Value) -> Option<Biome> {
    let effects = json.get("effects")?;
    // A missing colour is `Some(None)`, a damaged one `None`.
    let own = |name: &str| match effects.get(name) {
        Some(value) => colour(value).map(Some),
        None => Some(None),
    };
    Some(Biome {
        temperature: json["temperature"].as_f64()? as f32,
        downfall: json["downfall"].as_f64()? as f32,
        grass: own("grass_color")?,
        foliage: own("foliage_color")?,
        dry_foliage: own("dry_foliage_color")?,
        water: own("water_color")??,
        rule: match effects.get("grass_color_modifier").and_then(Value::as_str) {
            Some("dark_forest") => Rule::DarkForest,
            Some("swamp") => Rule::Swamp,
            _ => Rule::Plain,
        },
    })
}

/// The colours a biome's values lead to on the game's colour maps.
fn biome_colours(biome: &Biome, maps: &Maps) -> TintColours {
    let (temperature, downfall) = (biome.temperature, biome.downfall);
    let grass = biome
        .grass
        .unwrap_or_else(|| maps.grass.at(temperature, downfall));
    let grass = match biome.rule {
        Rule::DarkForest => std::array::from_fn(|i| {
            ((u16::from(grass[i] & 0xFE) + u16::from(DARK_FOREST[i])) / 2) as u8
        }),
        Rule::Swamp => SWAMP_GRASS,
        Rule::Plain => grass,
    };
    let foliage = biome
        .foliage
        .unwrap_or_else(|| maps.foliage.at(temperature, downfall));
    let dry_foliage = biome.dry_foliage.unwrap_or_else(|| {
        maps.dry_foliage
            .as_ref()
            .map_or(foliage, |map| map.at(temperature, downfall))
    });
    TintColours {
        grass,
        foliage,
        birch: BIRCH,
        evergreen: EVERGREEN,
        dry_foliage,
        water: biome.water,
        // The water picture of the game is see-through by itself.
        water_coverage: 1.0,
    }
}

/// The tint colours of every biome, by name and by id.
pub struct BiomeTints {
    /// Keyed by the name without `minecraft:`.
    by_name: BTreeMap<String, TintColours>,
    by_id: HashMap<i32, TintColours>,
}

impl BiomeTints {
    /// Reads the colour maps and biome files; a biome without a file that can be read has the
    /// values of the table, if it is one of those.
    pub fn load(game: &GameFiles) -> Result<BiomeTints, String> {
        let dry = "assets/minecraft/textures/colormap/dry_foliage.png";
        let maps = Maps {
            grass: Map::load(game, "grass")?,
            foliage: Map::load(game, "foliage")?,
            dry_foliage: match game.names(dry).next() {
                Some(_) => Some(Map::load(game, "dry_foliage")?),
                None => None,
            },
        };
        let mut by_name: BTreeMap<String, TintColours> = biome_table::names()
            .filter_map(|name| {
                let biome = biome_table::biome(name)?;
                Some((name.to_string(), biome_colours(&biome, &maps)))
            })
            .collect();
        by_name.extend(game.names(BIOME_DIR).filter_map(|path| {
            let name = path.strip_prefix(BIOME_DIR)?.strip_suffix(".json")?;
            let biome = file_biome(&game.json(path).ok()?)?;
            Some((name.to_string(), biome_colours(&biome, &maps)))
        }));
        let by_id = by_name
            .iter()
            .map(|(name, &colours)| (i32::from(id_of(name)), colours))
            .collect();
        Ok(BiomeTints { by_name, by_id })
    }

    /// The colours of a biome, named with or without `minecraft:`.
    pub fn colours(&self, name: &str) -> Result<TintColours, String> {
        let short = name.strip_prefix("minecraft:").unwrap_or(name);
        if let Some(&colours) = self.by_name.get(short) {
            return Ok(colours);
        }
        let mut close: Vec<&str> = self.by_name.keys().map(String::as_str).collect();
        close.sort_by_key(|known| distance(short, known));
        close.truncate(3);
        Err(format!(
            "unknown biome {name}; close names: {}",
            close.join(", ")
        ))
    }

    /// The colours of the biome with this id.
    pub fn of_id(&self, id: i32) -> Option<TintColours> {
        self.by_id.get(&id).copied()
    }

    /// The distinct water coverages of the biomes.
    pub fn coverages(&self) -> Vec<f32> {
        vec![1.0]
    }

    /// The names (without `minecraft:`) and colours, in name order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, TintColours)> {
        self.by_name.iter().map(|(n, &c)| (n.as_str(), c))
    }
}

/// The number of letters to add, drop or change to get from one text to the other.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, &y) in b.iter().enumerate() {
            let changed = corner + usize::from(x != y);
            corner = row[j + 1];
            row[j + 1] = changed.min(row[j] + 1).min(corner + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Entry, TempDir, archive, rgba_png, version_json};

    /// A colour map whose pixel at (x, y) is (x, y, `blue`).
    fn map(name: &str, blue: u8) -> Entry {
        let pixels: Vec<[u8; 4]> = (0..MAP_SIDE * MAP_SIDE)
            .map(|i| [(i % MAP_SIDE) as u8, (i / MAP_SIDE) as u8, blue, 255])
            .collect();
        let path = format!("assets/minecraft/textures/colormap/{name}.png");
        Entry::deflated(&path, &rgba_png(MAP_SIDE, MAP_SIDE, &pixels))
    }

    fn biome(name: &str, text: &str) -> Entry {
        Entry::stored(&format!("{BIOME_DIR}{name}.json"), text.as_bytes())
    }

    fn game(dir: &TempDir, dry: bool) -> GameFiles {
        let mut entries = vec![
            Entry::stored("version.json", &version_json("9.9", 9999, true)),
            map("grass", 1),
            map("foliage", 2),
            // Numbers, as older versions have them: 0x102030 and 0x405060.
            biome(
                "numbers",
                r#"{"temperature":0.8,"downfall":0.4,
                "effects":{"water_color":1056816,"grass_color":4214880}}"#,
            ),
            biome(
                "texts",
                r##"{"temperature":2.0,"downfall":-1,"effects":{"water_color":"#102030",
                "foliage_color":"#405060","dry_foliage_color":"#708090"}}"##,
            ),
            biome(
                "dark",
                r##"{"temperature":0.8,"downfall":0.4,"effects":{"water_color":"#000000",
                "grass_color":"#81FF00","grass_color_modifier":"dark_forest"}}"##,
            ),
            biome(
                "marsh",
                r#"{"temperature":0.8,"downfall":0.9,
                "effects":{"water_color":0,"grass_color_modifier":"swamp"}}"#,
            ),
            biome("broken", "{"),
            biome("dry", r#"{"temperature":0.8,"downfall":0.4,"effects":{}}"#),
        ];
        if dry {
            entries.push(map("dry_foliage", 3));
        }
        let jar = dir.path().join("game.jar");
        std::fs::write(&jar, archive(&entries)).unwrap();
        GameFiles::open(&jar).unwrap()
    }

    #[test]
    fn colours_of_the_files_and_maps() {
        let dir = TempDir::new("tints");
        let tints = BiomeTints::load(&game(&dir, true)).unwrap();
        let names: Vec<&str> = tints.iter().map(|(n, _)| n).collect();
        // The files of this game, among the biomes of the table.
        let made = ["dark", "marsh", "numbers", "texts"];
        assert_eq!(names.len(), biome_table::names().count() + made.len());
        assert!(made.iter().all(|n| names.contains(n)));
        assert!(!names.contains(&"broken") && !names.contains(&"dry"));

        let numbers = tints.colours("minecraft:numbers").unwrap();
        assert_eq!(numbers.water, [0x10, 0x20, 0x30]);
        assert_eq!(numbers.grass, [0x40, 0x50, 0x60]);
        // t = 0.8 and d = 0.32 give the pixel (50, 173).
        assert_eq!(numbers.foliage, [50, 173, 2]);
        assert_eq!(numbers.dry_foliage, [50, 173, 3]);
        assert_eq!((numbers.birch, numbers.evergreen), (BIRCH, EVERGREEN));
        assert_eq!(numbers.water_coverage, 1.0);
        assert_eq!(tints.coverages(), [1.0]);

        let texts = tints.colours("texts").unwrap();
        assert_eq!(texts.water, [0x10, 0x20, 0x30]);
        assert_eq!(texts.foliage, [0x40, 0x50, 0x60]);
        assert_eq!(texts.dry_foliage, [0x70, 0x80, 0x90]);
        // Cut to t = 1 and d = 0.
        assert_eq!(texts.grass, [0, 255, 1]);
    }

    #[test]
    fn both_modifiers() {
        let dir = TempDir::new("modifiers");
        let tints = BiomeTints::load(&game(&dir, true)).unwrap();
        let dark = tints.colours("dark").unwrap().grass;
        // (0x80 + 0x28) / 2, (0xFE + 0x34) / 2 and (0x00 + 0x0A) / 2.
        assert_eq!(dark, [84, 153, 5]);
        assert_eq!(tints.colours("marsh").unwrap().grass, SWAMP_GRASS);
    }

    #[test]
    fn a_biome_without_a_file_has_the_values_of_the_table() {
        let dir = TempDir::new("table");
        let tints = BiomeTints::load(&game(&dir, true)).unwrap();
        // t = 0.8 and d = 0.32 as in `numbers`; the water is named by the table.
        let plains = tints.colours("minecraft:plains").unwrap();
        assert_eq!(plains.grass, [50, 173, 1]);
        assert_eq!(plains.water, [0x3F, 0x76, 0xE4]);
        assert_eq!(tints.of_id(i32::from(id_of("plains"))), Some(plains));
        assert_eq!(tints.colours("swamp").unwrap().grass, SWAMP_GRASS);
        assert_eq!(tints.colours("badlands").unwrap().grass, [0x90, 0x81, 0x4D]);
    }

    #[test]
    fn a_missing_map_of_dry_foliage() {
        let dir = TempDir::new("no-dry");
        let tints = BiomeTints::load(&game(&dir, false)).unwrap();
        let numbers = tints.colours("numbers").unwrap();
        assert_eq!(numbers.dry_foliage, numbers.foliage);
        let texts = tints.colours("texts").unwrap();
        assert_eq!(texts.dry_foliage, [0x70, 0x80, 0x90]);
    }

    #[test]
    fn unknown_names_and_ids() {
        let dir = TempDir::new("ids");
        let tints = BiomeTints::load(&game(&dir, true)).unwrap();
        let error = tints.colours("marshes").unwrap_err();
        assert!(error.contains("marshes") && error.contains("close names: marsh,"));
        assert_eq!(
            tints.of_id(i32::from(id_of("minecraft:marsh"))),
            tints.colours("marsh").ok()
        );
        assert_eq!(tints.of_id(i32::from(id_of("broken"))), None);
        assert_eq!(tints.of_id(-1), None);
    }

    #[test]
    fn colour_forms() {
        use serde_json::json;
        assert_eq!(colour(&json!(4159204)), Some([0x3F, 0x76, 0xE4]));
        assert_eq!(colour(&json!("#3f76e4")), Some([0x3F, 0x76, 0xE4]));
        assert_eq!(colour(&json!("#ff3f76e4")), Some([0x3F, 0x76, 0xE4]));
        for bad in [
            json!("3f76e4"),
            json!("#3f76"),
            json!("#+f76e4"),
            json!(null),
        ] {
            assert_eq!(colour(&bad), None, "{bad}");
        }
    }
}
