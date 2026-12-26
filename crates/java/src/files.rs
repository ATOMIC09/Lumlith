//! The files of one installed version of the game, read by name.

use std::path::{Path, PathBuf};

use blocks::image::RgbaImage;
use serde_json::Value;

use crate::font::Font;
use crate::model_cache::Parsed;
use crate::renamed::{as_today, older_name};
use crate::shine;
use crate::special::{banner, old_pictures};
use crate::text;
use crate::versions::Version;
use crate::zip::{Archive, Error};
use crate::{hung, items, maps, pictures};

/// The starts of the entry names that are kept; the rest of a jar is mostly the game's program.
const WANTED: [&str; 11] = [
    "version.json",
    "assets/minecraft/blockstates/",
    "assets/minecraft/models/",
    "assets/minecraft/items/",
    "assets/minecraft/textures/",
    "assets/minecraft/lang/en_us.json",
    "assets/minecraft/font/",
    "data/minecraft/worldgen/biome/",
    "data/minecraft/dimension_type/",
    "data/minecraft/painting_variant/",
    "data/minecraft/banner_pattern/",
];

/// Where the block state files lie.
const BLOCKSTATES: &str = "assets/minecraft/blockstates/";

/// The block shapes, pictures, colours and names of an installed game.
pub struct GameFiles {
    archive: Archive,
    version: Version,
    /// The block states, models and pictures read so far.
    pub(crate) parsed: Parsed,
    /// Where the world's map files lie.
    maps: Option<PathBuf>,
    /// For a test: the block state files are read as the game wrote them.
    #[cfg(test)]
    pub(crate) as_written: bool,
}

impl GameFiles {
    /// Opens a jar of the game, of release 1.14 or later.
    pub fn open(jar: &Path) -> Result<GameFiles, Error> {
        let archive = Archive::open(jar, |name| WANTED.iter().any(|w| name.starts_with(w)))?;
        let version = Version::of(&archive, jar)?;
        let parsed = Parsed::default();
        Ok(GameFiles {
            archive,
            version,
            parsed,
            maps: None,
            #[cfg(test)]
            as_written: false,
        })
    }

    /// The same files, picturing the maps of this folder of a world.
    pub fn with_maps(mut self, folder: Option<PathBuf>) -> GameFiles {
        self.maps = folder;
        self
    }

    /// The folder of the map files.
    pub(crate) fn maps(&self) -> Option<&Path> {
        self.maps.as_deref()
    }

    /// The version the jar says it is.
    pub fn version(&self) -> &Version {
        &self.version
    }

    /// The bytes of memory the packed entries take.
    pub fn packed_len(&self) -> usize {
        self.archive.packed_len()
    }

    /// The bytes of the file of this full entry name.
    pub(crate) fn bytes(&self, path: &str) -> Result<Vec<u8>, Error> {
        self.archive.read(path)
    }

    /// The JSON file of this full entry name; a block state file of an older game asks for
    /// today's values.
    pub fn json(&self, path: &str) -> Result<Value, Error> {
        let mut value: Value = serde_json::from_slice(&self.bytes(path)?)
            .map_err(|e| Error::Bad(format!("{path}: {e}")))?;
        let block = path.strip_prefix(BLOCKSTATES);
        if let Some(name) = block.and_then(|n| n.strip_suffix(".json"))
            && !self.as_written()
        {
            as_today(name, &mut value);
        }
        Ok(value)
    }

    /// The full entry names that start with `prefix`.
    pub fn names<'a>(&'a self, prefix: &str) -> impl Iterator<Item = &'a str> + use<'a> {
        self.archive.names_under(prefix)
    }

    /// The name under which the game has a JSON file for this newest name in one of the folders:
    /// the name itself, or the older one when only that is there.
    pub(crate) fn known_as<'a>(&self, name: &'a str, folders: &[&str]) -> &'a str {
        let has = |name: &str| {
            folders
                .iter()
                .any(|f| self.archive.contains(&format!("{f}{name}.json")))
        };
        match older_name(name) {
            Some(older) if !has(name) && has(older) => older,
            _ => name,
        }
    }

    /// The entry name of the block state file of the block of this newest name.
    pub fn blockstate_entry(&self, name: &str) -> String {
        let name = self.known_as(name, &[BLOCKSTATES]);
        format!("{BLOCKSTATES}{name}.json")
    }

    fn as_written(&self) -> bool {
        #[cfg(test)]
        return self.as_written;
        #[cfg(not(test))]
        false
    }

    /// The whole picture of a key such as `minecraft:block/stone` or `block/stone`.
    pub fn image(&self, key: &str) -> Result<RgbaImage, String> {
        let path = picture_path(key)?;
        let bytes = self.archive.read(&path).map_err(|e| e.to_string())?;
        pictures::decode(&bytes).map_err(|e| format!("{path}: {e}"))
    }

    /// The default font, read when a text is first drawn.
    pub(crate) fn font(&self) -> &Font {
        self.parsed.font.get_or_init(|| Font::new(self))
    }

    /// The first frame of a picture, or a made banner or text of a sign; `<a>+<b>` lays the picture `b` over `a` as one image
    /// whose alpha marks where `b` shows.
    pub fn texture(&self, key: &str) -> Result<RgbaImage, String> {
        // Texts and a banner's cloth are made and not read. A text may hold any character.
        if let Some(spec) = key.strip_prefix(text::PREFIX) {
            return text::picture(self, spec);
        }
        if let Some(spec) = key.strip_prefix(banner::PREFIX) {
            return banner::picture(self, &banner::BANNER, spec);
        }
        if let Some(spec) = key.strip_prefix(banner::SHIELD.prefix) {
            return banner::picture(self, &banner::SHIELD, spec);
        }
        if let Some(name) = key.strip_prefix(old_pictures::CHEST) {
            return old_pictures::chest(self, name);
        }
        if let Some(spec) = key.strip_prefix(shine::PREFIX) {
            return shine::picture(self, spec);
        }
        if let Some(spec) = key.strip_prefix(items::PREFIX) {
            return items::picture(self, spec);
        }
        if let Some(spec) = key.strip_prefix(maps::PREFIX) {
            return maps::picture(self, spec);
        }
        if let Some(path) = key.strip_prefix(hung::SQUARE) {
            return hung::squared(self, path);
        }
        match key.split_once('+') {
            Some((under, over)) => pictures::layered(self.frame(under)?, self.frame(over)?)
                .map_err(|e| format!("{key}: {e}")),
            None => self.frame(key),
        }
    }

    /// True when the picture of the key is there (for `<a>+<b>`, both).
    pub fn has_texture(&self, key: &str) -> bool {
        if key.starts_with(text::PREFIX) {
            return true;
        }
        if let Some(spec) = key.strip_prefix(banner::PREFIX) {
            return banner::has_parts(self, &banner::BANNER, spec);
        }
        if let Some(spec) = key.strip_prefix(banner::SHIELD.prefix) {
            return banner::has_parts(self, &banner::SHIELD, spec);
        }
        if let Some(name) = key.strip_prefix(old_pictures::CHEST) {
            return old_pictures::has_chest(self, name);
        }
        if let Some(spec) = key.strip_prefix(shine::PREFIX) {
            return self.has_texture(shine::inner(spec));
        }
        if let Some(spec) = key.strip_prefix(items::PREFIX) {
            return items::has_parts(self, spec);
        }
        if key.starts_with(maps::PREFIX) {
            return maps::has_parts(self);
        }
        if let Some(path) = key.strip_prefix(hung::SQUARE) {
            return self.has_texture(path);
        }
        key.split('+')
            .all(|k| picture_path(k).is_ok_and(|path| self.archive.contains(&path)))
    }

    /// True when the picture of the key has frames that change.
    pub(crate) fn moves(&self, key: &str) -> bool {
        picture_path(key).is_ok_and(|path| {
            self.json(&format!("{path}.mcmeta"))
                .is_ok_and(|meta| meta.get("animation").is_some())
        })
    }

    fn frame(&self, key: &str) -> Result<RgbaImage, String> {
        let image = self.image(key)?;
        let meta = format!("{}.mcmeta", picture_path(key)?);
        if !self.archive.contains(&meta) {
            return Ok(image);
        }
        let meta = self.json(&meta).map_err(|e| e.to_string())?;
        pictures::first_frame(image, &meta).map_err(|e| format!("{key}: {e}"))
    }
}

/// The entry name of the picture of a key.
fn picture_path(key: &str) -> Result<String, String> {
    let path = match key.split_once(':') {
        Some(("minecraft", path)) => path,
        Some(_) => return Err(format!("{key} is not a key of the game")),
        None => key,
    };
    Ok(format!("assets/minecraft/textures/{path}.png"))
}

/// `GameFiles` is shared between threads.
const _: () = {
    const fn shared<T: Send + Sync>() {}
    shared::<GameFiles>();
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Entry, TempDir, archive, palette_png, rgba_png, version_json};

    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const HALF: [u8; 4] = [9, 8, 7, 1];
    const CLEAR: [u8; 4] = [50, 60, 70, 0];

    fn game(dir: &TempDir) -> GameFiles {
        let t = "assets/minecraft/textures/block";
        let name = |file: &str| format!("{t}/{file}");
        // Three frames of 2 x 2, each of one colour.
        let strip = rgba_png(2, 6, &[[RED; 4], [GREEN; 4], [BLUE; 4]].concat());
        let meta = |text: &str| Entry::stored("", text.as_bytes());
        let named = |file: &str, mut e: Entry| {
            e.name = name(file);
            e
        };
        let png = |file: &str, bytes: &[u8]| Entry::deflated(&name(file), bytes);
        let entries = [
            Entry::stored("version.json", &version_json("9.9", 9999, true)),
            Entry::stored("net/Program.class", b"code"),
            Entry::stored("assets/minecraft/lang/en_us.json", br#"{"a":"b"}"#),
            png("plain.png", &rgba_png(2, 2, &[RED, GREEN, BLUE, RED])),
            png(
                "palette.png",
                &palette_png(&[[1, 2, 3], [4, 5, 6]], &[0, 255]),
            ),
            png("strip.png", &strip),
            named("strip.png.mcmeta", meta(r#"{"animation":{"frametime":2}}"#)),
            png("listed.png", &strip),
            named(
                "listed.png.mcmeta",
                meta(r#"{"animation":{"frames":[{"index":2,"time":3},0]}}"#),
            ),
            png("second.png", &strip),
            named(
                "second.png.mcmeta",
                meta(r#"{"animation":{"frames":[1,0]}}"#),
            ),
            png("sized.png", &strip),
            named(
                "sized.png.mcmeta",
                meta(r#"{"animation":{"width":2,"height":3,"frames":[1]}}"#),
            ),
            png("outside.png", &strip),
            named(
                "outside.png.mcmeta",
                meta(r#"{"animation":{"frames":[3]}}"#),
            ),
            png("other.png", &strip),
            named("other.png.mcmeta", meta(r#"{"texture":{"blur":true}}"#)),
            png("over.png", &rgba_png(2, 2, &[HALF, CLEAR, CLEAR, BLUE])),
            png("dot.png", &rgba_png(1, 1, &[HALF])),
            png("wide.png", &rgba_png(3, 2, &[RED; 6])),
        ];
        let jar = dir.path().join("game.jar");
        std::fs::write(&jar, archive(&entries)).unwrap();
        GameFiles::open(&jar).unwrap()
    }

    #[test]
    fn files_by_name() {
        let dir = TempDir::new("files");
        let game = game(&dir);
        assert_eq!(game.version().id, "9.9");
        assert_eq!(game.version().data_version, 9999);
        assert_eq!(
            game.json("assets/minecraft/lang/en_us.json").unwrap()["a"],
            "b"
        );
        assert!(game.json("assets/minecraft/lang/de_de.json").is_err());
        assert_eq!(game.names("net/").count(), 0);
        assert_eq!(game.names("assets/minecraft/textures/block/p").count(), 2);
        assert!(game.has_texture("block/plain"));
        assert!(game.has_texture("minecraft:block/plain+block/over"));
        assert!(!game.has_texture("block/none"));
        assert!(!game.has_texture("other:block/plain"));
        assert!(game.texture("other:block/plain").is_err());
        assert_eq!(
            game.image("block/plain").unwrap(),
            game.image("minecraft:block/plain").unwrap()
        );
    }

    #[test]
    fn a_palette_picture() {
        let dir = TempDir::new("palette");
        let image = game(&dir).texture("block/palette").unwrap();
        assert_eq!((image.width, image.height), (2, 1));
        assert_eq!(image.pixels, [1, 2, 3, 255, 4, 5, 6, 255]);
    }

    #[test]
    fn animated_strips() {
        let dir = TempDir::new("strips");
        let game = game(&dir);
        let first = |key: &str| {
            let image = game.texture(key).unwrap();
            (image.width, image.height, image.pixels)
        };
        assert_eq!(first("block/strip"), (2, 2, [RED; 4].concat()));
        assert_eq!(first("block/listed"), (2, 2, [BLUE; 4].concat()));
        assert_eq!(first("block/second"), (2, 2, [GREEN; 4].concat()));
        // Frames of 3 rows: the second one starts in the middle of the green square.
        let lower = [[GREEN; 2], [BLUE; 2], [BLUE; 2]].concat().concat();
        assert_eq!(first("block/sized"), (2, 3, lower));
        assert!(game.texture("block/outside").is_err());
        assert_eq!(first("block/other").1, 6);
        assert_eq!(game.image("block/strip").unwrap().height, 6);
    }

    #[test]
    fn layered_faces() {
        let dir = TempDir::new("layers");
        let game = game(&dir);
        let both = game.texture("block/plain+block/over").unwrap();
        let shown = [9, 8, 7, 255];
        let want = [shown, [0, 255, 0, 0], [0, 0, 255, 0], BLUE].concat();
        assert_eq!(both.pixels, want);
        // The smaller one is scaled up, whichever side it is on.
        let dotted = game.texture("block/plain+block/dot").unwrap();
        assert_eq!(dotted.pixels, [shown; 4].concat());
        let dotted = game.texture("block/dot+minecraft:block/over").unwrap();
        let want = [shown, [9, 8, 7, 0], [9, 8, 7, 0], BLUE].concat();
        assert_eq!(dotted.pixels, want);
        assert!(game.texture("block/plain+block/wide").is_err());
        assert!(game.texture("block/plain+block/none").is_err());
    }
}
