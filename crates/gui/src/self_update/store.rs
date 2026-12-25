//! The folder of an update: the installer and the copy of the program, and their removal.

use std::fs;
use std::io;
use std::path::{Component, Path, Prefix};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use project::{UPDATE_INSTALLER, UPDATE_PROGRAM, delete_update};

use super::Failure;

/// Held while the folder is written or emptied; true once this program has stored an update.
static FOLDER: Mutex<()> = Mutex::new(());
static STORED: AtomicBool = AtomicBool::new(false);
/// How often and how far apart the folder is emptied again while a file in it is still in use.
const TRIES: u32 = 20;
const APART: Duration = Duration::from_millis(500);

/// Stores the installer and a copy of `program` in `folder`, unless the download is cancelled.
pub fn write(
    folder: &Path,
    installer: &[u8],
    program: &Path,
    cancelled: impl Fn() -> bool,
) -> Result<(), Failure> {
    let _held = FOLDER.lock().unwrap_or_else(PoisonError::into_inner);
    if cancelled() {
        return Ok(());
    }
    STORED.store(true, Ordering::SeqCst);
    let written = fill(folder, installer, program);
    if written.is_err() || cancelled() {
        delete_update(folder);
    }
    written.map_err(|e| failure(&e, folder))
}

fn fill(folder: &Path, installer: &[u8], program: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    if !fs::symlink_metadata(folder)?.is_dir() {
        return Err(io::Error::other("the folder is a link"));
    }
    // Removed first, so that no link under one of the names is written through.
    for name in [UPDATE_INSTALLER, UPDATE_PROGRAM] {
        match fs::remove_file(folder.join(name)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    fs::write(folder.join(UPDATE_INSTALLER), installer)?;
    fs::copy(program, folder.join(UPDATE_PROGRAM))?;
    Ok(())
}

/// What a failed writing into `folder` means.
fn failure(error: &io::Error, folder: &Path) -> Failure {
    if error.kind() == io::ErrorKind::StorageFull {
        Failure::NoSpace(drive(folder))
    } else {
        Failure::NotFinished
    }
}

/// The drive of a path, as `C:`; the path itself where there are no drives.
fn drive(path: &Path) -> String {
    match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                format!("{}:", char::from(letter))
            }
            _ => prefix.as_os_str().to_string_lossy().into_owned(),
        },
        _ => path.to_string_lossy().into_owned(),
    }
}

/// What the cleaning at a start does when it looks.
#[derive(Debug, PartialEq, Eq)]
enum Look {
    /// The folder is not this start's to empty.
    Leave,
    /// A copy is installing: look again.
    Wait,
    /// Empty it.
    Delete,
}

/// Another window may have an update ready, and a copy at work still needs its files.
fn look(other_window: bool, copy_at_work: bool) -> Look {
    if other_window {
        Look::Leave
    } else if copy_at_work {
        Look::Wait
    } else {
        Look::Delete
    }
}

/// A script stays away from the user's own data, except in a build for trying.
fn cleans(scripted: bool, scripts_count: bool) -> bool {
    !scripted || scripts_count
}

/// Empties the folder of the update before this start, in the background: the copy that
/// started this program may still be ending. `other_window` says whether one was open already.
pub fn clean(scripted: bool, other_window: bool) {
    if !cleans(scripted, super::SCRIPTS_COUNT) {
        return;
    }
    let Some(folder) = super::folder() else {
        return;
    };
    std::thread::spawn(move || {
        for _ in 0..TRIES {
            {
                let _held = FOLDER.lock().unwrap_or_else(PoisonError::into_inner);
                // Not what this program has stored meanwhile.
                if STORED.load(Ordering::SeqCst) {
                    return;
                }
                match look(other_window, super::copy_at_work()) {
                    Look::Leave => return,
                    Look::Wait => {}
                    Look::Delete if delete_update(&folder) => return,
                    Look::Delete => {}
                }
            }
            std::thread::sleep(APART);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_window_or_a_copy_at_work_keeps_the_update() {
        assert_eq!(look(true, false), Look::Leave);
        assert_eq!(look(true, true), Look::Leave);
        assert_eq!(look(false, true), Look::Wait);
        assert_eq!(look(false, false), Look::Delete);
    }

    #[test]
    fn a_script_run_cleans_only_in_a_build_for_trying() {
        assert!(cleans(false, false));
        assert!(!cleans(true, false));
        assert!(cleans(false, true));
        assert!(cleans(true, true));
    }

    #[cfg(windows)]
    #[test]
    fn a_full_disk_names_the_drive() {
        let full = io::Error::from(io::ErrorKind::StorageFull);
        for folder in [r"D:\data\update", r"\\?\D:\data\update"] {
            let said = failure(&full, Path::new(folder));
            assert_eq!(said, Failure::NoSpace("D:".to_string()), "{folder}");
        }
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        assert_eq!(failure(&denied, Path::new(r"D:\x")), Failure::NotFinished);
    }
}
