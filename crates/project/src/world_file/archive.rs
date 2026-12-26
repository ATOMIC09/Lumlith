//! An archive's index, read once, and a reader that several threads can clone.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use zip::result::ZipError;
use zip::{DateTime, ZipArchive};

use crate::Error;

/// The most entries an archive may have.
const MOST_ENTRIES: usize = 1_000_000;

/// A file read at a position of its own.
struct At {
    file: Arc<File>,
    pos: u64,
}

impl Read for At {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        #[cfg(windows)]
        let read = std::os::windows::fs::FileExt::seek_read(&*self.file, buffer, self.pos)?;
        #[cfg(unix)]
        let read = std::os::unix::fs::FileExt::read_at(&*self.file, buffer, self.pos)?;
        self.pos += read as u64;
        Ok(read)
    }
}

impl Seek for At {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let pos = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.pos.checked_add_signed(by),
            SeekFrom::End(by) => self.file.metadata()?.len().checked_add_signed(by),
        };
        self.pos = pos.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.pos)
    }
}

/// The archive file, buffered; each clone reads on its own.
pub(super) struct Source(BufReader<At>);

impl Source {
    fn new(file: Arc<File>) -> Source {
        Source(BufReader::with_capacity(1 << 16, At { file, pos: 0 }))
    }
}

impl Clone for Source {
    fn clone(&self) -> Source {
        Source::new(Arc::clone(&self.0.get_ref().file))
    }
}

impl Read for Source {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer)
    }
}

impl Seek for Source {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.0.seek(to)
    }
}

/// One entry of an archive.
pub(super) struct Entry {
    /// Its number in the archive.
    pub(super) at: usize,
    /// Its name with `/` between the parts; a folder's ends in one.
    pub(super) name: String,
    pub(super) size: u64,
    pub(super) time: Option<DateTime>,
    pub(super) encrypted: bool,
    pub(super) link: bool,
}

/// An opened archive.
pub(super) struct Archive {
    pub(super) zip: ZipArchive<Source>,
    /// Sorted by name.
    pub(super) entries: Vec<Entry>,
    /// The file as named in messages.
    pub(super) shown: String,
}

impl Archive {
    /// Opens the archive `file`, for reading only.
    pub(super) fn open(file: &Path) -> Result<Archive, Error> {
        Archive::open_as(file, file.to_string_lossy().into_owned())
    }

    /// [`Archive::open`] with another name for messages.
    pub(super) fn open_as(file: &Path, shown: String) -> Result<Archive, Error> {
        if matches!(super::ending(file).as_str(), "rar" | "7z") {
            return Err(Error::Other(format!("{shown} holds no Minecraft world")));
        }
        let unread = |e: io::Error| Error::Other(format!("could not read {shown}: {e}"));
        let source = Source::new(Arc::new(File::open(file).map_err(unread)?));
        let zip = ZipArchive::new(source).map_err(|e| match e {
            ZipError::Io(e) if e.kind() != io::ErrorKind::UnexpectedEof => unread(e),
            e => Error::Damaged(format!("{shown} is damaged or not a zip file: {e}")),
        })?;
        if zip.len() > MOST_ENTRIES {
            return Err(Error::Other(format!(
                "{shown} holds more than {MOST_ENTRIES} files"
            )));
        }
        let mut entries = Vec::with_capacity(zip.len());
        for at in 0..zip.len() {
            let damaged = |e: ZipError| Error::Damaged(format!("{shown} is damaged: {e}"));
            let entry = zip.by_index_data(at).map_err(damaged)?;
            entries.push(Entry {
                at,
                name: entry.name().map_err(damaged)?.replace('\\', "/"),
                size: entry.size(),
                time: entry.last_modified(),
                encrypted: entry.encrypted(),
                link: entry.is_symlink(),
            });
        }
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(Archive {
            zip,
            entries,
            shown,
        })
    }

    /// The entries whose names start with `prefix`.
    pub(super) fn under<'a>(&'a self, prefix: &str) -> impl Iterator<Item = &'a Entry> {
        let from = self.entries.partition_point(|e| e.name.as_str() < prefix);
        self.entries[from..]
            .iter()
            .take_while(move |e| e.name.starts_with(prefix))
    }

    /// True when something lies under `prefix`, or it is a folder's entry.
    pub(super) fn has(&self, prefix: &str) -> bool {
        self.under(prefix).next().is_some()
    }

    /// The place in `entries` of the file of this name.
    pub(super) fn find(&self, name: &str) -> Option<usize> {
        self.entries
            .binary_search_by(|e| e.name.as_str().cmp(name))
            .ok()
    }
}
