//! Worlds inside `.mcworld` and `.zip` files: their texts, their list and their unpacked copies.
//!
//! The text of such a world is the path of the file and then the world's folder in it. The path
//! of the file alone means its only world.

use std::fmt;
use std::path::{MAIN_SEPARATOR, MAIN_SEPARATOR_STR, Path, PathBuf};

use bedrock::snapshot::default_cache_root;

use crate::{Edition, Error, Folders, WorldEntry, other, sort_newest_first};

mod archive;
mod held;
mod unpack;
mod worlds;

#[cfg(test)]
mod tests;

use archive::Archive;
pub(crate) use held::{Held, delete_leftovers, leftovers_size};
pub(crate) use held::{delete_held, finish, wait_held};
use worlds::Found;

/// The folder of unpacked worlds in the program's own folder.
pub(crate) const UNPACKED: &str = "unpacked";

/// The worlds of one file, newest first. Their pictures last as long as this does.
pub struct FileWorlds {
    worlds: Vec<WorldEntry>,
    _held: Held,
}

impl FileWorlds {
    /// The worlds; each `path` is the text that opens it.
    pub fn worlds(&self) -> &[WorldEntry] {
        &self.worlds
    }
}

impl fmt::Debug for FileWorlds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.worlds.fmt(f)
    }
}

/// An unpacked world: its folder, which is deleted when this is dropped.
pub(crate) struct Unpacked {
    pub(crate) dir: PathBuf,
    pub(crate) edition: Edition,
    pub(crate) held: Held,
}

/// The ending of a file name, in lower case.
fn ending(path: &Path) -> String {
    let ending = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    ending.to_ascii_lowercase()
}

/// `name` without the ending `.mcworld`, whatever its case.
fn without_mcworld(name: &str) -> &str {
    match name.len().checked_sub(".mcworld".len()) {
        Some(at) if name.is_char_boundary(at) && name[at..].eq_ignore_ascii_case(".mcworld") => {
            &name[..at]
        }
        _ => name,
    }
}

/// Splits `spec` at the first part that is an archive file: that file, and the folder in it with
/// `/` between its parts. A folder named like an archive is passed over.
pub(crate) fn split(spec: &str) -> Option<(PathBuf, String)> {
    let cuts = spec.match_indices(['/', '\\']).map(|(at, _)| at);
    cuts.chain([spec.len()]).find_map(|at| {
        let file = Path::new(&spec[..at]);
        let known = matches!(ending(file).as_str(), "zip" | "mcworld" | "rar" | "7z");
        (known && file.is_file()).then(|| {
            let inner = spec[at..].replace('\\', "/");
            (file.to_path_buf(), inner.trim_matches('/').to_string())
        })
    })
}

/// The text of the world in the folder `rel` of `file`.
fn text_of(file: &str, rel: &str) -> String {
    let mut text = file.to_string();
    if !rel.is_empty() {
        if !text.ends_with(['/', '\\']) {
            text.push(MAIN_SEPARATOR);
        }
        text.push_str(&rel.replace('/', MAIN_SEPARATOR_STR));
    }
    text
}

/// The name of the world folder `rel` of `file`: its last part, or the file's name for a world
/// at the top.
fn name_of(file: &Path, rel: &str) -> String {
    match rel.rsplit('/').next().filter(|n| !n.is_empty()) {
        Some(last) => without_mcworld(last).to_string(),
        None => file
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or("world")
            .to_string(),
    }
}

/// The folder in `file` that `inner` stands for, as far as the outer archive tells: nothing is
/// unpacked, so what lies in an inner `.mcworld` is taken as written.
fn resolve(file: &Path, inner: &str) -> Option<String> {
    let outer = Archive::open(file).ok()?;
    let found = worlds::find(&outer);
    let mcworlds = worlds::mcworlds(&outer, file, &found);
    if inner.is_empty() {
        return match (&found[..], &mcworlds[..]) {
            ([world], []) => Some(world.folder().to_string()),
            ([], [at]) => Some(outer.entries[*at].name.clone()),
            _ => None,
        };
    }
    let exact = found.iter().any(|w| w.folder() == inner);
    let within = mcworlds
        .iter()
        .any(|at| is_in(inner, &outer.entries[*at].name));
    (exact || within).then(|| inner.to_string())
}

/// True when `inner` names `entry` or something in it.
fn is_in(inner: &str, entry: &str) -> bool {
    inner
        .strip_prefix(entry)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The `.mcworld` or `.zip` file that the text `spec` names, or names a world in; `None` for
/// any other text. The file is not looked into.
pub fn file_of(spec: &str) -> Option<PathBuf> {
    split(spec).map(|(file, _)| file)
}

/// The name of the world folder of an archive text, for file names.
pub(crate) fn folder_name(spec: &str) -> Option<String> {
    let (file, inner) = split(spec)?;
    let rel = resolve(&file, &inner).unwrap_or(inner);
    Some(name_of(&file, &rel))
}

/// What a world's map cache is kept by, and the name of its folder: the whole path of the file
/// and the world's folder in it.
pub(crate) fn cache_key(spec: &str) -> Option<(Vec<u8>, String)> {
    let (file, inner) = split(spec)?;
    let rel = resolve(&file, &inner)?;
    let full = file.canonicalize().ok()?;
    let mut key = full.as_os_str().as_encoded_bytes().to_vec();
    key.push(b'/');
    key.extend(rel.as_bytes());
    Some((key, name_of(&file, &rel)))
}

/// One world of a file: the archive it lies in and its folder in the whole file.
struct Place {
    /// 0 for the file itself, else the inner `.mcworld` of that number.
    archive: usize,
    rel: String,
    found: Found,
}

/// The archives of a file that were looked into, and the worlds in them.
struct Contents {
    archives: Vec<Archive>,
    worlds: Vec<Place>,
    /// Why the first inner `.mcworld` that was passed over could not be read.
    passed: Option<Error>,
}

/// Reads the index of `file` and of those inner `.mcworld` files that `inner` may mean, which
/// are unpacked to `folder` for that.
fn look(file: &Path, inner: &str, folder: &Path) -> Result<Contents, Error> {
    let outer = Archive::open(file)?;
    let found = worlds::find(&outer);
    let exact = !inner.is_empty() && found.iter().any(|w| w.folder() == inner);
    let mcworlds = if exact {
        Vec::new()
    } else {
        worlds::mcworlds(&outer, file, &found)
    };
    let mut worlds: Vec<Place> = found
        .into_iter()
        .map(|found| Place {
            archive: 0,
            rel: found.folder().to_string(),
            found,
        })
        .collect();
    let mut inners = Vec::new();
    let mut passed = None;
    for at in mcworlds {
        let name = outer.entries[at].name.clone();
        if !inner.is_empty() && !is_in(inner, &name) {
            continue;
        }
        let to = folder.join(format!("inner-{}.mcworld", inners.len() + 1));
        let opened = unpack::entry(&outer, at, &to)
            .and_then(|()| Archive::open_as(&to, outer.shown.clone()));
        let archive = match opened {
            Ok(archive) => archive,
            // The one that was asked for is told of; others do not hide the rest.
            Err(e) if !inner.is_empty() => return Err(e),
            Err(e) => {
                let _ = std::fs::remove_file(&to);
                passed.get_or_insert(e);
                continue;
            }
        };
        for found in worlds::find(&archive) {
            let rel = match found.folder() {
                "" => name.clone(),
                folder => format!("{name}/{folder}"),
            };
            worlds.push(Place {
                archive: inners.len() + 1,
                rel,
                found,
            });
        }
        inners.push(archive);
    }
    let mut archives = vec![outer];
    archives.extend(inners);
    Ok(Contents {
        archives,
        worlds,
        passed,
    })
}

/// The one world of `worlds` that `inner` means.
fn choose<'a>(worlds: &'a [Place], spec: &str, inner: &str) -> Result<&'a Place, Error> {
    if let Some(world) = worlds.iter().find(|w| w.rel == inner) {
        // A world at the top of the file is its only one.
        return Ok(world);
    }
    let file = &spec[..spec.len() - spec_tail(spec, inner)];
    let meant: Vec<&Place> = worlds
        .iter()
        .filter(|w| inner.is_empty() || is_in(&w.rel, inner))
        .collect();
    match meant[..] {
        [] if inner.is_empty() => Err(Error::Other(format!("{file} holds no Minecraft world"))),
        [] => Err(Error::NotAWorld(spec.to_string())),
        [world] => Ok(world),
        _ => {
            let mut text = format!("{spec} holds {} worlds; name one of them:", meant.len());
            for world in meant.iter().take(10) {
                text.push('\n');
                text.push_str(&text_of(file, &world.rel));
            }
            if meant.len() > 10 {
                text.push_str(&format!("\nand {} more", meant.len() - 10));
            }
            Err(Error::Other(text))
        }
    }
}

/// How many bytes at the end of `spec` name the folder `inner` and the separators around it.
fn spec_tail(spec: &str, inner: &str) -> usize {
    let trimmed = spec.trim_end_matches(['/', '\\']);
    if inner.is_empty() {
        return spec.len() - trimmed.len();
    }
    let file = trimmed[..trimmed.len() - inner.len()].trim_end_matches(['/', '\\']);
    spec.len() - file.len()
}

impl Folders {
    /// Where worlds are unpacked: the snapshot folder when one is given.
    fn unpack_root(&self) -> Result<PathBuf, Error> {
        self.snapshot_dir
            .clone()
            .or_else(|| default_cache_root().map(|p| p.join(UNPACKED)))
            .ok_or(Error::NoSnapshotFolder)
    }

    /// A new folder to unpack into.
    fn new_folder(&self) -> Result<Held, Error> {
        let root = self.unpack_root()?;
        Held::make(&root).map_err(|e| other(format!("could not make a folder to unpack into: {e}")))
    }

    /// The worlds in the `.mcworld` or `.zip` file `file`, the last changed first. Only their
    /// few small files are unpacked.
    pub fn worlds_in_file(&self, file: &Path) -> Result<FileWorlds, Error> {
        let held = self.new_folder()?;
        let contents = look(file, "", held.dir())?;
        let shown = file.to_string_lossy().into_owned();
        let mut passed = contents.passed;
        // `None` for a world of an inner file that could not be read.
        let mut changed = Vec::new();
        for (i, world) in contents.worlds.iter().enumerate() {
            let archive = &contents.archives[world.archive];
            let dir = held.dir().join(i.to_string());
            match unpack::small_files(archive, &world.found, &dir) {
                Ok(time) => changed.push(Some(time)),
                Err(e) if world.archive > 0 => {
                    passed.get_or_insert(e);
                    changed.push(None);
                }
                Err(e) => return Err(e),
            }
        }
        if changed.iter().all(Option::is_none) {
            let none = || Error::Other(format!("{shown} holds no Minecraft world"));
            return Err(passed.unwrap_or_else(none));
        }
        // The inner files can be big and are not needed any more.
        let inners = contents.archives.len() - 1;
        let places = contents.worlds;
        drop(contents.archives);
        for n in 1..=inners {
            let _ = std::fs::remove_file(held.dir().join(format!("inner-{n}.mcworld")));
        }
        let mut read: Vec<WorldEntry> = Vec::new();
        let bedrock = bedrock::discover::list_worlds(held.dir()).map_err(other)?;
        read.extend(bedrock.into_iter().map(WorldEntry::from));
        let java = java::discover::list_worlds(held.dir()).map_err(other)?;
        read.extend(java.into_iter().map(WorldEntry::from));
        // What a world passed over has left goes with the folder.
        read.retain(|entry| {
            let i = entry.folder.parse::<usize>().ok();
            !i.is_some_and(|i| changed.get(i) == Some(&None))
        });
        for entry in &mut read {
            let Some(i) = entry.folder.parse::<usize>().ok() else {
                continue;
            };
            let Some(world) = places.get(i) else {
                continue;
            };
            entry.folder = name_of(file, &world.rel);
            entry.path = PathBuf::from(text_of(&shown, &world.rel));
            entry.changed = changed[i].flatten();
        }
        sort_newest_first(&mut read);
        Ok(FileWorlds {
            worlds: read,
            _held: held,
        })
    }

    /// Unpacks the world `inner` of `file` that `spec` names.
    pub(crate) fn unpack_world(
        &self,
        spec: &str,
        file: &Path,
        inner: &str,
    ) -> Result<Unpacked, Error> {
        let held = self.new_folder()?;
        let mut contents = look(file, inner, held.dir())?;
        if contents.worlds.is_empty()
            && let Some(e) = contents.passed.take()
        {
            return Err(e);
        }
        let world = choose(&contents.worlds, spec, inner)?;
        let edition = world.found.edition;
        unpack::world(&contents.archives[world.archive], &world.found, held.dir())?;
        let inners = contents.archives.len() - 1;
        drop(contents);
        for n in 1..=inners {
            let _ = std::fs::remove_file(held.dir().join(format!("inner-{n}.mcworld")));
        }
        Ok(Unpacked {
            dir: held.dir().to_path_buf(),
            edition,
            held,
        })
    }
}
