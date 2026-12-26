//! A reader of zip archives (a jar is one) that keeps only the wanted entries, still packed.
//!
//! Stored and deflated entries are read; archives in several parts, of the 64-bit kind or
//! encrypted are refused.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use flate2::{Crc, Decompress, FlushDecompress, Status};

/// Entries larger than this, packed or not, are refused.
const MAX_ENTRY: u64 = 64 << 20;
/// The end record of an archive without its comment, and the longest comment there can be.
const END_LEN: usize = 22;
const MAX_COMMENT: usize = 0xffff;
const CENTRAL_LEN: usize = 46;
const LOCAL_LEN: usize = 30;

/// Why an archive or one of its entries cannot be read.
#[derive(Debug)]
pub enum Error {
    /// The file could not be read.
    Io(io::Error),
    /// There is no entry of this name.
    Missing(String),
    /// The content is damaged or of a kind that is not read.
    Bad(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Missing(name) => write!(f, "there is no {name}"),
            Error::Bad(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        Error::Io(e)
    }
}

fn bad(what: impl Into<String>) -> Error {
    Error::Bad(what.into())
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Where a wanted entry lies, as the table at the end of the file says.
struct Listed {
    name: String,
    method: u16,
    crc: u32,
    packed: u64,
    size: u64,
    offset: u64,
}

struct Entry {
    method: u16,
    crc: u32,
    size: usize,
    packed: Range<usize>,
}

/// The wanted entries of a zip archive, held in memory as packed.
pub struct Archive {
    entries: BTreeMap<String, Entry>,
    data: Vec<u8>,
}

impl Archive {
    /// Reads the entries of the archive at `path` whose names `wanted` accepts.
    pub fn open(path: &Path, wanted: impl Fn(&str) -> bool) -> Result<Archive, Error> {
        let file = File::open(path)?;
        let file_len = file.metadata()?.len();
        Archive::read_from(file, file_len, wanted)
    }

    /// As [`Archive::open`], from any source of `file_len` bytes.
    fn read_from(
        mut file: impl Read + Seek,
        file_len: u64,
        wanted: impl Fn(&str) -> bool,
    ) -> Result<Archive, Error> {
        let (mut listed, table_start) = read_table(&mut file, file_len, &wanted)?;
        // Entries that do not overlap cannot add up to more than the file.
        let total = listed.iter().try_fold(0u64, |sum, l| {
            sum.checked_add(l.packed).filter(|&s| s <= file_len)
        });
        let total = total.ok_or_else(|| bad("the entries are larger than the archive"))?;

        // In the order of the file, so that reading is one pass with short skips.
        listed.sort_by_key(|l| l.offset);
        file.seek(SeekFrom::Start(0))?;
        let mut reader = BufReader::with_capacity(1 << 18, file);
        let mut at = 0u64;
        let mut data = Vec::with_capacity(total as usize);
        let mut entries = BTreeMap::new();
        for l in listed {
            let mut header = [0u8; LOCAL_LEN];
            if l.offset + LOCAL_LEN as u64 > table_start {
                return Err(bad(format!("{} lies outside the archive", l.name)));
            }
            reader.seek_relative(l.offset as i64 - at as i64)?;
            reader.read_exact(&mut header)?;
            if u32_at(&header, 0) != 0x0403_4b50 {
                return Err(bad(format!("{} has no header", l.name)));
            }
            let skip = u64::from(u16_at(&header, 26)) + u64::from(u16_at(&header, 28));
            at = l.offset + LOCAL_LEN as u64 + skip;
            if at + l.packed > table_start {
                return Err(bad(format!("{} is cut short", l.name)));
            }
            reader.seek_relative(skip as i64)?;
            let start = data.len();
            data.resize(start + l.packed as usize, 0);
            reader.read_exact(&mut data[start..])?;
            at += l.packed;
            let entry = Entry {
                method: l.method,
                crc: l.crc,
                size: l.size as usize,
                packed: start..data.len(),
            };
            entries.insert(l.name, entry);
        }
        Ok(Archive { entries, data })
    }

    /// The names of the entries held, in order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    /// The names that start with `prefix`, in order.
    pub fn names_under<'a>(&'a self, prefix: &str) -> impl Iterator<Item = &'a str> + use<'a> {
        let prefix = prefix.to_string();
        self.entries
            .range(prefix.clone()..)
            .map(|(name, _)| name.as_str())
            .take_while(move |name| name.starts_with(&prefix))
    }

    /// True when the entry is held.
    pub fn contains(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    /// The bytes of memory the packed entries take.
    pub fn packed_len(&self) -> usize {
        self.data.len()
    }

    /// The unpacked content of an entry.
    pub fn read(&self, name: &str) -> Result<Vec<u8>, Error> {
        let entry = self
            .entries
            .get(name)
            .ok_or_else(|| Error::Missing(name.to_string()))?;
        let packed = &self.data[entry.packed.clone()];
        let out = match entry.method {
            0 => packed.to_vec(),
            8 => inflate(packed, entry.size).map_err(|e| bad(format!("{name}: {e}")))?,
            m => return Err(bad(format!("{name} is packed by the unknown method {m}"))),
        };
        if out.len() != entry.size || crc32(&out) != entry.crc {
            return Err(bad(format!("{name} is damaged")));
        }
        Ok(out)
    }
}

/// The wanted entries of the table of contents, and where the table starts.
fn read_table(
    file: &mut (impl Read + Seek),
    file_len: u64,
    wanted: &impl Fn(&str) -> bool,
) -> Result<(Vec<Listed>, u64), Error> {
    let tail_len = file_len.min((END_LEN + MAX_COMMENT) as u64) as usize;
    let tail_start = file_len - tail_len as u64;
    let mut tail = vec![0u8; tail_len];
    file.seek(SeekFrom::Start(tail_start))?;
    file.read_exact(&mut tail)?;
    // The last signature whose comment reaches exactly to the end of the file.
    let end = (0..=tail_len.saturating_sub(END_LEN))
        .rev()
        .find(|&i| {
            tail_len >= END_LEN
                && u32_at(&tail, i) == 0x0605_4b50
                && i + END_LEN + usize::from(u16_at(&tail, i + 20)) == tail_len
        })
        .ok_or_else(|| bad("not a zip archive, or cut short"))?;
    let record = &tail[end..];
    let count = u16_at(record, 10);
    let table_len = u32_at(record, 12);
    let table_start = u32_at(record, 16);
    if count == 0xffff || table_len == u32::MAX || table_start == u32::MAX {
        return Err(bad("a 64-bit zip archive is not read"));
    }
    if u16_at(record, 4) != 0 || u16_at(record, 6) != 0 || u16_at(record, 8) != count {
        return Err(bad("an archive in several parts is not read"));
    }
    let (table_start, table_len) = (u64::from(table_start), u64::from(table_len));
    if table_start + table_len > tail_start + end as u64 {
        return Err(bad("the table of the archive lies outside it"));
    }
    let mut table = vec![0u8; table_len as usize];
    file.seek(SeekFrom::Start(table_start))?;
    file.read_exact(&mut table)?;

    let mut listed = Vec::new();
    let mut rest = table.as_slice();
    for _ in 0..count {
        let damaged = || bad("the table of the archive is damaged");
        if rest.len() < CENTRAL_LEN || u32_at(rest, 0) != 0x0201_4b50 {
            return Err(damaged());
        }
        let name_len = usize::from(u16_at(rest, 28));
        let record_len =
            CENTRAL_LEN + name_len + usize::from(u16_at(rest, 30)) + usize::from(u16_at(rest, 32));
        if rest.len() < record_len {
            return Err(damaged());
        }
        let name = String::from_utf8_lossy(&rest[CENTRAL_LEN..CENTRAL_LEN + name_len]);
        // A name ending in `/` is a folder.
        if !name.ends_with('/') && wanted(&name) {
            let entry = Listed {
                method: u16_at(rest, 10),
                crc: u32_at(rest, 16),
                packed: u64::from(u32_at(rest, 20)),
                size: u64::from(u32_at(rest, 24)),
                offset: u64::from(u32_at(rest, 42)),
                name: name.into_owned(),
            };
            if u16_at(rest, 8) & 1 != 0 {
                return Err(bad(format!("{} is encrypted", entry.name)));
            }
            if entry.packed > MAX_ENTRY || entry.size > MAX_ENTRY {
                return Err(bad(format!("{} is too large", entry.name)));
            }
            listed.push(entry);
        }
        rest = &rest[record_len..];
    }
    Ok((listed, table_start))
}

/// Unpacks a raw deflate stream that must fill `packed` and give exactly `size` bytes.
fn inflate(packed: &[u8], size: usize) -> Result<Vec<u8>, &'static str> {
    let mut stream = Decompress::new(false);
    // The size is only what the table claims, so the output grows as data really comes.
    let mut out = Vec::new();
    let mut chunk = [0u8; 1 << 15];
    loop {
        // One byte more than the size is enough to notice a stream that runs on.
        let room = (size + 1 - out.len()).min(chunk.len());
        let (read, written) = (stream.total_in(), stream.total_out());
        let status = stream
            .decompress(
                &packed[read as usize..],
                &mut chunk[..room],
                FlushDecompress::None,
            )
            .map_err(|_| "the packed data is damaged")?;
        out.extend_from_slice(&chunk[..(stream.total_out() - written) as usize]);
        if out.len() > size {
            return Err("the packed data is longer than it says");
        }
        if status == Status::StreamEnd {
            break;
        }
        if (stream.total_in(), stream.total_out()) == (read, written) {
            return Err("the packed data is cut short");
        }
    }
    if out.len() != size || stream.total_in() as usize != packed.len() {
        return Err("the packed data does not have the length it says");
    }
    Ok(out)
}

/// The CRC-32 checksum a zip archive records for each entry.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.update(bytes);
    crc.sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Entry as E, Rng, TempDir, archive};
    use std::io::Cursor;

    fn open_bytes(bytes: &[u8]) -> Result<Archive, Error> {
        Archive::read_from(Cursor::new(bytes), bytes.len() as u64, |name| {
            !name.starts_with("skip/")
        })
    }

    fn sample() -> Vec<u8> {
        archive(&[
            E::stored("a/plain.txt", b"hello"),
            E::deflated("a/packed.txt", &b"again and again ".repeat(50)),
            E::stored("a/folder/", b""),
            E::stored("skip/program.class", b"code"),
            E::stored("b.txt", b""),
        ])
    }

    #[test]
    fn stored_and_deflated_entries() {
        // Through a file once; the other tests read from memory.
        let dir = TempDir::new("entries");
        let path = dir.path().join("a.zip");
        std::fs::write(&path, sample()).unwrap();
        let zip = Archive::open(&path, |name| !name.starts_with("skip/")).unwrap();
        assert_eq!(
            zip.names().collect::<Vec<_>>(),
            ["a/packed.txt", "a/plain.txt", "b.txt"]
        );
        assert_eq!(zip.names_under("a/").count(), 2);
        assert!(zip.contains("b.txt") && !zip.contains("skip/program.class"));
        assert_eq!(zip.read("a/plain.txt").unwrap(), b"hello");
        assert_eq!(
            zip.read("a/packed.txt").unwrap(),
            b"again and again ".repeat(50)
        );
        assert_eq!(zip.read("b.txt").unwrap(), b"");
        assert!(matches!(zip.read("no.txt"), Err(Error::Missing(_))));
    }

    #[test]
    fn a_comment_at_the_end() {
        let mut bytes = sample();
        // The comment holds what looks like an end record.
        let comment = b"PK\x05\x06 and some words, long enough to pass for a record";
        let at = bytes.len() - 2;
        bytes[at..].copy_from_slice(&(comment.len() as u16).to_le_bytes());
        bytes.extend_from_slice(comment);
        let zip = open_bytes(&bytes).unwrap();
        assert_eq!(zip.read("a/plain.txt").unwrap(), b"hello");
    }

    #[test]
    fn cut_and_damaged_archives() {
        let bytes = sample();
        for len in 0..bytes.len() {
            assert!(open_bytes(&bytes[..len]).is_err(), "{len}");
        }
        // The start is gone, so every offset is wrong.
        assert!(open_bytes(&bytes[10..]).is_err());
        // Any one byte changed: an error or an archive, but no panic.
        for at in 0..bytes.len() {
            let mut changed = bytes.clone();
            changed[at] ^= 0xff;
            if let Ok(zip) = open_bytes(&changed) {
                for name in zip.names() {
                    let _ = zip.read(name);
                }
            }
        }
        // A changed byte of the content is noticed by the checksum.
        let mut changed = bytes.clone();
        let at = bytes.windows(5).position(|w| w == b"hello").unwrap();
        changed[at] = b'j';
        assert!(open_bytes(&changed).unwrap().read("a/plain.txt").is_err());
    }

    #[test]
    fn random_bytes() {
        let mut rng = Rng(3);
        for len in [0, 1, 21, 22, 23, 500, 70_000] {
            assert!(open_bytes(&rng.bytes(len)).is_err());
        }
        // Random bytes before a valid end record that claims much.
        let mut bytes = rng.bytes(100);
        bytes.extend(b"PK\x05\x06\0\0\0\0\xfe\xff\xfe\xff\x64\0\0\0\0\0\0\0\0\0");
        assert!(open_bytes(&bytes).is_err());
    }

    #[test]
    fn packed_data_of_another_length() {
        let text = b"again and again ".repeat(5000);
        let read = |entry: E| open_bytes(&archive(&[entry])).unwrap().read("a");
        assert_eq!(read(E::deflated("a", &text)).unwrap(), text);
        // It unpacks to more than the table says, or to less.
        for claimed in [0, 100, text.len() - 1, text.len() + 1] {
            let mut entry = E::deflated("a", &text);
            entry.claimed_size = Some(claimed as u32);
            assert!(read(entry).is_err(), "{claimed}");
        }
        // The stream ends early, or bytes follow its end.
        let good = crate::testing::deflate(&text);
        let longer = [good.as_slice(), &[0]].concat();
        for packed in [&good[..good.len() - 1], &longer] {
            let mut entry = E::deflated("a", &text);
            entry.packed = Some(packed.to_vec());
            assert!(read(entry).is_err());
        }
    }

    #[test]
    fn an_entry_too_large() {
        let mut entry = E::deflated("big", b"small");
        entry.claimed_size = Some(65 << 20);
        assert!(open_bytes(&archive(&[entry])).is_err());
    }
}
