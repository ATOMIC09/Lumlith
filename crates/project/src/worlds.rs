//! The list of worlds of both editions.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::{Edition, Error, SavedBy, other};

/// One world found in a worlds folder or a saves folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldEntry {
    /// Name of the world's subfolder.
    pub folder: String,
    /// The name people gave the world, if it can be read.
    pub name: Option<String>,
    /// The world folder.
    pub path: PathBuf,
    /// When `level.dat` was last changed, if the system says.
    pub changed: Option<SystemTime>,
    /// The world's picture, if there is one.
    pub picture: Option<PathBuf>,
    /// The edition the world belongs to.
    pub edition: Edition,
    /// The version that saved a Java world last; `None` for Bedrock, and if `level.dat`
    /// cannot be read.
    pub saved_by: Option<SavedBy>,
}

impl WorldEntry {
    /// True for a world of a version too old to be read.
    pub fn too_old(&self) -> bool {
        self.saved_by.as_ref().is_some_and(SavedBy::too_old)
    }
}

impl From<bedrock::discover::WorldEntry> for WorldEntry {
    fn from(w: bedrock::discover::WorldEntry) -> WorldEntry {
        WorldEntry {
            folder: w.folder,
            name: w.name,
            path: w.path,
            changed: w.changed,
            picture: w.picture,
            edition: Edition::Bedrock,
            saved_by: None,
        }
    }
}

impl From<java::discover::Entry> for WorldEntry {
    fn from(w: java::discover::Entry) -> WorldEntry {
        WorldEntry {
            folder: w.folder,
            name: w.name,
            path: w.path,
            changed: w.changed,
            picture: w.picture,
            edition: Edition::Java,
            saved_by: w.saved_by,
        }
    }
}

/// The worlds of the Bedrock worlds folders `dirs` and the Java saves folders `saves`, folder by
/// folder. A Bedrock folder that cannot be read is an error only when there is no Java world to
/// show; `chosen`, the user's own worlds folder, never is one. A saves folder that cannot be read
/// has no worlds.
pub(crate) fn list(
    dirs: &[PathBuf],
    saves: &[PathBuf],
    chosen: Option<&Path>,
) -> Result<Vec<WorldEntry>, Error> {
    if dirs.is_empty() && !saves.iter().any(|d| d.is_dir()) {
        return Err(Error::NoWorldsFolder);
    }
    let mut worlds: Vec<WorldEntry> = Vec::new();
    let mut failed = None;
    for dir in dirs {
        match bedrock::discover::list_worlds(dir) {
            Ok(found) => worlds.extend(found.into_iter().map(WorldEntry::from)),
            Err(_) if Some(dir.as_path()) == chosen => {}
            Err(e) => failed = failed.or(Some(e)),
        }
    }
    let bedrock = worlds.len();
    for dir in saves {
        if let Ok(found) = java::discover::list_worlds(dir) {
            worlds.extend(found.into_iter().map(WorldEntry::from));
        }
    }
    match failed {
        Some(e) if worlds.len() == bedrock => Err(other(e)),
        _ => Ok(worlds),
    }
}
