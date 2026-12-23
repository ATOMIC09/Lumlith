//! The icon cache: the icons made for models, kept in one file so that a second run reads them
//! instead of tracing them again.
//!
//! File: the magic, the format version, the length and the FNV-1a checksum of the payload, then
//! the payload, compressed. A file that does not fit (other magic or version, a bad checksum,
//! anything that does not parse) is ignored and rewritten.
//!
//! The key of an icon is a 64-bit FNV-1a hash of everything the icon is made from, see
//! [`icon_key`].

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;

use blocks::surface::TintColours;
use blocks::{Medium, Model, ModelFace, ModelId, Registry, Shape, Tint};
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use trace::{Icon, IconLevel, IconTerm, SplitIcon, Vary};

/// The first bytes of the file.
const MAGIC: &[u8; 8] = b"CRICONS\0";
/// The layout of the file; change it whenever the layout changes.
const FORMAT_VERSION: u32 = 6;
/// The version of the icon maker; it is part of every key, so change it whenever the tracer or
/// the icon code changes what an icon looks like.
pub const ICON_MAKER_VERSION: u32 = 1;
/// The most bytes a payload may unpack to; a guard against damaged files.
const MAX_PAYLOAD: u64 = 1 << 30;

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

/// The icons of a world folder, loaded from and saved to one file.
pub struct IconCache {
    path: PathBuf,
    entries: HashMap<u64, Cached>,
    /// True when icons were made since the file was read or written.
    dirty: bool,
    /// Icons found in the cache.
    pub cached: usize,
    /// Icons made and stored.
    pub made: usize,
}

impl IconCache {
    /// The cache in the file `path`; an empty one when the file is missing or unusable.
    pub fn open(path: impl Into<PathBuf>) -> IconCache {
        let path = path.into();
        let entries = std::fs::read(&path)
            .ok()
            .and_then(|b| decode(&b).ok())
            .unwrap_or_default();
        IconCache {
            path,
            entries,
            dirty: false,
            cached: 0,
            made: 0,
        }
    }

    /// The plain icon under `key`.
    pub fn plain(&mut self, key: u64) -> Option<Icon> {
        match self.entries.get(&key) {
            Some(Cached::Plain(i)) => {
                self.cached += 1;
                Some(i.clone())
            }
            _ => None,
        }
    }

    /// The split icons under `key`.
    pub fn split(&mut self, key: u64) -> Option<Vec<SplitIcon>> {
        match self.entries.get(&key) {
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
        self.dirty = true;
        self.entries.insert(key, value);
    }

    /// The number of icons held.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when no icon is held.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Writes the file when icons were made since it was read or written; returns its size, or 0 when
    /// nothing was written.
    pub fn save(&mut self) -> std::io::Result<u64> {
        if !self.dirty {
            return Ok(0);
        }
        let bytes = encode(&self.entries);
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut tmp = self.path.clone().into_os_string();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        std::fs::write(&tmp, &bytes)?;
        std::fs::rename(&tmp, &self.path)?;
        // What is on disk is now what is held.
        self.dirty = false;
        Ok(bytes.len() as u64)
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
            | u8::from(icon.tilted) << 3,
    );
    put_f32(out, icon.top);
    put_f32(out, icon.cover);
}

fn vary_byte(v: Vary) -> u8 {
    Vary::ALL.iter().position(|&k| k == v).expect("a kind") as u8
}

/// The payload of `entries`, in key order so that the same icons give the same bytes.
fn payload(entries: &HashMap<u64, Cached>) -> Vec<u8> {
    let mut keys: Vec<u64> = entries.keys().copied().collect();
    keys.sort_unstable();
    let mut out = Vec::new();
    put_u32(&mut out, keys.len() as u32);
    for k in keys {
        out.extend_from_slice(&k.to_le_bytes());
        match &entries[&k] {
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

/// The bytes of the file for `entries`.
fn encode(entries: &HashMap<u64, Cached>) -> Vec<u8> {
    let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
    z.write_all(&payload(entries)).expect("writes to memory");
    let packed = z.finish().expect("writes to memory");
    let mut out = Vec::with_capacity(packed.len() + 32);
    out.extend_from_slice(MAGIC);
    put_u32(&mut out, FORMAT_VERSION);
    out.extend_from_slice(&(packed.len() as u64).to_le_bytes());
    out.extend_from_slice(&fnv(&packed).to_le_bytes());
    out.extend_from_slice(&packed);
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
            top: self.f32()?,
            cover: self.f32()?,
        })
    }
}

/// The entries of a file's bytes.
fn decode(bytes: &[u8]) -> Result<HashMap<u64, Cached>, String> {
    let mut head = Reader { bytes, at: 0 };
    if head.take(MAGIC.len())? != MAGIC {
        return Err("not an icon cache".to_string());
    }
    if head.u32()? != FORMAT_VERSION {
        return Err("another format version".to_string());
    }
    let len = head.u64()?;
    let sum = head.u64()?;
    let packed = &bytes[head.at..];
    if packed.len() as u64 != len || fnv(packed) != sum {
        return Err("bad length or checksum".to_string());
    }
    let mut data = Vec::new();
    ZlibDecoder::new(packed)
        .take(MAX_PAYLOAD)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    let mut r = Reader {
        bytes: &data,
        at: 0,
    };
    let n = r.count(9)?;
    let mut entries = HashMap::with_capacity(n);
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
        entries.insert(key, value);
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
        let mut m = HashMap::new();
        m.insert(1, c.clone());
        payload(&m)
    }

    #[test]
    fn icons_round_trip_bit_for_bit() {
        let mut entries = HashMap::new();
        entries.insert(7, Cached::Plain(icon(1.0)));
        entries.insert(9, Cached::Split(vec![split(), SplitIcon::plain(icon(2.0))]));
        let back = decode(&encode(&entries)).unwrap();
        assert_eq!(back.len(), 2);
        for (k, v) in &entries {
            assert_eq!(bits(&back[k]), bits(v));
        }
        assert_eq!(back[&7], entries[&7]);
        assert_eq!(encode(&back), encode(&entries));
    }

    #[test]
    fn a_damaged_file_is_ignored() {
        let mut entries = HashMap::new();
        entries.insert(7, Cached::Plain(icon(1.0)));
        let good = encode(&entries);
        let mut flipped = good.clone();
        *flipped.last_mut().unwrap() ^= 1;
        assert!(decode(&flipped).is_err());
        let mut old = good.clone();
        old[MAGIC.len()] ^= 1;
        assert!(decode(&old).is_err());
        assert!(decode(&good[..good.len() - 3]).is_err());
        assert!(decode(b"junk").is_err());

        let dir = std::env::temp_dir().join(format!("chunkray-icons-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("icons.bin");
        std::fs::write(&path, &flipped).unwrap();
        let mut cache = IconCache::open(&path);
        assert!(cache.is_empty());
        cache.put(5, Cached::Plain(icon(1.0)));
        cache.save().unwrap();
        assert_eq!(IconCache::open(&path).len(), 1);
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
