//! Region files: 32 x 32 chunks, two tables of 4096 bytes and the packed chunks. Files are
//! opened for reading only.
//!
//! Opening, sizing and closing a file costs far more than reading from it, on Windows most of
//! all, so a world keeps the files it read last open in a [`Files`]. The public functions keep
//! nothing and close again at once.

use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use flate2::read::{GzDecoder, ZlibDecoder};
use world::{ChunkPos, RegionPos, WorldError};

/// Bytes of the two tables at the start of a file.
const TABLES: usize = 8192;
const SECTOR: u64 = 4096;
/// The largest chunk that is unpacked, so damaged data cannot fill the memory.
const MAX_UNPACKED: usize = 128 << 20;
/// Region coordinates beyond this would overflow block coordinates.
const MAX_REGION: i32 = 1 << 21;
/// How often a read is repeated while the game may be writing, and the pause before.
const RETRIES: u32 = 3;
const PAUSE: Duration = Duration::from_millis(50);

/// The two tables of a region file.
pub struct Table(Box<[u8; TABLES]>);

impl Table {
    /// Reads the tables; `None` when the file is shorter than they are and so holds no chunk.
    pub fn read(path: &Path) -> Result<Option<Table>, WorldError> {
        let mut bytes = Box::new([0u8; TABLES]);
        match File::open(path).and_then(|mut f| f.read_exact(&mut bytes[..])) {
            Ok(()) => Ok(Some(Table(bytes))),
            Err(e) if matches!(e.kind(), ErrorKind::UnexpectedEof | ErrorKind::NotFound) => {
                Ok(None)
            }
            Err(e) => Err(e.into()),
        }
    }

    /// The chunks of the region `at` that the tables list.
    pub fn chunks(&self, at: RegionPos) -> impl Iterator<Item = ChunkPos> + '_ {
        (0..1024)
            .filter(|i| self.0[i * 4..i * 4 + 4] != [0; 4])
            .map(move |i| ChunkPos {
                x: at.x * 32 + (i % 32) as i32,
                z: at.z * 32 + (i / 32) as i32,
            })
    }

    /// The bytes of both tables: locations, then timestamps.
    pub fn bytes(&self) -> &[u8] {
        &self.0[..]
    }
}

/// What the tables say about one chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Offset (3 bytes) and length (1 byte), both in sectors.
    pub location: u32,
    /// When the chunk was last written.
    pub timestamp: u32,
}

/// The file of the region `at` in `folder`.
pub fn file_of(folder: &Path, at: RegionPos) -> PathBuf {
    folder.join(format!("r.{}.{}.mca", at.x, at.z))
}

/// The region files of a folder, sorted by region; a missing folder has none.
pub fn find(folder: &Path) -> Result<Vec<(RegionPos, PathBuf)>, WorldError> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut found = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if let Some(at) = path.file_name().and_then(|n| parse_name(n.to_str()?)) {
            found.push((at, path));
        }
    }
    found.sort();
    Ok(found)
}

fn parse_name(name: &str) -> Option<RegionPos> {
    let (x, z) = name
        .strip_prefix("r.")?
        .strip_suffix(".mca")?
        .split_once('.')?;
    let number = |s: &str| {
        s.parse::<i32>()
            .ok()
            .filter(|v| (-MAX_REGION..MAX_REGION).contains(v))
    };
    Some(RegionPos {
        x: number(x)?,
        z: number(z)?,
    })
}

fn slot(pos: ChunkPos) -> u64 {
    (pos.z.rem_euclid(32) * 32 + pos.x.rem_euclid(32)) as u64
}

/// Open region files, the one used longest ago first. A file is taken out for each read, so no
/// two threads share a handle, and at most `most` are kept. They close when this is dropped.
///
/// The game writes into a region file in place, so a kept file shows what was written since.
pub(crate) struct Files {
    idle: Mutex<Vec<(PathBuf, File)>>,
    most: usize,
}

impl Files {
    pub(crate) fn new(most: usize) -> Files {
        Files {
            idle: Mutex::new(Vec::new()),
            most,
        }
    }

    /// Runs `read` on the file at `path`; `None` when the file is shorter than its tables.
    fn with<T>(
        &self,
        path: &Path,
        read: impl FnOnce(&mut File) -> Result<T, WorldError>,
    ) -> Result<Option<T>, WorldError> {
        // Nothing panics while the list is held.
        let idle = || self.idle.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = {
            let mut idle = idle();
            // As text, which is quicker to compare than part by part.
            let at = idle
                .iter()
                .rposition(|(p, _)| p.as_os_str() == path.as_os_str());
            at.map(|at| idle.remove(at))
        };
        let (path, mut file) = match kept {
            Some(kept) => kept,
            None => {
                let file = File::open(path)?;
                // Asked once: a file does not get shorter than its tables again.
                if file.metadata()?.len() < TABLES as u64 {
                    return Ok(None);
                }
                (path.to_path_buf(), file)
            }
        };
        let value = read(&mut file)?;
        let mut idle = idle();
        idle.push((path, file));
        if idle.len() > self.most {
            idle.remove(0);
        }
        Ok(Some(value))
    }

    /// [`entry`] through the kept files.
    pub(crate) fn entry(&self, path: &Path, pos: ChunkPos) -> Result<Option<Entry>, WorldError> {
        let read = self.with(path, |file| {
            let mut number = |at: u64| -> std::io::Result<u32> {
                let mut b = [0u8; 4];
                file.seek(SeekFrom::Start(at))?;
                file.read_exact(&mut b)?;
                Ok(u32::from_be_bytes(b))
            };
            let location = number(slot(pos) * 4)?;
            if location == 0 {
                return Ok(None);
            }
            let timestamp = number(4096 + slot(pos) * 4)?;
            Ok(Some(Entry {
                location,
                timestamp,
            }))
        });
        match read {
            Err(WorldError::Io(e)) if e.kind() == ErrorKind::NotFound => Ok(None),
            read => Ok(read?.flatten()),
        }
    }

    /// The unpacked bytes of the chunk at `location`.
    fn unpacked(&self, path: &Path, pos: ChunkPos, location: u32) -> Result<Vec<u8>, WorldError> {
        let stored = self.with(path, |file| stored(file, path, pos, location))?;
        let (compression, data) = stored.ok_or_else(|| damaged("file is too short"))?;
        unpack(compression, data)
    }

    /// [`read_with`] through the kept files.
    pub(crate) fn read_with<T>(
        &self,
        path: &Path,
        pos: ChunkPos,
        parse: impl Fn(Vec<u8>) -> Result<T, WorldError>,
    ) -> Result<Option<(Entry, T)>, WorldError> {
        let mut attempt = 0;
        loop {
            let Some(before) = self.entry(path, pos)? else {
                return Ok(None);
            };
            let result = self.unpacked(path, pos, before.location).and_then(&parse);
            let unmoved = self
                .entry(path, pos)?
                .is_some_and(|e| e.location == before.location);
            if (result.is_ok() && unmoved) || attempt == RETRIES {
                return result.map(|value| Some((before, value)));
            }
            attempt += 1;
            std::thread::sleep(PAUSE);
        }
    }
}

/// The table entry of a chunk, read from the file; `None` when the file or the chunk is not
/// there.
pub fn entry(path: &Path, pos: ChunkPos) -> Result<Option<Entry>, WorldError> {
    Files::new(0).entry(path, pos)
}

fn damaged(what: &str) -> WorldError {
    WorldError::Corrupt(format!("region file: {what}"))
}

/// The chunk at `location` as stored: how it is packed, and its bytes.
fn stored(
    file: &mut File,
    path: &Path,
    pos: ChunkPos,
    location: u32,
) -> Result<(u8, Vec<u8>), WorldError> {
    let (offset, sectors) = (u64::from(location >> 8), u64::from(location & 0xFF));
    if offset < 2 || sectors == 0 {
        return Err(damaged("bad chunk location"));
    }
    let mut head = [0u8; 5];
    file.seek(SeekFrom::Start(offset * SECTOR))?;
    file.read_exact(&mut head)?;
    let length = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
    let compression = head[4];
    let data = if compression & 0x80 != 0 {
        // Too large for the region file: the data lies in a file of its own.
        let outside = path.with_file_name(format!("c.{}.{}.mcc", pos.x, pos.z));
        let mut data = Vec::new();
        File::open(outside)?
            .take(MAX_UNPACKED as u64)
            .read_to_end(&mut data)?;
        data
    } else {
        if length == 0 || length + 4 > sectors * SECTOR {
            return Err(damaged("bad chunk length"));
        }
        let mut data = vec![0; length as usize - 1];
        file.read_exact(&mut data)?;
        data
    };
    Ok((compression & 0x7F, data))
}

fn unpack(compression: u8, data: Vec<u8>) -> Result<Vec<u8>, WorldError> {
    fn all(from: impl Read, size: usize) -> Result<Vec<u8>, WorldError> {
        let mut out = Vec::with_capacity(size);
        from.take(MAX_UNPACKED as u64 + 1)
            .read_to_end(&mut out)
            .map_err(|e| damaged(&format!("chunk cannot be unpacked: {e}")))?;
        if out.len() > MAX_UNPACKED {
            return Err(damaged("chunk is too large"));
        }
        Ok(out)
    }
    let guess = data.len().saturating_mul(8).min(1 << 20);
    match compression {
        1 => all(GzDecoder::new(&data[..]), guess),
        2 => all(ZlibDecoder::new(&data[..]), guess),
        3 => Ok(data),
        4 => crate::lz4::unpack(&data, MAX_UNPACKED),
        other => Err(WorldError::Unsupported(format!(
            "chunk compression {other}"
        ))),
    }
}

/// Reads a chunk and gives its unpacked bytes to `parse`; `None` when there is no chunk.
///
/// The game may be writing while we read, so a read that fails, or during which the chunk
/// moved, is repeated.
pub fn read_with<T>(
    path: &Path,
    pos: ChunkPos,
    parse: impl Fn(Vec<u8>) -> Result<T, WorldError>,
) -> Result<Option<(Entry, T)>, WorldError> {
    Files::new(0).read_with(path, pos, parse)
}

/// The unpacked bytes of one chunk; `None` when there is none.
pub fn read_chunk(path: &Path, pos: ChunkPos) -> Result<Option<Vec<u8>>, WorldError> {
    Ok(read_with(path, pos, Ok)?.map(|(_, bytes)| bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    #[test]
    fn kept_files_show_later_writes_and_stay_few() {
        let dir = TempDir::new("kept-files");
        let pos = ChunkPos { x: 0, z: 0 };
        let write = |name: &str, location: u32| {
            let mut bytes = vec![0; TABLES];
            bytes[..4].copy_from_slice(&location.to_be_bytes());
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let files = Files::new(1);
        let location = |path: &Path| files.entry(path, pos).unwrap().map(|e| e.location);
        let first = write("r.0.0.mca", 0x201);
        assert_eq!(location(&first), Some(0x201));
        write("r.0.0.mca", 0x301);
        assert_eq!(location(&first), Some(0x301));
        assert_eq!(location(&write("r.1.0.mca", 0x401)), Some(0x401));
        assert_eq!(files.idle.lock().unwrap().len(), 1);
        let short = dir.path().join("r.2.0.mca");
        std::fs::write(&short, [1; 100]).unwrap();
        assert_eq!(location(&short), None);
        assert_eq!(location(&dir.path().join("r.3.0.mca")), None);
        assert_eq!(files.idle.lock().unwrap().len(), 1);
    }
}
