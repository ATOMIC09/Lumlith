//! The folders the program looks in, with the three the user can choose.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};

use bedrock::discover::{default_worlds_dirs, list_worlds};

use crate::open_world::find_world;
use crate::{
    Edition, Error, Folders, JavaVersion, OpenWorld, Packs, WorldEntry, edition, saves_of,
    sort_newest_first, worlds,
};

/// What the user chose; all clones of a [`Places`] share it.
#[derive(Debug, Default)]
struct Chosen {
    game: Option<PathBuf>,
    worlds: Option<PathBuf>,
    java: Option<PathBuf>,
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

    /// Chooses the Java game's folder, or with `None` leaves it to be found.
    pub fn choose_java(&self, folder: Option<PathBuf>) {
        let mut chosen = self.chosen.write().unwrap_or_else(PoisonError::into_inner);
        chosen.java = folder;
    }

    /// The chosen Java folder, also while it is not there.
    pub fn java(&self) -> Option<PathBuf> {
        let chosen = self.chosen.read().unwrap_or_else(PoisonError::into_inner);
        chosen.java.clone()
    }

    /// The Java folder given for this run alone, else the chosen one and then the game's own,
    /// each once.
    pub fn java_dirs(&self) -> Vec<PathBuf> {
        if let Some(given) = &self.folders.java_dir {
            return vec![given.clone()];
        }
        let mut dirs: Vec<PathBuf> = self.java().filter(|d| d.is_dir()).into_iter().collect();
        dirs.extend(java::discover::default_folders());
        let mut seen = HashSet::new();
        dirs.retain(|d| seen.insert(d.canonicalize().unwrap_or_else(|_| d.clone())));
        dirs
    }

    /// The jar of the first Java folder that has a usable version.
    fn java_jar(&self) -> Option<PathBuf> {
        let dirs = self.java_dirs();
        dirs.iter().find_map(|d| edition::java_jar(Some(d)))
    }

    /// Whether an installed Java Edition that can be read is there, and the version whose files
    /// are taken, if it says it. It reads the game's files: not for the window's thread.
    pub fn java_game(&self) -> (bool, Option<JavaVersion>) {
        let jar = self.java_jar();
        let version = jar.as_deref().and_then(java::versions::of_jar);
        (jar.is_some(), version)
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

    /// All worlds of both editions, each once, the last changed first.
    pub fn worlds_newest_first(&self) -> Result<Vec<WorldEntry>, Error> {
        let chosen = self.worlds();
        let saves = saves_of(self.java_dirs());
        newest_first(&self.worlds_dirs(), &saves, chosen.as_deref())
    }

    /// [`Folders::open_world`]; a Bedrock world in the chosen folder is copied first too.
    pub fn open_world(&self, spec: &str) -> Result<OpenWorld, Error> {
        let saves = saves_of(self.java_dirs());
        self.folders.open_in(spec, &self.worlds_dirs(), &saves)
    }

    /// The folder `spec` stands for: a path, or a name in a worlds folder or a saves folder.
    pub fn world_dir(&self, spec: &str) -> Option<PathBuf> {
        let saves = saves_of(self.java_dirs());
        find_world(spec, &self.worlds_dirs(), &saves).map(|(dir, _)| dir)
    }

    /// [`Folders::packs_for`], with the user's chosen folders.
    pub fn packs_for(&self, world: &OpenWorld) -> Result<Packs, Error> {
        match world.edition() {
            Some(Edition::Bedrock) => return self.open_packs(),
            Some(Edition::Java) => {}
            // As for `Folders`: only a missing Bedrock game is passed over.
            None => match self.open_packs() {
                Err(Error::NoPacksFolder) => {}
                found => return found,
            },
        }
        let Some(jar) = self.java_jar() else {
            return Err(match world.edition() {
                Some(_) => Error::NoJavaGame,
                None => Error::NoPacksFolder,
            });
        };
        let folders = Folders {
            java_dir: Some(jar),
            ..self.folders.clone()
        };
        folders.packs_for(world)
    }

    /// [`Folders::open_packs`], with the chosen game folder before the found ones.
    pub fn open_packs(&self) -> Result<Packs, Error> {
        self.folders.packs_with(self.game().as_deref())
    }

    /// [`Folders::map_cache`].
    pub fn map_cache(&self, spec: &str) -> Option<PathBuf> {
        let saves = saves_of(self.java_dirs());
        self.folders.map_cache_in(spec, &self.worlds_dirs(), &saves)
    }
}

/// The worlds of `dirs` and `saves`, each once, the last changed first; see [`worlds::list`].
fn newest_first(
    dirs: &[PathBuf],
    saves: &[PathBuf],
    chosen: Option<&Path>,
) -> Result<Vec<WorldEntry>, Error> {
    let mut worlds = worlds::list(dirs, saves, chosen)?;
    // Two folders may be one under other names.
    let mut seen = HashSet::new();
    worlds.retain(|w| seen.insert(w.path.canonicalize().unwrap_or_else(|_| w.path.clone())));
    sort_newest_first(&mut worlds);
    Ok(worlds)
}

/// The folder to keep for the Java folder the user picked: `picked` itself when it has a usable
/// version of the game or worlds, the folder around a picked `saves`, or `picked/.minecraft`.
pub fn java_folder(picked: &Path) -> Option<PathBuf> {
    let fits = |dir: &Path| {
        java::versions::newest(dir).is_some()
            || java::discover::list_worlds(&dir.join("saves")).is_ok_and(|w| !w.is_empty())
    };
    if fits(picked) {
        return Some(picked.to_path_buf());
    }
    if picked.file_name().is_some_and(|n| n == "saves")
        && let Some(around) = picked.parent()
        && fits(around)
    {
        return Some(around.to_path_buf());
    }
    Some(picked.join(".minecraft")).filter(|d| fits(d))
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
        assert_eq!(newest_first(&twice, &[], None).unwrap().len(), 1);
        let gone = dir.join("gone");
        let dirs = [dir.clone(), gone.clone()];
        assert_eq!(newest_first(&dirs, &[], Some(&gone)).unwrap().len(), 1);
        assert!(newest_first(&dirs, &[], None).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn both_editions_are_listed_and_neither_hides_the_other() {
        let dir = temp("both");
        let bedrock = dir.join("bedrock");
        std::fs::create_dir_all(bedrock.join("b").join("db")).unwrap();
        std::fs::write(bedrock.join("b").join("level.dat"), b"x").unwrap();
        let saves = dir.join("game").join("saves");
        std::fs::create_dir_all(saves.join("j").join("region")).unwrap();
        std::fs::write(saves.join("j").join("level.dat"), b"x").unwrap();
        let gone = dir.join("gone");
        let editions = |dirs: &[PathBuf], saves: &[PathBuf]| {
            let found = newest_first(dirs, saves, None).unwrap();
            let mut found: Vec<_> = found.iter().map(|w| w.edition.name()).collect();
            found.sort_unstable();
            found
        };
        let (dirs, saved) = ([bedrock.clone()], [saves.clone(), saves.clone()]);
        assert_eq!(editions(&dirs, &saved), ["Bedrock", "Java"]);
        assert_eq!(editions(&dirs, std::slice::from_ref(&gone)), ["Bedrock"]);
        assert_eq!(editions(std::slice::from_ref(&gone), &saved), ["Java"]);
        assert_eq!(editions(&[], &saved), ["Java"]);
        let game = dir.join("game");
        assert_eq!(java_folder(&game), Some(game.clone()));
        assert_eq!(java_folder(&saves), Some(game.clone()));
        assert_eq!(java_folder(&bedrock), None);
        std::fs::rename(&game, dir.join(".minecraft")).unwrap();
        assert_eq!(java_folder(&dir), Some(dir.join(".minecraft")));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_java_folders_are_the_given_one_or_the_chosen_first() {
        let dir = temp("java-dirs");
        let places = Places::default();
        places.choose_java(Some(dir.clone()));
        assert_eq!(places.java_dirs().first(), Some(&dir));
        places.choose_java(Some(dir.join("gone")));
        assert!(!places.java_dirs().contains(&dir.join("gone")));
        let given = Places::from(Folders {
            java_dir: Some(PathBuf::from("given")),
            ..Folders::default()
        });
        given.choose_java(Some(dir.clone()));
        assert_eq!(given.java_dirs(), [PathBuf::from("given")]);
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
