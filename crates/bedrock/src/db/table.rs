//! Table files (`.ldb`): sorted records in compressed blocks.

use std::io::Read;
use std::path::Path;

use flate2::read::{DeflateDecoder, ZlibDecoder};
use world::WorldError;

use super::varint::read_varint;

const FOOTER_SIZE: usize = 48;
const MAGIC: [u8; 8] = [0x57, 0xfb, 0x80, 0x8b, 0x24, 0x75, 0x47, 0xdb];
const TRAILER_SIZE: usize = 5;
/// A block that inflates to more than this is treated as damaged.
const MAX_BLOCK_SIZE: u64 = 1 << 28;

/// What a record does to its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The key is set to the value.
    Put,
    /// The key is deleted.
    Delete,
}

/// One record of a table.
#[derive(Debug, Clone, Copy)]
pub struct Record<'a> {
    /// The key without the 8-byte tail.
    pub user_key: &'a [u8],
    /// Sequence number (newer records have larger numbers).
    pub sequence: u64,
    /// Put or delete.
    pub kind: Kind,
    /// The value (empty for deletions).
    pub value: &'a [u8],
}

/// Counts from one scan of a table.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanStats {
    /// Data blocks listed in the index.
    pub blocks: u64,
    /// Data blocks that were skipped because they are damaged.
    pub bad_blocks: u64,
    /// Records passed to the callback.
    pub records: u64,
}

#[derive(Debug, Clone, Copy)]
struct BlockHandle {
    offset: u64,
    size: u64,
}

fn corrupt(msg: &str) -> WorldError {
    WorldError::Corrupt(msg.to_string())
}

/// A table file held in memory.
pub struct Table {
    bytes: Vec<u8>,
    index: BlockHandle,
}

impl Table {
    /// Reads a table file and checks its footer.
    pub fn open(path: &Path) -> Result<Table, WorldError> {
        Table::from_bytes(std::fs::read(path)?)
    }

    /// Checks the footer of table file contents.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Table, WorldError> {
        if bytes.len() < FOOTER_SIZE {
            return Err(corrupt("table is shorter than its footer"));
        }
        let footer = &bytes[bytes.len() - FOOTER_SIZE..];
        if footer[40..] != MAGIC {
            return Err(corrupt("table footer has the wrong magic"));
        }
        let handles = &footer[..40];
        let mut pos = 0;
        // The meta-index handle comes first; it is not needed.
        read_varint(handles, &mut pos)?;
        read_varint(handles, &mut pos)?;
        let index = BlockHandle {
            offset: read_varint(handles, &mut pos)?,
            size: read_varint(handles, &mut pos)?,
        };
        Ok(Table { bytes, index })
    }

    /// Returns the decoded contents of a block. Uncompressed blocks are
    /// borrowed from the file; others are inflated into `buf`.
    fn block<'a>(&'a self, h: BlockHandle, buf: &'a mut Vec<u8>) -> Result<&'a [u8], WorldError> {
        h.offset
            .checked_add(h.size)
            .and_then(|e| e.checked_add(TRAILER_SIZE as u64))
            .filter(|&e| e <= self.bytes.len() as u64 - FOOTER_SIZE as u64)
            .ok_or_else(|| corrupt("block handle is out of range"))?;
        // Both fit in usize: the checks above keep them inside the file.
        let start = h.offset as usize;
        let size = h.size as usize;
        let raw = &self.bytes[start..start + size];
        let ctype = self.bytes[start + size];
        buf.clear();
        match ctype {
            0 => Ok(raw),
            2 | 4 => {
                let read = if ctype == 2 {
                    ZlibDecoder::new(raw).take(MAX_BLOCK_SIZE).read_to_end(buf)
                } else {
                    DeflateDecoder::new(raw)
                        .take(MAX_BLOCK_SIZE)
                        .read_to_end(buf)
                };
                read.map_err(|e| WorldError::Corrupt(format!("block does not inflate: {e}")))?;
                if buf.len() as u64 >= MAX_BLOCK_SIZE {
                    return Err(corrupt("block is too large"));
                }
                Ok(&buf[..])
            }
            other => Err(WorldError::Unsupported(format!(
                "block compression type {other}"
            ))),
        }
    }

    /// Calls `f` for every record, in file order.
    ///
    /// A damaged data block is skipped and counted. A damaged footer or
    /// index block is an error.
    pub fn scan(&self, mut f: impl FnMut(Record<'_>)) -> Result<ScanStats, WorldError> {
        let mut index_buf = Vec::new();
        let index = self.block(self.index, &mut index_buf)?;
        // A handle that does not parse is kept as None: a bad data block.
        let mut handles: Vec<Option<BlockHandle>> = Vec::new();
        parse_block(index, |_, value| {
            let mut pos = 0;
            let h = (|| {
                let offset = read_varint(value, &mut pos).ok()?;
                let size = read_varint(value, &mut pos).ok()?;
                Some(BlockHandle { offset, size })
            })();
            handles.push(h);
            Ok(())
        })?;

        let mut stats = ScanStats::default();
        let mut buf = Vec::new();
        for handle in handles {
            stats.blocks += 1;
            let Some(handle) = handle else {
                stats.bad_blocks += 1;
                continue;
            };
            let data = match self.block(handle, &mut buf) {
                Ok(d) => d,
                Err(_) => {
                    stats.bad_blocks += 1;
                    continue;
                }
            };
            // Check the whole block first, so a damaged block gives no records.
            let checked = parse_block(data, |key, _| {
                if key.len() < 8 || key[key.len() - 8] > 1 {
                    return Err(corrupt("bad internal key"));
                }
                Ok(())
            });
            if checked.is_err() {
                stats.bad_blocks += 1;
                continue;
            }
            let emitted = parse_block(data, |key, value| {
                let (user_key, tail) = key.split_at(key.len() - 8);
                let mut t = [0u8; 8];
                t.copy_from_slice(tail);
                let tail = u64::from_le_bytes(t);
                let kind = if tail & 0xff == 1 {
                    Kind::Put
                } else {
                    Kind::Delete
                };
                f(Record {
                    user_key,
                    sequence: tail >> 8,
                    kind,
                    value,
                });
                stats.records += 1;
                Ok(())
            });
            debug_assert!(emitted.is_ok());
        }
        Ok(stats)
    }
}

/// Walks the entries of a decoded block, calling `f(full key, value)`.
fn parse_block(
    data: &[u8],
    mut f: impl FnMut(&[u8], &[u8]) -> Result<(), WorldError>,
) -> Result<(), WorldError> {
    if data.len() < 4 {
        return Err(corrupt("block is too short"));
    }
    let n = u32::from_le_bytes([
        data[data.len() - 4],
        data[data.len() - 3],
        data[data.len() - 2],
        data[data.len() - 1],
    ]) as usize;
    let entries_end = n
        .checked_mul(4)
        .and_then(|r| r.checked_add(4))
        .and_then(|r| data.len().checked_sub(r))
        .ok_or_else(|| corrupt("block restart array does not fit"))?;
    let entries = &data[..entries_end];

    let mut key: Vec<u8> = Vec::new();
    let mut pos = 0;
    while pos < entries.len() {
        let shared = read_varint(entries, &mut pos)?;
        let unshared = read_varint(entries, &mut pos)?;
        let value_len = read_varint(entries, &mut pos)?;
        let left = (entries.len() - pos) as u64;
        if shared > key.len() as u64 || unshared > left || value_len > left - unshared {
            return Err(corrupt("block entry does not fit"));
        }
        let (shared, unshared, value_len) =
            (shared as usize, unshared as usize, value_len as usize);
        key.truncate(shared);
        key.extend_from_slice(&entries[pos..pos + unshared]);
        pos += unshared;
        let value = &entries[pos..pos + value_len];
        pos += value_len;
        f(&key, value)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::testutil::{Entries, build_table, internal_key};

    fn block_a() -> Entries {
        vec![
            (internal_key(b"apple", 5, 1), b"red".to_vec()),
            (internal_key(b"apricot", 6, 1), b"orange".to_vec()),
            (internal_key(b"apricot", 4, 0), Vec::new()),
            (internal_key(b"avocado", 1 << 40, 1), vec![7; 300]),
        ]
    }

    fn block_b() -> Entries {
        vec![
            (internal_key(b"banana", 9, 1), b"yellow".to_vec()),
            (internal_key(b"bananas", 10, 0), Vec::new()),
            (internal_key(b"cherry", 11, 1), b"dark".to_vec()),
        ]
    }

    #[derive(Debug, PartialEq)]
    struct Owned(Vec<u8>, u64, Kind, Vec<u8>);

    fn collect(t: &Table) -> (Vec<Owned>, ScanStats) {
        let mut out = Vec::new();
        let stats = t
            .scan(|r| {
                out.push(Owned(
                    r.user_key.to_vec(),
                    r.sequence,
                    r.kind,
                    r.value.to_vec(),
                ))
            })
            .unwrap();
        (out, stats)
    }

    #[test]
    fn two_blocks_every_field() {
        let file = build_table(&[(0, block_a()), (4, block_b())]);
        let t = Table::from_bytes(file).unwrap();
        let (recs, stats) = collect(&t);
        assert_eq!(
            stats,
            ScanStats {
                blocks: 2,
                bad_blocks: 0,
                records: 7
            }
        );
        let expected = vec![
            Owned(b"apple".to_vec(), 5, Kind::Put, b"red".to_vec()),
            Owned(b"apricot".to_vec(), 6, Kind::Put, b"orange".to_vec()),
            Owned(b"apricot".to_vec(), 4, Kind::Delete, Vec::new()),
            Owned(b"avocado".to_vec(), 1 << 40, Kind::Put, vec![7; 300]),
            Owned(b"banana".to_vec(), 9, Kind::Put, b"yellow".to_vec()),
            Owned(b"bananas".to_vec(), 10, Kind::Delete, Vec::new()),
            Owned(b"cherry".to_vec(), 11, Kind::Put, b"dark".to_vec()),
        ];
        assert_eq!(recs, expected);
    }

    #[test]
    fn zlib_block() {
        let t = Table::from_bytes(build_table(&[(2, block_a())])).unwrap();
        let (recs, stats) = collect(&t);
        assert_eq!(recs.len(), 4);
        assert_eq!(stats.bad_blocks, 0);
    }

    #[test]
    fn unknown_compression_is_a_bad_block() {
        let file = build_table(&[(3, block_a()), (4, block_b())]);
        let t = Table::from_bytes(file).unwrap();
        let (recs, stats) = collect(&t);
        assert_eq!(
            stats,
            ScanStats {
                blocks: 2,
                bad_blocks: 1,
                records: 3
            }
        );
        assert_eq!(recs[0].0, b"banana");
    }

    #[test]
    fn bad_internal_key_gives_no_records_from_block() {
        let mut bad = block_a();
        bad.push((b"short".to_vec(), Vec::new()));
        let t = Table::from_bytes(build_table(&[(0, bad), (0, block_b())])).unwrap();
        let (recs, stats) = collect(&t);
        assert_eq!(stats.bad_blocks, 1);
        assert_eq!(recs.len(), 3);
        let bad_kind = vec![(internal_key(b"x", 1, 2), Vec::new())];
        let t = Table::from_bytes(build_table(&[(0, bad_kind)])).unwrap();
        assert_eq!(collect(&t).1.bad_blocks, 1);
    }

    #[test]
    fn bad_footer() {
        assert!(Table::from_bytes(vec![0; 10]).is_err());
        let mut file = build_table(&[(0, block_a())]);
        let n = file.len();
        file[n - 1] ^= 1;
        assert!(Table::from_bytes(file).is_err());
    }

    #[test]
    fn truncating_never_panics() {
        let file = build_table(&[(0, block_a()), (4, block_b()), (2, block_a())]);
        for len in 0..=file.len() {
            if let Ok(t) = Table::from_bytes(file[..len].to_vec()) {
                let _ = t.scan(|_| {});
            }
        }
        // Damage every byte once too.
        for i in 0..file.len() {
            let mut damaged = file.clone();
            damaged[i] ^= 0xff;
            if let Ok(t) = Table::from_bytes(damaged) {
                let _ = t.scan(|_| {});
            }
        }
    }
}
