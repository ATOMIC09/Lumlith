//! The folders worlds are unpacked into.
//!
//! A folder lives as long as its [`Held`]. Who may delete it: only the one who has locked the
//! file of its name with `.lock` beside it. What a crash left behind is deleted when the next
//! folder is made. No link is followed, and a folder that holds anything foreign stays.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use bedrock::snapshot::default_cache_root;

/// The start of every folder's name, which keeps them apart from snapshots in one folder.
const START: &str = "unpacked-";
/// The most folders in use at once.
const MOST: u32 = 1000;

/// The folders this process holds, with their locked lock files.
static HELD: Mutex<Vec<(PathBuf, File)>> = Mutex::new(Vec::new());
/// How many deletions are under way, and the signal that one has ended.
static REMOVING: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

fn held_list() -> MutexGuard<'static, Vec<(PathBuf, File)>> {
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `work` on a thread of its own; without one it is left to the next sweep.
fn in_background(work: impl FnOnce() + Send + 'static) {
    /// Counts one deletion as under way for as long as it lives.
    struct Counted;
    impl Drop for Counted {
        fn drop(&mut self) {
            *REMOVING.0.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
            REMOVING.1.notify_all();
        }
    }
    *REMOVING.0.lock().unwrap_or_else(PoisonError::into_inner) += 1;
    let counted = Counted;
    let _ = thread::Builder::new().spawn(move || {
        let _counted = counted;
        work();
    });
}

/// Waits until the deletions under way have ended.
pub(crate) fn finish() {
    let count = REMOVING.0.lock().unwrap_or_else(PoisonError::into_inner);
    let _count = REMOVING
        .1
        .wait_while(count, |n| *n > 0)
        .unwrap_or_else(PoisonError::into_inner);
}

/// Starts deleting the folders still held; for the end of the program.
pub(crate) fn delete_held() {
    let taken: Vec<(PathBuf, File)> = held_list().drain(..).collect();
    for (dir, lock) in taken {
        in_background(move || delete(&dir, lock));
    }
}

/// Waits at most `limit` for the deletions under way.
pub(crate) fn wait_held(limit: Duration) {
    let count = REMOVING.0.lock().unwrap_or_else(PoisonError::into_inner);
    let _ = REMOVING.1.wait_timeout_while(count, limit, |n| *n > 0);
}

/// A folder in use.
pub(crate) struct Held {
    dir: PathBuf,
}

impl Held {
    /// Makes a new empty folder in `root`, and sweeps what nobody holds there.
    pub(crate) fn make(root: &Path) -> io::Result<Held> {
        fs::create_dir_all(root)?;
        let root = root.canonicalize()?;
        for n in 1..=MOST {
            let dir = root.join(format!("{START}{n}"));
            let Some(lock) = lock(&lock_of(&dir), true)? else {
                continue;
            };
            // Left behind by a crash.
            if is_there(&dir) {
                remove_ours(&dir);
            }
            if is_there(&dir) {
                continue;
            }
            if let Err(e) = fs::create_dir(&dir) {
                release(&dir, lock);
                return Err(e);
            }
            held_list().push((dir.clone(), lock));
            let own = default_cache_root()
                .and_then(|p| p.join(super::UNPACKED).canonicalize().ok())
                .is_some_and(|own| own == root);
            in_background(move || sweep(&root, own));
            return Ok(Held { dir });
        }
        Err(io::Error::other("too many worlds are unpacked"))
    }

    /// The folder.
    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let mut list = held_list();
        let Some(at) = list.iter().position(|(d, _)| *d == self.dir) else {
            return;
        };
        let (dir, lock) = list.swap_remove(at);
        drop(list);
        in_background(move || delete(&dir, lock));
    }
}

fn lock_of(dir: &Path) -> PathBuf {
    let mut path = dir.as_os_str().to_owned();
    path.push(".lock");
    path.into()
}

/// Locks the file at `path`; `None` when another holds it. Unless `create`, it must be there.
fn lock(path: &Path, create: bool) -> io::Result<Option<File>> {
    let mut options = File::options();
    options.create(create).truncate(false).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Others may read and write, but not delete.
        options.share_mode(0x1 | 0x2);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        // Being deleted just now.
        Err(e) if is_busy(&e) => return Ok(None),
        Err(e) => return Err(e),
    };
    match file.try_lock() {
        Ok(()) if is_at(&file, path) => Ok(Some(file)),
        Ok(()) | Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

/// True when a failure can pass: someone else has the file open for a moment.
fn is_busy(e: &io::Error) -> bool {
    // Windows: a sharing violation as well as access denied.
    e.kind() == io::ErrorKind::PermissionDenied || (cfg!(windows) && e.raw_os_error() == Some(32))
}

/// False when the locked `file` was deleted before it was locked. Windows does not let that
/// happen.
#[cfg(unix)]
fn is_at(file: &File, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (file.metadata(), fs::metadata(path)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn is_at(_file: &File, _path: &Path) -> bool {
    true
}

/// True when something of this name is there, a link that leads nowhere included.
fn is_there(path: &Path) -> bool {
    !matches!(fs::symlink_metadata(path), Err(e) if e.kind() == io::ErrorKind::NotFound)
}

/// Deletes a held folder and then its lock file.
fn delete(dir: &Path, lock: File) {
    // Another program may hold a file for a moment, as virus scanners do.
    let start = Instant::now();
    loop {
        remove_ours(dir);
        if !is_there(dir) || start.elapsed() > Duration::from_secs(1) {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    release(dir, lock);
}

/// Lets go of the lock of `dir`, and deletes the lock file if the folder is gone.
fn release(dir: &Path, lock: File) {
    if is_there(dir) {
        return;
    }
    let path = lock_of(dir);
    // Windows refuses to delete a file that is open; elsewhere it is deleted while locked.
    #[cfg(windows)]
    drop(lock);
    // Another thread may have it open just now, to see whether it is held.
    let start = Instant::now();
    while !is_there(dir)
        && fs::remove_file(&path).is_err_and(|e| is_busy(&e))
        && start.elapsed() < Duration::from_secs(1)
    {
        thread::sleep(Duration::from_millis(10));
    }
    #[cfg(not(windows))]
    drop(lock);
}

/// True when this is something unpacking writes, by its parts below the folder.
fn is_ours(parts: &[String], is_dir: bool) -> bool {
    let mut parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    // The folder of one world of a list.
    if parts.first().is_some_and(|p| p.parse::<u32>().is_ok()) {
        parts.remove(0);
    }
    let world = |rest: &[&str]| match rest {
        [] => is_dir,
        [first, more @ ..] => {
            matches!(*first, "region" | "entities" | "data") && (is_dir || !more.is_empty())
        }
    };
    match parts[..] {
        [] => is_dir,
        ["db", ref more @ ..] => is_dir || !more.is_empty(),
        ["DIM-1" | "DIM1", ref rest @ ..] => world(rest),
        ["dimensions"] | ["dimensions", "minecraft"] => is_dir,
        [
            "dimensions",
            "minecraft",
            "overworld" | "the_nether" | "the_end",
            ref rest @ ..,
        ] => world(rest),
        [name] if !is_dir => {
            matches!(
                name,
                "level.dat" | "levelname.txt" | "world_icon.jpeg" | "icon.png"
            ) || (name.starts_with("inner-") && name.ends_with(".mcworld"))
        }
        _ => world(&parts),
    }
}

/// The files and folders of `dir`, inner ones first, when it is a folder that holds nothing but
/// what unpacking writes. `None` for anything else, links and junctions included.
fn ours_in(dir: &Path) -> Option<(Vec<PathBuf>, Vec<PathBuf>)> {
    fn walk(
        dir: &Path,
        parts: &mut Vec<String>,
        files: &mut Vec<PathBuf>,
        dirs: &mut Vec<PathBuf>,
    ) -> Option<()> {
        for entry in fs::read_dir(dir).ok()? {
            let entry = entry.ok()?;
            // Does not look behind a link: a link is no folder and no file.
            let kind = entry.file_type().ok()?;
            parts.push(entry.file_name().into_string().ok()?);
            if !(kind.is_file() || kind.is_dir()) || !is_ours(parts, kind.is_dir()) {
                return None;
            }
            if kind.is_dir() {
                walk(&entry.path(), parts, files, dirs)?;
                dirs.push(entry.path());
            } else {
                files.push(entry.path());
            }
            parts.pop();
        }
        Some(())
    }
    if !fs::symlink_metadata(dir).ok()?.is_dir() {
        return None;
    }
    let (mut files, mut dirs) = (Vec::new(), Vec::new());
    walk(dir, &mut Vec::new(), &mut files, &mut dirs)?;
    dirs.push(dir.to_path_buf());
    Some((files, dirs))
}

/// Deletes an unpacked folder, one name at a time. Best effort.
fn remove_ours(dir: &Path) {
    let Some((files, dirs)) = ours_in(dir) else {
        return;
    };
    for file in files {
        let _ = fs::remove_file(file);
    }
    // Fails for a folder that is not empty.
    for dir in dirs {
        let _ = fs::remove_dir(dir);
    }
}

/// Calls `found` with each folder in `root` that nobody holds and its lock, taken. A lock file
/// without a folder counts only in the program's own folder.
fn each_unheld(root: &Path, own: bool, mut found: impl FnMut(&Path, File)) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let number = name
            .strip_prefix(START)
            .and_then(|n| n.strip_suffix(".lock"));
        if number.is_none_or(|n| n.parse::<u32>().is_err()) {
            continue;
        }
        // The program's lock files are empty: another's is not taken for one.
        if !entry.metadata().is_ok_and(|m| m.is_file() && m.len() == 0) {
            continue;
        }
        let dir = root.join(name.trim_end_matches(".lock"));
        if !own && !is_there(&dir) {
            continue;
        }
        if let Ok(Some(held)) = lock(&entry.path(), false) {
            found(&dir, held);
        }
    }
}

fn sweep(root: &Path, own: bool) {
    each_unheld(root, own, |dir, held| {
        remove_ours(dir);
        release(dir, held);
    });
}

/// `root` resolved, when it is a folder itself and no link or junction to one.
fn real_folder(root: &Path) -> Option<PathBuf> {
    fs::symlink_metadata(root).ok()?.is_dir().then_some(())?;
    root.canonicalize().ok()
}

/// The bytes of the folders in the program's own folder `root` that nobody holds.
pub(crate) fn leftovers_size(root: &Path) -> u64 {
    let mut size = 0;
    if let Some(root) = real_folder(root) {
        each_unheld(&root, true, |dir, _| {
            for file in ours_in(dir).into_iter().flat_map(|(files, _)| files) {
                size += fs::symlink_metadata(file).map_or(0, |m| m.len());
            }
        });
    }
    size
}

/// Deletes the folders in the program's own folder `root` that nobody holds.
pub(crate) fn delete_leftovers(root: &Path) {
    if let Some(root) = real_folder(root) {
        sweep(&root, true);
    }
}
