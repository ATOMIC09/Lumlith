//! Finding the game's worlds folders and listing the worlds in them.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use world::WorldError;

/// One world found in a worlds folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldEntry {
    /// Name of the world's subfolder (a random id).
    pub folder: String,
    /// The display name from `levelname.txt`, if there is one.
    pub name: Option<String>,
    /// The world folder.
    pub path: PathBuf,
    /// When `level.dat` was last changed, if the system says.
    pub changed: Option<SystemTime>,
    /// The world's picture, `world_icon.jpeg`, if there is one.
    pub picture: Option<PathBuf>,
}

/// Native and Flatpak data roots, in preference order. Ignore relative XDG paths.
fn launcher_roots(home: Option<PathBuf>, data: Option<PathBuf>) -> Vec<PathBuf> {
    let home = home.filter(|p| p.is_absolute());
    let native = data
        .filter(|p| p.is_absolute())
        .or_else(|| home.as_ref().map(|p| p.join(".local/share")))
        .map(|p| p.join("mcpelauncher"));
    let flatpak = home.map(|p| p.join(".var/app/io.mrarm.mcpelauncher/data/mcpelauncher"));
    let mut roots: Vec<_> = native.into_iter().chain(flatpak).collect();
    roots.dedup();
    roots
}

pub(crate) fn mcpelauncher_roots() -> Vec<PathBuf> {
    let dir = |name| std::env::var_os(name).map(PathBuf::from);
    launcher_roots(dir("HOME"), dir("XDG_DATA_HOME"))
}

/// The game's worlds folders that exist on this machine.
pub fn default_worlds_dirs() -> Vec<PathBuf> {
    if cfg!(target_os = "linux") {
        return mcpelauncher_roots()
            .into_iter()
            .map(|root| root.join("games/com.mojang/minecraftWorlds"))
            .filter(|dir| dir.is_dir())
            .collect();
    }
    let mut found = Vec::new();
    if !cfg!(windows) {
        return found;
    }
    let tail = Path::new("games")
        .join("com.mojang")
        .join("minecraftWorlds");
    // Current installs: one worlds folder per user folder (`Shared`, numeric ids, ...).
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let users = Path::new(&appdata).join("Minecraft Bedrock").join("Users");
        let mut user_dirs: Vec<PathBuf> = match std::fs::read_dir(&users) {
            Ok(rd) => rd
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect(),
            Err(_) => Vec::new(),
        };
        user_dirs.sort();
        for user in user_dirs {
            let dir = user.join(&tail);
            if dir.is_dir() {
                found.push(dir);
            }
        }
    }
    // Older installs.
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let dir = Path::new(&local)
            .join("Packages")
            .join("Microsoft.MinecraftUWP_8wekyb3d8bbwe")
            .join("LocalState")
            .join(&tail);
        if dir.is_dir() {
            found.push(dir);
        }
    }
    found
}

/// Lists the worlds in `worlds_dir`: subfolders with `level.dat` and `db/`.
///
/// The result is sorted by name, then by folder.
pub fn list_worlds(worlds_dir: &Path) -> Result<Vec<WorldEntry>, WorldError> {
    let mut worlds = Vec::new();
    for entry in std::fs::read_dir(worlds_dir)? {
        let path = entry?.path();
        if !(path.join("level.dat").is_file() && path.join("db").is_dir()) {
            continue;
        }
        let Some(folder) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        let name = std::fs::read_to_string(path.join("levelname.txt"))
            .ok()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty());
        let changed = path
            .join("level.dat")
            .metadata()
            .and_then(|m| m.modified())
            .ok();
        let picture = Some(path.join("world_icon.jpeg")).filter(|p| p.is_file());
        worlds.push(WorldEntry {
            folder,
            name,
            path,
            changed,
            picture,
        });
    }
    worlds.sort_by(|a, b| (&a.name, &a.folder).cmp(&(&b.name, &b.folder)));
    Ok(worlds)
}

/// True when the game has the world in `world_dir` open; always false outside Windows.
///
/// Opens `db/LOCK` for reading only and closes it at once; nothing is written.
pub fn open_in_game(world_dir: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;

        const FILE_SHARE_READ: u32 = 1;
        const ERROR_SHARING_VIOLATION: i32 = 32;
        // Not sharing write access makes the open fail while another program writes the file.
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(world_dir.join("db").join("LOCK"))
            .is_err_and(|e| e.raw_os_error() == Some(ERROR_SHARING_VIOLATION))
    }
    #[cfg(not(windows))]
    {
        let _ = world_dir;
        false
    }
}

/// True when `path` is `dir` or lies inside it, comparing canonical paths.
///
/// False when either path cannot be canonicalized.
pub fn is_inside(path: &Path, dir: &Path) -> bool {
    match (path.canonicalize(), dir.canonicalize()) {
        (Ok(p), Ok(d)) => p.starts_with(d),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A temporary folder, removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(tag: &str) -> Temp {
            let dir =
                std::env::temp_dir().join(format!("lumlith-bedrock-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn fake_world(dir: &Path, name: Option<&str>) {
        std::fs::create_dir_all(dir.join("db")).unwrap();
        std::fs::write(dir.join("level.dat"), b"x").unwrap();
        if let Some(n) = name {
            std::fs::write(dir.join("levelname.txt"), format!("{n}\n")).unwrap();
        }
    }

    #[test]
    fn launcher_data_locations() {
        let tmp = Temp::new("launcher");
        let home = &tmp.0;
        let native = home.join(".local/share/mcpelauncher");
        let flatpak_data = home.join(".var/app/io.mrarm.mcpelauncher/data");
        let flatpak = flatpak_data.join("mcpelauncher");
        let roots = |data| launcher_roots(Some(home.clone()), data);
        assert_eq!(roots(None), [native.clone(), flatpak.clone()]);
        assert_eq!(roots(Some("relative".into())), [native, flatpak.clone()]);
        let custom = home.join("game data");
        assert_eq!(
            roots(Some(custom.clone())),
            [custom.join("mcpelauncher"), flatpak.clone()]
        );
        assert_eq!(roots(Some(flatpak_data)), [flatpak]);
        assert_eq!(
            launcher_roots(None, Some(custom.clone())),
            [custom.join("mcpelauncher")]
        );
        assert!(launcher_roots(None, None).is_empty());
    }

    #[test]
    fn lists_worlds_sorted() {
        let tmp = Temp::new("list");
        fake_world(&tmp.0.join("bbb"), Some("Alpha"));
        fake_world(&tmp.0.join("aaa"), None);
        std::fs::create_dir_all(tmp.0.join("ccc").join("db")).unwrap();
        std::fs::write(tmp.0.join("stray.txt"), b"x").unwrap();
        let worlds = list_worlds(&tmp.0).unwrap();
        let summary: Vec<(&str, Option<&str>)> = worlds
            .iter()
            .map(|w| (w.folder.as_str(), w.name.as_deref()))
            .collect();
        assert_eq!(summary, [("aaa", None), ("bbb", Some("Alpha"))]);
        assert_eq!(worlds[1].path, tmp.0.join("bbb"));
    }

    #[test]
    fn missing_folder_is_an_error() {
        let tmp = Temp::new("list-missing");
        assert!(list_worlds(&tmp.0.join("nope")).is_err());
    }

    #[test]
    fn inside_checks() {
        let tmp = Temp::new("inside");
        let sub = tmp.0.join("a").join("b");
        std::fs::create_dir_all(&sub).unwrap();
        assert!(is_inside(&sub, &tmp.0));
        assert!(!is_inside(&tmp.0, &sub));
        assert!(!is_inside(&sub, &tmp.0.join("missing")));
        assert!(!is_inside(&tmp.0.join("missing"), &tmp.0));
    }
}
