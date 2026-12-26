//! Small archives and pictures for the tests, built in code.

use std::io::Write;
use std::path::{Path, PathBuf};

use flate2::write::{DeflateEncoder, ZlibEncoder};
use flate2::{Compression, Crc};

/// A folder of its own for one test, removed afterwards.
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(name: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!("lumlith-java-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Repeatable noise (xorshift); the seed must not be 0.
pub(crate) struct Rng(pub u64);

impl Rng {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub(crate) fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| (self.next() >> 24) as u8).collect()
    }
}

/// The data as a raw deflate stream.
pub(crate) fn deflate(data: &[u8]) -> Vec<u8> {
    let mut packer = DeflateEncoder::new(Vec::new(), Compression::default());
    packer.write_all(data).unwrap();
    packer.finish().unwrap()
}

/// The CRC-32 checksum of the bytes.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.update(bytes);
    crc.sum()
}

/// One entry of a test archive.
pub(crate) struct Entry {
    pub name: String,
    pub data: Vec<u8>,
    pub deflated: bool,
    /// An unpacked size to write instead of the true one.
    pub claimed_size: Option<u32>,
    /// Packed bytes to write instead of the true ones.
    pub packed: Option<Vec<u8>>,
}

impl Entry {
    pub(crate) fn stored(name: &str, data: &[u8]) -> Entry {
        Entry {
            name: name.to_string(),
            data: data.to_vec(),
            deflated: false,
            claimed_size: None,
            packed: None,
        }
    }

    pub(crate) fn deflated(name: &str, data: &[u8]) -> Entry {
        Entry {
            deflated: true,
            ..Entry::stored(name, data)
        }
    }
}

/// A zip archive of the entries.
pub(crate) fn archive(entries: &[Entry]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut table = Vec::new();
    for e in entries {
        let packed = match &e.packed {
            Some(packed) => packed.clone(),
            None if e.deflated => deflate(&e.data),
            None => e.data.clone(),
        };
        // The fields both headers share, from the flags to the length of the extra part.
        let mut shared = Vec::new();
        shared.extend(0u16.to_le_bytes());
        shared.extend(if e.deflated { 8u16 } else { 0 }.to_le_bytes());
        shared.extend([0; 4]);
        shared.extend(crc32(&e.data).to_le_bytes());
        shared.extend((packed.len() as u32).to_le_bytes());
        let size = e.claimed_size.unwrap_or(e.data.len() as u32);
        shared.extend(size.to_le_bytes());
        shared.extend((e.name.len() as u16).to_le_bytes());
        shared.extend(0u16.to_le_bytes());

        let offset = out.len() as u32;
        out.extend(b"PK\x03\x04\x14\0");
        out.extend(&shared);
        out.extend(e.name.bytes());
        out.extend(packed);

        table.extend(b"PK\x01\x02\x14\0\x14\0");
        table.extend(&shared);
        table.extend([0; 10]);
        table.extend(offset.to_le_bytes());
        table.extend(e.name.bytes());
    }
    let (start, len) = (out.len() as u32, table.len() as u32);
    out.extend(table);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend(len.to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0; 2]);
    out
}

/// The content of a `version.json`.
pub(crate) fn version_json(id: &str, data_version: u32, stable: bool) -> Vec<u8> {
    serde_json::json!({"id": id, "world_version": data_version, "stable": stable})
        .to_string()
        .into_bytes()
}

/// Puts a jar with only a `version.json` into `game/versions/<folder>`.
pub(crate) fn install(game: &Path, folder: &str, id: &str, data_version: u32, stable: bool) {
    let dir = game.join("versions").join(folder);
    std::fs::create_dir_all(&dir).unwrap();
    let json = Entry::deflated("version.json", &version_json(id, data_version, stable));
    std::fs::write(dir.join(format!("{folder}.jar")), archive(&[json])).unwrap();
}

/// A PNG file of RGBA pixels.
pub(crate) fn rgba_png(width: u32, height: u32, pixels: &[[u8; 4]]) -> Vec<u8> {
    let image = blocks::image::RgbaImage {
        width,
        height,
        pixels: pixels.concat(),
    };
    image.encode_png().unwrap()
}

/// A PNG file one row high with a palette of two colours and one bit per pixel.
pub(crate) fn palette_png(palette: &[[u8; 3]; 2], bits: &[u8]) -> Vec<u8> {
    // `bits` holds 0 or anything else for each pixel; two pixels are written.
    let row = bits
        .iter()
        .enumerate()
        .fold(0u8, |b, (i, &p)| b | u8::from(p != 0) << (7 - i));
    let data = [0, row];
    let mut packer = ZlibEncoder::new(Vec::new(), Compression::default());
    packer.write_all(&data).unwrap();
    let zlib = packer.finish().unwrap();

    let mut header = Vec::new();
    header.extend((bits.len() as u32).to_be_bytes());
    header.extend(1u32.to_be_bytes());
    header.extend([1, 3, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, body) in [
        (b"IHDR", header),
        (b"PLTE", palette.concat()),
        (b"IDAT", zlib),
        (b"IEND", Vec::new()),
    ] {
        out.extend((body.len() as u32).to_be_bytes());
        let mut chunk = kind.to_vec();
        chunk.extend(body);
        out.extend(&chunk);
        out.extend(crc32(&chunk).to_be_bytes());
    }
    out
}
