//! Where each world's map cache is kept, and the removal of old height-cut caches.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use bedrock::snapshot::default_cache_root;
use world::SyntheticWorld;

use crate::{Folders, find_world_dir, folder_name};

impl Folders {
    /// The map cache folder of the world named by `spec`, without creating it.
    ///
    /// `None` for a synthetic world, when `spec` names no world and when there is no cache folder.
    pub fn map_cache(&self, spec: &str) -> Option<PathBuf> {
        if SyntheticWorld::from_spec(spec).is_some() {
            return None;
        }
        let dir = find_world_dir(spec, &self.worlds_dirs())?;
        let full = dir.canonicalize().ok()?;
        let root = self
            .cache_dir
            .clone()
            .or_else(|| default_cache_root().map(|p| p.join("maps")))?;
        // The hash of the whole path keeps worlds with the same folder name apart.
        let hash = fnv1a(full.as_os_str().as_encoded_bytes());
        let name = folder_name(&full.to_string_lossy());
        Some(root.join(format!("{name}-{hash:08x}")))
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

/// True for the name of a region's cache file or its unfinished copy.
fn is_region_file(name: &str) -> bool {
    name.strip_prefix("r.")
        .and_then(|rest| {
            [".map", ".map.tmp", ".iso", ".iso.tmp"]
                .iter()
                .find_map(|end| rest.strip_suffix(end))
        })
        .and_then(|rest| rest.split_once('.'))
        .is_some_and(|(x, z)| is_number(x) && is_number(z))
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

#[cfg(test)]
mod tests {
    use std::thread::sleep;
    use std::time::Duration;

    use super::*;

    /// A temporary folder, removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(tag: &str) -> Temp {
            let dir = std::env::temp_dir()
                .join(format!("chunkray-mapcache-{tag}-{}", std::process::id()));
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
