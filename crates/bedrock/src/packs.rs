//! The game's resource packs: pack order, `.brarchive` archives, the file index and the merged
//! game JSON files (`blocks.json`, `terrain_texture.json`, `flipbook_textures.json`).

use crate::details::geometry::Geometry;
use crate::maps;
use crate::models::heads;
use crate::view_data::ViewCache;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use rayon::prelude::*;
use serde_json::Value;

mod images;
pub use images::{RgbaImage, decode_image};

/// Magic bytes at the start of a `.brarchive` file.
const ARCHIVE_MAGIC: [u8; 8] = [0x7d, 0x27, 0x25, 0xb1, 0xa0, 0x52, 0x70, 0x26];
/// Size of the archive header in bytes.
const ARCHIVE_HEADER: usize = 16;
/// Size of one archive table entry in bytes.
const ARCHIVE_ENTRY: usize = 256;
/// Longest file name an archive entry can hold.
const ARCHIVE_MAX_NAME: usize = 247;

/// An error from reading the resource packs.
#[derive(Debug)]
pub struct PackError(String);

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PackError {}

impl PackError {
    /// An error with this message.
    pub fn new(message: String) -> PackError {
        PackError(message)
    }
}

/// Why a `.brarchive` could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchiveError {
    /// The file is shorter than its header or entry table.
    Truncated,
    /// The first eight bytes are not the archive magic.
    BadMagic,
    /// The version is not 1.
    BadVersion(u32),
    /// Entry `index` has a name length outside 1..=247.
    BadNameLength { index: usize, length: usize },
    /// Entry `index` has a name that is not UTF-8.
    BadName { index: usize },
    /// Entry `index` has data outside the file.
    OutOfBounds { index: usize },
}

impl fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArchiveError::Truncated => write!(f, "archive is truncated"),
            ArchiveError::BadMagic => write!(f, "archive has a bad magic"),
            ArchiveError::BadVersion(v) => write!(f, "archive version {v} is not 1"),
            ArchiveError::BadNameLength { index, length } => {
                write!(f, "entry {index} has a name length of {length}")
            }
            ArchiveError::BadName { index } => write!(f, "entry {index} has a bad name"),
            ArchiveError::OutOfBounds { index } => {
                write!(f, "entry {index} lies outside the file")
            }
        }
    }
}

impl std::error::Error for ArchiveError {}

/// One file inside an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveEntry {
    /// The file name, without a folder.
    pub name: String,
    /// Where the data starts, counted from the start of the archive file.
    pub offset: u64,
    /// Size of the data in bytes.
    pub size: u64,
}

/// The number of entries in an archive, from its first 16 bytes.
pub fn archive_entry_count(header: &[u8]) -> Result<usize, ArchiveError> {
    if header.len() < ARCHIVE_HEADER {
        return Err(ArchiveError::Truncated);
    }
    if header[..8] != ARCHIVE_MAGIC {
        return Err(ArchiveError::BadMagic);
    }
    let version = u32::from_le_bytes(header[12..16].try_into().unwrap());
    if version != 1 {
        return Err(ArchiveError::BadVersion(version));
    }
    Ok(u32::from_le_bytes(header[8..12].try_into().unwrap()) as usize)
}

/// Parses an archive's header and entry table.
///
/// `head` holds at least the header and the entry table (it may hold more); `file_len` is the
/// size of the whole archive file, used to check that every entry lies inside it.
pub fn parse_archive_table(head: &[u8], file_len: u64) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    let count = archive_entry_count(head)?;
    let data_start = ARCHIVE_HEADER as u64 + ARCHIVE_ENTRY as u64 * count as u64;
    if (head.len() as u64) < data_start || file_len < data_start {
        return Err(ArchiveError::Truncated);
    }
    let data_len = file_len - data_start;
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        let at = ARCHIVE_HEADER + index * ARCHIVE_ENTRY;
        let raw = &head[at..at + ARCHIVE_ENTRY];
        let length = raw[0] as usize;
        if length == 0 || length > ARCHIVE_MAX_NAME {
            return Err(ArchiveError::BadNameLength { index, length });
        }
        let name = std::str::from_utf8(&raw[1..1 + length])
            .map_err(|_| ArchiveError::BadName { index })?
            .to_string();
        let offset = u32::from_le_bytes(raw[248..252].try_into().unwrap()) as u64;
        let size = u32::from_le_bytes(raw[252..256].try_into().unwrap()) as u64;
        if offset + size > data_len {
            return Err(ArchiveError::OutOfBounds { index });
        }
        entries.push(ArchiveEntry {
            name,
            offset: data_start + offset,
            size,
        });
    }
    Ok(entries)
}

/// Parses a whole archive held in memory.
pub fn parse_archive(bytes: &[u8]) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    parse_archive_table(bytes, bytes.len() as u64)
}

/// Reads and parses the entry table of an archive file without reading its data.
fn read_archive_file(path: &Path) -> Result<Vec<ArchiveEntry>, String> {
    let io = |e: std::io::Error| e.to_string();
    let mut file = File::open(path).map_err(io)?;
    let file_len = file.metadata().map_err(io)?.len();
    let mut head = vec![0u8; ARCHIVE_HEADER.min(file_len as usize)];
    file.read_exact(&mut head).map_err(io)?;
    let count = archive_entry_count(&head).map_err(|e| e.to_string())?;
    let table_len = ARCHIVE_HEADER as u64 + ARCHIVE_ENTRY as u64 * count as u64;
    if table_len > file_len {
        return Err(ArchiveError::Truncated.to_string());
    }
    head.resize(table_len as usize, 0);
    file.read_exact(&mut head[ARCHIVE_HEADER..]).map_err(io)?;
    parse_archive_table(&head, file_len).map_err(|e| e.to_string())
}

/// Reads every file of a `.brarchive` into memory, as (name, bytes) pairs in table order.
pub fn read_archive_files(path: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let entries = parse_archive(&bytes).map_err(|e| e.to_string())?;
    Ok(entries
        .into_iter()
        .map(|e| {
            let start = e.offset as usize;
            (e.name, bytes[start..start + e.size as usize].to_vec())
        })
        .collect())
}

/// Turns the text of a game JSON file into strict JSON text.
///
/// Removes a byte order mark, `//` and `/* */` comments and trailing commas outside strings.
pub fn strip_game_json(text: &str) -> Result<String, String> {
    let bytes = text.strip_prefix('\u{feff}').unwrap_or(text).as_bytes();
    // Pass 1: comments. Only ASCII bytes are removed, so the result stays UTF-8.
    let mut plain = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'"' => {
                plain.push(b);
                i += 1;
                while i < bytes.len() {
                    plain.push(bytes[i]);
                    match bytes[i] {
                        b'\\' if i + 1 < bytes.len() => {
                            plain.push(bytes[i + 1]);
                            i += 2;
                        }
                        b'"' => {
                            i += 1;
                            break;
                        }
                        _ => i += 1,
                    }
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                let end = bytes[i + 2..]
                    .windows(2)
                    .position(|w| w == b"*/")
                    .ok_or("unterminated block comment")?;
                i += 2 + end + 2;
                // A comment separates tokens like a space does.
                plain.push(b' ');
            }
            _ => {
                plain.push(b);
                i += 1;
            }
        }
    }
    // Pass 2: trailing commas.
    let mut out = Vec::with_capacity(plain.len());
    let mut i = 0;
    while i < plain.len() {
        let b = plain[i];
        if b == b'"' {
            out.push(b);
            i += 1;
            while i < plain.len() {
                out.push(plain[i]);
                match plain[i] {
                    b'\\' if i + 1 < plain.len() => {
                        out.push(plain[i + 1]);
                        i += 2;
                    }
                    b'"' => {
                        i += 1;
                        break;
                    }
                    _ => i += 1,
                }
            }
        } else if b == b',' {
            let next = plain[i + 1..].iter().find(|c| !c.is_ascii_whitespace());
            if !matches!(next, Some(b']' | b'}')) {
                out.push(b);
            }
            i += 1;
        } else {
            out.push(b);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|e| e.to_string())
}

/// Parses a game JSON file: JSON with comments, trailing commas and maybe a byte order mark.
pub fn parse_game_json(text: &str) -> Result<Value, String> {
    let strict = strip_game_json(text)?;
    serde_json::from_str(&strict).map_err(|e| e.to_string())
}

/// One pack of the stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackInfo {
    /// The folder name, for example `vanilla_1.16.100`.
    pub name: String,
    /// The version numbers; empty for `vanilla`.
    pub version: Vec<u32>,
}

/// The version of a folder named `vanilla_<numbers>`; `None` for any other name.
pub fn pack_version(name: &str) -> Option<Vec<u32>> {
    version_numbers(name.strip_prefix("vanilla_")?)
}

fn version_numbers(name: &str) -> Option<Vec<u32>> {
    name.split('.')
        .map(|part| {
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                None
            } else {
                part.parse().ok()
            }
        })
        .collect()
}

/// Where the bytes of an indexed file are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    /// A file on disk.
    Loose(PathBuf),
    /// A range of an archive file (`PackStack` keeps the archive paths).
    Archive {
        /// Index into the archive file list.
        archive: usize,
        /// Where the data starts in the archive file.
        offset: u64,
        /// Size of the data in bytes.
        size: u64,
    },
}

/// An indexed pack file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// Index into [`PackStack::packs`] of the pack the file comes from.
    pub pack: usize,
    /// The last extension, without the dot (`png`, `json`); empty if there is none.
    pub ext: String,
    /// Where the bytes are.
    pub location: Location,
}

/// Splits a file name into the part before its last extension and the extension.
fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot + 1..]),
        _ => (name, ""),
    }
}

/// The result of decoding every block image of a stack.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ImageReport {
    /// Images that decoded.
    pub decoded: usize,
    /// Keys that did not decode, with the message, in key order.
    pub errors: Vec<(String, String)>,
    /// Decoded images of 16 x 16.
    pub small: usize,
    /// Decoded squares larger than 16 x 16.
    pub larger_squares: usize,
    /// Decoded images taller than wide (animation strips).
    pub strips: usize,
    /// Decoded images of any other shape (wider than tall, or empty).
    pub other: usize,
}

/// The game's resource packs, merged.
#[derive(Debug)]
pub struct PackStack {
    /// The packs, earliest first; later packs win.
    pub packs: Vec<PackInfo>,
    /// Every file of every pack by key (path in the pack, `/` separators, without its last
    /// extension).
    pub files: HashMap<String, FileEntry>,
    /// Merged `blocks.json` entries (without `format_version`), merged field by field.
    pub blocks: BTreeMap<String, Value>,
    /// Merged `texture_data` entries of `terrain_texture.json`.
    pub terrain: BTreeMap<String, Value>,
    /// Merged `flipbook_textures.json` entries by `atlas_tile`.
    pub flipbooks: BTreeMap<String, Value>,
    /// Archives read without error.
    pub archives_read: usize,
    /// One message per archive that could not be read (such archives are skipped).
    pub archive_errors: Vec<String>,
    archive_paths: Vec<PathBuf>,
    /// The packs folder, for the files that are not indexed.
    dir: PathBuf,
    /// Read on first use.
    dragon_head: OnceLock<Option<Geometry>>,
    /// What the models of blocks with data of their own share.
    pub(crate) view: ViewCache,
}

/// A newer download can be incomplete. Keep looking for an installed game with
/// both kinds of packs. For the same version prefer the first launcher root.
fn launcher_packs(roots: &[PathBuf]) -> Option<PathBuf> {
    let mut newest = None;
    for root in roots {
        let Ok(versions) = std::fs::read_dir(root.join("versions")) else {
            continue;
        };
        for entry in versions.flatten() {
            let Some(version) = entry.file_name().to_str().and_then(version_numbers) else {
                continue;
            };
            let assets = entry.path().join("assets/assets");
            let packs = assets.join("resource_packs");
            if packs.join("vanilla/blocks.json").is_file()
                && packs
                    .join("vanilla/textures/terrain_texture.json")
                    .is_file()
                && assets.join("behavior_packs/vanilla").is_dir()
                && newest.as_ref().is_none_or(|(best, _)| version > *best)
            {
                newest = Some((version, packs));
            }
        }
    }
    newest.map(|(_, path)| path)
}

/// The game's resource packs folder on this machine, if there is one.
pub fn default_packs_dir() -> Option<PathBuf> {
    if cfg!(target_os = "linux") {
        return launcher_packs(&crate::discover::mcpelauncher_roots());
    }
    if !cfg!(windows) {
        return None;
    }
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
    let dir = PathBuf::from(format!(
        "{drive}\\XboxGames\\Minecraft for Windows\\Content\\data\\resource_packs"
    ));
    dir.is_dir().then_some(dir)
}

/// The bytes of one file of one named pack, from an archive or loose, whatever the stack's
/// winner is.
///
/// `path` has its extension (`textures/blocks/stone.png`). A loose file wins over an archive.
pub fn read_pack_file(packs_dir: &Path, pack: &str, path: &str) -> Result<Vec<u8>, PackError> {
    let fail = |e: String| PackError(format!("{pack}/{path}: {e}"));
    let plain = |part: &str| !part.is_empty() && part != "." && part != "..";
    if !plain(pack) || pack.contains(['/', '\\']) || !path.split('/').all(plain) {
        return Err(fail("bad pack or path".to_string()));
    }
    let root = packs_dir.join(pack);
    let loose = root.join(path);
    if loose.is_file() {
        return std::fs::read(&loose).map_err(|e| fail(e.to_string()));
    }
    // An archive holds the files of one folder: `a/b/c.png` is `c.png` in `a/b.brarchive`.
    let (folder, name) = path
        .rsplit_once('/')
        .ok_or_else(|| fail("no such file".to_string()))?;
    let archive = root.join("__brarchive").join(format!("{folder}.brarchive"));
    if !archive.is_file() {
        return Err(fail("no such file".to_string()));
    }
    let entries = read_archive_file(&archive).map_err(fail)?;
    let entry = entries
        .iter()
        .find(|e| e.name == name)
        .ok_or_else(|| fail("no such file".to_string()))?;
    let io = |e: std::io::Error| fail(e.to_string());
    let mut file = File::open(&archive).map_err(io)?;
    file.seek(SeekFrom::Start(entry.offset)).map_err(io)?;
    let mut bytes = vec![0u8; entry.size as usize];
    file.read_exact(&mut bytes).map_err(io)?;
    Ok(bytes)
}

/// The bytes of the file at `path` from the latest of the stack's packs that has it, for files
/// the stack does not index (models, animations, attachables).
pub fn read_latest(packs_dir: &Path, stack: &PackStack, path: &str) -> Option<Vec<u8>> {
    let mut packs = stack.packs.iter().rev();
    packs.find_map(|p| read_pack_file(packs_dir, &p.name, path).ok())
}

/// Merges one `blocks.json` into `blocks`: an entry updates only the fields it has.
pub fn merge_blocks(blocks: &mut BTreeMap<String, Value>, new: Value) -> Result<(), String> {
    let Value::Object(map) = new else {
        return Err("blocks.json is not an object".to_string());
    };
    for (key, value) in map {
        if key == "format_version" {
            continue;
        }
        match (blocks.get_mut(&key), value) {
            (Some(Value::Object(old)), Value::Object(fields)) => {
                for (field, v) in fields {
                    old.insert(field, v);
                }
            }
            (_, value) => {
                blocks.insert(key, value);
            }
        }
    }
    Ok(())
}

/// Merges one `terrain_texture.json` into `terrain`: a key replaces the earlier one whole.
pub fn merge_terrain(terrain: &mut BTreeMap<String, Value>, new: Value) -> Result<(), String> {
    let Some(Value::Object(data)) = new.get("texture_data") else {
        return Err("terrain_texture.json has no texture_data object".to_string());
    };
    for (key, value) in data {
        terrain.insert(key.clone(), value.clone());
    }
    Ok(())
}

/// Merges one `flipbook_textures.json` into `flipbooks`, keyed by `atlas_tile`.
pub fn merge_flipbooks(flipbooks: &mut BTreeMap<String, Value>, new: Value) -> Result<(), String> {
    let Value::Array(items) = new else {
        return Err("flipbook_textures.json is not an array".to_string());
    };
    for item in items {
        let Some(tile) = item.get("atlas_tile").and_then(Value::as_str) else {
            return Err("a flipbook entry has no atlas_tile string".to_string());
        };
        flipbooks.insert(tile.to_string(), item.clone());
    }
    Ok(())
}

/// Lists the files below `dir` (recursively, in name order) with their `/`-separated path
/// relative to `dir`, each prefixed with `prefix`.
fn walk_files(dir: &Path, prefix: &str, out: &mut Vec<(PathBuf, String)>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut items: Vec<(String, PathBuf)> = read
        .filter_map(Result::ok)
        .filter_map(|e| Some((e.file_name().into_string().ok()?, e.path())))
        .collect();
    items.sort();
    for (name, path) in items {
        let rel = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if path.is_dir() {
            walk_files(&path, &rel, out);
        } else {
            out.push((path, rel));
        }
    }
}

impl PackStack {
    /// Reads the packs in `dir`: `vanilla`, then every `vanilla_<version>` by version.
    pub fn open(dir: &Path) -> Result<PackStack, PackError> {
        let read = std::fs::read_dir(dir)
            .map_err(|e| PackError(format!("cannot read the packs folder: {e}")))?;
        let mut packs = Vec::new();
        let mut has_base = false;
        for entry in read.filter_map(Result::ok) {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !entry.path().is_dir() {
                continue;
            }
            if name == "vanilla" {
                has_base = true;
            } else if let Some(version) = pack_version(&name) {
                packs.push(PackInfo { name, version });
            }
        }
        if !has_base {
            return Err(PackError(
                "the packs folder has no `vanilla` pack".to_string(),
            ));
        }
        packs.sort_by(|a, b| a.version.cmp(&b.version));
        packs.insert(
            0,
            PackInfo {
                name: "vanilla".to_string(),
                version: Vec::new(),
            },
        );

        let mut stack = PackStack {
            packs,
            files: HashMap::new(),
            blocks: BTreeMap::new(),
            terrain: BTreeMap::new(),
            flipbooks: BTreeMap::new(),
            archives_read: 0,
            archive_errors: Vec::new(),
            archive_paths: Vec::new(),
            dir: dir.to_path_buf(),
            dragon_head: OnceLock::new(),
            view: ViewCache::default(),
        };
        for index in 0..stack.packs.len() {
            let root = dir.join(&stack.packs[index].name);
            stack.add_pack(index, &root)?;
        }
        Ok(stack)
    }

    /// Indexes the files of one pack and merges its JSON files.
    fn add_pack(&mut self, pack: usize, root: &Path) -> Result<(), PackError> {
        // Archives first, so that a loose file of the same pack wins.
        let mut archives = Vec::new();
        walk_files(
            &root.join("__brarchive").join("textures"),
            "textures",
            &mut archives,
        );
        for (path, rel) in archives {
            let Some(folder) = rel.strip_suffix(".brarchive") else {
                continue;
            };
            match read_archive_file(&path) {
                Ok(entries) => {
                    self.archives_read += 1;
                    let archive = self.archive_paths.len();
                    self.archive_paths.push(path);
                    for e in entries {
                        let (stem, ext) = split_extension(&e.name);
                        self.files.insert(
                            format!("{folder}/{stem}"),
                            FileEntry {
                                pack,
                                ext: ext.to_string(),
                                location: Location::Archive {
                                    archive,
                                    offset: e.offset,
                                    size: e.size,
                                },
                            },
                        );
                    }
                }
                Err(message) => self
                    .archive_errors
                    .push(format!("{}: {message}", path.display())),
            }
        }

        let mut loose = Vec::new();
        walk_files(&root.join("textures"), "textures", &mut loose);
        for (path, rel) in loose {
            let (stem, ext) = split_extension(&rel);
            let (stem, ext) = (stem.to_string(), ext.to_string());
            self.files.insert(
                stem,
                FileEntry {
                    pack,
                    ext,
                    location: Location::Loose(path),
                },
            );
        }

        let name = self.packs[pack].name.clone();
        let json = |rel: &str| -> Result<Option<Value>, PackError> {
            let path = root.join(rel);
            if !path.is_file() {
                return Ok(None);
            }
            let text = std::fs::read_to_string(&path)
                .map_err(|e| PackError(format!("{name}/{rel}: {e}")))?;
            parse_game_json(&text)
                .map(Some)
                .map_err(|e| PackError(format!("{name}/{rel}: {e}")))
        };
        let wrap = |e: String| PackError(format!("{name}: {e}"));
        if let Some(v) = json("blocks.json")? {
            merge_blocks(&mut self.blocks, v).map_err(wrap)?;
        }
        if let Some(v) = json("textures/terrain_texture.json")? {
            merge_terrain(&mut self.terrain, v).map_err(wrap)?;
        }
        if let Some(v) = json("textures/flipbook_textures.json")? {
            merge_flipbooks(&mut self.flipbooks, v).map_err(wrap)?;
        }
        Ok(())
    }

    /// The folder the packs were opened from.
    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    /// The geometry of the dragon's head; `None` when the game's file does not have it.
    pub(crate) fn dragon_head(&self) -> Option<&Geometry> {
        let read = |path: &str| read_latest(&self.dir, self, path);
        self.dragon_head
            .get_or_init(|| heads::dragon_shape(&read))
            .as_ref()
    }

    /// The bytes of the file with this key (for example `textures/blocks/stone`).
    pub fn read(&self, key: &str) -> Result<Vec<u8>, PackError> {
        let entry = self
            .files
            .get(key)
            .ok_or_else(|| PackError(format!("no pack file with key {key}")))?;
        let fail = |e: std::io::Error| PackError(format!("{key}: {e}"));
        match &entry.location {
            Location::Loose(path) => std::fs::read(path).map_err(fail),
            Location::Archive {
                archive,
                offset,
                size,
            } => {
                let mut file = File::open(&self.archive_paths[*archive]).map_err(fail)?;
                file.seek(SeekFrom::Start(*offset)).map_err(fail)?;
                let mut bytes = vec![0u8; *size as usize];
                file.read_exact(&mut bytes).map_err(fail)?;
                Ok(bytes)
            }
        }
    }

    /// Keys of the block images (`textures/blocks/...` whose winning file is `png` or `tga`),
    /// sorted.
    pub fn block_image_keys(&self) -> Vec<&str> {
        let mut keys: Vec<&str> = self
            .files
            .iter()
            .filter(|(key, e)| {
                key.starts_with("textures/blocks/") && matches!(e.ext.as_str(), "png" | "tga")
            })
            .map(|(key, _)| key.as_str())
            .collect();
        keys.sort_unstable();
        keys
    }

    /// Decodes every block image (in parallel) and counts the results by size.
    pub fn decode_block_images(&self) -> ImageReport {
        let keys = self.block_image_keys();
        let results: Vec<Result<RgbaImage, PackError>> =
            keys.par_iter().map(|key| self.image(key)).collect();
        let mut report = ImageReport::default();
        for (key, result) in keys.iter().zip(results) {
            match result {
                Err(e) => report.errors.push((key.to_string(), e.to_string())),
                Ok(image) => {
                    report.decoded += 1;
                    match (image.width, image.height) {
                        (16, 16) => report.small += 1,
                        (w, h) if w == h && w > 16 => report.larger_squares += 1,
                        (w, h) if h > w && w > 0 => report.strips += 1,
                        _ => report.other += 1,
                    }
                }
            }
        }
        report
    }

    /// The image with this key (for example `textures/blocks/stone`), decoded to RGBA8.
    pub fn image(&self, key: &str) -> Result<RgbaImage, PackError> {
        if key.starts_with(maps::PREFIX) {
            return maps::named_picture(key, self)
                .ok_or_else(|| PackError(format!("no map picture {key}")));
        }
        let ext = &self
            .files
            .get(key)
            .ok_or_else(|| PackError(format!("no pack file with key {key}")))?
            .ext;
        let bytes = self.read(key)?;
        decode_image(&bytes, ext).map_err(|e| PackError(format!("{key}: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds archive bytes from `(name, data)` pairs.
    fn make_archive(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = ARCHIVE_MAGIC.to_vec();
        out.extend((files.len() as u32).to_le_bytes());
        out.extend(1u32.to_le_bytes());
        let mut data = Vec::new();
        for (name, bytes) in files {
            let mut entry = vec![0u8; ARCHIVE_ENTRY];
            entry[0] = name.len() as u8;
            entry[1..1 + name.len()].copy_from_slice(name.as_bytes());
            entry[248..252].copy_from_slice(&(data.len() as u32).to_le_bytes());
            entry[252..256].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
            out.extend(entry);
            data.extend_from_slice(bytes);
        }
        out.extend(data);
        out
    }

    #[test]
    fn valid_archive() {
        let bytes = make_archive(&[("a.png", b"abc"), ("b.tga", b"de")]);
        let entries = parse_archive(&bytes).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "a.png");
        assert_eq!(entries[1].name, "b.tga");
        let slice =
            |e: &ArchiveEntry| bytes[e.offset as usize..(e.offset + e.size) as usize].to_vec();
        assert_eq!(slice(&entries[0]), b"abc");
        assert_eq!(slice(&entries[1]), b"de");
    }

    #[test]
    fn empty_archive() {
        assert_eq!(parse_archive(&make_archive(&[])).unwrap(), vec![]);
    }

    #[test]
    fn bad_magic_and_version() {
        let mut bytes = make_archive(&[("a.png", b"abc")]);
        bytes[0] ^= 1;
        assert_eq!(parse_archive(&bytes), Err(ArchiveError::BadMagic));
        let mut bytes = make_archive(&[("a.png", b"abc")]);
        bytes[12] = 2;
        assert_eq!(parse_archive(&bytes), Err(ArchiveError::BadVersion(2)));
        assert_eq!(parse_archive(&[1, 2, 3]), Err(ArchiveError::Truncated));
    }

    #[test]
    fn name_length_limits() {
        let mut bytes = make_archive(&[("a.png", b"abc")]);
        bytes[16] = 0;
        assert_eq!(
            parse_archive(&bytes),
            Err(ArchiveError::BadNameLength {
                index: 0,
                length: 0
            })
        );
        bytes[16] = 248;
        assert_eq!(
            parse_archive(&bytes),
            Err(ArchiveError::BadNameLength {
                index: 0,
                length: 248
            })
        );
        bytes[16] = 247;
        assert!(parse_archive(&bytes).is_ok());
    }

    #[test]
    fn entry_past_the_end() {
        let mut bytes = make_archive(&[("a.png", b"abc")]);
        bytes.pop();
        assert_eq!(
            parse_archive(&bytes),
            Err(ArchiveError::OutOfBounds { index: 0 })
        );
        // The table itself is cut short.
        let bytes = make_archive(&[("a.png", b"abc")]);
        assert_eq!(parse_archive(&bytes[..100]), Err(ArchiveError::Truncated));
    }

    #[test]
    fn json_comments() {
        let v = parse_game_json("{ \"a\": 1, // note\n \"b\": \"http://x\" /* c */ }").unwrap();
        assert_eq!(v["a"], 1);
        assert_eq!(v["b"], "http://x");
    }

    #[test]
    fn json_block_comment_in_string_and_across_lines() {
        let v = parse_game_json("/* head\n more */ {\"a\": \"/* no */ // no\"}").unwrap();
        assert_eq!(v["a"], "/* no */ // no");
        assert!(parse_game_json("{ /* open").is_err());
    }

    #[test]
    fn json_trailing_commas() {
        let v = parse_game_json("{\"a\": [1, 2, ], \"b\": {\"c\": 3,\n},\n}").unwrap();
        assert_eq!(v["a"], serde_json::json!([1, 2]));
        assert_eq!(v["b"]["c"], 3);
        // A comma inside a string is kept.
        let v = parse_game_json("{\"a\": \",}\",}").unwrap();
        assert_eq!(v["a"], ",}");
        // A comma before a comment then a closing bracket is trailing too.
        let v = parse_game_json("[1, // x\n]").unwrap();
        assert_eq!(v, serde_json::json!([1]));
    }

    #[test]
    fn json_byte_order_mark_and_escapes() {
        let v = parse_game_json("\u{feff}{\"a\": \"q\\\"//\"}").unwrap();
        assert_eq!(v["a"], "q\"//");
    }

    #[test]
    fn version_names() {
        assert_eq!(pack_version("vanilla_1.14"), Some(vec![1, 14]));
        assert_eq!(pack_version("vanilla_1.16.100"), Some(vec![1, 16, 100]));
        assert_eq!(pack_version("vanilla"), None);
        assert_eq!(pack_version("vanilla_base"), None);
        assert_eq!(pack_version("vanilla_music"), None);
        assert_eq!(pack_version("vanilla_1."), None);
        assert_eq!(pack_version("chemistry_1.20.50"), None);
        let mut names = ["1.26.0", "1.21.130", "1.16.100", "1.14", "1.16"]
            .map(|v| pack_version(&format!("vanilla_{v}")).unwrap());
        names.sort();
        let order: Vec<String> = names
            .iter()
            .map(|v| v.iter().map(u32::to_string).collect::<Vec<_>>().join("."))
            .collect();
        assert_eq!(order, ["1.14", "1.16", "1.16.100", "1.21.130", "1.26.0"]);
    }

    #[test]
    fn per_field_merge() {
        let mut blocks = BTreeMap::new();
        let first = serde_json::json!({
            "format_version": [1, 1, 0],
            "orange_terracotta": {"textures": "orange_terracotta", "sound": "stone"},
            "dirt": {"sound": "gravel"}
        });
        let second = serde_json::json!({
            "format_version": [1, 1, 0],
            "orange_terracotta": {"sound": "terracotta"}
        });
        merge_blocks(&mut blocks, first).unwrap();
        merge_blocks(&mut blocks, second).unwrap();
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks["orange_terracotta"]["textures"], "orange_terracotta");
        assert_eq!(blocks["orange_terracotta"]["sound"], "terracotta");
        assert_eq!(blocks["dirt"]["sound"], "gravel");
    }

    #[test]
    fn terrain_and_flipbook_merge_replace_whole() {
        let mut terrain = BTreeMap::new();
        merge_terrain(
            &mut terrain,
            serde_json::json!({"texture_data": {"a": {"textures": "x", "extra": 1}}}),
        )
        .unwrap();
        merge_terrain(
            &mut terrain,
            serde_json::json!({"texture_data": {"a": {"textures": "y"}}}),
        )
        .unwrap();
        assert_eq!(terrain["a"], serde_json::json!({"textures": "y"}));

        let mut flipbooks = BTreeMap::new();
        merge_flipbooks(
            &mut flipbooks,
            serde_json::json!([{"atlas_tile": "lava", "ticks_per_frame": 2}]),
        )
        .unwrap();
        merge_flipbooks(
            &mut flipbooks,
            serde_json::json!([{"atlas_tile": "lava", "ticks_per_frame": 5}]),
        )
        .unwrap();
        assert_eq!(flipbooks.len(), 1);
        assert_eq!(flipbooks["lava"]["ticks_per_frame"], 5);
    }

    #[test]
    fn extension_split() {
        assert_eq!(split_extension("stone.png"), ("stone", "png"));
        assert_eq!(
            split_extension("textures/blocks/a.texture_set.json"),
            ("textures/blocks/a.texture_set", "json")
        );
        assert_eq!(split_extension("noext"), ("noext", ""));
    }

    /// A temporary folder, removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(tag: &str) -> Temp {
            let dir =
                std::env::temp_dir().join(format!("lumlith-packs-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn write(path: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn launcher_uses_latest_installed_game() {
        let tmp = Temp::new("launcher");
        let roots = [tmp.0.join("native"), tmp.0.join("flatpak")];
        let install = |root: &Path, name: &str| {
            let assets = root.join("versions").join(name).join("assets/assets");
            let packs = assets.join("resource_packs");
            write(&packs.join("vanilla/blocks.json"), b"{}");
            write(&packs.join("vanilla/textures/terrain_texture.json"), b"{}");
            std::fs::create_dir_all(assets.join("behavior_packs/vanilla")).unwrap();
            packs
        };
        install(&roots[1], "99.0.partial");
        let partial = roots[0].join("versions/1.27.0/assets/assets/resource_packs");
        write(&partial.join("vanilla/blocks.json"), b"{}");
        write(
            &partial.join("vanilla/textures/terrain_texture.json"),
            b"{}",
        );
        assert_eq!(launcher_packs(&roots), None);
        let flatpak = install(&roots[1], "1.26.10.0");
        install(&roots[0], "1.26.9.9");
        assert_eq!(launcher_packs(&roots), Some(flatpak));
        let native = install(&roots[0], "1.26.10.0");
        assert_eq!(launcher_packs(&roots), Some(native));
    }

    #[test]
    fn open_a_fake_stack() {
        let tmp = Temp::new("stack");
        let dir = &tmp.0;
        // Missing `vanilla` is an error.
        std::fs::create_dir_all(dir.join("vanilla_1.2")).unwrap();
        assert!(PackStack::open(dir).is_err());

        write(
            &dir.join("vanilla/blocks.json"),
            b"\xef\xbb\xbf{\"format_version\": [1,1,0], // c\n \"rock\": {\"textures\": \"rock\", \"sound\": \"stone\"},}",
        );
        write(
            &dir.join("vanilla/textures/terrain_texture.json"),
            b"{\"texture_data\": {\"rock\": {\"textures\": \"textures/blocks/rock\"}}}",
        );
        write(&dir.join("vanilla/textures/blocks/rock.png"), b"png0");
        write(
            &dir.join("vanilla/__brarchive/textures/blocks.brarchive"),
            &make_archive(&[("sand.png", b"sand0"), ("rock.png", b"old")]),
        );
        write(
            &dir.join("vanilla_1.10/blocks.json"),
            b"{\"rock\": {\"sound\": \"gravel\"}}",
        );
        write(&dir.join("vanilla_1.10/textures/blocks/rock.tga"), b"tga1");
        write(
            &dir.join("vanilla_1.10/__brarchive/textures/blocks/deep.brarchive"),
            &make_archive(&[("x.png", b"deepx")]),
        );
        // A broken archive is counted and skipped.
        write(
            &dir.join("vanilla_1.9/__brarchive/textures/bad.brarchive"),
            b"nope",
        );
        // Not packs.
        std::fs::create_dir_all(dir.join("vanilla_base")).unwrap();
        std::fs::create_dir_all(dir.join("chemistry_1.9")).unwrap();

        let stack = PackStack::open(dir).unwrap();
        let names: Vec<&str> = stack.packs.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            ["vanilla", "vanilla_1.2", "vanilla_1.9", "vanilla_1.10"]
        );
        assert_eq!(stack.archives_read, 2);
        assert_eq!(stack.archive_errors.len(), 1);
        assert_eq!(stack.blocks.len(), 1);
        assert_eq!(stack.blocks["rock"]["textures"], "rock");
        assert_eq!(stack.blocks["rock"]["sound"], "gravel");
        assert_eq!(stack.terrain.len(), 1);
        // The later `.tga` replaced the earlier `.png` (loose and archived).
        let rock = &stack.files["textures/blocks/rock"];
        assert_eq!((rock.ext.as_str(), rock.pack), ("tga", 3));
        assert_eq!(stack.read("textures/blocks/rock").unwrap(), b"tga1");
        assert_eq!(stack.read("textures/blocks/sand").unwrap(), b"sand0");
        assert_eq!(stack.read("textures/blocks/deep/x").unwrap(), b"deepx");
        assert!(stack.read("textures/blocks/none").is_err());

        // One named pack, whatever the winner is.
        let read = |pack, path| read_pack_file(dir, pack, path);
        assert_eq!(
            read("vanilla", "textures/blocks/rock.png").unwrap(),
            b"png0"
        );
        assert_eq!(
            read("vanilla", "textures/blocks/sand.png").unwrap(),
            b"sand0"
        );
        assert_eq!(read("vanilla", "textures/blocks/rock.tga").ok(), None);
        assert_eq!(
            read("vanilla_1.10", "textures/blocks/deep/x.png").unwrap(),
            b"deepx"
        );
        assert!(read("vanilla", "textures/blocks/../blocks/rock.png").is_err());
        assert!(read("..", "textures/blocks/rock.png").is_err());
        assert!(read("vanilla", "textures/blocks/none.png").is_err());
        // An undecodable file is an error naming the key.
        let err = stack.image("textures/blocks/rock").unwrap_err().to_string();
        assert!(err.starts_with("textures/blocks/rock:"), "{err}");
    }
}
