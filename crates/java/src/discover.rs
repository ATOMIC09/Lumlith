//! Finding the game's folder and listing the worlds in a saves folder.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rayon::prelude::*;
use world::WorldError;

use crate::level::Level;
use crate::save::dimension_folders;

/// The data version of release 1.13, the oldest whose worlds are read.
const FIRST_DATA_VERSION: i32 = 1519;

/// The version of the game that saved a world last, as its `level.dat` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedBy {
    /// The number of the version of the game's data; 0 when `level.dat` gives none, which only
    /// old versions do.
    pub data_version: i32,
    /// The name of the version, such as `1.14.4`, if `level.dat` gives it.
    pub name: Option<String>,
}

impl SavedBy {
    /// True when the version is older than 1.13.
    pub fn too_old(&self) -> bool {
        self.data_version < FIRST_DATA_VERSION
    }
}

/// One world found in a saves folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Name of the world's subfolder.
    pub folder: String,
    /// The name people gave the world, if `level.dat` can be read.
    pub name: Option<String>,
    /// The world folder.
    pub path: PathBuf,
    /// When `level.dat` was last changed, if the system says.
    pub changed: Option<SystemTime>,
    /// The world's picture, `icon.png`, if there is one.
    pub picture: Option<PathBuf>,
    /// The version that saved it last, if `level.dat` can be read.
    pub saved_by: Option<SavedBy>,
}

/// The game's folders that exist on this machine.
pub fn default_folders() -> Vec<PathBuf> {
    let variable = |name| std::env::var_os(name).map(PathBuf::from);
    let folder = if cfg!(windows) {
        variable("APPDATA").map(|d| d.join(".minecraft"))
    } else if cfg!(target_os = "macos") {
        variable("HOME").map(|d| d.join("Library/Application Support/minecraft"))
    } else {
        variable("HOME").map(|d| d.join(".minecraft"))
    };
    folder.into_iter().filter(|f| f.is_dir()).collect()
}

/// True when `folder` holds `level.dat` and the region folder of a dimension.
pub fn is_world(folder: &Path) -> bool {
    folder.join("level.dat").is_file()
        && dimension_folders(folder)
            .iter()
            .any(|d| d.join("region").is_dir())
}

/// The path, size and time of `level.dat` and of every file in the region and entities folders,
/// sorted; `None` when `level.dat` cannot be looked at. Nothing is opened.
pub fn file_marks(folder: &Path) -> Option<Vec<(PathBuf, u64, SystemTime)>> {
    let mark = |path: PathBuf| {
        let data = path.metadata().ok()?;
        Some((path, data.len(), data.modified().ok()?))
    };
    let mut marks = vec![mark(folder.join("level.dat"))?];
    for dimension in dimension_folders(folder) {
        for kind in ["region", "entities"] {
            let Ok(files) = std::fs::read_dir(dimension.join(kind)) else {
                continue;
            };
            marks.extend(files.filter_map(|f| mark(f.ok()?.path())));
        }
    }
    marks.sort();
    Some(marks)
}

/// Lists the worlds in a saves folder, sorted by name, then by folder.
pub fn list_worlds(saves: &Path) -> Result<Vec<Entry>, WorldError> {
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(saves)? {
        paths.push(entry?.path());
    }
    let mut worlds: Vec<Entry> = paths
        .into_par_iter()
        .filter(|p| is_world(p))
        .filter_map(|path| {
            let folder = path.file_name()?.to_string_lossy().into_owned();
            let level = path.join("level.dat");
            let read = Level::read(&level).ok();
            let saved_by = read.as_ref().map(|l| SavedBy {
                data_version: l.data_version,
                name: l.version_name.clone(),
            });
            Some(Entry {
                folder,
                name: read.and_then(|l| l.name),
                saved_by,
                changed: level.metadata().and_then(|m| m.modified()).ok(),
                picture: Some(path.join("icon.png")).filter(|p| p.is_file()),
                path,
            })
        })
        .collect();
    worlds.sort_by(|a, b| (&a.name, &a.folder).cmp(&(&b.name, &b.folder)));
    Ok(worlds)
}

/// True when the game has the world open; always false outside Windows.
///
/// The game locks the first byte of `session.lock`, which is read here; nothing is written.
pub fn open_in_game(folder: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::io::Read;

        const ERROR_LOCK_VIOLATION: i32 = 33;
        std::fs::File::open(folder.join("session.lock"))
            .and_then(|mut f| f.read(&mut [0u8; 1]))
            .is_err_and(|e| e.raw_os_error() == Some(ERROR_LOCK_VIOLATION))
    }
    #[cfg(not(windows))]
    {
        let _ = folder;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_than_1_13_is_too_old() {
        let saved = |data_version| SavedBy {
            data_version,
            name: None,
        };
        // No `DataVersion`, 1.12.2 and 1.13.
        assert!(saved(0).too_old() && saved(1343).too_old());
        assert!(!saved(1519).too_old());
    }
}
