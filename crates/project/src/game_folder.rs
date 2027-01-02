//! Where the game is installed, as Windows knows it: it may be on any drive.

use std::path::PathBuf;

/// The packs folder to open: the given one, else the one the user chose, else one of the game
/// Windows knows, else `old`.
///
/// Windows is asked (`game`) only when no folder is given or chosen.
pub(crate) fn packs_dir(
    given: Option<&PathBuf>,
    chosen: impl FnOnce() -> Option<PathBuf>,
    game: impl FnOnce() -> Vec<PathBuf>,
    old: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    let chosen = || given.cloned().or_else(chosen);
    chosen().or_else(|| with_packs(game())).or_else(old)
}

/// The resource packs folder of the first game folder that has one.
fn with_packs(candidates: Vec<PathBuf>) -> Option<PathBuf> {
    candidates.into_iter().find_map(|folder| {
        // Windows names a link that changes with every update of the game; resolve it.
        let real = plain(folder.canonicalize().ok()?);
        let packs = real.join("data").join("resource_packs");
        packs.is_dir().then_some(packs)
    })
}

/// `path` without the `\\?\` in front, if a drive path follows; any other path as it is.
fn plain(path: PathBuf) -> PathBuf {
    let drive_path = path
        .to_str()
        .and_then(|text| text.strip_prefix(r"\\?\"))
        .filter(|rest| {
            matches!(rest.as_bytes(), [letter, b':', b'\\', ..] if letter.is_ascii_alphabetic())
        })
        .map(PathBuf::from);
    drive_path.unwrap_or(path)
}

/// The folders of the game installed for this user; empty if Windows cannot say.
#[cfg(windows)]
pub(crate) fn game_folders() -> Vec<PathBuf> {
    // Test builds only: as on a computer where Windows knows no game. Not in a release.
    #[cfg(debug_assertions)]
    if std::env::var_os("LUMLITH_TEST_NO_GAME").is_some() {
        return Vec::new();
    }
    windows::family_folders("Microsoft.MinecraftUWP_8wekyb3d8bbwe")
}

/// Other systems use the default packs lookup instead of the Windows package registry.
#[cfg(not(windows))]
pub(crate) fn game_folders() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(windows)]
mod windows {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
    use windows_sys::Win32::Storage::Packaging::Appx::{
        GetPackagePathByFullName, GetPackagesByPackageFamily,
    };

    /// How often a list that grew between two calls is asked for again.
    const TRIES: usize = 4;

    /// The folders of the packages of one family.
    pub(super) fn family_folders(family: &str) -> Vec<PathBuf> {
        let names = full_names(family).unwrap_or_default();
        names.iter().filter_map(|name| folder(name)).collect()
    }

    /// The full names of the family's packages, each ending in 0.
    fn full_names(family: &str) -> Option<Vec<Vec<u16>>> {
        let family: Vec<u16> = family.encode_utf16().chain([0]).collect();
        let (mut count, mut length) = (0, 0);
        // The first round has no room and only learns the sizes.
        for _ in 0..=TRIES {
            let mut names = vec![null_mut::<u16>(); count as usize];
            let mut buffer = vec![0u16; length as usize];
            // SAFETY: `family` ends in 0. `count` and `length` are the sizes of `names` and
            // `buffer`, so the call writes inside them; with both 0 it writes neither.
            let result = unsafe {
                GetPackagesByPackageFamily(
                    family.as_ptr(),
                    &mut count,
                    names.as_mut_ptr(),
                    &mut length,
                    buffer.as_mut_ptr(),
                )
            };
            match result {
                ERROR_SUCCESS => {
                    // Each name points into `buffer`; find it there by its address.
                    let start = buffer.as_ptr().addr();
                    return names
                        .iter()
                        .take(count as usize)
                        .map(|name| {
                            let at = name.addr().checked_sub(start)? / size_of::<u16>();
                            let rest = buffer.get(at..)?;
                            let end = rest.iter().position(|&c| c == 0)?;
                            Some(rest[..=end].to_vec())
                        })
                        .collect();
                }
                ERROR_INSUFFICIENT_BUFFER => {}
                _ => return None,
            }
        }
        None
    }

    /// The folder of the package with this full name, which ends in 0.
    fn folder(name: &[u16]) -> Option<PathBuf> {
        let mut length = 0;
        for _ in 0..=TRIES {
            let mut path = vec![0u16; length as usize];
            // SAFETY: `name` ends in 0. `length` is the size of `path`, so the call writes inside
            // it; with 0 it writes nothing there.
            let result =
                unsafe { GetPackagePathByFullName(name.as_ptr(), &mut length, path.as_mut_ptr()) };
            match result {
                ERROR_SUCCESS => {
                    let end = path.iter().position(|&c| c == 0)?;
                    return Some(PathBuf::from(OsString::from_wide(&path[..end])));
                }
                ERROR_INSUFFICIENT_BUFFER => {}
                _ => return None,
            }
        }
        None
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn a_family_that_is_not_there_has_no_folders() {
            let folders = super::family_folders("Lumlith.NoSuchGame_8wekyb3d8bbwe");
            assert!(folders.is_empty());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    /// A new empty folder for one test, in its plain resolved form.
    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lumlith-game-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        plain(dir.canonicalize().unwrap())
    }

    fn game_at(folder: &Path) -> PathBuf {
        let packs = folder.join("data").join("resource_packs");
        std::fs::create_dir_all(&packs).unwrap();
        packs
    }

    #[test]
    fn the_first_folder_with_packs_is_taken() {
        let dir = temp("first");
        std::fs::create_dir(dir.join("empty")).unwrap();
        let packs = game_at(&dir.join("game"));
        let candidates = vec![dir.join("missing"), dir.join("empty"), dir.join("game")];
        assert_eq!(with_packs(candidates), Some(packs));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_is_resolved() {
        let dir = temp("junction");
        let packs = game_at(&dir.join("game"));
        let link = dir.join("link");
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([&link, &dir.join("game")])
            .output()
            .unwrap();
        assert!(made.status.success());
        assert_eq!(with_packs(vec![link.clone()]), Some(packs));
        // The link goes first, so that removing the folder cannot follow it.
        std::fs::remove_dir(&link).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_a_drive_path_loses_the_long_form() {
        for (long, short) in [
            (r"\\?\D:\Games\Content", r"D:\Games\Content"),
            (r"D:\Games", r"D:\Games"),
            (
                r"\\?\UNC\server\share\Content",
                r"\\?\UNC\server\share\Content",
            ),
            (r"\\?\Volume{0}\Content", r"\\?\Volume{0}\Content"),
        ] {
            assert_eq!(plain(long.into()).as_os_str(), short);
        }
    }

    #[test]
    fn the_given_folder_then_the_chosen_then_the_game_then_the_old_one() {
        let dir = temp("order");
        let packs = game_at(&dir.join("game"));
        let old = || Some(PathBuf::from("old"));
        let given = PathBuf::from("given");
        let not_asked = || -> Vec<PathBuf> { panic!("Windows was asked") };
        let chosen = || Some(PathBuf::from("chosen"));
        let first = packs_dir(Some(&given), chosen, not_asked, old);
        assert_eq!(first, Some(given.clone()));
        assert_eq!(packs_dir(None, chosen, not_asked, old), chosen());
        let game = || vec![dir.join("game")];
        assert_eq!(packs_dir(None, || None, game, old), Some(packs));
        assert_eq!(packs_dir(None, || None, Vec::new, old), old());
        let missing = || vec![dir.join("missing")];
        assert_eq!(packs_dir(None, || None, missing, || None), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
