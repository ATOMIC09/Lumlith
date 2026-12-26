//! The folders the program looks in, with the two the user can choose in the window.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};

use bedrock::discover::{WorldEntry, default_worlds_dirs, list_worlds};

use crate::{Error, Folders, OpenWorld, Packs, other, sort_newest_first};

/// What the user chose; all clones of a [`Places`] share it.
#[derive(Debug, Default)]
struct Chosen {
    game: Option<PathBuf>,
    worlds: Option<PathBuf>,
}

/// The [`Folders`] of a run and the user's own choices, which may change while it runs.
///
/// A chosen folder that is not there is passed over.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// The folders of this run; a folder given here goes before a chosen one.
    pub folders: Folders,
    chosen: Arc<RwLock<Chosen>>,
}

impl From<Folders> for Places {
    fn from(folders: Folders) -> Places {
        Places {
            folders,
            ..Places::default()
        }
    }
}

impl Places {
    /// Chooses the game's folder, or with `None` leaves it to be found.
    pub fn choose_game(&self, folder: Option<PathBuf>) {
        let mut chosen = self.chosen.write().unwrap_or_else(PoisonError::into_inner);
        chosen.game = folder;
    }

    /// Chooses a folder of further worlds, or none.
    pub fn choose_worlds(&self, folder: Option<PathBuf>) {
        let mut chosen = self.chosen.write().unwrap_or_else(PoisonError::into_inner);
        chosen.worlds = folder;
    }

    /// The chosen game folder, also while it is not there.
    pub fn game(&self) -> Option<PathBuf> {
        let chosen = self.chosen.read().unwrap_or_else(PoisonError::into_inner);
        chosen.game.clone()
    }

    /// The chosen worlds folder, also while it is not there.
    pub fn worlds(&self) -> Option<PathBuf> {
        let chosen = self.chosen.read().unwrap_or_else(PoisonError::into_inner);
        chosen.worlds.clone()
    }

    /// The given worlds folder alone, else the game's own and the chosen one.
    pub fn worlds_dirs(&self) -> Vec<PathBuf> {
        if self.folders.worlds_dir.is_some() {
            return self.folders.worlds_dirs();
        }
        let mut dirs = default_worlds_dirs();
        dirs.extend(self.worlds().filter(|d| d.is_dir()));
        dirs
    }

    /// All worlds, each once, the last changed first.
    pub fn worlds_newest_first(&self) -> Result<Vec<WorldEntry>, Error> {
        let chosen = self.worlds();
        newest_first(&self.worlds_dirs(), chosen.as_deref())
    }

    /// [`Folders::open_world`] for Bedrock worlds alone; a world in the chosen folder is copied
    /// first too.
    pub fn open_world(&self, spec: &str) -> Result<OpenWorld, Error> {
        self.folders.open_in(spec, &self.worlds_dirs(), false)
    }

    /// [`Folders::open_packs`], with the chosen game folder before the found ones.
    pub fn open_packs(&self) -> Result<Packs, Error> {
        self.folders.packs_with(self.game().as_deref())
    }

    /// [`Folders::map_cache`].
    pub fn map_cache(&self, spec: &str) -> Option<PathBuf> {
        self.folders.map_cache_in(spec, &self.worlds_dirs())
    }
}

/// The worlds of `dirs`, each once. A `chosen` folder that cannot be read has none.
fn newest_first(dirs: &[PathBuf], chosen: Option<&Path>) -> Result<Vec<WorldEntry>, Error> {
    if dirs.is_empty() {
        return Err(Error::NoWorldsFolder);
    }
    let mut worlds = Vec::new();
    for dir in dirs {
        match list_worlds(dir) {
            Ok(found) => worlds.extend(found),
            Err(_) if Some(dir.as_path()) == chosen => {}
            Err(e) => return Err(other(e)),
        }
    }
    // The chosen folder may be one of the game's, under another name.
    let mut seen = HashSet::new();
    worlds.retain(|w| seen.insert(w.path.canonicalize().unwrap_or_else(|_| w.path.clone())));
    sort_newest_first(&mut worlds);
    Ok(worlds)
}

/// The resource packs folder of `folder`: itself, or where an installed game keeps it.
pub fn game_packs(folder: &Path) -> Option<PathBuf> {
    let tails: [&[&str]; 4] = [
        &[],
        &["data", "resource_packs"],
        &["Content", "data", "resource_packs"],
        &["Minecraft for Windows", "Content", "data", "resource_packs"],
    ];
    tails
        .iter()
        .map(|tail| tail.iter().fold(folder.to_path_buf(), |at, p| at.join(p)))
        // The base pack is what the packs cannot be opened without.
        .find(|packs| packs.join("vanilla").is_dir())
}

/// True when `folder` holds at least one world.
pub fn has_worlds(folder: &Path) -> bool {
    list_worlds(folder).is_ok_and(|worlds| !worlds.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new empty folder for one test.
    fn temp(name: &str) -> PathBuf {
        let name = format!("lumlith-places-{name}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_packs_are_found_at_each_depth() {
        let dir = temp("packs");
        assert_eq!(game_packs(&dir), None);
        let install = dir.join("Minecraft for Windows");
        let packs = install.join("Content").join("data").join("resource_packs");
        std::fs::create_dir_all(packs.join("vanilla")).unwrap();
        for folder in [
            packs.clone(),
            install.join("Content"),
            install.clone(),
            dir.clone(),
        ] {
            assert_eq!(game_packs(&folder), Some(packs.clone()));
        }
        assert_eq!(game_packs(&packs.join("vanilla")), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_world_is_listed_once_and_a_missing_chosen_folder_is_passed_over() {
        let dir = temp("worlds");
        assert!(!has_worlds(&dir));
        std::fs::create_dir_all(dir.join("w").join("db")).unwrap();
        std::fs::write(dir.join("w").join("level.dat"), b"x").unwrap();
        assert!(has_worlds(&dir) && !has_worlds(&dir.join("w")));
        let twice = [dir.clone(), dir.join("w").join("..")];
        assert_eq!(newest_first(&twice, None).unwrap().len(), 1);
        let gone = dir.join("gone");
        let dirs = [dir.clone(), gone.clone()];
        assert_eq!(newest_first(&dirs, Some(&gone)).unwrap().len(), 1);
        assert!(newest_first(&dirs, None).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn clones_share_the_choice_and_a_given_folder_replaces_all() {
        let dir = temp("chosen");
        let places = Places::default();
        let clone = places.clone();
        places.choose_worlds(Some(dir.clone()));
        assert_eq!(clone.worlds_dirs().last(), Some(&dir));
        places.choose_worlds(Some(dir.join("gone")));
        assert!(!clone.worlds_dirs().contains(&dir.join("gone")));
        assert_eq!(clone.worlds(), Some(dir.join("gone")), "still chosen");
        let given = Places::from(Folders {
            worlds_dir: Some(PathBuf::from("given")),
            ..Folders::default()
        });
        given.choose_worlds(Some(dir.clone()));
        assert_eq!(given.worlds_dirs(), [PathBuf::from("given")]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
