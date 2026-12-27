//! The places the user has saved, by world, in a small JSON file of their own. Nothing is ever
//! written into a world.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use world::Dimension;

use crate::dimension_name;

/// The name of the file, beside the settings file.
pub const PLACES_FILE: &str = "places.json";
/// The version of the file's layout.
const VERSION: u64 = 1;

/// The places file that belongs to the settings file `settings`.
pub fn places_file(settings: &Path) -> PathBuf {
    settings.with_file_name(PLACES_FILE)
}

/// A place the user saved: a block and its name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedPlace {
    /// What the user called it.
    pub name: String,
    /// Its dimension.
    #[serde(with = "dimension")]
    pub dimension: Dimension,
    /// East.
    pub x: i32,
    /// Up.
    pub y: i32,
    /// South.
    pub z: i32,
}

/// A dimension by its name.
mod dimension {
    use serde::{Deserialize, Deserializer, Serializer, de};
    use world::Dimension;

    use super::dimension_name;

    pub fn serialize<S: Serializer>(dim: &Dimension, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(dimension_name(*dim))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Dimension, D::Error> {
        let name = String::deserialize(from)?;
        let all = [Dimension::Overworld, Dimension::Nether, Dimension::End];
        let found = all.into_iter().find(|&d| dimension_name(d) == name);
        found.ok_or_else(|| de::Error::custom("unknown dimension"))
    }
}

type Worlds = BTreeMap<String, Vec<SavedPlace>>;

#[derive(Serialize)]
struct Written<'a> {
    version: u64,
    worlds: &'a Worlds,
}

/// The places of all worlds. A world is named by the text the program names it by; one that is
/// gone keeps its places.
#[derive(Debug)]
pub struct PlaceStore {
    /// `None` keeps the places only as long as the store.
    file: Option<PathBuf>,
    worlds: Worlds,
    readable: bool,
}

/// The places in `file`; `None` for a file that is damaged, newer or cannot be read.
fn read(file: &Path) -> Option<Worlds> {
    let bytes = match fs::read(file) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Some(Worlds::new()),
        Err(_) => return None,
    };
    let mut value: Value = serde_json::from_slice(&bytes).ok()?;
    if value.get("version").and_then(Value::as_u64) != Some(VERSION) {
        return None;
    }
    serde_json::from_value(value.get_mut("worlds")?.take()).ok()
}

/// Writes `worlds` to `file` through a temporary file, making its folder.
fn write(file: &Path, worlds: &Worlds) -> io::Result<()> {
    let written = Written {
        version: VERSION,
        worlds,
    };
    let text = serde_json::to_vec_pretty(&written)?;
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut part = OsString::from(file);
    part.push(format!(".{}.part", std::process::id()));
    let written = fs::write(&part, text).and_then(|()| fs::rename(&part, file));
    if written.is_err() {
        // Best effort; the write's error is the one to tell.
        let _ = fs::remove_file(&part);
    }
    written
}

impl PlaceStore {
    /// Reads the places of `file`; a missing file has none.
    pub fn load(file: Option<PathBuf>) -> PlaceStore {
        let read = file.as_deref().map_or_else(|| Some(Worlds::new()), read);
        PlaceStore {
            file,
            readable: read.is_some(),
            worlds: read.unwrap_or_default(),
        }
    }

    /// False when the file is damaged or newer: it is left alone and nothing can be saved.
    pub fn readable(&self) -> bool {
        self.readable
    }

    /// The places of a world, in the order they were saved.
    pub fn of(&self, world: &str) -> &[SavedPlace] {
        self.worlds.get(world).map_or(&[], Vec::as_slice)
    }

    /// Saves a further place of a world.
    pub fn add(&mut self, world: &str, place: SavedPlace) -> io::Result<()> {
        self.change(world, |places| places.push(place))
    }

    /// Gives the place equal to `place` another name.
    pub fn rename(&mut self, world: &str, place: &SavedPlace, name: &str) -> io::Result<()> {
        self.change(world, |places| {
            if let Some(held) = places.iter_mut().find(|p| *p == place) {
                held.name = name.to_string();
            }
        })
    }

    /// Removes one place equal to `place`.
    pub fn remove(&mut self, world: &str, place: &SavedPlace) -> io::Result<()> {
        self.change(world, |places| {
            if let Some(at) = places.iter().position(|p| p == place) {
                places.remove(at);
            }
        })
    }

    /// Changes the places of a world, on what the file holds now, as another window may have
    /// written it since.
    fn change(&mut self, world: &str, act: impl FnOnce(&mut Vec<SavedPlace>)) -> io::Result<()> {
        if let Some(file) = &self.file {
            let now = read(file);
            self.readable = now.is_some();
            let Some(now) = now else {
                return Err(io::Error::other("the places could not be read"));
            };
            self.worlds = now;
        }
        let mut worlds = self.worlds.clone();
        let places = worlds.entry(world.to_string()).or_default();
        act(places);
        if places.is_empty() {
            worlds.remove(world);
        }
        if let Some(file) = &self.file {
            write(file, &worlds)?;
        }
        self.worlds = worlds;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let name = format!("lumlith-places-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn place(name: &str, x: i32) -> SavedPlace {
        SavedPlace {
            name: name.to_string(),
            dimension: Dimension::Nether,
            x,
            y: 64,
            z: -3,
        }
    }

    #[test]
    fn places_of_two_worlds_and_of_one_in_a_file_come_back() {
        let dir = temp("round");
        let file = places_file(&dir.join("settings.json"));
        assert_eq!(file, dir.join("places.json"));
        let mut store = PlaceStore::load(Some(file.clone()));
        assert!(store.readable() && store.of("Town").is_empty());
        let zipped = r"backups.zip\New World";
        store.add("Town", place("Mill", 1)).unwrap();
        store.add("Town", place("Mill", 1)).unwrap();
        store.add(zipped, place("Camp", 2)).unwrap();
        let mut again = PlaceStore::load(Some(file.clone()));
        assert_eq!(again.of("Town"), [place("Mill", 1), place("Mill", 1)]);
        assert_eq!(again.of(zipped), [place("Camp", 2)]);
        again.rename("Town", &place("Mill", 1), "Farm").unwrap();
        again.remove(zipped, &place("Camp", 2)).unwrap();
        // The first store has not seen it, and writes on what the file holds.
        store.remove("Town", &place("Mill", 1)).unwrap();
        let last = PlaceStore::load(Some(file));
        assert_eq!(last.of("Town"), [place("Farm", 1)]);
        assert!(last.of(zipped).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_damaged_or_newer_file_is_never_overwritten() {
        let dir = temp("bad");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join(PLACES_FILE);
        for text in [
            "not json",
            r#"{"version": 2, "worlds": {}}"#,
            r#"{"version": 1, "worlds": {"a": [{"name": "x"}]}}"#,
        ] {
            fs::write(&file, text).unwrap();
            let mut store = PlaceStore::load(Some(file.clone()));
            assert!(!store.readable(), "{text}");
            assert!(store.add("a", place("b", 0)).is_err());
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn without_a_file_places_are_only_held() {
        let mut store = PlaceStore::load(None);
        store.add("Town", place("Mill", 1)).unwrap();
        assert_eq!(store.of("Town").len(), 1);
    }
}
