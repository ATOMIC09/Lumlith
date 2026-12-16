//! Biome climates and tint colours, read from the game's own files at run time.
//!
//! Climate and map tints come from the behaviour packs' biome definitions, water colours from
//! the resource packs' `biomes_client.json`, and grass, foliage and dry foliage colours from the
//! resource packs' colour maps.

use std::collections::BTreeMap;
use std::path::Path;

use blocks::surface::TintColours;
use serde_json::{Map, Value};

use crate::packs::{
    PackError, PackStack, RgbaImage, pack_version, parse_game_json, read_archive_files,
};

/// An RGB colour.
pub type Rgb = [u8; 3];

/// Water colour when no `biomes_client.json` gives one (never expected with the game's files).
const FALLBACK_WATER: Rgb = [0x44, 0xAF, 0xF5];
/// Water transparency when no `biomes_client.json` gives one.
const FALLBACK_TRANSPARENCY: f32 = 0.65;

/// Where a grass or foliage colour came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TintSource {
    /// Looked up in the colour map by climate.
    ColorMap,
    /// A fixed colour given by the biome's map tints.
    Fixed,
    /// The biome asks for something not handled (such as `noise`); the colour map value is
    /// given instead.
    NotHandled,
}

/// The climate and colours of one biome.
#[derive(Clone, Debug, PartialEq)]
pub struct BiomeTint {
    /// The biome name without `minecraft:`.
    pub name: String,
    /// Temperature.
    pub temperature: f32,
    /// Downfall.
    pub downfall: f32,
    /// Grass colour.
    pub grass: Rgb,
    /// Where the grass colour came from.
    pub grass_source: TintSource,
    /// Foliage colour.
    pub foliage: Rgb,
    /// Where the foliage colour came from.
    pub foliage_source: TintSource,
    /// Dry foliage colour (from the colour map).
    pub dry_foliage: Rgb,
    /// Birch leaf colour (from the birch colour map, by the same climate rule).
    pub birch: Rgb,
    /// Spruce leaf colour (from the evergreen colour map, by the same climate rule).
    pub evergreen: Rgb,
    /// Water surface colour.
    pub water: Rgb,
    /// Water surface transparency (opacity as the game's file calls it).
    pub transparency: f32,
    /// Remarks: what was assumed or not handled; empty if nothing.
    pub notes: String,
}

/// All biomes of a pack stack with their tints.
#[derive(Clone, Debug, Default)]
pub struct BiomeTints {
    biomes: BTreeMap<String, BiomeTint>,
    /// How many biomes use each kind of map tint, such as `grass:noise` or `foliage:color`.
    pub map_tint_kinds: BTreeMap<String, usize>,
    /// Behaviour packs that hold biome definitions, with how many files each has.
    pub biome_packs: Vec<(String, usize)>,
}

/// The name without `minecraft:`.
fn short_name(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// Parses `#rrggbb`.
pub fn parse_hex(text: &str) -> Option<Rgb> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// The colour map pixel for a climate.
///
/// `t` is the temperature clamped to 0..1 and `d` the downfall clamped to 0..1 times `t`; the
/// pixel is x = (1 - t) * (width - 1), y = (1 - d) * (height - 1), each rounded to the nearest
/// pixel.
pub fn lookup(map: &RgbaImage, temperature: f32, downfall: f32) -> Rgb {
    let t = temperature.clamp(0.0, 1.0);
    let d = downfall.clamp(0.0, 1.0) * t;
    let x = (((1.0 - t) * (map.width - 1) as f32).round() as u32).min(map.width - 1);
    let y = (((1.0 - d) * (map.height - 1) as f32).round() as u32).min(map.height - 1);
    let at = (y as usize * map.width as usize + x as usize) * 4;
    [map.pixels[at], map.pixels[at + 1], map.pixels[at + 2]]
}

/// Lists the folders `vanilla` and `vanilla_<version>` of a packs folder, base first, then by
/// version (the order a pack stack uses).
fn stacked_packs(dir: &Path) -> Vec<String> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut packs: Vec<(Vec<u32>, String)> = Vec::new();
    for entry in read.filter_map(Result::ok) {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !entry.path().is_dir() {
            continue;
        }
        if name == "vanilla" {
            packs.push((Vec::new(), name));
        } else if let Some(version) = pack_version(&name) {
            packs.push((version, name));
        }
    }
    packs.sort();
    packs.into_iter().map(|(_, name)| name).collect()
}

/// A biome definition as read: climate and map tints.
struct Definition {
    temperature: Option<f32>,
    downfall: Option<f32>,
    grass: Option<Value>,
    foliage: Option<Value>,
}

fn definition(json: &Value) -> Option<(String, Definition)> {
    let biome = json.get("minecraft:biome")?;
    let name = biome
        .get("description")?
        .get("identifier")?
        .as_str()?
        .to_string();
    let components = biome.get("components");
    let climate = components.and_then(|c| c.get("minecraft:climate"));
    let number = |key: &str| {
        climate
            .and_then(|c| c.get(key))
            .and_then(Value::as_f64)
            .map(|v| v as f32)
    };
    let tints = components.and_then(|c| c.get("minecraft:map_tints"));
    Some((
        short_name(&name).to_string(),
        Definition {
            temperature: number("temperature"),
            downfall: number("downfall"),
            grass: tints.and_then(|t| t.get("grass")).cloned(),
            foliage: tints.and_then(|t| t.get("foliage")).cloned(),
        },
    ))
}

/// Reads the biome definitions of the behaviour packs in `dir`; later packs replace a biome of
/// the same name as a whole.
fn read_definitions(
    dir: &Path,
    packs: &mut Vec<(String, usize)>,
) -> Result<BTreeMap<String, Definition>, PackError> {
    let mut all = BTreeMap::new();
    for pack in stacked_packs(dir) {
        let root = dir.join(&pack);
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        let archive = root.join("__brarchive").join("biomes.brarchive");
        if archive.is_file() {
            files = read_archive_files(&archive)
                .map_err(|e| PackError::new(format!("{pack}/biomes.brarchive: {e}")))?;
        }
        // Loose files of the same pack win over the archive.
        if let Ok(read) = std::fs::read_dir(root.join("biomes")) {
            let mut loose: Vec<_> = read.filter_map(Result::ok).collect();
            loose.sort_by_key(|e| e.file_name());
            for e in loose {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.ends_with(".biome.json")
                    && let Ok(bytes) = std::fs::read(e.path())
                {
                    files.push((name, bytes));
                }
            }
        }
        let mut count = 0;
        for (name, bytes) in files {
            if !name.ends_with(".biome.json") {
                continue;
            }
            let text = String::from_utf8_lossy(&bytes);
            let json = parse_game_json(&text)
                .map_err(|e| PackError::new(format!("{pack}/{name}: {e}")))?;
            let (biome, def) = definition(&json)
                .ok_or_else(|| PackError::new(format!("{pack}/{name}: no biome identifier")))?;
            all.insert(biome, def);
            count += 1;
        }
        if count > 0 {
            packs.push((pack, count));
        }
    }
    Ok(all)
}

/// The water entries of the stacked `biomes_client.json` files: per biome name (or `default`),
/// the fields merged field by field, later packs winning.
fn read_water(
    dir: &Path,
    packs: &[String],
) -> Result<BTreeMap<String, Map<String, Value>>, PackError> {
    let mut merged: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    for pack in packs {
        let path = dir.join(pack).join("biomes_client.json");
        if !path.is_file() {
            continue;
        }
        let fail = |e: String| PackError::new(format!("{pack}/biomes_client.json: {e}"));
        let text = std::fs::read_to_string(&path).map_err(|e| fail(e.to_string()))?;
        let json = parse_game_json(&text).map_err(fail)?;
        let Some(Value::Object(biomes)) = json.get("biomes") else {
            return Err(fail("no `biomes` object".to_string()));
        };
        for (name, entry) in biomes {
            if let Value::Object(fields) = entry {
                let slot = merged.entry(short_name(name).to_string()).or_default();
                for (k, v) in fields {
                    slot.insert(k.clone(), v.clone());
                }
            }
        }
    }
    Ok(merged)
}

/// A fixed colour or "not handled" from one map tint value, plus a label for its kind.
fn map_tint(value: &Value) -> (Result<Rgb, String>, String) {
    match value {
        Value::String(s) => match parse_hex(s) {
            Some(c) => (Ok(c), "color".to_string()),
            None => (Err(format!("unreadable colour {s}")), "color?".to_string()),
        },
        Value::Object(map) => {
            let kind = map
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("untyped")
                .to_string();
            if kind == "tint"
                && let Some(c) = map.get("tint").and_then(Value::as_str).and_then(parse_hex)
            {
                return (Ok(c), "tint".to_string());
            }
            (Err(format!("map tint type {kind}")), kind)
        }
        _ => (
            Err("map tint of an unknown shape".to_string()),
            "other".to_string(),
        ),
    }
}

impl BiomeTints {
    /// Loads everything from the game folders.
    ///
    /// `packs_dir` is the resource packs folder; the behaviour packs folder is its sibling
    /// `behavior_packs`. The colour maps come from `stack`, the stack opened on `packs_dir`.
    pub fn load(packs_dir: &Path, stack: &PackStack) -> Result<BiomeTints, PackError> {
        let behavior = packs_dir
            .parent()
            .map(|p| p.join("behavior_packs"))
            .filter(|p| p.is_dir())
            .ok_or_else(|| {
                PackError::new("no behavior_packs folder beside the resource packs".to_string())
            })?;
        let mut out = BiomeTints::default();
        let definitions = read_definitions(&behavior, &mut out.biome_packs)?;
        let names: Vec<String> = stack.packs.iter().map(|p| p.name.clone()).collect();
        let water = read_water(packs_dir, &names)?;
        let map = |name: &str| stack.image(&format!("textures/colormap/{name}"));
        let (grass_map, foliage_map, dry_map) =
            (map("grass")?, map("foliage")?, map("dry_foliage")?);
        let (birch_map, evergreen_map) = (map("birch")?, map("evergreen")?);

        let default_water = water.get("default");
        for (name, def) in definitions {
            let mut notes: Vec<String> = Vec::new();
            let (temperature, downfall) = match (def.temperature, def.downfall) {
                (Some(t), Some(d)) => (t, d),
                (t, d) => {
                    notes.push("no climate: 0.5 assumed".to_string());
                    (t.unwrap_or(0.5), d.unwrap_or(0.5))
                }
            };
            let mut tint = |what: &str, value: &Option<Value>, image: &RgbaImage| {
                let from_map = lookup(image, temperature, downfall);
                let Some(value) = value else {
                    return (from_map, TintSource::ColorMap);
                };
                let (result, kind) = map_tint(value);
                *out.map_tint_kinds
                    .entry(format!("{what}:{kind}"))
                    .or_default() += 1;
                match result {
                    Ok(c) => (c, TintSource::Fixed),
                    Err(why) => {
                        notes.push(format!("{what}: {why} not handled, colour map used"));
                        (from_map, TintSource::NotHandled)
                    }
                }
            };
            let (grass, grass_source) = tint("grass", &def.grass, &grass_map);
            let (foliage, foliage_source) = tint("foliage", &def.foliage, &foliage_map);
            let field = |key: &str| {
                water
                    .get(&name)
                    .and_then(|e| e.get(key))
                    .or_else(|| default_water.and_then(|e| e.get(key)))
            };
            let water_color = field("water_surface_color")
                .and_then(Value::as_str)
                .and_then(parse_hex)
                .unwrap_or(FALLBACK_WATER);
            let transparency = field("water_surface_transparency")
                .and_then(Value::as_f64)
                .map_or(FALLBACK_TRANSPARENCY, |v| v as f32);
            out.biomes.insert(
                name.clone(),
                BiomeTint {
                    name,
                    temperature,
                    downfall,
                    grass,
                    grass_source,
                    foliage,
                    foliage_source,
                    dry_foliage: lookup(&dry_map, temperature, downfall),
                    birch: lookup(&birch_map, temperature, downfall),
                    evergreen: lookup(&evergreen_map, temperature, downfall),
                    water: water_color,
                    transparency,
                    notes: notes.join("; "),
                },
            );
        }
        Ok(out)
    }

    /// The tint colours of a biome for the renderer; an unknown name is an error that lists
    /// close names.
    pub fn colours(&self, name: &str) -> Result<TintColours, String> {
        let Some(b) = self.get(name) else {
            let wanted = short_name(name).to_lowercase();
            let mut close: Vec<&str> = self
                .biomes
                .keys()
                .map(String::as_str)
                .filter(|k| !wanted.is_empty() && (k.contains(&wanted) || wanted.contains(k)))
                .take(8)
                .collect();
            if close.is_empty() {
                close = self.biomes.keys().map(String::as_str).take(8).collect();
                return Err(format!(
                    "no biome named {name}; some biomes: {}",
                    close.join(", ")
                ));
            }
            return Err(format!(
                "no biome named {name}; close names: {}",
                close.join(", ")
            ));
        };
        Ok(TintColours {
            grass: b.grass,
            foliage: b.foliage,
            birch: b.birch,
            evergreen: b.evergreen,
            dry_foliage: b.dry_foliage,
            water: b.water,
            water_coverage: b.transparency,
        })
    }

    /// The tints of a biome; the name may have `minecraft:` in front.
    pub fn get(&self, name: &str) -> Option<&BiomeTint> {
        self.biomes.get(short_name(name))
    }

    /// How many biomes are loaded.
    pub fn len(&self) -> usize {
        self.biomes.len()
    }

    /// True when no biome is loaded.
    pub fn is_empty(&self) -> bool {
        self.biomes.is_empty()
    }

    /// All biomes in name order.
    pub fn iter(&self) -> impl Iterator<Item = &BiomeTint> {
        self.biomes.values()
    }
}

/// `#rrggbb` for a colour.
pub fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// One tab-separated line of the table (no newline).
pub fn row_text(b: &BiomeTint) -> String {
    format!(
        "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
        b.name,
        b.temperature,
        b.downfall,
        hex(b.grass),
        hex(b.foliage),
        hex(b.dry_foliage),
        hex(b.water),
        b.transparency,
        b.notes
    )
}

/// The table of all biomes as tab-separated text, with a header.
pub fn table_text(tints: &BiomeTints) -> String {
    let mut out = String::from(
        "name\ttemperature\tdownfall\tgrass\tfoliage\tdry_foliage\twater\ttransparency\tnotes\n",
    );
    for b in tints.iter() {
        out.push_str(&row_text(b));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 256 x 256 map whose pixel (x, y) is (x, y, 7).
    fn gradient() -> RgbaImage {
        let mut pixels = Vec::new();
        for y in 0..256u32 {
            for x in 0..256u32 {
                pixels.extend([x as u8, y as u8, 7, 255]);
            }
        }
        RgbaImage {
            width: 256,
            height: 256,
            pixels,
        }
    }

    #[test]
    fn lookup_follows_the_rule() {
        let map = gradient();
        // Plains: t 0.8, d 0.4 * 0.8 = 0.32 -> x 51, y 173.
        assert_eq!(lookup(&map, 0.8, 0.4), [51, 173, 7]);
        // Hottest and wettest: top right corner; coldest: left column.
        assert_eq!(lookup(&map, 1.0, 1.0), [0, 0, 7]);
        assert_eq!(lookup(&map, 0.0, 1.0), [255, 255, 7]);
        // Out of range values are clamped.
        assert_eq!(lookup(&map, 2.0, 5.0), [0, 0, 7]);
        assert_eq!(lookup(&map, -1.0, -1.0), [255, 255, 7]);
        // Downfall is scaled by temperature.
        assert_eq!(lookup(&map, 0.5, 1.0), [128, 128, 7]);
    }

    #[test]
    fn hex_colours() {
        assert_eq!(parse_hex("#6a7039"), Some([0x6a, 0x70, 0x39]));
        assert_eq!(parse_hex("#6A7039"), Some([0x6a, 0x70, 0x39]));
        assert_eq!(parse_hex("6a7039"), None);
        assert_eq!(parse_hex("#6a70"), None);
        assert_eq!(parse_hex("#6a70zz"), None);
        assert_eq!(hex([1, 2, 255]), "#0102ff");
    }

    #[test]
    fn names_with_and_without_prefix() {
        let mut tints = BiomeTints::default();
        tints.biomes.insert(
            "plains".to_string(),
            BiomeTint {
                name: "plains".to_string(),
                temperature: 0.8,
                downfall: 0.4,
                grass: [1, 2, 3],
                grass_source: TintSource::ColorMap,
                foliage: [4, 5, 6],
                foliage_source: TintSource::ColorMap,
                dry_foliage: [7, 8, 9],
                birch: [1, 1, 1],
                evergreen: [2, 2, 2],
                water: [10, 11, 12],
                transparency: 0.65,
                notes: String::new(),
            },
        );
        assert!(tints.get("plains").is_some());
        assert!(tints.get("minecraft:plains").is_some());
        assert!(tints.get("desert").is_none());
        assert_eq!(tints.len(), 1);
        let c = tints.colours("minecraft:plains").unwrap();
        assert_eq!(
            (c.grass, c.birch, c.evergreen, c.water),
            ([1, 2, 3], [1, 1, 1], [2, 2, 2], [10, 11, 12])
        );
        let err = tints.colours("plain").unwrap_err();
        assert!(err.contains("plains"), "{err}");
        assert!(tints.colours("zzz").is_err());
    }

    #[test]
    fn map_tint_kinds() {
        let json = |s: &str| serde_json::from_str::<Value>(s).unwrap();
        assert_eq!(map_tint(&json("\"#112233\"")).0, Ok([0x11, 0x22, 0x33]));
        assert_eq!(
            map_tint(&json(r##"{"type":"tint","tint":"#445566"}"##)).0,
            Ok([0x44, 0x55, 0x66])
        );
        let (result, kind) = map_tint(&json(r#"{"type":"noise"}"#));
        assert!(result.is_err());
        assert_eq!(kind, "noise");
        assert!(map_tint(&json("5")).0.is_err());
    }

    #[test]
    fn definition_reads_climate_and_tints() {
        let json: Value = serde_json::from_str(
            r##"{"minecraft:biome":{"description":{"identifier":"minecraft:test"},
            "components":{"minecraft:climate":{"temperature":0.25,"downfall":0.5},
            "minecraft:map_tints":{"foliage":"#010203"}}}}"##,
        )
        .unwrap();
        let (name, def) = definition(&json).unwrap();
        assert_eq!(name, "test");
        assert_eq!(def.temperature, Some(0.25));
        assert_eq!(def.downfall, Some(0.5));
        assert!(def.grass.is_none());
        assert!(def.foliage.is_some());
    }
}
