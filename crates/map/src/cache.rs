//! The region cache: one file per scanned region, so that a second run reads instead of scans.
//!
//! The container ([`seal`], [`open`], [`write_atomic`]) and [`Reader`] serve other caches too.
//!
//! File: the magic, the format version, the world's stamp, the length and checksum of the
//! payload, then the payload, compressed. A file that does not fit (other magic, version or
//! stamp or start rule, a bad checksum, anything that does not parse) is refused and the region is scanned
//! again. The same region always gives the same bytes.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use blocks::Context;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use world::{BlockState, Dimension, PropValue, RegionPos};

use crate::REGION_COLUMNS;
use crate::scan::{Layer, PaletteEntry, RegionColumns, ScanStart, ScanStats};
use crate::table::Class;

/// The first bytes of every cache file.
const MAGIC: &[u8; 6] = b"LLMAP\0";
/// The layout of the files; change it whenever the layout or what is stored changes.
pub const FORMAT_VERSION: u32 = 17;
/// The most bytes a payload may unpack to; a guard against damaged files.
const MAX_PAYLOAD: u64 = 1 << 30;

/// FNV-1a 64 over `bytes`.
fn fnv(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Appends `v` as a base-128 varint.
pub fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8 & 0x7f) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// Appends `v` as a zigzag varint.
fn put_signed(out: &mut Vec<u8>, v: i64) {
    put_varint(out, ((v << 1) ^ (v >> 63)) as u64);
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u32).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

/// Appends a block state, as [`Reader::state`] reads it.
pub fn put_state(out: &mut Vec<u8>, s: &BlockState) {
    put_str(out, &s.name);
    out.extend_from_slice(&(s.properties.len() as u32).to_le_bytes());
    for (name, value) in &s.properties {
        put_str(out, name);
        match value {
            PropValue::Bool(b) => out.extend_from_slice(&[0, u8::from(*b)]),
            PropValue::Int(i) => {
                out.push(1);
                out.extend_from_slice(&i.to_le_bytes());
            }
            PropValue::Str(t) => {
                out.push(2);
                put_str(out, t);
            }
        }
    }
}

fn class_byte(c: Class) -> u8 {
    match c {
        Class::Empty => 0,
        Class::Floor => 1,
        Class::Partial => 2,
        Class::Tilted => 3,
    }
}

/// The payload of `r`, not yet compressed.
fn payload(r: &RegionColumns) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&r.region.x.to_le_bytes());
    out.extend_from_slice(&r.region.z.to_le_bytes());
    let s = &r.stats;
    for v in [s.chunks, s.columns]
        .into_iter()
        .chain(s.layer_counts)
        .chain([s.capped, s.bottomless, s.tilted_kept, s.tilted_dropped])
    {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&(r.palette.len() as u32).to_le_bytes());
    for e in &r.palette {
        put_state(&mut out, &e.layer0);
        match &e.layer1 {
            Some(l1) => {
                out.push(1);
                put_state(&mut out, l1);
            }
            None => out.push(0),
        }
        out.extend_from_slice(&e.ctx.layer0.to_le_bytes());
        out.extend_from_slice(&e.ctx.layer1.to_le_bytes());
        out.push(class_byte(e.class));
    }
    // The missing flags as bits.
    let mut bits = vec![0u8; REGION_COLUMNS / 8];
    for (i, &m) in r.missing.iter().enumerate() {
        bits[i / 8] |= u8::from(m) << (i % 8);
    }
    out.extend_from_slice(&bits);
    out.extend_from_slice(&r.counts);
    for b in &r.biomes {
        out.extend_from_slice(&b.to_le_bytes());
    }
    // Palette indices of all layers, then their heights as steps: the first layer of a column
    // from the first layer of the last column that had one, the others from the layer above.
    for l in &r.layers {
        put_varint(&mut out, u64::from(l.palette));
    }
    let mut layers = r.layers.iter();
    let mut last_top = 0i32;
    for &n in &r.counts {
        let mut prev = last_top;
        for k in 0..n {
            let l = layers.next().expect("counts and layers agree");
            put_signed(&mut out, i64::from(l.y) - i64::from(prev));
            prev = l.y;
            if k == 0 {
                last_top = l.y;
            }
        }
    }
    out
}

/// The start rule as a tag and a number, for the header.
fn start_bytes(start: ScanStart) -> [u8; 5] {
    let (tag, y) = match start {
        ScanStart::Top => (0u8, 0),
        ScanStart::UnderRoof => (1, 0),
        ScanStart::Cut(y) => (2, y),
    };
    let mut out = [tag, 0, 0, 0, 0];
    out[1..].copy_from_slice(&y.to_le_bytes());
    out
}

/// A cache file: `magic`, `version`, the `tag` of the scan's rule, the world's `stamp`, then the
/// length, checksum and compressed bytes of `payload`.
pub fn seal(
    magic: &[u8; 6],
    version: u32,
    tag: &[u8],
    stamp: &[u8],
    payload: &[u8],
    level: u32,
) -> Vec<u8> {
    let mut z = ZlibEncoder::new(Vec::new(), Compression::new(level));
    z.write_all(payload).expect("writing to memory");
    let packed = z.finish().expect("writing to memory");
    let mut out = Vec::with_capacity(packed.len() + tag.len() + stamp.len() + 40);
    out.extend_from_slice(magic);
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(&(stamp.len() as u32).to_le_bytes());
    out.extend_from_slice(stamp);
    out.extend_from_slice(&(packed.len() as u64).to_le_bytes());
    out.extend_from_slice(&fnv(&packed).to_le_bytes());
    out.extend_from_slice(&packed);
    out
}

/// The payload of a file made by [`seal`]; an error says why the file was refused.
pub fn open(
    bytes: &[u8],
    magic: &[u8; 6],
    version: u32,
    tag: &[u8],
    stamp: &[u8],
) -> Result<Vec<u8>, String> {
    let mut head = Reader::new(bytes);
    if head.take(magic.len())? != magic {
        return Err("not a cache file".to_string());
    }
    if head.u32()? != version {
        return Err("another format version".to_string());
    }
    if head.take(tag.len())? != tag {
        return Err("another start rule".to_string());
    }
    let n = head.u32()? as usize;
    if head.take(n)? != stamp {
        return Err("another world stamp".to_string());
    }
    let len = head.u64()?;
    let sum = head.u64()?;
    let packed = &bytes[head.at..];
    if packed.len() as u64 != len {
        return Err("wrong payload length".to_string());
    }
    if fnv(packed) != sum {
        return Err("bad checksum".to_string());
    }
    let mut data = Vec::new();
    ZlibDecoder::new(packed)
        .take(MAX_PAYLOAD)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    Ok(data)
}

/// Writes `bytes` to `path` through a `.tmp` file of this write alone, making the folder if
/// needed.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_watched(path, bytes, |_| {})
}

/// How far a write has come; a test empties the cache there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Done {
    Folder,
    File,
}

fn write_watched(path: &Path, bytes: &[u8], mut done: impl FnMut(Done)) -> std::io::Result<()> {
    // A name shared with another writer of the same file would let one rename or truncate what
    // the other has just written.
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let mut tmp = path.as_os_str().to_os_string();
    let n = WRITES.fetch_add(1, Ordering::Relaxed);
    tmp.push(format!(".{}.{n}.tmp", std::process::id()));
    let tmp = Path::new(&tmp);
    let mut once = || {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        done(Done::Folder);
        std::fs::write(tmp, bytes)?;
        done(Done::File);
        std::fs::rename(tmp, path)
    };
    let written = match once() {
        // Another window may have emptied the cache in between: once more.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => once(),
        written => written,
    };
    if written.is_err() {
        // Best effort; the first failure is the one to tell.
        let _ = std::fs::remove_file(tmp);
    }
    written
}

/// The bytes of the cache file of `r` for a world with `stamp`, scanned with `start`.
pub fn encode(r: &RegionColumns, stamp: &[u8], start: ScanStart) -> Vec<u8> {
    seal(
        MAGIC,
        FORMAT_VERSION,
        &start_bytes(start),
        stamp,
        &payload(r),
        Compression::default().level(),
    )
}

/// A reader over bytes that fails instead of panicking.
pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

type Res<T> = Result<T, String>;

impl<'a> Reader<'a> {
    /// A reader at the start of `bytes`.
    pub fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes, at: 0 }
    }

    /// True when every byte has been read.
    pub fn is_done(&self) -> bool {
        self.at == self.bytes.len()
    }

    /// The next `n` bytes.
    pub fn take(&mut self, n: usize) -> Res<&'a [u8]> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.bytes.len());
        let end = end.ok_or("the file ends early")?;
        let s = &self.bytes[self.at..end];
        self.at = end;
        Ok(s)
    }

    /// The next byte.
    pub fn u8(&mut self) -> Res<u8> {
        Ok(self.take(1)?[0])
    }

    /// The next `u32`, little-endian.
    pub fn u32(&mut self) -> Res<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    /// The next `i32`, little-endian.
    pub fn i32(&mut self) -> Res<i32> {
        Ok(self.u32()? as i32)
    }

    /// The next `u64`, little-endian.
    pub fn u64(&mut self) -> Res<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }

    /// The next base-128 varint.
    pub fn varint(&mut self) -> Res<u64> {
        let (mut v, mut shift) = (0u64, 0u32);
        loop {
            let b = self.u8()?;
            if shift > 63 {
                return Err("a number is too long".to_string());
            }
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Ok(v);
            }
            shift += 7;
        }
    }

    fn signed(&mut self) -> Res<i64> {
        let v = self.varint()?;
        Ok(((v >> 1) as i64) ^ -((v & 1) as i64))
    }

    fn string(&mut self) -> Res<String> {
        let n = self.u32()? as usize;
        String::from_utf8(self.take(n)?.to_vec()).map_err(|_| "text is not UTF-8".to_string())
    }

    /// The next block state.
    pub fn state(&mut self) -> Res<BlockState> {
        let name = self.string()?;
        let n = self.u32()?;
        let mut properties = Vec::new();
        for _ in 0..n {
            let key = self.string()?;
            let value = match self.u8()? {
                0 => PropValue::Bool(self.u8()? != 0),
                1 => PropValue::Int(self.i32()?),
                2 => PropValue::Str(self.string()?),
                _ => return Err("unknown property type".to_string()),
            };
            properties.push((key, value));
        }
        // Stored in order already; `new` would only sort again.
        Ok(BlockState { name, properties })
    }
}

fn class_of_byte(b: u8) -> Res<Class> {
    Ok(match b {
        0 => Class::Empty,
        1 => Class::Floor,
        2 => Class::Partial,
        3 => Class::Tilted,
        _ => return Err("unknown class".to_string()),
    })
}

/// The region in the cache file bytes `bytes`; an error says why the file was refused.
pub fn decode(bytes: &[u8], stamp: &[u8], start: ScanStart) -> Result<RegionColumns, String> {
    let data = open(bytes, MAGIC, FORMAT_VERSION, &start_bytes(start), stamp)?;
    let mut r = Reader::new(&data);
    let region = RegionPos {
        x: r.i32()?,
        z: r.i32()?,
    };
    let mut stats = ScanStats {
        chunks: r.u64()?,
        columns: r.u64()?,
        ..ScanStats::default()
    };
    for c in &mut stats.layer_counts {
        *c = r.u64()?;
    }
    stats.capped = r.u64()?;
    stats.bottomless = r.u64()?;
    stats.tilted_kept = r.u64()?;
    stats.tilted_dropped = r.u64()?;
    let palette_len = r.u32()?;
    let mut palette = Vec::new();
    for _ in 0..palette_len {
        let layer0 = r.state()?;
        let layer1 = match r.u8()? {
            0 => None,
            1 => Some(r.state()?),
            _ => return Err("bad layer 1 flag".to_string()),
        };
        let ctx = Context {
            layer0: r.u32()?,
            layer1: r.u32()?,
        };
        palette.push(PaletteEntry {
            layer0,
            layer1,
            ctx,
            class: class_of_byte(r.u8()?)?,
        });
    }
    let missing: Vec<bool> = {
        let bits = r.take(REGION_COLUMNS / 8)?;
        (0..REGION_COLUMNS)
            .map(|i| (bits[i / 8] >> (i % 8)) & 1 != 0)
            .collect()
    };
    let counts = r.take(REGION_COLUMNS)?.to_vec();
    let biomes: Vec<u16> = r
        .take(REGION_COLUMNS * 2)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .collect();
    let total: usize = counts.iter().map(|&c| usize::from(c)).sum();
    let mut indices = Vec::new();
    for _ in 0..total {
        let p = r.varint()?;
        indices.push(u32::try_from(p).map_err(|_| "palette index too big".to_string())?);
    }
    let mut layers = Vec::with_capacity(total);
    let mut at = 0;
    let mut last_top = 0i64;
    for &n in &counts {
        let mut prev = last_top;
        for k in 0..n {
            let y = prev + r.signed()?;
            prev = y;
            if k == 0 {
                last_top = y;
            }
            layers.push(Layer {
                palette: indices[at],
                y: i32::try_from(y).map_err(|_| "height out of range".to_string())?,
            });
            at += 1;
        }
    }
    if !r.is_done() {
        return Err("bytes left over".to_string());
    }
    RegionColumns::from_parts(region, palette, counts, missing, layers, biomes, stats)
        .ok_or_else(|| "the columns do not fit together".to_string())
}

/// The cache folder of a world, and the stamp and start rule its files must carry.
#[derive(Debug, Clone)]
pub struct RegionCache {
    dir: PathBuf,
    stamp: Vec<u8>,
    start: ScanStart,
}

fn dim_name(dim: Dimension) -> &'static str {
    match dim {
        Dimension::Overworld => "overworld",
        Dimension::Nether => "nether",
        Dimension::End => "end",
    }
}

impl RegionCache {
    /// A cache in `dir` for a world with `stamp`, of regions scanned with `start`.
    pub fn new(dir: impl Into<PathBuf>, stamp: Vec<u8>, start: ScanStart) -> RegionCache {
        RegionCache {
            dir: dir.into(),
            stamp,
            start,
        }
    }

    /// The file of a region: `<dir>/<dim>/r.<rx>.<rz>.map`, or `<dir>/<dim>-top<y>/...` for a cut.
    pub fn path(&self, dim: Dimension, region: RegionPos) -> PathBuf {
        let folder = match self.start {
            ScanStart::Cut(y) => format!("{}-top{y}", dim_name(dim)),
            _ => dim_name(dim).to_string(),
        };
        self.dir
            .join(folder)
            .join(format!("r.{}.{}.map", region.x, region.z))
    }

    /// The region from its file and the file's size, or `None` when there is no usable file.
    pub fn load(&self, dim: Dimension, region: RegionPos) -> Option<(RegionColumns, u64)> {
        let bytes = std::fs::read(self.path(dim, region)).ok()?;
        let columns = decode(&bytes, &self.stamp, self.start).ok()?;
        (columns.region == region).then_some((columns, bytes.len() as u64))
    }

    /// Writes the file of `columns` through a `.tmp` file and returns its size.
    pub fn store(&self, dim: Dimension, columns: &RegionColumns) -> std::io::Result<u64> {
        let bytes = encode(columns, &self.stamp, self.start);
        write_atomic(&self.path(dim, columns.region), &bytes)?;
        Ok(bytes.len() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes into a new folder that is emptied the first `times` it comes to `when`.
    fn emptied(tag: &str, when: Done, times: u32) -> std::io::Result<()> {
        let name = format!("lumlith-map-write-{tag}-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&root);
        let path = root.join("world").join("r.0.0.map");
        let mut left = times;
        let written = write_watched(&path, b"region", |done| {
            if done == when && left > 0 {
                left -= 1;
                std::fs::remove_dir_all(&root).unwrap();
            }
        });
        if written.is_ok() {
            assert_eq!(std::fs::read(&path).unwrap(), b"region");
        }
        let _ = std::fs::remove_dir_all(&root);
        written
    }

    #[test]
    fn a_folder_removed_before_the_write_is_made_again() {
        emptied("before-write", Done::Folder, 1).unwrap();
    }

    #[test]
    fn a_file_removed_before_the_rename_is_written_again() {
        emptied("before-rename", Done::File, 1).unwrap();
    }

    #[test]
    fn two_writers_and_a_reader_do_not_disturb_each_other() {
        let name = format!("lumlith-map-write-race-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&root);
        let path = root.join("r.0.0.map");
        let versions = [vec![1u8; 100_000], vec![2u8; 70_000]];
        write_atomic(&path, &versions[0]).unwrap();
        let writing = std::sync::atomic::AtomicUsize::new(versions.len());
        std::thread::scope(|scope| {
            for bytes in &versions {
                let (path, writing) = (&path, &writing);
                scope.spawn(move || {
                    let written: std::io::Result<()> =
                        (0..200).try_for_each(|_| write_atomic(path, bytes));
                    // Counted before a failure is told, so that the reader ends.
                    writing.fetch_sub(1, Ordering::SeqCst);
                    written.unwrap();
                });
            }
            // Windows may refuse a read for a moment while the file is replaced; the cache takes
            // that as no usable file, so it is passed over here too.
            let mut whole = 0u32;
            while writing.load(Ordering::SeqCst) > 0 {
                if let Ok(read) = std::fs::read(&path) {
                    assert!(versions.contains(&read), "{} bytes", read.len());
                    whole += 1;
                }
            }
            assert!(whole > 0, "no read worked while the writers ran");
        });
        let left: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["r.0.0.map"]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn it_is_tried_only_once_more() {
        let error = emptied("twice", Done::Folder, 2).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    }
}
