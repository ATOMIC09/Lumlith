//! Links block names to their textures per face, from the merged `blocks.json` and terrain table.

use std::collections::BTreeMap;
use std::fmt;

use blocks::{BlockTextures, Face, FaceTexture, Rgb, TextureVariant};
use serde_json::{Map, Value};

use crate::census::Census;
use crate::packs::PackStack;

/// Names whose `blocks.json` key is a different word.
const ALIASES: [(&str, &str); 2] = [("grass_block", "grass"), ("iron_chain", "chain")];

/// How a block name was matched to a `blocks.json` key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// The key is the name.
    Exact,
    /// The key is the name in `camelCase`.
    CamelCase,
    /// The key comes from the alias table.
    Alias,
}

impl Resolution {
    /// A short label for tables.
    pub fn label(self) -> &'static str {
        match self {
            Resolution::Exact => "exact",
            Resolution::CamelCase => "camelCase",
            Resolution::Alias => "alias",
        }
    }
}

/// How many texture keys an entry gives for the six faces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaceForm {
    /// One key for all faces.
    One,
    /// `up`, `down` and `side` keys.
    Three,
    /// At least one of `north`, `south`, `east`, `west` is named.
    Six,
}

impl FaceForm {
    /// A short label for tables.
    pub fn label(self) -> &'static str {
        match self {
            FaceForm::One => "one",
            FaceForm::Three => "three",
            FaceForm::Six => "six",
        }
    }
}

/// Why a block name has no textures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextureError {
    /// No `blocks.json` key matches the name.
    UnknownName,
    /// The entry has no `textures` field.
    NoTextures,
    /// The entry names no texture for this face.
    MissingFace(Face),
    /// The terrain table has no such key.
    MissingTerrainKey(String),
    /// No `png` or `tga` file has this key.
    MissingImage(String),
    /// A field has a shape or value that is not understood.
    BadEntry(String),
}

impl fmt::Display for TextureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TextureError::UnknownName => write!(f, "unknown name"),
            TextureError::NoTextures => write!(f, "no textures"),
            TextureError::MissingFace(face) => write!(f, "missing face {}", face.name()),
            TextureError::MissingTerrainKey(key) => write!(f, "missing terrain key {key}"),
            TextureError::MissingImage(path) => write!(f, "missing image {path}"),
            TextureError::BadEntry(message) => write!(f, "bad entry: {message}"),
        }
    }
}

impl std::error::Error for TextureError {}

/// A block's textures with how they were found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedBlock {
    /// How the name matched its key.
    pub resolution: Resolution,
    /// How the entry names its faces.
    pub form: FaceForm,
    /// The textures of the six faces.
    pub textures: BlockTextures,
}

/// `sea_lantern` as `seaLantern`.
fn camel_case(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for (i, part) in name.split('_').enumerate() {
        if i == 0 {
            out.push_str(part);
            continue;
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

/// Finds the `blocks.json` key of a block name (with or without `minecraft:`).
///
/// Tries the exact name, then `camelCase`, then the alias table.
pub fn resolve_key<'a>(
    blocks: &'a BTreeMap<String, Value>,
    name: &str,
) -> Option<(Resolution, &'a str)> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    if let Some((key, _)) = blocks.get_key_value(name) {
        return Some((Resolution::Exact, key));
    }
    if let Some((key, _)) = blocks.get_key_value(&camel_case(name)) {
        return Some((Resolution::CamelCase, key));
    }
    let (_, target) = ALIASES.iter().find(|(from, _)| *from == name)?;
    blocks
        .get_key_value(*target)
        .map(|(key, _)| (Resolution::Alias, key.as_str()))
}

/// The value an object holds for `face`: its own key, else `side` for the four sides.
fn face_value(object: &Map<String, Value>, face: Face) -> Option<&Value> {
    let side = matches!(face, Face::North | Face::South | Face::East | Face::West);
    object
        .get(face.name())
        .or_else(|| if side { object.get("side") } else { None })
}

/// The terrain key of each face (in `Face::ALL` order) and the form of the entry.
fn face_keys(entry: &Value) -> Result<(FaceForm, [String; 6]), TextureError> {
    let textures = entry.get("textures").ok_or(TextureError::NoTextures)?;
    match textures {
        Value::String(key) => Ok((FaceForm::One, std::array::from_fn(|_| key.clone()))),
        Value::Object(object) => {
            let mut keys: [String; 6] = Default::default();
            for face in Face::ALL {
                match face_value(object, face) {
                    Some(Value::String(key)) => keys[face.index()] = key.clone(),
                    Some(_) => {
                        return Err(TextureError::BadEntry(format!(
                            "the {} texture is not a string",
                            face.name()
                        )));
                    }
                    None => return Err(TextureError::MissingFace(face)),
                }
            }
            let six = ["north", "south", "east", "west"]
                .iter()
                .any(|k| object.contains_key(*k));
            Ok((if six { FaceForm::Six } else { FaceForm::Three }, keys))
        }
        _ => Err(TextureError::BadEntry(
            "textures is neither a string nor an object".to_string(),
        )),
    }
}

/// The `isotropic` flag of each face (missing means false).
fn isotropic_flags(entry: &Value) -> Result<[bool; 6], TextureError> {
    let bad = |what: &str| TextureError::BadEntry(format!("isotropic: {what}"));
    match entry.get("isotropic") {
        None => Ok([false; 6]),
        Some(Value::Bool(all)) => Ok([*all; 6]),
        Some(Value::Object(object)) => {
            let mut flags = [false; 6];
            for face in Face::ALL {
                match face_value(object, face) {
                    None => {}
                    Some(Value::Bool(flag)) => flags[face.index()] = *flag,
                    Some(_) => return Err(bad("a face value is not a bool")),
                }
            }
            Ok(flags)
        }
        Some(_) => Err(bad("neither a bool nor an object")),
    }
}

/// Reads an optional `#rrggbb` field of a terrain item.
fn colour_field(item: &Map<String, Value>, field: &str) -> Result<Option<Rgb>, TextureError> {
    match item.get(field) {
        None => Ok(None),
        Some(Value::String(text)) => Rgb::from_hex(text)
            .map(Some)
            .ok_or_else(|| TextureError::BadEntry(format!("{field} {text:?} is not #rrggbb"))),
        Some(_) => Err(TextureError::BadEntry(format!("{field} is not a string"))),
    }
}

/// Reads one variant of a terrain key: a path string or an object with a `path`.
fn variant(item: &Value, has_image: &dyn Fn(&str) -> bool) -> Result<TextureVariant, TextureError> {
    let (path, overlay, tint) = match item {
        Value::String(path) => (path.as_str(), None, None),
        Value::Object(object) => {
            let path = object.get("path").and_then(Value::as_str).ok_or_else(|| {
                TextureError::BadEntry("a texture object has no path string".to_string())
            })?;
            (
                path,
                colour_field(object, "overlay_color")?,
                colour_field(object, "tint_color")?,
            )
        }
        _ => {
            return Err(TextureError::BadEntry(
                "a texture is neither a string nor an object".to_string(),
            ));
        }
    };
    if !has_image(path) {
        return Err(TextureError::MissingImage(path.to_string()));
    }
    Ok(TextureVariant {
        image: path.to_string(),
        overlay,
        tint,
    })
}

/// The variants of one terrain key.
fn terrain_variants(
    terrain: &BTreeMap<String, Value>,
    key: &str,
    has_image: &dyn Fn(&str) -> bool,
) -> Result<Vec<TextureVariant>, TextureError> {
    let entry = terrain
        .get(key)
        .ok_or_else(|| TextureError::MissingTerrainKey(key.to_string()))?;
    let textures = entry
        .get("textures")
        .ok_or_else(|| TextureError::BadEntry(format!("terrain key {key} has no textures")))?;
    match textures {
        Value::Array(items) if items.is_empty() => Err(TextureError::BadEntry(format!(
            "terrain key {key} has an empty list"
        ))),
        Value::Array(items) => items.iter().map(|i| variant(i, has_image)).collect(),
        Value::String(_) | Value::Object(_) => Ok(vec![variant(textures, has_image)?]),
        _ => Err(TextureError::BadEntry(format!(
            "terrain key {key} has textures of a wrong shape"
        ))),
    }
}

/// Resolves a block name to its textures over plain data.
///
/// `has_image` tells whether a `png` or `tga` file with this key exists.
pub fn resolve_textures(
    blocks: &BTreeMap<String, Value>,
    terrain: &BTreeMap<String, Value>,
    has_image: &dyn Fn(&str) -> bool,
    name: &str,
) -> Result<ResolvedBlock, TextureError> {
    let (resolution, key) = resolve_key(blocks, name).ok_or(TextureError::UnknownName)?;
    let entry = &blocks[key];
    let (form, keys) = face_keys(entry)?;
    let isotropic = isotropic_flags(entry)?;
    let mut faces = Vec::with_capacity(6);
    for (i, terrain_key) in keys.into_iter().enumerate() {
        let variants = terrain_variants(terrain, &terrain_key, has_image)?;
        faces.push(FaceTexture {
            terrain_key,
            variants,
            isotropic: isotropic[i],
        });
    }
    let Ok(faces) = <[FaceTexture; 6]>::try_from(faces) else {
        unreachable!("one texture per face");
    };
    Ok(ResolvedBlock {
        resolution,
        form,
        textures: BlockTextures { faces },
    })
}

/// Resolves a block name (with or without `minecraft:`) to its textures, with how it was found.
pub fn block_entry(stack: &PackStack, name: &str) -> Result<ResolvedBlock, TextureError> {
    let has_image = |key: &str| {
        stack
            .files
            .get(key)
            .is_some_and(|f| matches!(f.ext.as_str(), "png" | "tga"))
    };
    resolve_textures(&stack.blocks, &stack.terrain, &has_image, name)
}

/// The textures of a block name (with or without `minecraft:`) and how its key was found.
pub fn block_textures(
    stack: &PackStack,
    name: &str,
) -> Result<(Resolution, BlockTextures), TextureError> {
    block_entry(stack, name).map(|r| (r.resolution, r.textures))
}

/// One non-air block name of a world with its result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameRow {
    /// The full block name (`minecraft:stone`).
    pub name: String,
    /// Distinct states of the name.
    pub states: usize,
    /// Blocks of the name, both layers.
    pub blocks: u64,
    /// The textures, or why there are none.
    pub result: Result<ResolvedBlock, TextureError>,
}

/// Resolves every non-air name of a census, most blocks first, ties by name.
pub fn coverage(stack: &PackStack, census: &Census) -> Vec<NameRow> {
    let mut by_name: BTreeMap<&str, (usize, u64)> = BTreeMap::new();
    for s in census.states.iter().filter(|s| !s.state.is_air()) {
        let entry = by_name.entry(s.state.name.as_str()).or_default();
        entry.0 += 1;
        entry.1 += s.layer0 + s.layer1;
    }
    let mut rows: Vec<NameRow> = by_name
        .into_iter()
        .map(|(name, (states, blocks))| NameRow {
            name: name.to_string(),
            states,
            blocks,
            result: block_entry(stack, name),
        })
        .collect();
    rows.sort_by(|a, b| b.blocks.cmp(&a.blocks).then_with(|| a.name.cmp(&b.name)));
    rows
}

/// The counts of a coverage run.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Summary {
    /// Non-air names.
    pub names: usize,
    /// Names matched by their exact key.
    pub exact: usize,
    /// Names matched by their `camelCase` key.
    pub camel_case: usize,
    /// Names matched by the alias table.
    pub alias: usize,
    /// Names without a key.
    pub unknown: usize,
    /// States of the unknown names.
    pub unknown_states: usize,
    /// Blocks of the unknown names.
    pub unknown_blocks: u64,
    /// Names that failed on a missing terrain key.
    pub missing_terrain: usize,
    /// Names that failed on a missing image.
    pub missing_images: usize,
    /// Names that failed any other way (no textures, missing face, bad entry).
    pub other_errors: usize,
    /// Resolved names with one key for all faces.
    pub one: usize,
    /// Resolved names with up, down and side keys.
    pub three: usize,
    /// Resolved names with a key for at least one side face.
    pub six: usize,
    /// Resolved names using at least one terrain key with more than one variant.
    pub multi_variant: usize,
}

/// Counts the rows of [`coverage`].
pub fn summarize(rows: &[NameRow]) -> Summary {
    let mut s = Summary {
        names: rows.len(),
        ..Summary::default()
    };
    for row in rows {
        match &row.result {
            Ok(r) => {
                match r.resolution {
                    Resolution::Exact => s.exact += 1,
                    Resolution::CamelCase => s.camel_case += 1,
                    Resolution::Alias => s.alias += 1,
                }
                match r.form {
                    FaceForm::One => s.one += 1,
                    FaceForm::Three => s.three += 1,
                    FaceForm::Six => s.six += 1,
                }
                if r.textures.faces.iter().any(|f| f.variants.len() > 1) {
                    s.multi_variant += 1;
                }
            }
            Err(TextureError::UnknownName) => {
                s.unknown += 1;
                s.unknown_states += row.states;
                s.unknown_blocks += row.blocks;
            }
            Err(TextureError::MissingTerrainKey(_)) => s.missing_terrain += 1,
            Err(TextureError::MissingImage(_)) => s.missing_images += 1,
            Err(_) => s.other_errors += 1,
        }
    }
    s
}

/// The tab-separated table of rows: a header, then one line per name.
///
/// Columns: name, blocks, resolution or error, face form, then the terrain key of each face in
/// `Face::ALL` order. Empty columns hold `-`.
pub fn table_text(rows: &[NameRow]) -> String {
    let mut out = String::from("name\tblocks\tresult");
    out.push_str("\tform");
    for face in Face::ALL {
        out.push('\t');
        out.push_str(face.name());
    }
    out.push('\n');
    for row in rows {
        out.push_str(&format!("{}\t{}", row.name, row.blocks));
        match &row.result {
            Ok(r) => {
                out.push_str(&format!("\t{}\t{}", r.resolution.label(), r.form.label()));
                for face in &r.textures.faces {
                    out.push('\t');
                    out.push_str(&face.terrain_key);
                }
            }
            Err(e) => {
                out.push_str(&format!("\t{e}"));
                for _ in 0..7 {
                    out.push_str("\t-");
                }
            }
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    type Table = BTreeMap<String, Value>;

    fn table(value: Value) -> Table {
        let Value::Object(map) = value else {
            panic!("not an object")
        };
        map.into_iter().collect()
    }

    /// Every path of the form `textures/blocks/<x>` exists, except `.../gone`.
    fn exists(key: &str) -> bool {
        key.starts_with("textures/blocks/") && !key.ends_with("gone")
    }

    fn terrain() -> Table {
        table(json!({
            "stone": {"textures": "textures/blocks/stone"},
            "top": {"textures": "textures/blocks/top"},
            "bottom": {"textures": "textures/blocks/bottom"},
            "side": {"textures": "textures/blocks/side"},
            "many": {"textures": ["textures/blocks/a", "textures/blocks/b"]},
            "object": {"textures": {"path": "textures/blocks/o", "overlay_color": "#102030"}},
            "mixed": {"textures": [
                "textures/blocks/a",
                {"path": "textures/blocks/b", "tint_color": "#FF0080"}
            ]},
            "gone": {"textures": "textures/blocks/gone"},
            "badcolour": {"textures": {"path": "textures/blocks/x", "tint_color": "red"}},
            "nopath": {"textures": {"overlay_color": "#000000"}},
            "number": {"textures": 3},
            "empty": {"textures": []},
            "notextures": {"carried": 1},
            "badlist": {"textures": [1]}
        }))
    }

    fn resolve(blocks: Value, name: &str) -> Result<ResolvedBlock, TextureError> {
        resolve_textures(&table(blocks), &terrain(), &exists, name)
    }

    #[test]
    fn key_resolution_paths() {
        let blocks = table(json!({
            "stone": {}, "seaLantern": {}, "sea_lantern": {}, "grass": {}, "chain": {},
            "stickyPistonArmCollision": {}, "iron_chain": {}
        }));
        let r = |name| resolve_key(&blocks, name);
        assert_eq!(r("minecraft:stone"), Some((Resolution::Exact, "stone")));
        assert_eq!(r("stone"), Some((Resolution::Exact, "stone")));
        // The exact key wins over camelCase.
        assert_eq!(
            r("minecraft:sea_lantern"),
            Some((Resolution::Exact, "sea_lantern"))
        );
        assert_eq!(
            r("minecraft:sticky_piston_arm_collision"),
            Some((Resolution::CamelCase, "stickyPistonArmCollision"))
        );
        assert_eq!(
            r("minecraft:grass_block"),
            Some((Resolution::Alias, "grass"))
        );
        // The exact key wins over the alias.
        assert_eq!(
            r("minecraft:iron_chain"),
            Some((Resolution::Exact, "iron_chain"))
        );
        assert_eq!(r("minecraft:nothing"), None);
        assert_eq!(r("other:stone"), None);
        assert_eq!(camel_case("a_b_c"), "aBC");
        assert_eq!(camel_case("plain"), "plain");
    }

    #[test]
    fn camel_and_alias_resolve_end_to_end() {
        let blocks = json!({"seaLantern": {"textures": "stone"}, "chain": {"textures": "stone"}});
        assert_eq!(
            resolve(blocks.clone(), "minecraft:sea_lantern")
                .unwrap()
                .resolution,
            Resolution::CamelCase
        );
        assert_eq!(
            resolve(blocks, "minecraft:iron_chain").unwrap().resolution,
            Resolution::Alias
        );
    }

    #[test]
    fn one_key_form() {
        let r = resolve(json!({"a": {"textures": "stone"}}), "a").unwrap();
        assert_eq!(r.form, FaceForm::One);
        for face in Face::ALL {
            let t = r.textures.face(face);
            assert_eq!(t.terrain_key, "stone");
            assert_eq!(t.variants.len(), 1);
            assert_eq!(t.variants[0].image, "textures/blocks/stone");
            assert_eq!(t.variants[0].overlay, None);
            assert_eq!(t.variants[0].tint, None);
            assert!(!t.isotropic);
        }
    }

    #[test]
    fn three_key_form() {
        let r = resolve(
            json!({"a": {"textures": {"up": "top", "down": "bottom", "side": "side"}}}),
            "a",
        )
        .unwrap();
        assert_eq!(r.form, FaceForm::Three);
        let keys: Vec<&str> = Face::ALL
            .iter()
            .map(|f| r.textures.face(*f).terrain_key.as_str())
            .collect();
        assert_eq!(keys, ["top", "bottom", "side", "side", "side", "side"]);
    }

    #[test]
    fn six_key_form_and_side_override() {
        let r = resolve(
            json!({"a": {"textures": {
                "up": "top", "down": "bottom", "side": "side", "north": "stone"
            }}}),
            "a",
        )
        .unwrap();
        assert_eq!(r.form, FaceForm::Six);
        let keys: Vec<&str> = Face::ALL
            .iter()
            .map(|f| r.textures.face(*f).terrain_key.as_str())
            .collect();
        assert_eq!(keys, ["top", "bottom", "stone", "side", "side", "side"]);

        let r = resolve(
            json!({"a": {"textures": {
                "up": "top", "down": "bottom", "north": "stone", "south": "side",
                "east": "top", "west": "bottom"
            }}}),
            "a",
        )
        .unwrap();
        assert_eq!(r.form, FaceForm::Six);
        assert_eq!(r.textures.face(Face::West).terrain_key, "bottom");
    }

    #[test]
    fn isotropic_forms() {
        let object = |iso: Value| {
            resolve(
                json!({"a": {"textures": {"up": "top", "down": "bottom", "side": "side"},
                             "isotropic": iso}}),
                "a",
            )
        };
        let flags = |r: &ResolvedBlock| Face::ALL.map(|f| r.textures.face(f).isotropic);
        assert_eq!(flags(&object(json!(true)).unwrap()), [true; 6]);
        assert_eq!(flags(&object(json!(false)).unwrap()), [false; 6]);
        assert_eq!(
            flags(&object(json!({"up": true, "side": true, "north": false})).unwrap()),
            [true, false, false, true, true, true]
        );
        assert!(matches!(
            object(json!("yes")),
            Err(TextureError::BadEntry(_))
        ));
        assert!(matches!(
            object(json!({"up": 1})),
            Err(TextureError::BadEntry(_))
        ));
        // Missing means false.
        let r = resolve(json!({"a": {"textures": "stone"}}), "a").unwrap();
        assert_eq!(flags(&r), [false; 6]);
    }

    #[test]
    fn terrain_forms_and_colours() {
        let one = |key: &str| {
            resolve(json!({"a": {"textures": key}}), "a")
                .unwrap()
                .textures
                .faces[0]
                .variants
                .clone()
        };
        assert_eq!(one("many").len(), 2);
        assert_eq!(one("many")[1].image, "textures/blocks/b");
        let object = one("object");
        assert_eq!(object.len(), 1);
        assert_eq!(object[0].image, "textures/blocks/o");
        assert_eq!(object[0].overlay, Some(Rgb([0x10, 0x20, 0x30])));
        assert_eq!(object[0].tint, None);
        let mixed = one("mixed");
        assert_eq!(mixed[0].tint, None);
        assert_eq!(mixed[1].tint, Some(Rgb([255, 0, 128])));
        assert_eq!(mixed[1].overlay, None);
    }

    #[test]
    fn each_error() {
        let name = "a";
        let err = |entry: Value| resolve(json!({"a": entry}), name).unwrap_err();
        assert_eq!(
            resolve(json!({}), "minecraft:a").unwrap_err(),
            TextureError::UnknownName
        );
        assert_eq!(err(json!({"sound": "x"})), TextureError::NoTextures);
        assert_eq!(
            err(json!({"textures": {"up": "top", "side": "side"}})),
            TextureError::MissingFace(Face::Down)
        );
        assert_eq!(
            err(json!({"textures": {"up": "top", "down": "top", "north": "top"}})),
            TextureError::MissingFace(Face::South)
        );
        assert!(matches!(
            err(json!({"textures": {"up": 1, "down": "top", "side": "top"}})),
            TextureError::BadEntry(_)
        ));
        assert!(matches!(
            err(json!({"textures": 5})),
            TextureError::BadEntry(_)
        ));
        assert_eq!(
            err(json!({"textures": "nokey"})),
            TextureError::MissingTerrainKey("nokey".to_string())
        );
        assert_eq!(
            err(json!({"textures": "gone"})),
            TextureError::MissingImage("textures/blocks/gone".to_string())
        );
        for bad in [
            "badcolour",
            "nopath",
            "number",
            "empty",
            "notextures",
            "badlist",
        ] {
            assert!(
                matches!(err(json!({"textures": bad})), TextureError::BadEntry(_)),
                "{bad}"
            );
        }
    }

    #[test]
    fn summary_and_table() {
        let blocks = table(json!({
            "stone": {"textures": "stone"},
            "log": {"textures": {"up": "top", "down": "top", "side": "many"}},
            "broken": {"textures": "nokey"}
        }));
        let terrain = terrain();
        let row = |name: &str, n: u64| NameRow {
            name: name.to_string(),
            states: 1,
            blocks: n,
            result: resolve_textures(&blocks, &terrain, &exists, name),
        };
        let rows = vec![
            row("minecraft:stone", 50),
            row("minecraft:log", 20),
            row("minecraft:broken", 5),
            row("minecraft:missing", 3),
        ];
        let s = summarize(&rows);
        assert_eq!(
            (
                s.names,
                s.exact,
                s.unknown,
                s.unknown_blocks,
                s.missing_terrain
            ),
            (4, 2, 1, 3, 1)
        );
        assert_eq!((s.one, s.three, s.six, s.multi_variant), (1, 1, 0, 1));
        let text = table_text(&rows);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[0],
            "name\tblocks\tresult\tform\tup\tdown\tnorth\tsouth\teast\twest"
        );
        assert_eq!(
            lines[1],
            "minecraft:stone\t50\texact\tone\tstone\tstone\tstone\tstone\tstone\tstone"
        );
        assert_eq!(
            lines[2],
            "minecraft:log\t20\texact\tthree\ttop\ttop\tmany\tmany\tmany\tmany"
        );
        assert_eq!(
            lines[3],
            "minecraft:broken\t5\tmissing terrain key nokey\t-\t-\t-\t-\t-\t-\t-"
        );
        assert_eq!(
            lines[4],
            "minecraft:missing\t3\tunknown name\t-\t-\t-\t-\t-\t-\t-"
        );
    }
}
