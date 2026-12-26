//! Writes the NBT, region files and world folders the tests read.

// Every test file uses its own part of this.
#![allow(dead_code)]

use std::io::Write;
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::{GzEncoder, ZlibEncoder};
use java::Tag;

pub fn compound(entries: Vec<(&str, Tag)>) -> Tag {
    Tag::Compound(
        entries
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
    )
}

pub fn text(value: &str) -> Tag {
    Tag::String(value.to_owned())
}

fn type_of(tag: &Tag) -> u8 {
    match tag {
        Tag::Byte(_) => 1,
        Tag::Short(_) => 2,
        Tag::Int(_) => 3,
        Tag::Long(_) => 4,
        Tag::Float(_) => 5,
        Tag::Double(_) => 6,
        Tag::ByteArray(_) => 7,
        Tag::String(_) => 8,
        Tag::List(_) => 9,
        Tag::Compound(_) => 10,
        Tag::IntArray(_) => 11,
        Tag::LongArray(_) => 12,
    }
}

fn put_text(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(&(text.len() as u16).to_be_bytes());
    out.extend_from_slice(text.as_bytes());
}

fn put_len(out: &mut Vec<u8>, len: usize) {
    out.extend_from_slice(&(len as i32).to_be_bytes());
}

fn payload(out: &mut Vec<u8>, tag: &Tag) {
    match tag {
        Tag::Byte(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Short(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Float(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Double(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::ByteArray(v) => {
            put_len(out, v.len());
            out.extend_from_slice(v);
        }
        Tag::String(v) => put_text(out, v),
        Tag::List(items) => {
            out.push(items.first().map_or(0, type_of));
            put_len(out, items.len());
            items.iter().for_each(|i| payload(out, i));
        }
        Tag::Compound(entries) => {
            for (name, value) in entries {
                out.push(type_of(value));
                put_text(out, name);
                payload(out, value);
            }
            out.push(0);
        }
        Tag::IntArray(v) => {
            put_len(out, v.len());
            v.iter()
                .for_each(|n| out.extend_from_slice(&n.to_be_bytes()));
        }
        Tag::LongArray(v) => {
            put_len(out, v.len());
            v.iter()
                .for_each(|n| out.extend_from_slice(&n.to_be_bytes()));
        }
    }
}

/// A root compound with an empty name.
pub fn nbt(root: &Tag) -> Vec<u8> {
    let mut out = vec![type_of(root), 0, 0];
    payload(&mut out, root);
    out
}

/// Packs values low bits first; `spanning` values run on across longs.
pub fn pack(values: &[u16], bits: usize, spanning: bool) -> Vec<i64> {
    let mut longs = Vec::<u64>::new();
    let mut bit = 0;
    for &value in values {
        if !spanning && bit % 64 + bits > 64 {
            bit += 64 - bit % 64;
        }
        for i in 0..bits {
            if (bit + i) / 64 >= longs.len() {
                longs.push(0);
            }
            longs[(bit + i) / 64] |= u64::from(value >> i & 1) << ((bit + i) % 64);
        }
        bit += bits;
    }
    longs.into_iter().map(|l| l as i64).collect()
}

/// Packs `data` as the region compression `kind` (LZ4 as one stored block).
pub fn compress(kind: u8, data: &[u8]) -> Vec<u8> {
    match kind {
        1 => {
            let mut e = GzEncoder::new(Vec::new(), Compression::default());
            e.write_all(data).unwrap();
            e.finish().unwrap()
        }
        2 => {
            let mut e = ZlibEncoder::new(Vec::new(), Compression::default());
            e.write_all(data).unwrap();
            e.finish().unwrap()
        }
        4 => {
            let block = |out: &mut Vec<u8>, data: &[u8]| {
                out.extend_from_slice(b"LZ4Block");
                out.push(0x10);
                out.extend_from_slice(&(data.len() as u32).to_le_bytes());
                out.extend_from_slice(&(data.len() as u32).to_le_bytes());
                out.extend_from_slice(&[0; 4]);
                out.extend_from_slice(data);
            };
            let mut out = Vec::new();
            data.chunks(100).for_each(|part| block(&mut out, part));
            block(&mut out, &[]);
            out
        }
        _ => data.to_vec(),
    }
}

/// A chunk to be written: position, compression byte and unpacked data.
pub struct Stored {
    pub x: i32,
    pub z: i32,
    pub compression: u8,
    pub data: Vec<u8>,
}

impl Stored {
    pub fn new(x: i32, z: i32, root: &Tag) -> Stored {
        Stored {
            x,
            z,
            compression: 2,
            data: nbt(root),
        }
    }
}

/// Writes region `r.0.0.mca` or the one the first chunk lies in.
pub fn write_region(folder: &Path, chunks: &[Stored]) -> PathBuf {
    std::fs::create_dir_all(folder).unwrap();
    let (rx, rz) = (chunks[0].x.div_euclid(32), chunks[0].z.div_euclid(32));
    let mut file = vec![0u8; 8192];
    for chunk in chunks {
        let slot = (chunk.z.rem_euclid(32) * 32 + chunk.x.rem_euclid(32)) as usize;
        let mut body = compress(chunk.compression & 0x7F, &chunk.data);
        if chunk.compression & 0x80 != 0 {
            let outside = folder.join(format!("c.{}.{}.mcc", chunk.x, chunk.z));
            std::fs::write(outside, &body).unwrap();
            body.clear();
        }
        let offset = file.len() / 4096;
        file.extend_from_slice(&(body.len() as u32 + 1).to_be_bytes());
        file.push(chunk.compression);
        file.extend_from_slice(&body);
        file.resize(file.len().next_multiple_of(4096), 0);
        let sectors = file.len() / 4096 - offset;
        let location = ((offset as u32) << 8) | sectors as u32;
        file[slot * 4..slot * 4 + 4].copy_from_slice(&location.to_be_bytes());
        file[4096 + slot * 4 + 3] = 1;
    }
    let path = folder.join(format!("r.{rx}.{rz}.mca"));
    std::fs::write(&path, file).unwrap();
    path
}

/// A temporary folder, removed when dropped.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(tag: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("lumlith-java-{tag}-{}", std::process::id()));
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

pub fn write_level(world: &Path, data: Vec<(&str, Tag)>) {
    std::fs::create_dir_all(world).unwrap();
    let root = compound(vec![("Data", compound(data))]);
    std::fs::write(world.join("level.dat"), compress(1, &nbt(&root))).unwrap();
}

/// A palette entry.
pub fn block(name: &str, properties: &[(&str, &str)]) -> Tag {
    let mut entries = vec![("Name", text(name))];
    if !properties.is_empty() {
        let properties = properties.iter().map(|(k, v)| (*k, text(v))).collect();
        entries.push(("Properties", compound(properties)));
    }
    compound(entries)
}

/// A section of the form from 1.18 on.
pub fn section(y: i8, palette: Vec<Tag>, data: Option<Vec<i64>>) -> Tag {
    let mut states = vec![("palette", Tag::List(palette))];
    states.extend(data.map(|d| ("data", Tag::LongArray(d))));
    compound(vec![
        ("Y", Tag::Byte(y)),
        ("block_states", compound(states)),
    ])
}

/// A finished chunk from 1.18 on.
pub fn chunk(sections: Vec<Tag>) -> Tag {
    compound(vec![
        ("DataVersion", Tag::Int(3000)),
        ("Status", text("minecraft:full")),
        ("sections", Tag::List(sections)),
    ])
}

/// A finished chunk up to 1.17, with `extra` in `Level`.
pub fn old_chunk(version: i32, sections: Vec<Tag>, extra: Vec<(&str, Tag)>) -> Tag {
    let mut level = vec![("Status", text("full")), ("Sections", Tag::List(sections))];
    level.extend(extra);
    compound(vec![
        ("DataVersion", Tag::Int(version)),
        ("Level", compound(level)),
    ])
}
