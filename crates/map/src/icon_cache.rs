//! The icon cache: the icons made for models, kept in one file so that a second run reads them
//! instead of tracing them again.
//!
//! File: the magic and the format version, then chunks. A chunk is the length and the FNV-1a
//! checksum of its packed bytes, then those bytes: some icons, compressed. A save only adds
//! chunks at the end. Reading stops at a chunk that is cut off or damaged; what came before is
//! kept, and the next save cuts the file back to it. A file of another format is started anew.
//! Programs that share the file take turns with a lock on it.
//!
//! The key of an icon is a 64-bit FNV-1a hash of everything the icon is made from, see
//! [`icon_key`].

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use blocks::surface::TintColours;
use blocks::{Medium, Model, ModelFace, ModelId, Registry, Shape, Tint};
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use rayon::prelude::*;
use trace::{Icon, IconLevel, IconTerm, SplitIcon, Vary};

/// The first bytes of the file.
const MAGIC: &[u8; 8] = b"LLICONS\0";
/// The layout of the file; change it whenever the layout changes.
const FORMAT_VERSION: u32 = 7;
/// The version of the icon maker; it is part of every key, so change it whenever the tracer or
/// the icon code changes what an icon looks like.
pub const ICON_MAKER_VERSION: u32 = 2;
/// The most bytes a chunk may unpack to; a guard against damaged files.
const MAX_PAYLOAD: u64 = 1 << 30;
/// The bytes before the first chunk: the magic and the version.
const HEADER: u64 = 12;
/// The bytes before the packed bytes of a chunk: their length and checksum.
const CHUNK_HEAD: u64 = 16;
/// About the most bytes a chunk unpacks to: a large save makes several, which are packed and
/// unpacked side by side.
const CHUNK_RAW: usize = 1 << 25;
/// With more chunks than this the small ones are put together.
const MOST_CHUNKS: usize = 64;
/// A chunk with fewer packed bytes than this is small.
const SMALL: u64 = 1 << 20;
/// How long a lock another program holds is waited for.
const LOCK_WAIT: Duration = Duration::from_secs(2);

/// FNV-1a 64 over `bytes`.
fn fnv(bytes: &[u8]) -> u64 {
    let mut h = Hasher::new();
    h.bytes(bytes);
    h.finish()
}

/// An FNV-1a 64 hash that takes typed values.
pub struct Hasher(u64);

impl Hasher {
    /// A fresh hash.
    pub fn new() -> Hasher {
        Hasher(0xcbf2_9ce4_8422_2325)
    }

    /// Mixes in raw bytes.
    pub fn bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    fn u8(&mut self, v: u8) {
        self.bytes(&[v]);
    }

    fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }

    fn f32(&mut self, v: f32) {
        self.u32(v.to_bits());
    }

    fn str(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.bytes(s.as_bytes());
    }

    /// The hash so far.
    pub fn finish(&self) -> u64 {
        self.0
    }
}

impl Default for Hasher {
    fn default() -> Hasher {
        Hasher::new()
    }
}

/// What the key of an icon says about how it is made.
#[derive(Debug, Clone, Copy)]
pub enum IconKind<'a> {
    /// A plain icon, made with all the tint colours.
    Plain,
    /// A split icon; the water coverages of the biomes (empty for the one in the tint colours).
    Split(&'a [f32]),
}

fn hash_face(h: &mut Hasher, f: &ModelFace, image_hash: &mut dyn FnMut(&str) -> u64) {
    h.str(&f.image);
    // The pixels of the image; an empty key has none.
    h.bytes(
        &(if f.image.is_empty() {
            0
        } else {
            image_hash(&f.image)
        })
        .to_le_bytes(),
    );
    match f.overlay {
        Some(c) => {
            h.u8(1);
            h.bytes(&c.0);
        }
        None => h.u8(0),
    }
    f.uv.iter().for_each(|&v| h.f32(v));
    h.bytes(&f.rotation.to_le_bytes());
    match f.tint {
        Tint::None => h.u8(0),
        Tint::Grass => h.u8(1),
        Tint::Foliage => h.u8(2),
        Tint::Birch => h.u8(3),
        Tint::Evergreen => h.u8(4),
        Tint::DryFoliage => h.u8(5),
        Tint::Water => h.u8(6),
        Tint::Fixed(c) => {
            h.u8(7);
            h.bytes(&c.0);
        }
    }
    h.u8(f.cull.map_or(255, |c| c.index() as u8));
    h.u8(u8::from(f.isotropic));
}

fn hash_faces(
    h: &mut Hasher,
    faces: &[Option<ModelFace>; 6],
    image_hash: &mut dyn FnMut(&str) -> u64,
) {
    for f in faces {
        match f {
            Some(f) => {
                h.u8(1);
                hash_face(h, f, image_hash);
            }
            None => h.u8(0),
        }
    }
}

fn hash_model(h: &mut Hasher, model: &Model, image_hash: &mut dyn FnMut(&str) -> u64) {
    h.u8(u8::from(model.fallback));
    h.u32(model.parts.len() as u32);
    for part in &model.parts {
        match &part.shape {
            Shape::Box { min, max, faces } => {
                h.u8(0);
                min.iter().chain(max).for_each(|&v| h.f32(v));
                hash_faces(h, faces, image_hash);
            }
            Shape::Quad { corners, face } => {
                h.u8(1);
                corners.iter().flatten().for_each(|&v| h.f32(v));
                hash_face(h, face, image_hash);
            }
            Shape::Liquid {
                heights,
                flow,
                faces,
            } => {
                h.u8(2);
                heights.iter().for_each(|&v| h.f32(v));
                match flow {
                    Some(f) => {
                        h.u8(1);
                        f.iter().for_each(|&v| h.f32(v));
                    }
                    None => h.u8(0),
                }
                hash_faces(h, faces, image_hash);
            }
        }
        let m = &part.material;
        h.u8(m.opacity as u8);
        h.f32(m.emission);
        h.u8(m.medium as u8);
        h.u8(u8::from(m.shade_up));
        h.f32(m.ior);
    }
}

/// True when some part of `model` holds water.
fn has_water(model: &Model) -> bool {
    model
        .parts
        .iter()
        .any(|p| p.material.medium == Medium::Water)
}

/// The key of the icon of `model`, a 64-bit hash of:
///
/// - the icon-maker version ([`ICON_MAKER_VERSION`]) and whether the icon is plain or split;
/// - the model as it is compiled: the fallback flag and, per part, the shape (box corners,
///   quad corners, liquid heights and flow, as float bits), the six faces or the one face (image
///   key, overlay colour, uv, rotation, tint kind and fixed colour, cull side, isotropy) and the
///   material (opacity, emission, medium, shade-up, index of refraction);
/// - for every face image, `image_hash(key)`: the hash of its width, height and RGBA pixels;
/// - the tint colours: for a plain icon all seven (grass, foliage, birch, evergreen, dry
///   foliage, water, water coverage); for a split icon only birch and evergreen (the varying
///   colours are made black or white), and the water coverage as the biomes list it
///   (`coverages`, when the model has water and the list is not empty) or as `tints` has it.
///
/// The packing of the atlas the icon was made with is not in the key.
pub fn icon_key(
    registry: &Registry,
    model: ModelId,
    tints: &TintColours,
    kind: IconKind<'_>,
    image_hash: &mut dyn FnMut(&str) -> u64,
) -> u64 {
    let mut h = Hasher::new();
    h.u32(ICON_MAKER_VERSION);
    let m = registry.get(model);
    hash_model(&mut h, m, image_hash);
    match kind {
        IconKind::Plain => {
            h.u8(0);
            for c in [
                tints.grass,
                tints.foliage,
                tints.birch,
                tints.evergreen,
                tints.dry_foliage,
                tints.water,
            ] {
                h.bytes(&c);
            }
            h.f32(tints.water_coverage);
        }
        IconKind::Split(coverages) => {
            h.u8(1);
            h.bytes(&tints.birch);
            h.bytes(&tints.evergreen);
            if has_water(m) && !coverages.is_empty() {
                h.u8(1);
                h.u32(coverages.len() as u32);
                coverages.iter().for_each(|&c| h.f32(c));
            } else {
                h.u8(0);
                h.f32(tints.water_coverage);
            }
        }
    }
    h.finish()
}

/// What is stored under one key.
#[derive(Debug, Clone, PartialEq)]
pub enum Cached {
    /// A plain icon.
    Plain(Icon),
    /// The split icons of a model.
    Split(Vec<SplitIcon>),
}

/// A chunk of the file: where it starts, and the length and checksum of its packed bytes.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Chunk {
    at: u64,
    len: u64,
    sum: u64,
}

impl Chunk {
    fn end(&self) -> u64 {
        self.at + CHUNK_HEAD + self.len
    }
}

/// What is known of the chunks of the file, so that a save need not read them again.
#[derive(Default)]
struct Seen {
    good: Vec<Chunk>,
    /// A chunk with a right checksum whose icons cannot be read: it is cut off like a damaged one.
    bad: Option<Chunk>,
}

/// One icon to be written.
type Unsaved = (u64, Arc<Cached>);

/// What the thread that writes in the background works on.
#[derive(Default)]
struct Queue {
    waiting: Vec<Unsaved>,
    running: bool,
}

/// The icons of a world folder, loaded from and saved to one file.
pub struct IconCache {
    path: PathBuf,
    entries: HashMap<u64, Arc<Cached>>,
    /// The keys stored since the last save.
    unsaved: Vec<u64>,
    seen: Arc<Mutex<Seen>>,
    queue: Arc<Mutex<Queue>>,
    writer: Option<JoinHandle<()>>,
    /// Icons found in the cache.
    pub cached: usize,
    /// Icons made and stored.
    pub made: usize,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Takes the lock on `file`, shared for reading; false when another program keeps it too long.
fn lock_file(file: &File, shared: bool) -> bool {
    let until = Instant::now() + LOCK_WAIT;
    loop {
        let taken = if shared {
            file.try_lock_shared()
        } else {
            file.try_lock()
        };
        match taken {
            Ok(()) => return true,
            Err(std::fs::TryLockError::WouldBlock) if Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(_) => return false,
        }
    }
}

/// The magic and the version.
fn header() -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    put_u32(&mut out, FORMAT_VERSION);
    out
}

/// The chunks that lie whole in the bytes of a file, their checksums not yet looked at; none for
/// another format.
fn chunks_in(bytes: &[u8]) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    if !bytes.starts_with(&header()) {
        return chunks;
    }
    let mut at = HEADER;
    let len = bytes.len() as u64;
    while at + CHUNK_HEAD <= len {
        let head = &bytes[at as usize..(at + CHUNK_HEAD) as usize];
        let number = |i: usize| u64::from_le_bytes(head[i..i + 8].try_into().expect("8"));
        let chunk = Chunk {
            at,
            len: number(0),
            sum: number(8),
        };
        if chunk.len > len - at - CHUNK_HEAD {
            break;
        }
        chunks.push(chunk);
        at = chunk.end();
    }
    chunks
}

/// The packed bytes of a chunk in the bytes of its file.
fn packed_of<'a>(bytes: &'a [u8], chunk: &Chunk) -> &'a [u8] {
    &bytes[(chunk.at + CHUNK_HEAD) as usize..chunk.end() as usize]
}

/// The payload of a chunk; an error when it is damaged.
fn unpack(bytes: &[u8], chunk: &Chunk) -> Result<Vec<u8>, String> {
    let packed = packed_of(bytes, chunk);
    if fnv(packed) != chunk.sum {
        return Err("bad checksum".to_string());
    }
    let mut data = Vec::new();
    ZlibDecoder::new(packed)
        .take(MAX_PAYLOAD)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    Ok(data)
}

/// A chunk of `payload` as it is written: length, checksum, packed bytes.
fn chunk_bytes(payload: &[u8]) -> Vec<u8> {
    let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
    z.write_all(payload).expect("writes to memory");
    let packed = z.finish().expect("writes to memory");
    let mut out = Vec::with_capacity(packed.len() + CHUNK_HEAD as usize);
    out.extend_from_slice(&(packed.len() as u64).to_le_bytes());
    out.extend_from_slice(&fnv(&packed).to_le_bytes());
    out.extend_from_slice(&packed);
    out
}

/// The end of the last good chunk of `file`, which is locked. A file of another format or with
/// no whole header counts as empty (0).
fn good_end(file: &mut File, seen: &mut Seen) -> std::io::Result<u64> {
    let len = file.metadata()?.len();
    let mut head = [0; HEADER as usize];
    file.seek(SeekFrom::Start(0))?;
    if len < HEADER || file.read_exact(&mut head).is_err() || head[..] != header()[..] {
        seen.good.clear();
        return Ok(0);
    }
    let mut at = HEADER;
    let mut good = Vec::new();
    while at + CHUNK_HEAD <= len {
        let mut head = [0; CHUNK_HEAD as usize];
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut head)?;
        let number = |i: usize| u64::from_le_bytes(head[i..i + 8].try_into().expect("8"));
        let chunk = Chunk {
            at,
            len: number(0),
            sum: number(8),
        };
        if chunk.len > len - at - CHUNK_HEAD || seen.bad == Some(chunk) {
            break;
        }
        // Only a chunk not seen before is read: another program added it, or it is damaged.
        if !seen.good.contains(&chunk) {
            let mut packed = vec![0; chunk.len as usize];
            file.read_exact(&mut packed)?;
            if fnv(&packed) != chunk.sum {
                break;
            }
        }
        good.push(chunk);
        at = chunk.end();
    }
    seen.good = good;
    Ok(at)
}

/// Adds `icons` to the file `path` as one write after its last good chunk; returns the bytes
/// written, or `None` when another program keeps the file locked.
fn append(path: &Path, seen: &mut Seen, icons: &[Unsaved]) -> std::io::Result<Option<u64>> {
    let chunks: Vec<Vec<u8>> = groups(icons)
        .into_par_iter()
        .map(|group| chunk_bytes(&payload(group)))
        .collect();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    if !lock_file(&file, false) {
        return Ok(None);
    }
    let mut end = good_end(&mut file, seen)?;
    file.set_len(end)?;
    let mut out = Vec::new();
    if end == 0 {
        out = header();
        end = HEADER;
    }
    let mut at = end;
    let mut added = Vec::new();
    for c in &chunks {
        let chunk = Chunk {
            at,
            len: c.len() as u64 - CHUNK_HEAD,
            sum: u64::from_le_bytes(c[8..16].try_into().expect("8")),
        };
        at = chunk.end();
        added.push(chunk);
        out.extend_from_slice(c);
    }
    file.seek(SeekFrom::End(0))?;
    file.write_all(&out)?;
    seen.good.extend(added);
    Ok(Some(out.len() as u64))
}

/// Puts the small chunks of the file together when it has more than [`MOST_CHUNKS`]; the file
/// is replaced as a whole. Gives up without a word when anything is in the way.
fn tidy(path: &Path, seen: &mut Seen) -> std::io::Result<()> {
    if seen.good.len() <= MOST_CHUNKS {
        return Ok(());
    }
    let mut file = File::options().read(true).write(true).open(path)?;
    if !lock_file(&file, false) {
        return Ok(());
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let chunks = chunks_in(&bytes);
    let (small, large): (Vec<Chunk>, Vec<Chunk>) = chunks.into_iter().partition(|c| c.len < SMALL);
    if small.len() < 2 {
        return Ok(());
    }
    let mut out = header();
    let mut good = Vec::new();
    let mut add = |out: &mut Vec<u8>, chunk: &[u8]| {
        good.push(Chunk {
            at: out.len() as u64,
            len: chunk.len() as u64 - CHUNK_HEAD,
            sum: u64::from_le_bytes(chunk[8..16].try_into().expect("8")),
        });
        out.extend_from_slice(chunk);
    };
    for c in &large {
        // Carried over as it is, unless it is damaged.
        if fnv(packed_of(&bytes, c)) != c.sum {
            return Ok(());
        }
        add(&mut out, &bytes[c.at as usize..c.end() as usize]);
    }
    // A payload is a count and then the icons one after the other: joining them adds the counts.
    let (mut count, mut joined) = (0u32, vec![0; 4]);
    for (i, c) in small.iter().enumerate() {
        let Ok(data) = unpack(&bytes, c) else {
            return Ok(());
        };
        let Some((n, icons)) = data.split_first_chunk::<4>() else {
            return Ok(());
        };
        count += u32::from_le_bytes(*n);
        joined.extend_from_slice(icons);
        if joined.len() >= CHUNK_RAW || i + 1 == small.len() {
            joined[..4].copy_from_slice(&count.to_le_bytes());
            add(&mut out, &chunk_bytes(&joined));
            (count, joined) = (0, vec![0; 4]);
        }
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, &out)?;
    // The lock on the old file is held until the new one is in its place.
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    seen.good = good;
    Ok(())
}

/// Writes what waits in the queue until nothing does.
fn write_waiting(path: &Path, seen: &Mutex<Seen>, queue: &Mutex<Queue>) {
    loop {
        let icons = {
            let mut queue = lock(queue);
            if queue.waiting.is_empty() {
                queue.running = false;
                return;
            }
            std::mem::take(&mut queue.waiting)
        };
        let mut seen = lock(seen);
        if !matches!(append(path, &mut seen, &icons), Ok(Some(_))) {
            // They wait for the next save, which tells what is wrong.
            let mut queue = lock(queue);
            queue.waiting.extend(icons);
            queue.running = false;
            return;
        }
        // Only tidiness: the file is good either way.
        let _ = tidy(path, &mut seen);
    }
}

/// The icons of the file's bytes, and what is known of its chunks.
fn decode(bytes: &[u8]) -> (HashMap<u64, Arc<Cached>>, Seen) {
    let chunks = chunks_in(bytes);
    let read: Vec<Result<Vec<(u64, Cached)>, String>> = chunks
        .par_iter()
        .map(|c| entries_of(&unpack(bytes, c)?))
        .collect();
    let mut entries = HashMap::new();
    let mut seen = Seen::default();
    for (chunk, icons) in chunks.into_iter().zip(read) {
        let Ok(icons) = icons else {
            if fnv(packed_of(bytes, &chunk)) == chunk.sum {
                seen.bad = Some(chunk);
            }
            break;
        };
        // The last one of a key counts.
        entries.extend(icons.into_iter().map(|(k, v)| (k, Arc::new(v))));
        seen.good.push(chunk);
    }
    (entries, seen)
}

impl IconCache {
    /// The cache in the file `path`; an empty one when the file is missing or unusable.
    pub fn open(path: impl Into<PathBuf>) -> IconCache {
        let path = path.into();
        let bytes = File::open(&path).ok().and_then(|mut file| {
            let mut bytes = Vec::new();
            (lock_file(&file, true) && file.read_to_end(&mut bytes).is_ok()).then_some(bytes)
        });
        let (entries, seen) = decode(&bytes.unwrap_or_default());
        IconCache {
            path,
            entries,
            unsaved: Vec::new(),
            seen: Arc::new(Mutex::new(seen)),
            queue: Arc::default(),
            writer: None,
            cached: 0,
            made: 0,
        }
    }

    /// The plain icon under `key`.
    pub fn plain(&mut self, key: u64) -> Option<Icon> {
        match self.entries.get(&key).map(|c| &**c) {
            Some(Cached::Plain(i)) => {
                self.cached += 1;
                Some(i.clone())
            }
            _ => None,
        }
    }

    /// The split icons under `key`.
    pub fn split(&mut self, key: u64) -> Option<Vec<SplitIcon>> {
        match self.entries.get(&key).map(|c| &**c) {
            Some(Cached::Split(i)) => {
                self.cached += 1;
                Some(i.clone())
            }
            _ => None,
        }
    }

    /// Stores a made icon.
    pub fn put(&mut self, key: u64, value: Cached) {
        self.made += 1;
        self.unsaved.push(key);
        self.entries.insert(key, Arc::new(value));
    }

    /// The number of icons held.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when no icon is held.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The icons stored since the last save, taken out.
    fn take_unsaved(&mut self) -> Vec<Unsaved> {
        let entries = &self.entries;
        self.unsaved
            .drain(..)
            .map(|k| (k, Arc::clone(&entries[&k])))
            .collect()
    }

    /// Writes the icons stored since the last save on a thread of its own, without waiting for
    /// it; that thread also puts small chunks together when there are many.
    pub fn save_aside(&mut self) {
        let icons = self.take_unsaved();
        let mut queue = lock(&self.queue);
        queue.waiting.extend(icons);
        // The second test is for a thread that ended in a panic.
        let busy = queue.running && self.writer.as_ref().is_some_and(|w| !w.is_finished());
        if busy || queue.waiting.is_empty() {
            return;
        }
        queue.running = true;
        drop(queue);
        let (path, seen, queue) = (
            self.path.clone(),
            Arc::clone(&self.seen),
            Arc::clone(&self.queue),
        );
        self.writer = Some(std::thread::spawn(move || {
            write_waiting(&path, &seen, &queue)
        }));
    }

    /// Waits for a write in the background, then adds the icons not yet written to the file;
    /// returns the bytes written, or 0 when there was nothing to write or another program kept
    /// the file locked.
    pub fn save(&mut self) -> std::io::Result<u64> {
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
        let mut icons = std::mem::take(&mut lock(&self.queue).waiting);
        icons.extend(self.take_unsaved());
        if icons.is_empty() {
            return Ok(0);
        }
        let written = append(&self.path, &mut lock(&self.seen), &icons);
        if !matches!(written, Ok(Some(_))) {
            lock(&self.queue).waiting = icons;
        }
        Ok(written?.unwrap_or(0))
    }
}

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_f32(out: &mut Vec<u8>, v: f32) {
    put_u32(out, v.to_bits());
}

fn put_icon(out: &mut Vec<u8>, icon: &Icon) {
    put_u32(out, icon.levels.len() as u32);
    for l in &icon.levels {
        put_u32(out, l.size as u32);
        put_u32(out, l.acc.len() as u32);
        for a in &l.acc {
            a.iter().for_each(|&v| put_f32(out, v));
        }
        l.left.iter().for_each(|&v| put_f32(out, v));
    }
    out.push(
        u8::from(icon.empty)
            | u8::from(icon.floor) << 1
            | u8::from(icon.fallback) << 2
            | u8::from(icon.tilted) << 3
            | u8::from(icon.fine) << 4,
    );
    put_f32(out, icon.top);
    put_f32(out, icon.cover);
}

fn vary_byte(v: Vary) -> u8 {
    Vary::ALL.iter().position(|&k| k == v).expect("a kind") as u8
}

/// About the bytes an icon takes in a payload.
fn weight(cached: &Cached) -> usize {
    let icon = |i: &Icon| i.levels.iter().map(|l| l.acc.len() * 16).sum::<usize>();
    match cached {
        Cached::Plain(i) => icon(i),
        Cached::Split(v) => v
            .iter()
            .map(|s| {
                let terms = s.terms.iter().flat_map(|t| &t.levels);
                icon(&s.icon) + terms.map(|l| l.len() * 12).sum::<usize>()
            })
            .sum(),
    }
}

/// `icons` cut into parts of about [`CHUNK_RAW`] bytes.
fn groups(icons: &[Unsaved]) -> Vec<&[Unsaved]> {
    let mut out = Vec::new();
    let (mut from, mut bytes) = (0, 0);
    for (i, (_, cached)) in icons.iter().enumerate() {
        bytes += weight(cached);
        if bytes >= CHUNK_RAW || i + 1 == icons.len() {
            out.push(&icons[from..=i]);
            (from, bytes) = (i + 1, 0);
        }
    }
    out
}

/// The payload of `icons`: their number, then each with its key.
fn payload(icons: &[Unsaved]) -> Vec<u8> {
    let mut out = Vec::new();
    put_u32(&mut out, icons.len() as u32);
    for (k, cached) in icons {
        out.extend_from_slice(&k.to_le_bytes());
        match &**cached {
            Cached::Plain(i) => {
                out.push(0);
                put_icon(&mut out, i);
            }
            Cached::Split(v) => {
                out.push(1);
                put_u32(&mut out, v.len() as u32);
                for s in v {
                    put_icon(&mut out, &s.icon);
                    match s.coverage {
                        Some(c) => {
                            out.push(1);
                            put_f32(&mut out, c);
                        }
                        None => out.push(0),
                    }
                    put_u32(&mut out, s.terms.len() as u32);
                    for t in &s.terms {
                        out.push(vary_byte(t.kind));
                        put_u32(&mut out, t.levels.len() as u32);
                        for level in &t.levels {
                            put_u32(&mut out, level.len() as u32);
                            for a in level {
                                a.iter().for_each(|&v| put_f32(&mut out, v));
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self.at.checked_add(n).ok_or("overflow")?;
        let s = self.bytes.get(self.at..end).ok_or("the data ends early")?;
        self.at = end;
        Ok(s)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("4")))
    }

    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().expect("8")))
    }

    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_bits(self.u32()?))
    }

    /// A count that must fit in the data left (each item takes at least `min` bytes).
    fn count(&mut self, min: usize) -> Result<usize, String> {
        let n = self.u32()? as usize;
        if n.checked_mul(min)
            .is_none_or(|b| b > self.bytes.len() - self.at)
        {
            return Err("a count is larger than the data".to_string());
        }
        Ok(n)
    }

    fn rgb(&mut self) -> Result<[f32; 3], String> {
        Ok([self.f32()?, self.f32()?, self.f32()?])
    }

    fn icon(&mut self) -> Result<Icon, String> {
        let n = self.count(8)?;
        let mut levels = Vec::with_capacity(n);
        for _ in 0..n {
            let size = self.u32()? as usize;
            let len = self.count(16)?;
            let mut acc = Vec::with_capacity(len);
            for _ in 0..len {
                acc.push(self.rgb()?);
            }
            let mut left = Vec::with_capacity(len);
            for _ in 0..len {
                left.push(self.f32()?);
            }
            levels.push(IconLevel { size, acc, left });
        }
        let flags = self.u8()?;
        Ok(Icon {
            levels,
            empty: flags & 1 != 0,
            floor: flags & 2 != 0,
            fallback: flags & 4 != 0,
            tilted: flags & 8 != 0,
            fine: flags & 16 != 0,
            top: self.f32()?,
            cover: self.f32()?,
        })
    }
}

/// The icons of a payload, in its order.
fn entries_of(data: &[u8]) -> Result<Vec<(u64, Cached)>, String> {
    let mut r = Reader { bytes: data, at: 0 };
    let n = r.count(9)?;
    let mut entries = Vec::with_capacity(n);
    for _ in 0..n {
        let key = r.u64()?;
        let value = match r.u8()? {
            0 => Cached::Plain(r.icon()?),
            1 => {
                let count = r.count(1)?;
                let mut v = Vec::with_capacity(count);
                for _ in 0..count {
                    let icon = r.icon()?;
                    let coverage = match r.u8()? {
                        0 => None,
                        1 => Some(r.f32()?),
                        _ => return Err("bad coverage flag".to_string()),
                    };
                    let tn = r.count(5)?;
                    let mut terms = Vec::with_capacity(tn);
                    for _ in 0..tn {
                        let kind = *Vary::ALL.get(r.u8()? as usize).ok_or("bad tint kind")?;
                        let ln = r.count(4)?;
                        let mut levels = Vec::with_capacity(ln);
                        for _ in 0..ln {
                            let len = r.count(12)?;
                            let mut level = Vec::with_capacity(len);
                            for _ in 0..len {
                                level.push(r.rgb()?);
                            }
                            levels.push(level);
                        }
                        terms.push(IconTerm { kind, levels });
                    }
                    v.push(SplitIcon {
                        icon,
                        coverage,
                        terms,
                    });
                }
                Cached::Split(v)
            }
            _ => return Err("bad entry kind".to_string()),
        };
        entries.push((key, value));
    }
    if r.at != data.len() {
        return Err("data left over".to_string());
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use blocks::{Face, Family, Material, Opacity};
    use world::BlockState;

    fn level(size: usize, seed: f32) -> IconLevel {
        IconLevel {
            size,
            acc: (0..size * size)
                .map(|i| [seed + i as f32 * 0.37, -0.0, f32::MIN_POSITIVE])
                .collect(),
            left: (0..size * size).map(|i| i as f32 / 7.0).collect(),
        }
    }

    fn icon(seed: f32) -> Icon {
        Icon {
            levels: vec![level(4, seed), level(2, seed), level(1, seed)],
            empty: false,
            floor: true,
            fallback: false,
            tilted: true,
            fine: true,
            top: 0.75,
            cover: 0.1,
        }
    }

    fn split() -> SplitIcon {
        SplitIcon {
            icon: icon(3.0),
            coverage: Some(0.65),
            terms: vec![IconTerm {
                kind: Vary::Water,
                levels: vec![
                    vec![[1.5, 2.5, f32::NAN]; 16],
                    vec![[0.1; 3]; 4],
                    vec![[9.0; 3]],
                ],
            }],
        }
    }

    /// Bit patterns of every float, to compare a NaN too.
    fn bits(c: &Cached) -> Vec<u8> {
        payload(&[(1, Arc::new(c.clone()))])
    }

    /// A folder of its own for one test, empty.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lumlith-icons-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Stores one icon under each key and saves.
    fn add(path: &Path, keys: &[u64]) {
        let mut cache = IconCache::open(path);
        for &k in keys {
            cache.put(k, Cached::Plain(icon(k as f32)));
        }
        cache.save().unwrap();
    }

    fn keys(path: &Path) -> Vec<u64> {
        let mut keys: Vec<u64> = IconCache::open(path).entries.keys().copied().collect();
        keys.sort_unstable();
        keys
    }

    fn chunks(path: &Path) -> Vec<Chunk> {
        chunks_in(&std::fs::read(path).unwrap())
    }

    #[test]
    fn icons_round_trip_bit_for_bit() {
        let dir = folder("round");
        let path = dir.join("icons.bin");
        let entries = [
            (7, Cached::Plain(icon(1.0))),
            (9, Cached::Split(vec![split(), SplitIcon::plain(icon(2.0))])),
        ];
        let mut cache = IconCache::open(&path);
        for (k, v) in &entries {
            cache.put(*k, v.clone());
        }
        cache.save().unwrap();
        let back = IconCache::open(&path);
        assert_eq!(back.len(), 2);
        for (k, v) in &entries {
            assert_eq!(bits(&back.entries[k]), bits(v));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_save_adds_a_chunk_and_leaves_what_is_there() {
        let dir = folder("add");
        let path = dir.join("icons.bin");
        let mut cache = IconCache::open(&path);
        cache.put(1, Cached::Plain(icon(1.0)));
        cache.save().unwrap();
        let first = std::fs::read(&path).unwrap();
        assert_eq!(cache.save().unwrap(), 0);
        cache.put(2, Cached::Plain(icon(2.0)));
        cache.save_aside();
        cache.save().unwrap();
        assert!(std::fs::read(&path).unwrap().starts_with(&first));
        assert_eq!(chunks(&path).len(), 2);
        assert_eq!(keys(&path), [1, 2]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn two_that_share_a_file_keep_each_others_icons() {
        let dir = folder("share");
        let path = dir.join("icons.bin");
        add(&path, &[1]);
        let mut first = IconCache::open(&path);
        add(&path, &[2]);
        first.put(3, Cached::Plain(icon(3.0)));
        first.save().unwrap();
        assert_eq!(keys(&path), [1, 2, 3]);

        // While another holds the lock, the save is given up and made later.
        let held = File::open(&path).unwrap();
        held.lock().unwrap();
        first.put(4, Cached::Plain(icon(4.0)));
        assert_eq!(first.save().unwrap(), 0);
        drop(held);
        assert!(first.save().unwrap() > 0);
        assert_eq!(keys(&path), [1, 2, 3, 4]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_cut_off_or_damaged_chunk_ends_the_reading() {
        let dir = folder("damaged");
        let path = dir.join("icons.bin");
        add(&path, &[1]);
        add(&path, &[2]);
        add(&path, &[3]);
        let good = std::fs::read(&path).unwrap();
        let at = chunks(&path);

        // Cut off in the middle of the last chunk.
        std::fs::write(&path, &good[..at[2].at as usize + 20]).unwrap();
        assert_eq!(keys(&path), [1, 2]);
        add(&path, &[4]);
        assert_eq!(keys(&path), [1, 2, 4]);
        assert_eq!(chunks(&path).len(), 3);

        // A damaged chunk in the middle.
        let mut flipped = good.clone();
        flipped[at[1].end() as usize - 1] ^= 1;
        std::fs::write(&path, &flipped).unwrap();
        assert_eq!(keys(&path), [1]);
        add(&path, &[5]);
        assert_eq!(keys(&path), [1, 5]);

        // A right checksum over bytes that are no icons.
        let mut odd = good[..at[0].end() as usize].to_vec();
        odd.extend(chunk_bytes(&[9, 0, 0, 0]));
        std::fs::write(&path, &odd).unwrap();
        assert_eq!(keys(&path), [1]);
        add(&path, &[6]);
        assert_eq!(keys(&path), [1, 6]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn another_format_is_started_anew() {
        let dir = folder("format");
        let path = dir.join("icons.bin");
        add(&path, &[1]);
        let mut old = std::fs::read(&path).unwrap();
        old[MAGIC.len()] ^= 1;
        for other in [&old[..], b"junk", b""] {
            std::fs::write(&path, other).unwrap();
            assert!(keys(&path).is_empty());
            add(&path, &[5]);
            assert_eq!(keys(&path), [5]);
            assert_eq!(chunks(&path).len(), 1);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn many_small_chunks_are_put_together() {
        let dir = folder("tidy");
        let path = dir.join("icons.bin");
        let many: Vec<u64> = (0..=MOST_CHUNKS as u64).collect();
        many[1..].iter().for_each(|&k| add(&path, &[k]));
        assert_eq!(chunks(&path).len(), MOST_CHUNKS);
        let mut cache = IconCache::open(&path);
        cache.put(0, Cached::Plain(icon(0.0)));
        cache.save_aside();
        cache.save().unwrap();
        assert_eq!(chunks(&path).len(), 1);
        assert_eq!(keys(&path), many);
        // What it holds of the new file is right: the next save adds to it.
        cache.put(100, Cached::Plain(icon(1.0)));
        cache.save().unwrap();
        assert_eq!(chunks(&path).len(), 2);
        assert_eq!(keys(&path).len(), many.len() + 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn registry_with(image: &str, uv: [f32; 4]) -> (Registry, ModelId) {
        let mut face = ModelFace::new(image);
        face.uv = uv;
        let model = Model::cube(
            Face::ALL.map(|_| face.clone()),
            Material::plain(Opacity::Opaque),
        );
        let mut r = Registry::new();
        let id = r.model(&BlockState::new("test:block", vec![]), |_| {
            (Family::Cube, model)
        });
        (r, id)
    }

    #[test]
    fn the_key_follows_pixels_and_uv() {
        let tints = TintColours::default();
        let key = |pixel: u64, uv: [f32; 4], tints: &TintColours, kind| {
            let (r, id) = registry_with("a", uv);
            icon_key(&r, id, tints, kind, &mut |_| pixel)
        };
        let uv = [0.0, 0.0, 16.0, 16.0];
        let base = key(1, uv, &tints, IconKind::Plain);
        assert_eq!(base, key(1, uv, &tints, IconKind::Plain));
        assert_ne!(base, key(2, uv, &tints, IconKind::Plain));
        assert_ne!(base, key(1, [0.0, 0.0, 16.0, 8.0], &tints, IconKind::Plain));
        assert_ne!(base, key(1, uv, &tints, IconKind::Split(&[])));
        let grass = TintColours {
            grass: [1, 2, 3],
            ..tints
        };
        assert_ne!(base, key(1, uv, &grass, IconKind::Plain));
        // A split icon does not depend on the varying colours.
        assert_eq!(
            key(1, uv, &tints, IconKind::Split(&[])),
            key(1, uv, &grass, IconKind::Split(&[]))
        );
    }
}
