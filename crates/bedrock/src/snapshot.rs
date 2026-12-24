//! Snapshot copies of worlds, so the game's own files are never read directly.
//!
//! A copy lives as long as its [`Hold`]; then its folder and its lock file are deleted. A program
//! that ends without dropping its holds deletes their copies with [`delete_held_before_exit`].
//! Copies that a crash or a hard exit left behind are deleted when the next copy is made. A lock
//! file that stands alone goes only from the program's own folder ([`default_snapshot_dir`]):
//! in a folder the user names, it may be another program's.
//!
//! Who may delete: only the one who has locked `<copy>.lock`. On Windows a lock file is opened so
//! that nobody can delete it while anyone else has it open; elsewhere whoever has locked one looks
//! whether it is still the file of that name. So two never hold one copy.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use world::WorldError;

/// How long replacing an old snapshot waits for another program to let go of a file.
const REPLACE_LIMIT: Duration = Duration::from_secs(5);
/// The pause between two tries.
const REPLACE_PAUSE: Duration = Duration::from_millis(50);
/// The most copies of one world that can be held at once.
const MOST_COPIES: u32 = 64;

/// How long deleting waits for another program to let go of a file.
const REMOVE_LIMIT: Duration = Duration::from_secs(1);

/// The longest the end of the program waits for [`delete_held_before_exit`].
const EXIT_LIMIT: Duration = Duration::from_secs(1);

/// One snapshot copy in use: while it lives, the copy is neither replaced nor removed, also by
/// other runs of the program. Dropping it deletes the copy, on a thread of its own (see
/// [`finish_removals`]). Only making a copy makes one.
pub struct Hold {
    /// Set when the copy is deleted before the process ends; tells its entry in [`HELD`].
    going: Arc<AtomicBool>,
}

impl Hold {
    /// Takes the copy out of the list; `None` when it has been taken already.
    fn take(&self) -> Option<Held> {
        let mut list = held_list();
        let at = list
            .iter()
            .position(|h| Arc::ptr_eq(&h.going, &self.going))?;
        Some(list.swap_remove(at))
    }

    /// For a reader of the copy whose read failed. When the copy was deleted because the process
    /// is ending, the thread waits here for that end, so that the failure is neither shown nor
    /// taken for a part of the world that is not there.
    pub(crate) fn wait_out_the_end(&self) {
        while self.going.load(Ordering::SeqCst) {
            thread::park();
        }
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        if let Some(held) = self.take() {
            in_background(move || held.delete());
        }
    }
}

/// A copy this process holds.
struct Held {
    going: Arc<AtomicBool>,
    root: PathBuf,
    copy: String,
    /// The locked lock file.
    lock: File,
}

impl Held {
    fn delete(self) {
        remove_copy(&self.root.join(&self.copy));
        release(&self.root, &self.copy, self.lock);
    }
}

/// The copies this process holds. Never locked while a file is touched.
static HELD: Mutex<Vec<Held>> = Mutex::new(Vec::new());

fn held_list() -> MutexGuard<'static, Vec<Held>> {
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Deletes the copies this process still holds, although they are in use, and waits at most a
/// second for that and for the deletions already under way. **Only for the moment before the
/// process ends:** a thread that then reads such a copy and finds it gone is stopped for good.
/// What is not done in time is left for the next copy that is made.
pub fn delete_held_before_exit() {
    delete_held(EXIT_LIMIT, |_| true);
}

/// [`delete_held_before_exit`] with the wait and the snapshot folders as parameters.
fn delete_held(limit: Duration, root: impl Fn(&Path) -> bool) {
    let start = Instant::now();
    let taken: Vec<Held> = held_list().extract_if(.., |h| root(&h.root)).collect();
    // All are marked before anything is deleted.
    for held in &taken {
        held.going.store(true, Ordering::SeqCst);
    }
    for held in taken {
        in_background(move || held.delete());
    }
    let count = REMOVING.0.lock().unwrap_or_else(PoisonError::into_inner);
    let _ = REMOVING
        .1
        .wait_timeout_while(count, limit.saturating_sub(start.elapsed()), |n| *n > 0);
}

/// How many deletions are under way, and the signal that one has ended.
static REMOVING: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

/// Counts one deletion as under way for as long as it lives.
struct Removing;

impl Removing {
    fn start() -> Removing {
        *REMOVING.0.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Removing
    }
}

impl Drop for Removing {
    fn drop(&mut self) {
        *REMOVING.0.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        REMOVING.1.notify_all();
    }
}

/// Runs `work` on a thread of its own. Without a thread the work is left undone: the next copy
/// that is made finds what was left.
fn in_background(work: impl FnOnce() + Send + 'static) {
    let counted = Removing::start();
    let _ = thread::Builder::new().spawn(move || {
        let _counted = counted;
        work();
    });
}

/// Waits until the deletions under way have ended. For a program without a window, before it
/// ends; a window does not wait.
pub fn finish_removals() {
    let count = REMOVING.0.lock().unwrap_or_else(PoisonError::into_inner);
    let _count = REMOVING
        .1
        .wait_while(count, |n| *n > 0)
        .unwrap_or_else(PoisonError::into_inner);
}

/// What a few files of a world say of the state it is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marks(Vec<(String, u64, SystemTime)>);

/// The marks of the world in `world_dir`: size and time of `level.dat`, `db/CURRENT`, the
/// newest manifest and the newest log. `None` when they cannot be read. Nothing is opened.
pub fn marks(world_dir: &Path) -> Option<Marks> {
    let db = world_dir.join("db");
    // The newest of each kind, by its number.
    let mut manifest: Option<(u64, String)> = None;
    let mut log: Option<(u64, String)> = None;
    for entry in fs::read_dir(&db).ok()? {
        let Ok(name) = entry.ok()?.file_name().into_string() else {
            continue;
        };
        let (kept, number) = if let Some(n) = name.strip_prefix("MANIFEST-") {
            (&mut manifest, n)
        } else if let Some(n) = name.strip_suffix(".log") {
            (&mut log, n)
        } else {
            continue;
        };
        if let Ok(number) = number.parse::<u64>()
            && kept.as_ref().is_none_or(|(most, _)| number > *most)
        {
            *kept = Some((number, name));
        }
    }
    let mut files = vec!["level.dat".to_string(), "db/CURRENT".to_string()];
    files.extend(
        [manifest, log]
            .into_iter()
            .flatten()
            .map(|(_, n)| format!("db/{n}")),
    );
    let marks = files.into_iter().map(|name| {
        let meta = fs::metadata(world_dir.join(&name)).ok()?;
        Some((name, meta.len(), meta.modified().ok()?))
    });
    marks.collect::<Option<_>>().map(Marks)
}

/// Opens a lock file. On Windows nobody can delete it for as long as it is open.
fn open_lock(path: &Path, create: bool) -> io::Result<File> {
    let mut options = File::options();
    options.create(create).truncate(false).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Others may read and write, but not delete.
        options.share_mode(0x1 | 0x2);
    }
    options.open(path)
}

/// False when the locked `file` was deleted before it was locked, so that `path` now names
/// another file or none. Windows does not let that happen, see [`open_lock`].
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

/// Locks the file at `path`; `None` when another holds it. Unless `create`, it must be there.
fn lock(path: &Path, create: bool) -> io::Result<Option<File>> {
    loop {
        // It cannot be opened in the moment another run deletes it.
        let file = persist(|| open_lock(path, create))?;
        match file.try_lock() {
            Ok(()) if is_at(&file, path) => return Ok(Some(file)),
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(e)) => return Err(e),
        }
    }
}

/// Tries `op` again for a short time while another program holds the file.
fn persist<T>(mut op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let start = Instant::now();
    loop {
        match op() {
            Err(e) if is_held(&e) && start.elapsed() < REMOVE_LIMIT => thread::sleep(REPLACE_PAUSE),
            done => return done,
        }
    }
}

/// True when something of this name is there, a link that leads nowhere included.
fn is_there(path: &Path) -> bool {
    !matches!(fs::symlink_metadata(path), Err(e) if e.kind() == io::ErrorKind::NotFound)
}

/// The files of the copy in `dir`, when it is a folder that holds nothing but what a copy holds:
/// `level.dat`, `levelname.txt` and `db/` with plain files. `None` for anything else, links and
/// junctions included, none of which is followed.
fn copy_files_in(dir: &Path) -> Option<Vec<PathBuf>> {
    // Neither looks behind a link: a link is no folder and no file.
    if !fs::symlink_metadata(dir).ok()?.is_dir() {
        return None;
    }
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        let kind = entry.file_type().ok()?;
        let name = entry.file_name();
        if kind.is_file() && (name == "level.dat" || name == "levelname.txt") {
            files.push(entry.path());
        } else if kind.is_dir() && name == "db" {
            for entry in fs::read_dir(entry.path()).ok()? {
                let entry = entry.ok()?;
                if !entry.file_type().ok()?.is_file() {
                    return None;
                }
                files.push(entry.path());
            }
        } else {
            return None;
        }
    }
    Some(files)
}

/// Deletes the copy in `dir` if it is one, one name at a time, so that nothing that was not
/// looked at goes with it. Best effort.
fn remove_copy(dir: &Path) {
    let Some(files) = copy_files_in(dir) else {
        return;
    };
    for file in files {
        if persist(|| fs::remove_file(&file)).is_err() {
            return;
        }
    }
    // Both fail for a folder that is not empty.
    let _ = persist(|| fs::remove_dir(dir.join("db")));
    let _ = persist(|| fs::remove_dir(dir));
}

/// Lets go of the lock of `copy`, and deletes its lock file if no folder is left beside it.
fn release(root: &Path, copy: &str, lock: File) {
    let path = root.join(format!("{copy}.lock"));
    let folders = [root.join(copy), root.join(format!("{copy}.tmp"))];
    let gone = || !folders.iter().any(|f| is_there(f));
    if !gone() {
        return;
    }
    // Windows refuses to delete a file that is open, so the lock is let go first; the deletion
    // then fails if another run has opened the file meanwhile. Elsewhere the file is deleted
    // while it is locked, and a run that had it open sees that with `is_at`.
    #[cfg(windows)]
    drop(lock);
    let _ = persist(|| {
        if gone() {
            fs::remove_file(&path)
        } else {
            Ok(())
        }
    });
    #[cfg(not(windows))]
    drop(lock);
}

/// Deletes the copies in `root` that nobody holds: what a crash or a hard exit left behind.
/// When `root` is the program's own folder `own`, its lock files that stand alone are deleted
/// too. `root` is resolved. Best effort.
fn sweep(root: &Path, own: Option<&Path>) {
    let own = own.and_then(|o| resolve(o).ok()).is_some_and(|o| o == root);
    each_unheld(root, own, |copy, folders, held| {
        folders.iter().for_each(|f| remove_copy(f));
        // Also deletes a lock file that stands alone, in the own folder. A run about to make this
        // copy creates no folder before it has the lock: either it has it, and we do not get here,
        // or it finds the lock held and takes the next name, or the file stays or is made anew,
        // see `release`.
        release(root, copy, held);
    });
}

/// Calls `found` with each copy in `root` that nobody holds: its name, the folders it may lie in
/// and its lock, taken. Only folders with their lock file beside them are looked at; a lock file
/// that stands alone counts only in the program's own folder.
fn each_unheld(root: &Path, own: bool, mut found: impl FnMut(&str, &[PathBuf; 2], File)) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some(copy) = name.strip_suffix(".lock") else {
            continue;
        };
        // No name that stands for another folder; `x.tmp` belongs to the lock of `x`.
        if copy.is_empty() || copy.ends_with(['.', ' ']) || copy.ends_with(".tmp") {
            continue;
        }
        // The program's lock files are empty: another's is not taken for one.
        if !entry.metadata().is_ok_and(|m| m.is_file() && m.len() == 0) {
            continue;
        }
        let folders = [root.join(copy), root.join(format!("{copy}.tmp"))];
        // In another folder a lock file without a copy is not touched, not even locked.
        if !own && !folders.iter().any(|f| is_there(f)) {
            continue;
        }
        if let Ok(Some(held)) = lock(&entry.path(), false) {
            found(copy, &folders, held);
        }
    }
}

/// `root` resolved, when it is a folder itself and no link or junction to one.
fn real_folder(root: &Path) -> Option<PathBuf> {
    // A link is no folder here, as it is not followed.
    if !fs::symlink_metadata(root).ok()?.is_dir() {
        return None;
    }
    resolve(root).ok()
}

/// The bytes of the copies in the program's own snapshot folder `root` that nobody holds: those
/// [`delete_leftovers`] deletes.
pub fn leftovers_size(root: &Path) -> u64 {
    let mut size = 0;
    if let Some(root) = real_folder(root) {
        // The lock is let go at once.
        each_unheld(&root, true, |_, folders, _| {
            for file in folders.iter().filter_map(|f| copy_files_in(f)).flatten() {
                size += fs::symlink_metadata(file).map_or(0, |m| m.len());
            }
        });
    }
    size
}

/// Deletes the copies in the program's own snapshot folder `root` that nobody holds, and their
/// lock files. No link is followed; what is held, foreign or cannot be deleted stays.
pub fn delete_leftovers(root: &Path) {
    if let Some(root) = real_folder(root) {
        sweep(&root, Some(&root));
    }
}

/// The folder name of the copy number `n` of the world `name`.
fn copy_name(name: &str, n: u32) -> String {
    if n == 1 {
        name.to_string()
    } else {
        format!("{name}.copy{n}")
    }
}

/// The default folder for the program's cached files, or `None` when the needed variable is not set.
pub fn default_cache_root() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    if cfg!(windows) {
        var("LOCALAPPDATA").map(|p| Path::new(&p).join("Lumlith"))
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|p| Path::new(&p).join("Library").join("Caches").join("Lumlith"))
    } else {
        match var("XDG_CACHE_HOME") {
            Some(p) => Some(Path::new(&p).join("lumlith")),
            None => var("HOME").map(|p| Path::new(&p).join(".cache").join("lumlith")),
        }
    }
}

/// The default folder for snapshots, or `None` when the needed variable is not set.
pub fn default_snapshot_dir() -> Option<PathBuf> {
    default_cache_root().map(|p| p.join("snapshots"))
}

/// An absolute path with symlinks resolved, also when the last parts do not exist yet.
fn resolve(path: &Path) -> io::Result<PathBuf> {
    let abs = std::path::absolute(path)?;
    let mut missing = Vec::new();
    let mut cur = abs.as_path();
    loop {
        if let Ok(real) = cur.canonicalize() {
            let mut out = real;
            out.extend(missing.iter().rev());
            return Ok(out);
        }
        // `file_name` is `None` for a trailing `..`, which could point anywhere.
        let (Some(parent), Some(name)) = (cur.parent(), cur.file_name()) else {
            return Err(io::Error::other("the folder path cannot be resolved"));
        };
        missing.push(name);
        cur = parent;
    }
}

/// A source file with what was seen when the copy started.
struct Source {
    /// Path relative to the world folder.
    rel: PathBuf,
    len: u64,
    modified: SystemTime,
}

/// Lists the files to copy, with their length and modified time.
fn list_sources(world_dir: &Path) -> io::Result<Vec<Source>> {
    let mut out = Vec::new();
    let mut add = |rel: PathBuf| -> io::Result<()> {
        let meta = fs::metadata(world_dir.join(&rel))?;
        out.push(Source {
            rel,
            len: meta.len(),
            modified: meta.modified()?,
        });
        Ok(())
    };
    add(PathBuf::from("level.dat"))?;
    if world_dir.join("levelname.txt").is_file() {
        add(PathBuf::from("levelname.txt"))?;
    }
    let mut names = Vec::new();
    for entry in fs::read_dir(world_dir.join("db"))? {
        let entry = entry?;
        // Regular files only: no subfolders, and not the lock file the game holds.
        if entry.file_type()?.is_file() && entry.file_name() != "LOCK" {
            names.push(entry.file_name());
        }
    }
    names.sort();
    for name in names {
        add(Path::new("db").join(name))?;
    }
    Ok(out)
}

/// Copies the files into `tmp`, then checks that nothing changed.
/// `copied` runs between the copy and the check; tests change the world there.
fn copy_files(world_dir: &Path, tmp: &Path, copied: impl FnOnce()) -> Result<(), WorldError> {
    let copy_err = |e: io::Error| {
        io::Error::other(format!(
            "could not copy the world (is the game running?): {e}"
        ))
    };
    let sources = list_sources(world_dir).map_err(copy_err)?;
    fs::create_dir_all(tmp.join("db")).map_err(copy_err)?;
    for s in &sources {
        fs::copy(world_dir.join(&s.rel), tmp.join(&s.rel)).map_err(copy_err)?;
    }
    copied();
    // Compare with a fresh listing, so added and removed files are noticed too.
    let after = list_sources(world_dir).map_err(copy_err)?;
    let same = after.len() == sources.len()
        && sources
            .iter()
            .zip(&after)
            .all(|(a, b)| a.rel == b.rel && a.len == b.len && a.modified == b.modified);
    if !same {
        return Err(WorldError::Changed);
    }
    for s in &sources {
        let copied = fs::metadata(tmp.join(&s.rel)).map_err(copy_err)?;
        if copied.len() != s.len {
            return Err(WorldError::Changed);
        }
    }
    Ok(())
}

/// True when a failure can pass: another program holds a file for a moment, as virus scanners do.
fn is_held(e: &io::Error) -> bool {
    if cfg!(windows) {
        // Access denied, sharing violation, lock violation.
        matches!(e.raw_os_error(), Some(5 | 32 | 33))
    } else {
        e.kind() == io::ErrorKind::PermissionDenied
    }
}

/// Puts the finished copy `tmp` in the place of `dest`, trying again for up to `limit`.
fn replace(tmp: &Path, dest: &Path, limit: Duration) -> Result<(), WorldError> {
    let once = || -> io::Result<()> {
        match fs::remove_dir_all(dest) {
            // No old copy, or an earlier try got that far.
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        fs::rename(tmp, dest)
    };
    let start = Instant::now();
    loop {
        match once() {
            Ok(()) => return Ok(()),
            Err(e) if !is_held(&e) => {
                return Err(WorldError::Io(io::Error::other(format!(
                    "could not replace the old snapshot: {e}"
                ))));
            }
            Err(e) if start.elapsed() >= limit => return Err(WorldError::InUse(e.to_string())),
            Err(_) => thread::sleep(REPLACE_PAUSE),
        }
    }
}

/// Copies the needed files of `world_dir` to `<snapshot_root>/<folder name>/` and returns that
/// folder with its [`Hold`].
///
/// Copies `level.dat`, `levelname.txt` and the files directly in `db/`
/// except `LOCK`. The copy is made in a `.tmp` folder first and replaces
/// a leftover one only when it is complete. Nothing in `world_dir` is
/// written, renamed or deleted.
///
/// While the hold lives, no later snapshot touches the folder, and one of the same world goes to
/// `<folder name>.copy2` and on. Copies of `snapshot_root` that nobody holds are then deleted on
/// a thread of their own.
pub fn snapshot_held(
    world_dir: &Path,
    snapshot_root: &Path,
) -> Result<(PathBuf, Hold), WorldError> {
    snapshot_with(world_dir, snapshot_root, REPLACE_LIMIT, |_| {})
}

/// [`snapshot_held`] with the wait as a parameter; `copied` gets the folder of the new copy.
fn snapshot_with(
    world_dir: &Path,
    snapshot_root: &Path,
    limit: Duration,
    copied: impl FnOnce(&Path),
) -> Result<(PathBuf, Hold), WorldError> {
    let world_real = world_dir.canonicalize()?;
    let root_real = resolve(snapshot_root)?;
    if root_real.starts_with(&world_real) || world_real.starts_with(&root_real) {
        return Err(WorldError::Unsupported(
            "the snapshot folder and the world folder must not be inside each other".to_string(),
        ));
    }
    let name = world_real
        .file_name()
        .ok_or_else(|| WorldError::Unsupported("the world folder has no name".to_string()))?
        .to_string_lossy()
        .into_owned();
    fs::create_dir_all(&root_real)?;
    let mut taken = None;
    for n in 1..=MOST_COPIES {
        let copy = copy_name(&name, n);
        if let Some(held) = lock(&root_real.join(format!("{copy}.lock")), true)? {
            taken = Some((copy, held));
            break;
        }
    }
    let Some((copy, held)) = taken else {
        return Err(WorldError::InUse("too many copies are held".to_string()));
    };
    let tmp = root_real.join(format!("{copy}.tmp"));
    let dest = root_real.join(&copy);
    let make = || -> Result<(), WorldError> {
        // A leftover from an earlier failed run.
        if tmp.exists() {
            fs::remove_dir_all(&tmp)?;
        }
        copy_files(&world_real, &tmp, || copied(&tmp))?;
        replace(&tmp, &dest, limit)
    };
    if let Err(e) = make() {
        let _ = fs::remove_dir_all(&tmp);
        release(&root_real, &copy, held);
        return Err(e);
    }
    // Its lock keeps the sweep away from it.
    let going = Arc::new(AtomicBool::new(false));
    held_list().push(Held {
        going: Arc::clone(&going),
        root: root_real.clone(),
        copy,
        lock: held,
    });
    let hold = Hold { going };
    let own = default_snapshot_dir();
    in_background(move || sweep(&root_real, own.as_deref()));
    Ok((dest, hold))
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

    /// A copy that is left behind without a holder, as by a crash.
    fn snapshot_world(world: &Path, root: &Path) -> Result<PathBuf, WorldError> {
        let (dir, hold) = snapshot_held(world, root)?;
        // The sweep first: once let go, the copy would be a leftover to it.
        finish_removals();
        drop(hold.take());
        Ok(dir)
    }

    /// The names in `dir`, sorted.
    fn names(dir: &Path) -> Vec<String> {
        let mut out: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        out.sort();
        out
    }

    /// Makes the folder `link` lead to the folder `to`; false where that cannot be done.
    fn link_folder(to: &Path, link: &Path) -> bool {
        #[cfg(windows)]
        {
            // A junction, which needs no rights, unlike a symbolic link.
            std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(to)
                .output()
                .is_ok_and(|o| o.status.success())
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(to, link).is_ok()
        }
    }

    /// Writes a fake world and returns every file's path and bytes.
    fn fake_world(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        fs::create_dir_all(dir.join("db").join("lost")).unwrap();
        let files: [(&str, &[u8]); 7] = [
            ("level.dat", b"level"),
            ("levelname.txt", b"Name"),
            ("world_icon.jpeg", b"icon"),
            ("db/CURRENT", b"MANIFEST-000001\n"),
            ("db/000001.ldb", b"table"),
            ("db/LOCK", b""),
            ("db/lost/old.ldb", b"lost"),
        ];
        let mut out = Vec::new();
        for (rel, bytes) in files {
            let p = dir.join(rel);
            fs::write(&p, bytes).unwrap();
            out.push((p, bytes.to_vec()));
        }
        out
    }

    /// Relative paths of all files under `dir`, sorted, with `/` separators.
    fn tree(dir: &Path) -> Vec<String> {
        fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
            for e in fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    walk(base, &p, out);
                } else {
                    let rel = p.strip_prefix(base).unwrap();
                    out.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        let mut out = Vec::new();
        walk(dir, dir, &mut out);
        out.sort();
        out
    }

    #[test]
    fn copies_the_right_files_and_leaves_the_source() {
        let tmp = Temp::new("snap");
        let world = tmp.0.join("worlds").join("abc");
        let sources = fake_world(&world);
        let root = tmp.0.join("snaps");
        let copy = snapshot_world(&world, &root).unwrap();
        assert_eq!(copy.file_name().unwrap(), "abc");
        assert_eq!(
            tree(&copy),
            ["db/000001.ldb", "db/CURRENT", "level.dat", "levelname.txt"]
        );
        assert_eq!(fs::read(copy.join("db/000001.ldb")).unwrap(), b"table");
        assert!(!root.join("abc.tmp").exists());
        for (path, bytes) in sources {
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
        assert_eq!(tree(&world).len(), 7);
    }

    #[test]
    fn replaces_an_older_snapshot() {
        let tmp = Temp::new("snap-replace");
        let world = tmp.0.join("worlds").join("abc");
        fake_world(&world);
        let root = tmp.0.join("snaps");
        let old = root.join("abc");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("stale.txt"), b"old").unwrap();
        let copy = snapshot_world(&world, &root).unwrap();
        assert_eq!(copy, root.canonicalize().unwrap().join("abc"));
        assert!(!copy.join("stale.txt").exists());
        assert!(copy.join("level.dat").is_file());
    }

    #[test]
    fn refuses_nested_folders() {
        let tmp = Temp::new("snap-nested");
        let world = tmp.0.join("abc");
        fake_world(&world);
        let inside = snapshot_world(&world, &world.join("snaps"));
        assert!(matches!(inside, Err(WorldError::Unsupported(_))));
        assert!(!world.join("snaps").exists());
        let outside = snapshot_world(&world, &tmp.0);
        assert!(matches!(outside, Err(WorldError::Unsupported(_))));
        assert_eq!(tree(&world).len(), 7);
    }

    #[test]
    fn a_world_that_changes_during_the_copy_is_told_apart() {
        let tmp = Temp::new("snap-changed");
        let world = tmp.0.join("abc");
        fake_world(&world);
        let err = copy_files(&world, &tmp.0.join("copy"), || {
            fs::write(world.join("db/000002.ldb"), b"new").unwrap();
        })
        .unwrap_err();
        assert!(matches!(err, WorldError::Changed), "{err}");
        assert_eq!(
            err.to_string(),
            "I/O error: the world changed while it was copied; close the game and try again"
        );
    }

    /// Opens a file so that nobody else can remove or rename it; only Windows does that.
    #[cfg(windows)]
    fn hold(path: &Path) -> fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(path)
            .unwrap()
    }

    /// Lets go of a held file after 300 ms.
    #[cfg(windows)]
    fn release_soon(file: fs::File) -> thread::JoinHandle<()> {
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            drop(file);
        })
    }

    #[cfg(windows)]
    #[test]
    fn waits_for_a_file_of_the_old_copy() {
        let tmp = Temp::new("snap-held-old");
        let world = tmp.0.join("worlds").join("abc");
        fake_world(&world);
        let root = tmp.0.join("snaps");
        let copy = snapshot_world(&world, &root).unwrap();
        fs::write(world.join("db/000001.ldb"), b"newer").unwrap();
        let released = release_soon(hold(&copy.join("db/000001.ldb")));
        let copy = snapshot_world(&world, &root).unwrap();
        released.join().unwrap();
        assert_eq!(fs::read(copy.join("db/000001.ldb")).unwrap(), b"newer");
        assert!(!root.join("abc.tmp").exists());
    }

    #[cfg(windows)]
    #[test]
    fn waits_for_a_file_of_the_new_copy() {
        let tmp = Temp::new("snap-held-new");
        let world = tmp.0.join("worlds").join("abc");
        fake_world(&world);
        let root = tmp.0.join("snaps");
        let mut released = None;
        let copy = snapshot_with(&world, &root, REPLACE_LIMIT, |new| {
            released = Some(release_soon(hold(&new.join("db/000001.ldb"))));
        })
        .unwrap()
        .0;
        released.unwrap().join().unwrap();
        assert_eq!(fs::read(copy.join("db/000001.ldb")).unwrap(), b"table");
        assert!(!root.join("abc.tmp").exists());
    }

    #[cfg(windows)]
    #[test]
    fn a_file_held_too_long_is_told_apart() {
        let tmp = Temp::new("snap-held-long");
        let world = tmp.0.join("worlds").join("abc");
        fake_world(&world);
        let root = tmp.0.join("snaps");
        let copy = snapshot_world(&world, &root).unwrap();
        let held = hold(&copy.join("db/000001.ldb"));
        let limit = Duration::from_millis(200);
        let start = Instant::now();
        let err = snapshot_with(&world, &root, limit, |_| {}).err().unwrap();
        assert!(start.elapsed() >= limit);
        assert!(matches!(err, WorldError::InUse(_)), "{err}");
        let text = err.to_string();
        assert!(
            text.starts_with("I/O error: could not replace the old snapshot: ")
                && text.ends_with("(os error 32)"),
            "{text}"
        );
        assert!(!root.join("abc.tmp").exists());
        drop(held);
    }

    #[test]
    fn a_held_copy_is_left_alone() {
        let tmp = Temp::new("snap-hold");
        let world = tmp.0.join("worlds").join("abc");
        fake_world(&world);
        let root = tmp.0.join("snaps");
        let (first, held) = snapshot_held(&world, &root).unwrap();
        fs::write(world.join("db/000001.ldb"), b"newer").unwrap();
        let (second, also) = snapshot_held(&world, &root).unwrap();
        assert_eq!(second.file_name().unwrap(), "abc.copy2");
        assert_eq!(fs::read(first.join("db/000001.ldb")).unwrap(), b"table");
        assert_eq!(fs::read(second.join("db/000001.ldb")).unwrap(), b"newer");
        // Each hold deletes its own copy and nothing else.
        drop(held);
        finish_removals();
        assert_eq!(names(&root), ["abc.copy2", "abc.copy2.lock"]);
        let (again, third) = snapshot_held(&world, &root).unwrap();
        assert_eq!(again, first);
        finish_removals();
        assert!(second.is_dir(), "still held");
        drop(also);
        finish_removals();
        assert_eq!(names(&root), ["abc", "abc.lock"]);
        drop(third);
        finish_removals();
        assert!(names(&root).is_empty());
    }

    #[test]
    fn the_copy_goes_with_its_hold_and_the_source_stays() {
        let tmp = Temp::new("snap-drop");
        let world = tmp.0.join("worlds").join("abc");
        let sources = fake_world(&world);
        let root = tmp.0.join("snaps");
        let (copy, hold) = snapshot_held(&world, &root).unwrap();
        finish_removals();
        assert!(copy.join("level.dat").is_file());
        drop(hold);
        finish_removals();
        assert!(names(&root).is_empty(), "{:?}", names(&root));
        for (path, bytes) in sources {
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
        assert_eq!(tree(&world).len(), 7);
    }

    #[test]
    fn leftovers_go_when_another_world_is_copied() {
        let tmp = Temp::new("snap-left");
        let worlds = tmp.0.join("worlds");
        for name in ["left", "kept", "new"] {
            fake_world(&worlds.join(name));
        }
        let root = tmp.0.join("snaps");
        snapshot_world(&worlds.join("left"), &root).unwrap();
        let (kept, held) = snapshot_held(&worlds.join("kept"), &root).unwrap();
        // A copy that was broken off.
        fs::create_dir_all(root.join("cut.tmp").join("db")).unwrap();
        fs::write(root.join("cut.tmp").join("db/000001.ldb"), b"part").unwrap();
        fs::write(root.join("cut.lock"), b"").unwrap();
        // Without a lock file.
        fs::create_dir_all(root.join("bare").join("db")).unwrap();
        fs::write(root.join("bare").join("level.dat"), b"x").unwrap();
        // With more than a copy holds, at each depth.
        for (name, file) in [("top", "notes.txt"), ("deep", "db/more/notes.txt")] {
            let dir = root.join(name);
            fs::create_dir_all(dir.join(file).parent().unwrap()).unwrap();
            fs::create_dir_all(dir.join("db")).unwrap();
            fs::write(dir.join("level.dat"), b"x").unwrap();
            fs::write(dir.join("db/000001.ldb"), b"x").unwrap();
            fs::write(dir.join(file), b"mine").unwrap();
            fs::write(root.join(format!("{name}.lock")), b"").unwrap();
        }
        // A lock file of another program.
        fs::create_dir_all(root.join("other")).unwrap();
        fs::write(root.join("other.lock"), b"theirs").unwrap();
        let foreign = [tree(&root.join("top")), tree(&root.join("deep"))];

        let (new, also) = snapshot_held(&worlds.join("new"), &root).unwrap();
        finish_removals();
        assert_eq!(
            names(&root),
            [
                "bare",
                "deep",
                "deep.lock",
                "kept",
                "kept.lock",
                "new",
                "new.lock",
                "other",
                "other.lock",
                "top",
                "top.lock",
            ]
        );
        assert_eq!(foreign, [tree(&root.join("top")), tree(&root.join("deep"))]);
        assert_eq!(tree(&kept).len(), 4, "held");
        assert_eq!(tree(&new).len(), 4);
        drop((held, also));
        finish_removals();
        assert!(!kept.exists() && !new.exists());
        for name in ["left", "kept", "new"] {
            assert_eq!(tree(&worlds.join(name)).len(), 7);
        }
    }

    #[test]
    fn links_are_not_followed() {
        let tmp = Temp::new("snap-link");
        let world = tmp.0.join("worlds").join("abc");
        fake_world(&world);
        let root = tmp.0.join("snaps");
        // What the links lead to looks just like a copy.
        let outside = tmp.0.join("outside");
        fs::create_dir_all(outside.join("db")).unwrap();
        fs::write(outside.join("level.dat"), b"mine").unwrap();
        fs::write(outside.join("db/000001.ldb"), b"mine").unwrap();
        let before = tree(&outside);
        // The copy itself is a link, and the database of another is one.
        fs::create_dir_all(root.join("inner")).unwrap();
        fs::write(root.join("linked.lock"), b"").unwrap();
        fs::write(root.join("inner.lock"), b"").unwrap();
        if !link_folder(&outside, &root.join("linked"))
            || !link_folder(&outside.join("db"), &root.join("inner").join("db"))
        {
            eprintln!("links cannot be made here; skipping");
            return;
        }
        let (_, hold) = snapshot_held(&world, &root).unwrap();
        drop(hold);
        finish_removals();
        assert_eq!(
            names(&root),
            ["inner", "inner.lock", "linked", "linked.lock"]
        );
        assert_eq!(names(&root.join("inner")), ["db"]);
        assert_eq!(tree(&outside), before);
        assert_eq!(tree(&world).len(), 7);
    }

    /// [`delete_held_before_exit`] for the copies under `root` only, as other tests hold theirs.
    fn delete_held_in(root: &Path, limit: Duration) {
        let root = root.canonicalize().unwrap();
        delete_held(limit, |r| r == root);
    }

    #[test]
    fn held_copies_go_before_the_end() {
        let tmp = Temp::new("snap-exit");
        let world = tmp.0.join("worlds").join("abc");
        fake_world(&world);
        let root = tmp.0.join("snaps");
        let (copy, hold) = snapshot_held(&world, &root).unwrap();
        let (second, also) = snapshot_held(&world, &root).unwrap();
        // Held as another run of the program holds it: not in this one's list.
        fs::create_dir_all(root.join("theirs").join("db")).unwrap();
        fs::write(root.join("theirs").join("level.dat"), b"x").unwrap();
        let theirs = lock(&root.join("theirs.lock"), true).unwrap().unwrap();
        delete_held_in(&root, EXIT_LIMIT);
        assert!(!copy.exists() && !second.exists());
        assert_eq!(names(&root), ["theirs", "theirs.lock"]);
        // The holds are dropped late, after copies of the same names were made.
        let (again, new) = snapshot_held(&world, &root).unwrap();
        assert_eq!(again, copy);
        drop((hold, also));
        finish_removals();
        assert_eq!(tree(&again).len(), 4);
        drop((new, theirs));
        finish_removals();
        assert_eq!(tree(&world).len(), 7);
    }

    #[cfg(windows)]
    #[test]
    fn a_held_file_does_not_hold_up_the_end() {
        let tmp = Temp::new("snap-exit-held");
        let world = tmp.0.join("worlds").join("abc");
        fake_world(&world);
        let root = tmp.0.join("snaps");
        let (copy, kept) = snapshot_held(&world, &root).unwrap();
        finish_removals();
        let file = hold(&copy.join("db/000001.ldb"));
        let limit = Duration::from_millis(200);
        let start = Instant::now();
        delete_held_in(&root, limit);
        let took = start.elapsed();
        assert!(took >= limit && took < REMOVE_LIMIT, "{took:?}");
        assert!(copy.join("db/000001.ldb").exists());
        drop(file);
        drop(kept);
        finish_removals();
    }

    #[test]
    fn a_lone_lock_file_goes_only_from_the_own_folder() {
        let tmp = Temp::new("snap-lone");
        let world = tmp.0.join("worlds").join("abc");
        fake_world(&world);
        let root = tmp.0.join("snaps");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("lone.lock"), b"").unwrap();
        fs::write(root.join("theirs.lock"), b"theirs").unwrap();
        let held = lock(&root.join("held.lock"), true).unwrap().unwrap();
        let all = ["held.lock", "lone.lock", "theirs.lock"];
        // A folder of the user's is not the own one: its copies are swept, no lone file is.
        let (_, hold) = snapshot_held(&world, &root).unwrap();
        drop(hold);
        finish_removals();
        assert_eq!(names(&root), all);
        let real = root.canonicalize().unwrap();
        sweep(&real, None);
        sweep(&real, Some(&tmp.0.join("own")));
        assert_eq!(names(&root), all);
        // As the own folder, named in another way than the resolved one.
        sweep(&real, Some(&tmp.0.join("worlds").join("..").join("snaps")));
        assert_eq!(names(&root), ["held.lock", "theirs.lock"]);
        drop(held);
    }

    #[test]
    fn leftovers_are_counted_and_deleted_and_held_copies_stay() {
        let tmp = Temp::new("snap-leftovers");
        let world = tmp.0.join("worlds").join("abc");
        fake_world(&world);
        let root = tmp.0.join("snaps");
        assert_eq!(leftovers_size(&root), 0);
        snapshot_world(&world, &root).unwrap();
        // "level", "Name", "table" and the line of CURRENT.
        let one = 5 + 4 + 5 + 16;
        assert_eq!(leftovers_size(&root), one);
        let (held, hold) = snapshot_held(&world, &root).unwrap();
        finish_removals();
        fs::write(root.join("notes.txt"), b"mine").unwrap();
        // The first copy was taken again, so nothing is left over.
        assert_eq!(leftovers_size(&root), 0);
        let (other, second) = snapshot_held(&world, &root).unwrap();
        finish_removals();
        drop(second.take());
        assert_eq!(leftovers_size(&root), one);
        delete_leftovers(&root);
        assert!(!other.exists() && held.is_dir());
        assert_eq!(names(&root), ["abc", "abc.lock", "notes.txt"]);
        drop(hold);
        finish_removals();
    }

    #[test]
    fn leftovers_behind_a_link_stay() {
        let tmp = Temp::new("snap-leftlink");
        let world = tmp.0.join("worlds").join("abc");
        fake_world(&world);
        let real = tmp.0.join("real");
        snapshot_world(&world, &real).unwrap();
        let link = tmp.0.join("snaps");
        if !link_folder(&real, &link) {
            eprintln!("links cannot be made here; skipping");
            return;
        }
        assert_eq!(leftovers_size(&link), 0);
        delete_leftovers(&link);
        assert_eq!(names(&real), ["abc", "abc.lock"]);
    }

    #[test]
    fn marks_tell_a_changed_world() {
        let tmp = Temp::new("marks");
        let world = tmp.0.join("abc");
        fake_world(&world);
        let then = marks(&world).unwrap();
        assert_eq!(marks(&world), Some(then.clone()));
        // Neither the lock file nor a table is looked at.
        fs::write(world.join("db/LOCK"), b"x").unwrap();
        assert_eq!(marks(&world), Some(then.clone()));
        fs::write(world.join("level.dat"), b"level two").unwrap();
        let second = marks(&world).unwrap();
        assert_ne!(second, then);
        // A new log, as while the world is being written, and then its growth.
        fs::write(world.join("db/000003.log"), b"a").unwrap();
        let third = marks(&world).unwrap();
        assert_ne!(third, second);
        fs::write(world.join("db/000003.log"), b"ab").unwrap();
        assert_ne!(marks(&world).unwrap(), third);
        fs::write(world.join("db/MANIFEST-000004"), b"m").unwrap();
        assert_ne!(marks(&world).unwrap(), third);
        // A missing file says nothing.
        fs::remove_file(world.join("db/CURRENT")).unwrap();
        assert_eq!(marks(&world), None);
        assert_eq!(marks(&tmp.0.join("nope")), None);
    }

    #[test]
    fn missing_db_fails_and_leaves_no_tmp() {
        let tmp = Temp::new("snap-nodb");
        let world = tmp.0.join("abc");
        fs::create_dir_all(&world).unwrap();
        fs::write(world.join("level.dat"), b"x").unwrap();
        let root = tmp.0.join("snaps");
        let err = snapshot_world(&world, &root).unwrap_err();
        assert!(
            err.to_string().contains("could not copy the world"),
            "{err}"
        );
        assert!(!root.join("abc.tmp").exists());
    }
}
