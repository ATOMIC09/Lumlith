//! Test-only writers for varints, log framing, blocks and tiny tables.

use std::io::Write;

use flate2::Compression;
use flate2::write::DeflateEncoder;

/// Appends a varint.
pub fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8 & 0x7f) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// Appends a length-prefixed byte string.
pub fn put_bytes(out: &mut Vec<u8>, b: &[u8]) {
    put_varint(out, b.len() as u64);
    out.extend_from_slice(b);
}

/// Frames records into a log file, splitting them over 32 KiB blocks.
pub fn write_log(records: &[Vec<u8>]) -> Vec<u8> {
    const BLOCK: usize = 32768;
    let mut out = Vec::new();
    for rec in records {
        let mut rest = &rec[..];
        let mut first = true;
        loop {
            let left = BLOCK - out.len() % BLOCK;
            if left < 7 {
                out.extend(std::iter::repeat_n(0u8, left));
                continue;
            }
            let avail = left - 7;
            let take = rest.len().min(avail);
            let last = take == rest.len();
            let kind: u8 = match (first, last) {
                (true, true) => 1,
                (true, false) => 2,
                (false, false) => 3,
                (false, true) => 4,
            };
            out.extend_from_slice(&[0; 4]);
            out.extend_from_slice(&(take as u16).to_le_bytes());
            out.push(kind);
            out.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
            first = false;
            if last {
                break;
            }
        }
    }
    out
}

/// Builds a write batch. Each operation is (kind, key, value); the value
/// is ignored for a delete (kind 0).
pub fn build_batch(first: u64, ops: &[(u8, &[u8], &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&first.to_le_bytes());
    out.extend_from_slice(&(ops.len() as u32).to_le_bytes());
    for (kind, key, value) in ops {
        out.push(*kind);
        put_bytes(&mut out, key);
        if *kind == 1 {
            put_bytes(&mut out, value);
        }
    }
    out
}

/// Block entries: (full key, value).
pub type Entries = Vec<(Vec<u8>, Vec<u8>)>;

/// Builds a block from (full key, value) entries, with shared-prefix keys.
pub fn build_block(entries: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut prev: &[u8] = &[];
    for (key, value) in entries {
        let shared = prev.iter().zip(key).take_while(|(a, b)| a == b).count();
        put_varint(&mut out, shared as u64);
        put_varint(&mut out, (key.len() - shared) as u64);
        put_varint(&mut out, value.len() as u64);
        out.extend_from_slice(&key[shared..]);
        out.extend_from_slice(value);
        prev = key;
    }
    // One restart point at offset 0.
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out
}

/// An internal key: user key, then sequence and kind.
pub fn internal_key(user: &[u8], sequence: u64, kind: u8) -> Vec<u8> {
    let mut k = user.to_vec();
    k.extend_from_slice(&((sequence << 8) | u64::from(kind)).to_le_bytes());
    k
}

/// Compresses block contents by type (0 none, 2 zlib, 4 raw deflate; other
/// types store the bytes as they are).
pub fn compress(block: &[u8], ctype: u8) -> Vec<u8> {
    match ctype {
        2 => {
            let mut e = flate2::write::ZlibEncoder::new(Vec::new(), Compression::default());
            e.write_all(block).unwrap();
            e.finish().unwrap()
        }
        4 => {
            let mut e = DeflateEncoder::new(Vec::new(), Compression::default());
            e.write_all(block).unwrap();
            e.finish().unwrap()
        }
        _ => block.to_vec(),
    }
}

/// Builds a table file. Each data block is a list of (internal key, value)
/// entries with its compression type.
pub fn build_table(blocks: &[(u8, Entries)]) -> Vec<u8> {
    let mut file = Vec::new();
    let mut index_entries = Vec::new();
    for (ctype, entries) in blocks {
        let data = compress(&build_block(entries), *ctype);
        let offset = file.len() as u64;
        file.extend_from_slice(&data);
        file.push(*ctype);
        file.extend_from_slice(&[0; 4]);
        let mut handle = Vec::new();
        put_varint(&mut handle, offset);
        put_varint(&mut handle, data.len() as u64);
        let last_key = entries.last().map(|e| e.0.clone()).unwrap_or_default();
        index_entries.push((last_key, handle));
    }
    let index = build_block(&index_entries);
    let index_off = file.len() as u64;
    file.extend_from_slice(&index);
    file.push(0);
    file.extend_from_slice(&[0; 4]);

    // An empty meta-index block.
    let meta = build_block(&[]);
    let meta_off = file.len() as u64;
    file.extend_from_slice(&meta);
    file.push(0);
    file.extend_from_slice(&[0; 4]);

    let mut footer = Vec::new();
    put_varint(&mut footer, meta_off);
    put_varint(&mut footer, meta.len() as u64);
    put_varint(&mut footer, index_off);
    put_varint(&mut footer, index.len() as u64);
    footer.resize(40, 0);
    footer.extend_from_slice(&[0x57, 0xfb, 0x80, 0x8b, 0x24, 0x75, 0x47, 0xdb]);
    file.extend_from_slice(&footer);
    file
}
