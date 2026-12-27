//! The world's `level.dat` file.

use std::io::Read;
use std::path::Path;

use flate2::read::GzDecoder;
use world::WorldError;

use crate::nbt::{Tag, read_root};
use crate::player::InLevel;

/// The largest unpacked `level.dat` that is read.
const MAX_LEVEL: u64 = 64 << 20;

/// What is used of `level.dat`.
pub(crate) struct Level {
    pub name: Option<String>,
    pub data_version: i32,
    pub version_name: Option<String>,
    /// A snapshot of the game saved the world.
    pub snapshot: bool,
    pub spawn: Option<[i32; 2]>,
    /// What it says of the world's own player.
    pub player: InLevel,
    /// The mod loaders that have run the world.
    pub mods: Vec<&'static str>,
}

/// The mod loaders among the brands in `Data.ServerBrands`.
fn mods_of(data: &Tag) -> Vec<&'static str> {
    let brands = data.get("ServerBrands").and_then(Tag::as_list);
    let brands = brands.unwrap_or_default();
    [
        ("fabric", "Fabric"),
        ("forge", "Forge"),
        ("neoforge", "NeoForge"),
        ("quilt", "Quilt"),
    ]
    .into_iter()
    .filter(|(brand, _)| brands.iter().any(|b| b.as_str() == Some(brand)))
    .map(|(_, name)| name)
    .collect()
}

/// Removes the colour codes, `§` and the character after it.
fn plain(text: &str) -> String {
    let mut chars = text.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out.trim().to_owned()
}

/// x and z of the spawn point, if it lies in the overworld.
fn spawn_of(data: &Tag) -> Option<[i32; 2]> {
    if let Some(spawn) = data.get("spawn") {
        let dimension = spawn.get("dimension").and_then(Tag::as_str);
        if dimension.is_some_and(|d| d != "minecraft:overworld") {
            return None;
        }
        let pos = spawn.get("pos")?;
        return match pos.as_int_array() {
            Some([x, _, z]) => Some([*x, *z]),
            _ => match pos.as_list()? {
                [x, _, z] => Some([x.as_int()?, z.as_int()?]),
                _ => None,
            },
        };
    }
    Some([data.get("SpawnX")?.as_int()?, data.get("SpawnZ")?.as_int()?])
}

impl Level {
    pub(crate) fn read(path: &Path) -> Result<Level, WorldError> {
        let file = std::fs::File::open(path)?;
        let mut bytes = Vec::new();
        GzDecoder::new(file)
            .take(MAX_LEVEL)
            .read_to_end(&mut bytes)
            .map_err(|e| WorldError::Corrupt(format!("level.dat cannot be unpacked: {e}")))?;
        let (_, root) = read_root(&bytes)?;
        let data = root
            .get("Data")
            .ok_or_else(|| WorldError::Corrupt("level.dat has no Data".to_owned()))?;
        Ok(Level {
            name: data
                .get("LevelName")
                .and_then(Tag::as_str)
                .map(plain)
                .filter(|n| !n.is_empty()),
            data_version: data.get("DataVersion").and_then(Tag::as_int).unwrap_or(0),
            version_name: data
                .get("Version")
                .and_then(|v| v.get("Name"))
                .and_then(Tag::as_str)
                .map(str::to_owned),
            snapshot: data
                .get("Version")
                .and_then(|v| v.get("Snapshot"))
                .and_then(Tag::as_int)
                == Some(1),
            spawn: spawn_of(data),
            player: InLevel::of(data),
            mods: mods_of(data),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_mod_loaders_are_mods() {
        let data = |brands: &[&str]| {
            let list = brands.iter().map(|b| Tag::String((*b).to_owned()));
            Tag::Compound(vec![("ServerBrands".to_owned(), Tag::List(list.collect()))])
        };
        assert_eq!(
            mods_of(&data(&["vanilla", "quilt", "fabric", "paper"])),
            ["Fabric", "Quilt"]
        );
        assert_eq!(
            mods_of(&data(&["forge", "neoforge"])),
            ["Forge", "NeoForge"]
        );
        assert!(mods_of(&data(&["vanilla"])).is_empty());
        assert!(mods_of(&Tag::Compound(Vec::new())).is_empty());
    }
}
