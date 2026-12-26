//! Which folders of an archive are worlds.

use std::path::Path;

use super::archive::Archive;
use crate::Edition;

/// The folders of the dimensions below the overworld's in the old and the new layout.
const NETHER: [&str; 2] = ["DIM-1/", "dimensions/minecraft/the_nether/"];
const END: [&str; 2] = ["DIM1/", "dimensions/minecraft/the_end/"];

/// One world of an archive. Folders end in `/`; the top is empty.
pub(super) struct Found {
    pub(super) dir: String,
    pub(super) edition: Edition,
    /// A Java world in the layout of 26.1 on.
    pub(super) new_layout: bool,
    /// The dimension folders a server keeps beside the world: the nether's and the End's.
    pub(super) beside: [Option<String>; 2],
}

impl Found {
    /// The world's folder without the closing `/`.
    pub(super) fn folder(&self) -> &str {
        self.dir.trim_end_matches('/')
    }
}

/// True when the folder `dimension` holds region files.
fn has_regions(archive: &Archive, dimension: &str) -> bool {
    let region = format!("{dimension}region/");
    archive.under(&region).any(|e| e.name.ends_with(".mca"))
}

/// The world in `dir`, which holds a `level.dat`, if it is one.
fn world_in(archive: &Archive, dir: &str) -> Option<Found> {
    let has = |folder: &str| archive.has(&format!("{dir}{folder}"));
    let new_layout = has("dimensions/minecraft/overworld/region/");
    let edition = if has("db/") {
        Edition::Bedrock
    } else if new_layout
        || ["region/", "DIM-1/region/", "DIM1/region/"]
            .into_iter()
            .any(has)
    {
        Edition::Java
    } else {
        return None;
    };
    Some(Found {
        dir: dir.to_string(),
        edition,
        new_layout,
        beside: [None, None],
    })
}

/// True for a folder whose name is absolute, holds `..` or starts at a drive: no world is
/// looked for in it.
fn outside(dir: &str) -> bool {
    let drive = dir.split('/').next().is_some_and(|p| p.ends_with(':'));
    let mut parts = dir.strip_suffix('/').unwrap_or(dir).split('/');
    !dir.is_empty() && (drive || parts.any(|p| matches!(p, "" | "." | "..")))
}

/// The worlds of an archive. Folders inside a world are no further worlds, and the folders a
/// server keeps for the nether and the End beside a Java world are part of it.
pub(super) fn find(archive: &Archive) -> Vec<Found> {
    let mut dirs: Vec<&str> = archive
        .entries
        .iter()
        .filter_map(|e| e.name.strip_suffix("level.dat"))
        .filter(|dir| (dir.is_empty() || dir.ends_with('/')) && !outside(dir))
        .collect();
    // Outer folders first.
    dirs.sort_by_key(|d| (d.matches('/').count(), *d));
    let mut worlds: Vec<Found> = Vec::new();
    for dir in dirs {
        if !worlds.iter().any(|w| dir.starts_with(&w.dir)) {
            worlds.extend(world_in(archive, dir));
        }
    }
    let mut taken = Vec::new();
    for world in &mut worlds {
        if world.edition != Edition::Java || world.dir.is_empty() {
            continue;
        }
        let parts = [("_nether", NETHER), ("_the_end", END)];
        for (slot, (ending, folders)) in parts.into_iter().enumerate() {
            let other = format!("{}{ending}/", world.folder());
            let [old, new] = folders.map(|f| format!("{other}{f}"));
            if !archive.has(&old) && !archive.has(&new) {
                continue;
            }
            world.beside[slot] = [new, old].into_iter().find(|f| has_regions(archive, f));
            taken.push(other);
        }
    }
    worlds.retain(|w| !taken.contains(&w.dir));
    worlds.sort_by(|a, b| a.dir.cmp(&b.dir));
    worlds
}

/// The places of the inner `.mcworld` files of the `.zip` file `file` that lie in no world.
pub(super) fn mcworlds(archive: &Archive, file: &Path, worlds: &[Found]) -> Vec<usize> {
    if super::ending(file) != "zip" {
        return Vec::new();
    }
    let inner = |name: &str| {
        super::without_mcworld(name) != name
            && !name.starts_with("__MACOSX/")
            && !worlds.iter().any(|w| name.starts_with(&w.dir))
    };
    let entries = archive.entries.iter().enumerate();
    entries
        .filter(|(_, e)| inner(&e.name))
        .map(|(at, _)| at)
        .collect()
}
