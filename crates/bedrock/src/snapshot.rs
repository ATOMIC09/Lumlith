//! Snapshot copies of worlds, so the game's own files are never read directly.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use world::WorldError;

/// How long replacing an old snapshot waits for another program to let go of a file.
const REPLACE_LIMIT: Duration = Duration::from_secs(5);
/// The pause between two tries.
const REPLACE_PAUSE: Duration = Duration::from_millis(50);
/// The most copies of one world that can be held at once.
const MOST_COPIES: u32 = 64;

/// Keeps one snapshot folder from being replaced or removed for as long as it lives, also
/// against other runs of the program.
pub struct Hold {
    _lock: File,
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

/// Locks the file at `path`; `None` when another holds it.
fn lock(path: &Path) -> io::Result<Option<Hold>> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(Hold { _lock: file })),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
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

/// Removes the copies of `name` after number `kept` that nobody holds. Best effort.
fn remove_spares(root: &Path, name: &str, kept: u32) {
    for n in kept + 1..=MOST_COPIES {
        let spare = copy_name(name, n);
        let dir = root.join(&spare);
        if dir.is_dir()
            && let Ok(Some(_hold)) = lock(&root.join(format!("{spare}.lock")))
        {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// The default folder for the program's cached files, or `None` when the needed variable is not set.
pub fn default_cache_root() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    if cfg!(windows) {
        var("LOCALAPPDATA").map(|p| Path::new(&p).join("ChunkRay"))
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|p| {
            Path::new(&p)
                .join("Library")
                .join("Caches")
                .join("ChunkRay")
        })
    } else {
        match var("XDG_CACHE_HOME") {
            Some(p) => Some(Path::new(&p).join("chunkray")),
            None => var("HOME").map(|p| Path::new(&p).join(".cache").join("chunkray")),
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

/// Copies the needed files of `world_dir` to `<snapshot_root>/<folder name>/` and returns that folder.
///
/// Copies `level.dat`, `levelname.txt` and the files directly in `db/`
/// except `LOCK`. The copy is made in a `.tmp` folder first and replaces
/// an older snapshot only when it is complete. Nothing in `world_dir` is
/// written, renamed or deleted.
pub fn snapshot_world(world_dir: &Path, snapshot_root: &Path) -> Result<PathBuf, WorldError> {
    snapshot_held(world_dir, snapshot_root).map(|(dir, _)| dir)
}

/// [`snapshot_world`] for a copy that stays in use: while the returned hold lives, no later
/// snapshot touches its folder, and one of the same world goes to `<folder name>.copy2` and on.
pub fn snapshot_held(
    world_dir: &Path,
    snapshot_root: &Path,
) -> Result<(PathBuf, Hold), WorldError> {
    snapshot_with(world_dir, snapshot_root, REPLACE_LIMIT, |_| {})
}

/// [`snapshot_world`] with the wait as a parameter; `copied` gets the folder of the new copy.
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
        if let Some(hold) = lock(&root_real.join(format!("{copy}.lock")))? {
            taken = Some((n, copy, hold));
            break;
        }
    }
    let Some((number, copy, hold)) = taken else {
        return Err(WorldError::InUse("too many copies are held".to_string()));
    };
    let tmp = root_real.join(format!("{copy}.tmp"));
    let dest = root_real.join(&copy);
    // A leftover from an earlier failed run.
    if tmp.exists() {
        fs::remove_dir_all(&tmp)?;
    }
    if let Err(e) = copy_files(&world_real, &tmp, || copied(&tmp)) {
        let _ = fs::remove_dir_all(&tmp);
        return Err(e);
    }
    if let Err(e) = replace(&tmp, &dest, limit) {
        let _ = fs::remove_dir_all(&tmp);
        return Err(e);
    }
    remove_spares(&root_real, &name, number);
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
                std::env::temp_dir().join(format!("chunkray-bedrock-{tag}-{}", std::process::id()));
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
        // Once let go, the first folder is used again and the spare goes; a held one stays.
        drop(held);
        let (again, third) = snapshot_held(&world, &root).unwrap();
        assert_eq!(again, first);
        assert!(second.is_dir(), "still held");
        drop((also, third));
        snapshot_world(&world, &root).unwrap();
        assert!(!second.exists());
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
