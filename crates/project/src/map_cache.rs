//! Where each world's map cache is kept, the removal of old height-cut caches and of all of them.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use bedrock::snapshot::default_cache_root;
use world::SyntheticWorld;

use crate::{Folders, find_world, folder_name, world_file};

impl Folders {
    /// The map cache folder of the world named by `spec`, without creating it.
    ///
    /// `None` for a synthetic world, when `spec` names no world and when there is no cache folder.
    pub fn map_cache(&self, spec: &str) -> Option<PathBuf> {
        self.map_cache_in(spec, &self.worlds_dirs(), &self.saves_dirs())
    }

    /// [`Folders::map_cache`] with these worlds folders and saves folders.
    pub(crate) fn map_cache_in(
        &self,
        spec: &str,
        dirs: &[PathBuf],
        saves: &[PathBuf],
    ) -> Option<PathBuf> {
        if SyntheticWorld::from_spec(spec).is_some() {
            return None;
        }
        let (key, name) = match find_world(spec, dirs, saves) {
            Some((dir, _)) => {
                let full = dir.canonicalize().ok()?;
                let name = folder_name(&full.to_string_lossy());
                (full.as_os_str().as_encoded_bytes().to_vec(), name)
            }
            None => world_file::cache_key(spec)?,
        };
        let root = self.map_cache_root()?;
        // The hash of the whole path keeps worlds with the same folder name apart.
        let hash = fnv1a(&key);
        Some(root.join(format!("{name}-{hash:08x}")))
    }

    /// The folder that holds every world's map cache; `None` when there is no cache folder.
    pub fn map_cache_root(&self) -> Option<PathBuf> {
        self.cache_dir
            .clone()
            .or_else(|| default_cache_root().map(|p| p.join("maps")))
    }
}

/// FNV-1a 32 over `bytes`.
fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |h, &b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// True when `text` is an integer written the way the cache writes it.
fn is_number(text: &str) -> bool {
    text.parse::<i32>().is_ok_and(|n| n.to_string() == text)
}

/// True for the folder name of a height cut: `<dimension>-top<y>`.
fn is_cut_folder(name: &str) -> bool {
    name.split_once("-top")
        .is_some_and(|(dim, y)| matches!(dim, "overworld" | "nether" | "end") && is_number(y))
}

/// True for the name of a region's cache file or its unfinished copy:
/// `r.<x>.<z>.map`, `.iso` or `.lit`, then nothing, `.tmp` or `.<process>.<write>.tmp`.
fn is_region_file(name: &str) -> bool {
    let parts: Vec<&str> = name.split('.').collect();
    let ["r", x, z, "map" | "iso" | "lit", ref unfinished @ ..] = parts[..] else {
        return false;
    };
    is_number(x)
        && is_number(z)
        && match unfinished {
            [] | ["tmp"] => true,
            [process, write, "tmp"] => {
                process.parse::<u32>().is_ok() && write.parse::<u64>().is_ok()
            }
            _ => false,
        }
}

/// Keeps the `keep` last modified height-cut caches in `dir` and removes the others.
///
/// Only region cache files are removed, and then the folder if that left it empty.
/// Links are not followed. A missing `dir` is not an error.
pub fn prune_cut_caches(dir: &Path, keep: usize) -> io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let mut cuts: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in entries {
        let entry = entry?;
        // `file_type` does not follow links, so a link is never a folder here.
        if entry.file_type()?.is_dir() && entry.file_name().to_str().is_some_and(is_cut_folder) {
            cuts.push((entry.metadata()?.modified()?, entry.path()));
        }
    }
    // Newest first.
    cuts.sort_by(|a, b| b.cmp(a));
    for (_, folder) in cuts.into_iter().skip(keep) {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && entry.file_name().to_str().is_some_and(is_region_file)
            {
                fs::remove_file(entry.path())?;
            }
        }
        match fs::remove_dir(&folder) {
            Err(e) if e.kind() != ErrorKind::DirectoryNotEmpty => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// The bytes of the program's cache files under `root`, exactly those [`clear_map_caches`]
/// deletes; `None` when there are none.
pub fn map_caches_size(root: &Path) -> Option<u64> {
    let found = cache_files(root);
    (!found.files.is_empty()).then(|| found.files.iter().map(|f| f.1).sum())
}

/// Deletes the program's own cache files under `root`, then the folders that left empty.
///
/// What cannot be deleted stays, without an error: [`map_caches_size`] tells what is left.
/// `root` itself, links, junctions and every file the cache does not name stay.
pub fn clear_map_caches(root: &Path) {
    let found = cache_files(root);
    for (file, _) in &found.files {
        let _ = fs::remove_file(file);
    }
    // Fails, as it should, on a folder that still holds something.
    for folder in &found.folders {
        let _ = fs::remove_dir(folder);
    }
}

/// The cache files under a root and the folders that may hold them.
#[derive(Default)]
struct CacheFiles {
    /// Each file with its size.
    files: Vec<(PathBuf, u64)>,
    /// A folder stands after all that are inside it.
    folders: Vec<PathBuf>,
}

/// What lies directly in `dir`: name, path, whether it is a folder, and size. Links and
/// junctions are left out, as `file_type` does not follow them; so is what cannot be read.
fn entries(dir: &Path) -> impl Iterator<Item = (String, PathBuf, bool, u64)> {
    fs::read_dir(dir).into_iter().flatten().filter_map(|entry| {
        let entry = entry.ok()?;
        let kind = entry.file_type().ok()?;
        if !kind.is_dir() && !kind.is_file() {
            return None;
        }
        let name = entry.file_name().into_string().ok()?;
        let size = entry.metadata().ok()?.len();
        Some((name, entry.path(), kind.is_dir(), size))
    })
}

/// True for the folder name [`Folders::map_cache`] gives a world: `<name>-<8 hex digits>`.
fn is_world_folder(name: &str) -> bool {
    name.rsplit_once('-').is_some_and(|(world, hash)| {
        !world.is_empty()
            && hash.len() == 8
            && hash
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// True for the folder of a dimension, at full height or cut.
fn is_dimension_folder(name: &str) -> bool {
    matches!(name, "overworld" | "nether" | "end") || is_cut_folder(name)
}

/// True for the icon cache and its temporary file, `icons.bin.<process>.tmp`.
fn is_icon_file(name: &str) -> bool {
    name == "icons.bin"
        || name
            .strip_prefix("icons.bin.")
            .and_then(|rest| rest.strip_suffix(".tmp"))
            .is_some_and(|id| id.parse::<u32>().is_ok())
}

/// All that the program itself wrote under `root`.
fn cache_files(root: &Path) -> CacheFiles {
    let mut found = CacheFiles::default();
    for (name, world, is_dir, _) in entries(root) {
        if !is_dir || !is_world_folder(&name) {
            continue;
        }
        for (name, path, is_dir, size) in entries(&world) {
            if !is_dir {
                if is_icon_file(&name) {
                    found.files.push((path, size));
                }
            } else if is_dimension_folder(&name) {
                region_files(path, &mut found);
            } else if name == "iso" {
                // The isometric view's region files have the same layout, one folder deeper.
                for (name, inner, is_dir, _) in entries(&path) {
                    if is_dir && is_dimension_folder(&name) {
                        region_files(inner, &mut found);
                    }
                }
                found.folders.push(path);
            }
        }
        found.folders.push(world);
    }
    found
}

/// Adds the region files of a dimension's folder, and the folder.
fn region_files(folder: PathBuf, found: &mut CacheFiles) {
    for (name, path, is_dir, size) in entries(&folder) {
        if !is_dir && is_region_file(&name) {
            found.files.push((path, size));
        }
    }
    found.folders.push(folder);
}

#[cfg(test)]
mod tests {
    use std::thread::sleep;
    use std::time::Duration;

    use super::*;

    /// A temporary folder, removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(tag: &str) -> Temp {
            let dir =
                std::env::temp_dir().join(format!("lumlith-mapcache-{tag}-{}", std::process::id()));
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

    fn fake_world(dir: &Path) {
        fs::create_dir_all(dir.join("db")).unwrap();
        fs::write(dir.join("level.dat"), b"x").unwrap();
    }

    /// Makes `dir/name` with the files, later than every folder made before.
    fn folder(dir: &Path, name: &str, files: &[&str]) -> PathBuf {
        sleep(Duration::from_millis(50));
        let path = dir.join(name);
        fs::create_dir_all(&path).unwrap();
        for file in files {
            fs::write(path.join(file), b"x").unwrap();
        }
        path
    }

    /// The names directly in `dir`, sorted.
    fn names(dir: &Path) -> Vec<String> {
        let mut out: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        out.sort();
        out
    }

    #[test]
    fn hash_is_fnv1a() {
        assert_eq!(fnv1a(b""), 0x811c_9dc5);
        assert_eq!(fnv1a(b"a"), 0xe40c_292c);
        assert_eq!(fnv1a(b"foobar"), 0xbf9c_f968);
    }

    #[test]
    fn worlds_of_one_name_get_their_own_cache() {
        let tmp = Temp::new("names");
        let (a, b) = (tmp.0.join("a"), tmp.0.join("b"));
        fake_world(&a.join("town"));
        fake_world(&b.join("town"));
        let cache = tmp.0.join("cache");
        let folders = Folders {
            worlds_dir: Some(a.clone()),
            cache_dir: Some(cache.clone()),
            ..Folders::default()
        };
        let by_name = folders.map_cache("town").unwrap();
        let by_path = folders.map_cache(a.join("town").to_str().unwrap()).unwrap();
        let other = folders.map_cache(b.join("town").to_str().unwrap()).unwrap();
        assert_eq!(by_name, by_path);
        assert_ne!(by_name, other);
        for path in [&by_name, &other] {
            assert_eq!(path.parent(), Some(cache.as_path()));
            let name = path.file_name().unwrap().to_str().unwrap();
            let digits = name.strip_prefix("town-").unwrap();
            assert_eq!(digits.len(), 8);
            assert!(digits.chars().all(|c| c.is_ascii_hexdigit()));
        }
        assert!(!cache.exists());
    }

    #[test]
    fn no_cache_for_synthetic_or_unknown_worlds() {
        let tmp = Temp::new("none");
        let folders = Folders {
            worlds_dir: Some(tmp.0.clone()),
            cache_dir: Some(tmp.0.join("cache")),
            ..Folders::default()
        };
        assert_eq!(folders.map_cache("synthetic:demo"), None);
        assert_eq!(folders.map_cache("no-such-world"), None);
    }

    #[test]
    fn the_default_cache_is_named_maps() {
        let tmp = Temp::new("default");
        fake_world(&tmp.0.join("w"));
        let folders = Folders {
            worlds_dir: Some(tmp.0.clone()),
            ..Folders::default()
        };
        let got = folders.map_cache("w");
        assert_eq!(
            got.as_deref().and_then(Path::parent),
            default_cache_root().map(|p| p.join("maps")).as_deref()
        );
    }

    #[test]
    fn a_region_file_is_known_by_its_old_and_new_names() {
        let own = [
            "r.0.0.map",
            "r.-1.2.iso",
            "r.-1.2.lit",
            "r.0.0.map.tmp",
            "r.0.0.iso.tmp",
            "r.0.0.map.4711.0.tmp",
            "r.-3.-4.iso.4711.12.tmp",
        ];
        for name in own {
            assert!(is_region_file(name), "{name}");
        }
        let foreign = [
            "r.0.0.png",
            "r.0.map",
            "r.0.0.map.bak",
            "r.a.0.map",
            "r.0.0.map.4711.tmp",
            "r.0.0.map.x.0.tmp",
            "r.0.0.map.4711.x.tmp",
            "r.0.0.map.4711.0.bak",
            "r.0.0.map.1.2.3.tmp",
            "s.0.0.map",
        ];
        for name in foreign {
            assert!(!is_region_file(name), "{name}");
        }
    }

    #[test]
    fn only_old_cut_caches_are_removed() {
        let tmp = Temp::new("prune");
        let dir = &tmp.0;
        let files = ["r.0.0.map", "r.-1.2.map.tmp"];
        // The isometric view's region files are caches of the same kind.
        folder(dir, "nether-top7", &["r.0.0.iso", "r.1.1.iso.tmp"]);
        folder(dir, "overworld-top10", &files);
        folder(dir, "nether-top-5", &files);
        let others = ["r.0.0.map", "notes.txt", "r.a.0.map", "r.0.0.map.bak"];
        let held = folder(dir, "end-top0", &others);
        folder(&held, "r.1.1.map", &[]);
        // Names that are not a height cut.
        let not_cuts = [
            "overworld",
            "overworld-top",
            "overworld-top1x",
            "overworld-top+1",
            "sky-top1",
        ];
        for name in not_cuts {
            folder(dir, name, &files);
        }
        fs::write(dir.join("nether-top1"), b"a file").unwrap();
        folder(dir, "overworld-top-64", &files);
        folder(dir, "end-top100", &files);
        prune_cut_caches(dir, 2).unwrap();
        let mut expected: Vec<&str> = not_cuts.to_vec();
        expected.extend(["end-top0", "end-top100", "nether-top1", "overworld-top-64"]);
        expected.sort();
        assert_eq!(names(dir), expected);
        assert_eq!(
            names(&held),
            ["notes.txt", "r.0.0.map.bak", "r.1.1.map", "r.a.0.map"]
        );
        for name in not_cuts.iter().chain(&["overworld-top-64", "end-top100"]) {
            assert_eq!(names(&dir.join(name)), ["r.-1.2.map.tmp", "r.0.0.map"]);
        }
    }

    #[test]
    fn a_missing_folder_is_fine() {
        let tmp = Temp::new("missing");
        prune_cut_caches(&tmp.0.join("none"), 0).unwrap();
        assert!(!tmp.0.join("none").exists());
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

    /// Every file and link under `dir`, as paths from it with `/`, sorted.
    fn all(dir: &Path) -> Vec<String> {
        let mut out = Vec::new();
        for name in names(dir) {
            let path = dir.join(&name);
            if fs::symlink_metadata(&path).unwrap().is_dir() {
                let inside = all(&path);
                if inside.is_empty() {
                    out.push(format!("{name}/"));
                }
                out.extend(inside.into_iter().map(|p| format!("{name}/{p}")));
            } else {
                out.push(name);
            }
        }
        out.sort();
        out
    }

    #[test]
    fn only_the_programs_cache_files_are_counted_and_deleted() {
        let tmp = Temp::new("clear");
        let root = tmp.0.join("maps");
        // Each file has one byte.
        let own = root.join("town-0123abcf");
        folder(&own, "", &["icons.bin", "icons.bin.4711.tmp"]);
        folder(&own, "overworld", &["r.0.0.map", "r.-1.2.map.tmp"]);
        folder(&own, "nether-top-5", &["r.0.0.map"]);
        folder(&own, "iso/end", &["r.0.0.iso", "r.0.1.iso.tmp"]);
        folder(&own, "iso/overworld-top70", &["r.3.3.iso"]);
        folder(&root.join("empty-00000000"), "", &[]);
        // Foreign files, also beside ours, and folders that are not ours.
        let mixed = root.join("old-town-deadbeef");
        folder(&mixed, "", &["notes.txt", "icons.bin", "icons.bin.x.tmp"]);
        folder(&mixed, "overworld", &["r.0.0.map", "r.0.0.png"]);
        folder(&mixed, "photos", &["r.0.0.map"]);
        folder(&mixed, "iso", &["r.0.0.iso"]);
        folder(&root, "", &["icons.bin", "settings.json"]);
        for name in ["town", "city-0123ABCF", "town-123", "-01234567"] {
            folder(&root.join(name), "overworld", &["r.0.0.map"]);
        }

        assert_eq!(map_caches_size(&root), Some(10));
        clear_map_caches(&root);
        assert_eq!(map_caches_size(&root), None);
        assert_eq!(
            all(&root),
            [
                "-01234567/overworld/r.0.0.map",
                "city-0123ABCF/overworld/r.0.0.map",
                "icons.bin",
                "old-town-deadbeef/icons.bin.x.tmp",
                "old-town-deadbeef/iso/r.0.0.iso",
                "old-town-deadbeef/notes.txt",
                "old-town-deadbeef/overworld/r.0.0.png",
                "old-town-deadbeef/photos/r.0.0.map",
                "settings.json",
                "town-123/overworld/r.0.0.map",
                "town/overworld/r.0.0.map",
            ]
        );
        assert!(!own.exists() && !root.join("empty-00000000").exists());
    }

    #[test]
    fn no_cache_folder_has_no_size() {
        let tmp = Temp::new("nosize");
        assert_eq!(map_caches_size(&tmp.0.join("none")), None);
        clear_map_caches(&tmp.0.join("none"));
        assert!(!tmp.0.join("none").exists());
    }

    #[test]
    fn clearing_follows_no_link_or_junction() {
        let tmp = Temp::new("clearlinks");
        let root = tmp.0.join("maps");
        let outside = tmp.0.join("outside");
        folder(&outside, "", &["r.0.0.map", "icons.bin"]);
        folder(&outside, "overworld", &["r.0.0.map"]);
        let world = folder(&root, "town-01234567", &[]);
        link_dir(&outside, &root.join("linked-01234567"));
        link_dir(&outside, &world.join("overworld"));
        link_dir(&outside, &world.join("iso"));
        assert_eq!(map_caches_size(&root), None);
        clear_map_caches(&root);
        assert_eq!(
            all(&outside),
            ["icons.bin", "overworld/r.0.0.map", "r.0.0.map"]
        );
        assert!(root.join("linked-01234567").exists() && world.join("overworld").exists());
    }

    /// A file that another program holds without sharing cannot be deleted on Windows.
    #[cfg(windows)]
    #[test]
    fn what_is_in_use_stays_and_is_counted() {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp = Temp::new("inuse");
        let world = folder(&tmp.0, "town-01234567", &["icons.bin"]);
        folder(&world, "end", &["r.0.0.map"]);
        let held = fs::File::options()
            .read(true)
            .share_mode(0)
            .open(world.join("icons.bin"))
            .unwrap();
        clear_map_caches(&tmp.0);
        assert_eq!(map_caches_size(&tmp.0), Some(1));
        assert!(!world.join("end").exists());
        drop(held);
        clear_map_caches(&tmp.0);
        assert!(!world.exists());
    }

    #[test]
    fn links_are_not_followed() {
        let tmp = Temp::new("links");
        let dir = tmp.0.join("cache");
        let outside = folder(&tmp.0, "outside", &["r.0.0.map"]);
        fs::create_dir_all(&dir).unwrap();
        link_dir(&outside, &dir.join("overworld-top1"));
        prune_cut_caches(&dir, 0).unwrap();
        assert_eq!(names(&dir), ["overworld-top1"]);
        assert_eq!(names(&outside), ["r.0.0.map"]);
    }
}
