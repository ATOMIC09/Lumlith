//! All the program has saved in its own folder of the local app data, for its removal: the map
//! caches, leftover copies and unpacked worlds, a downloaded update and the settings file.

use std::fs;
use std::path::{Path, PathBuf};

use bedrock::snapshot::{default_cache_root, delete_leftovers, leftovers_size};

use crate::PLACES_FILE;
use crate::world_file::{self, UNPACKED};
use crate::{clear_map_caches, map_caches_size};

/// The settings file's name in the folder, as [`crate::settings_path`] gives it.
const SETTINGS: &str = "settings.json";
/// The folder of a downloaded update, in the program's folder.
const UPDATE: &str = "update";
/// The downloaded installer's file name in the folder of an update.
pub const UPDATE_INSTALLER: &str = "lumlith-setup.msi";
/// The file name there of the copy of the program that runs the installer.
pub const UPDATE_PROGRAM: &str = "lumlith-update.exe";

/// The program's folder, or `None` when the needed variable is not set. Meant for Windows, where
/// caches and settings share it.
pub fn own_data_folder() -> Option<PathBuf> {
    default_cache_root()
}

/// True when `path` is a folder itself: a link or junction to one is not.
fn is_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// The size of the file `name` in `folder`, if it is a plain file.
fn file_size(folder: &Path, name: &str) -> Option<u64> {
    let meta = fs::symlink_metadata(folder.join(name)).ok()?;
    meta.is_file().then_some(meta.len())
}

/// The folder of a downloaded update in the program's folder `own`.
pub fn update_folder(own: &Path) -> PathBuf {
    own.join(UPDATE)
}

/// The update's two files that are plain files in `folder`, with their sizes.
fn update_files(folder: &Path) -> Vec<(PathBuf, u64)> {
    if !is_folder(folder) {
        return Vec::new();
    }
    let plain = |name: &str| {
        let path = folder.join(name);
        let meta = fs::symlink_metadata(&path).ok()?;
        meta.is_file().then_some((path, meta.len()))
    };
    [UPDATE_INSTALLER, UPDATE_PROGRAM]
        .into_iter()
        .filter_map(plain)
        .collect()
}

/// Deletes the two files of an update in `folder` and then the folder if that left it empty,
/// following no link; false while one of the files cannot be deleted.
pub fn delete_update(folder: &Path) -> bool {
    for (path, _) in update_files(folder) {
        let _ = fs::remove_file(path);
    }
    if is_folder(folder) {
        let _ = fs::remove_dir(folder);
    }
    update_files(folder).is_empty()
}

/// The bytes of all that [`delete_own_data`] would delete; `None` when there is nothing.
pub fn own_data_size(folder: &Path) -> Option<u64> {
    if !is_folder(folder) {
        return None;
    }
    let maps = folder.join("maps");
    let caches = is_folder(&maps).then(|| map_caches_size(&maps)).flatten();
    let copies = Some(leftovers_size(&folder.join("snapshots"))).filter(|&n| n > 0);
    let unpacked = world_file::leftovers_size(&folder.join(UNPACKED));
    let unpacked = Some(unpacked).filter(|&n| n > 0);
    let update = update_files(&update_folder(folder));
    let update = update.into_iter().map(|(_, bytes)| bytes);
    let settings = file_size(folder, SETTINGS);
    let places = file_size(folder, PLACES_FILE);
    [caches, copies, unpacked, settings, places]
        .into_iter()
        .flatten()
        .chain(update)
        .reduce(u64::saturating_add)
}

/// Deletes the map caches, the copies and unpacked worlds nobody holds, a downloaded update, the
/// saved places and the settings file in `folder`, then the folders that left empty.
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
    let unpacked = folder.join(UNPACKED);
    world_file::delete_leftovers(&unpacked);
    delete_update(&update_folder(folder));
    for name in [SETTINGS, PLACES_FILE] {
        if file_size(folder, name).is_some() {
            let _ = fs::remove_file(folder.join(name));
        }
    }
    // `remove_dir` leaves a folder that holds something; a junction is not touched at all.
    for dir in [&maps, &snapshots, &unpacked, &folder.to_path_buf()] {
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

    /// One cache file, one leftover copy and unpacked world, the settings, the places and an
    /// update in `folder`: 1 + 2 + 4 + 8 + 16 + 32 + 64 bytes.
    fn fill(folder: &Path) {
        file(folder.join("maps/town-01234567/overworld/r.0.0.map"), 1);
        file(folder.join("snapshots/town/level.dat"), 2);
        file(folder.join("snapshots/town.lock"), 0);
        file(folder.join("unpacked/unpacked-1/db/CURRENT"), 32);
        file(folder.join("unpacked/unpacked-1.lock"), 0);
        file(folder.join(SETTINGS), 4);
        file(folder.join(PLACES_FILE), 64);
        file(folder.join("update").join(UPDATE_INSTALLER), 8);
        file(folder.join("update").join(UPDATE_PROGRAM), 16);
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
        assert_eq!(own_data_size(&folder), Some(127));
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
        // The folder itself, then each of those inside it.
        for part in ["", "maps", "snapshots", "unpacked", "update"] {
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
            // Only what lies beside the link counts and goes.
            assert_eq!(own_data_size(&folder), None, "{part}");
            delete_own_data(&folder);
            assert_eq!(own_data_size(&outside), Some(127), "{part}");
            assert!(at.exists(), "{part}: the junction stays");
        }
    }

    #[test]
    fn only_the_two_files_of_an_update_are_deleted_and_no_link_is_followed() {
        let tmp = Temp::new("update");
        let folder = update_folder(&tmp.0);
        assert!(delete_update(&folder));
        fill(&tmp.0);
        assert!(delete_update(&folder));
        assert!(!folder.exists() && tmp.0.join(SETTINGS).is_file());
        // A foreign file and a link under a known name stay, and so does the folder.
        let outside = tmp.0.join("outside");
        file(outside.join("mine.txt"), 1);
        file(folder.join("notes.txt"), 1);
        file(folder.join(UPDATE_INSTALLER), 1);
        link_dir(&outside, &folder.join(UPDATE_PROGRAM));
        assert!(delete_update(&folder));
        assert!(!folder.join(UPDATE_INSTALLER).exists());
        assert!(folder.join("notes.txt").is_file());
        assert!(folder.join(UPDATE_PROGRAM).join("mine.txt").is_file());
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
