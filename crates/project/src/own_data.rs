//! All the program has saved in its own folder of the local app data, for its removal: the map
//! caches, leftover copies of worlds and the settings file.

use std::fs;
use std::path::{Path, PathBuf};

use bedrock::snapshot::{default_cache_root, delete_leftovers, leftovers_size};

use crate::{clear_map_caches, map_caches_size};

/// The settings file's name in the folder, as [`crate::settings_path`] gives it.
const SETTINGS: &str = "settings.json";

/// The program's folder, or `None` when the needed variable is not set. Meant for Windows, where
/// caches and settings share it.
pub fn own_data_folder() -> Option<PathBuf> {
    default_cache_root()
}

/// True when `path` is a folder itself: a link or junction to one is not.
fn is_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// The size of the settings file in `folder`, if it is a plain file.
fn settings_size(folder: &Path) -> Option<u64> {
    let meta = fs::symlink_metadata(folder.join(SETTINGS)).ok()?;
    meta.is_file().then_some(meta.len())
}

/// The bytes of all that [`delete_own_data`] would delete; `None` when there is nothing.
pub fn own_data_size(folder: &Path) -> Option<u64> {
    if !is_folder(folder) {
        return None;
    }
    let maps = folder.join("maps");
    let caches = is_folder(&maps).then(|| map_caches_size(&maps)).flatten();
    let copies = Some(leftovers_size(&folder.join("snapshots"))).filter(|&n| n > 0);
    [caches, copies, settings_size(folder)]
        .into_iter()
        .flatten()
        .reduce(u64::saturating_add)
}

/// Deletes the map caches, the copies of worlds nobody holds and the settings file in `folder`,
/// then the folders that left empty.
///
/// No link or junction is followed, `folder` itself included; foreign files stay, and so does what
/// cannot be deleted, without an error.
pub fn delete_own_data(folder: &Path) {
    if !is_folder(folder) {
        return;
    }
    let maps = folder.join("maps");
    let snapshots = folder.join("snapshots");
    if is_folder(&maps) {
        clear_map_caches(&maps);
    }
    delete_leftovers(&snapshots);
    if settings_size(folder).is_some() {
        let _ = fs::remove_file(folder.join(SETTINGS));
    }
    // `remove_dir` leaves a folder that holds something; a junction is not touched at all.
    for dir in [&maps, &snapshots, &folder.to_path_buf()] {
        if is_folder(dir) {
            let _ = fs::remove_dir(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A temporary folder, removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(tag: &str) -> Temp {
            let name = format!("lumlith-own-{tag}-{}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn file(path: PathBuf, bytes: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![b'x'; bytes]).unwrap();
    }

    /// One cache file, one leftover copy and the settings in `folder`: 1 + 2 + 4 bytes.
    fn fill(folder: &Path) {
        file(folder.join("maps/town-01234567/overworld/r.0.0.map"), 1);
        file(folder.join("snapshots/town/level.dat"), 2);
        file(folder.join("snapshots/town.lock"), 0);
        file(folder.join(SETTINGS), 4);
    }

    /// Makes `link` point at the folder `target`.
    fn link_dir(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        // A junction, which needs no special right.
        #[cfg(windows)]
        assert!(
            std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .args([link, target])
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap()
                .success()
        );
    }

    #[test]
    fn all_own_data_goes_and_the_folders_with_it() {
        let tmp = Temp::new("all");
        let folder = tmp.0.join("data");
        assert_eq!(own_data_size(&folder), None);
        fill(&folder);
        assert_eq!(own_data_size(&folder), Some(7));
        delete_own_data(&folder);
        assert!(!folder.exists() && tmp.0.exists());
    }

    #[test]
    fn foreign_files_stay() {
        let tmp = Temp::new("foreign");
        let folder = tmp.0.join("data");
        fill(&folder);
        let foreign = [
            "notes.txt",
            "maps/mine.txt",
            "snapshots/mine.txt",
            "settings.json.bak",
        ];
        for name in foreign {
            file(folder.join(name), 8);
        }
        delete_own_data(&folder);
        assert_eq!(own_data_size(&folder), None);
        assert!(foreign.iter().all(|name| folder.join(name).is_file()));
        assert!(!folder.join(SETTINGS).exists() && !folder.join("snapshots/town").exists());
        assert!(!folder.join("maps/town-01234567").exists());
    }

    #[test]
    fn no_junction_is_followed_or_removed() {
        // The folder itself, then each of the two inside it.
        for part in ["", "maps", "snapshots"] {
            let tmp = Temp::new(&format!("link-{part}"));
            let folder = tmp.0.join("data");
            let outside = tmp.0.join("outside");
            fill(&outside);
            // Not `join("")`, which would end the path with a separator.
            let (at, to) = if part.is_empty() {
                (folder.clone(), outside.clone())
            } else {
                fs::create_dir_all(&folder).unwrap();
                (folder.join(part), outside.join(part))
            };
            link_dir(&to, &at);
            assert_eq!(own_data_size(&folder), None, "{part}");
            delete_own_data(&folder);
            assert_eq!(own_data_size(&outside), Some(7), "{part}");
            assert!(at.exists(), "{part}: the junction stays");
        }
    }

    /// A file that another program holds without sharing cannot be deleted on Windows.
    #[cfg(windows)]
    #[test]
    fn what_is_in_use_stays_and_the_rest_goes() {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp = Temp::new("inuse");
        let folder = tmp.0.join("data");
        fill(&folder);
        let held = fs::File::options()
            .read(true)
            .share_mode(0)
            .open(folder.join(SETTINGS))
            .unwrap();
        delete_own_data(&folder);
        assert!(folder.join(SETTINGS).is_file());
        assert!(!folder.join("maps").exists() && !folder.join("snapshots").exists());
        drop(held);
    }
}
