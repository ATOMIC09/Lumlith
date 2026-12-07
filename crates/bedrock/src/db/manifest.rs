//! `CURRENT` and the manifest: which table files are live.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use world::WorldError;

use super::logfile::read_records;
use super::varint::{read_bytes, read_varint};

/// A live table file as recorded in the manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableFile {
    /// Level of the table (0 is the newest).
    pub level: u32,
    /// File number.
    pub number: u64,
    /// File size in bytes, as the manifest records it.
    pub size: u64,
    /// Smallest internal key in the table.
    pub smallest: Vec<u8>,
    /// Largest internal key in the table.
    pub largest: Vec<u8>,
}

/// The state of the database after replaying every manifest edit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Manifest {
    /// Name of the key comparator.
    pub comparator: Option<String>,
    /// Number of the live log file.
    pub log_number: Option<u64>,
    /// Number of the previous log file.
    pub prev_log_number: Option<u64>,
    /// Next unused file number.
    pub next_file: Option<u64>,
    /// Last sequence number used.
    pub last_sequence: Option<u64>,
    /// Live tables, sorted by (level, number).
    pub tables: Vec<TableFile>,
}

fn corrupt(msg: &str) -> WorldError {
    WorldError::Corrupt(msg.to_string())
}

fn read_u32(data: &[u8], pos: &mut usize) -> Result<u32, WorldError> {
    u32::try_from(read_varint(data, pos)?).map_err(|_| corrupt("manifest level is too large"))
}

impl Manifest {
    /// Reads `CURRENT` in `db_dir`, then the manifest it names.
    pub fn read(db_dir: &Path) -> Result<Manifest, WorldError> {
        let current = std::fs::read(db_dir.join("CURRENT"))?;
        let name = std::str::from_utf8(&current)
            .map_err(|_| corrupt("CURRENT is not text"))?
            .trim();
        let digits = name.strip_prefix("MANIFEST-").unwrap_or("");
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(WorldError::Corrupt(format!(
                "CURRENT names an unexpected file: {name:?}"
            )));
        }
        let bytes = std::fs::read(db_dir.join(name))?;
        Manifest::parse(&bytes)
    }

    /// Replays the version edits in the bytes of a manifest file.
    pub fn parse(bytes: &[u8]) -> Result<Manifest, WorldError> {
        let mut m = Manifest::default();
        let mut live: BTreeMap<(u32, u64), TableFile> = BTreeMap::new();
        for rec in read_records(bytes) {
            let mut pos = 0;
            while pos < rec.len() {
                let tag = read_varint(&rec, &mut pos)?;
                match tag {
                    1 => {
                        let name = read_bytes(&rec, &mut pos)?;
                        m.comparator = Some(String::from_utf8_lossy(name).into_owned());
                    }
                    2 => m.log_number = Some(read_varint(&rec, &mut pos)?),
                    3 => m.next_file = Some(read_varint(&rec, &mut pos)?),
                    4 => m.last_sequence = Some(read_varint(&rec, &mut pos)?),
                    5 => {
                        read_u32(&rec, &mut pos)?;
                        read_bytes(&rec, &mut pos)?;
                    }
                    6 => {
                        let level = read_u32(&rec, &mut pos)?;
                        let number = read_varint(&rec, &mut pos)?;
                        live.remove(&(level, number));
                    }
                    7 => {
                        let level = read_u32(&rec, &mut pos)?;
                        let number = read_varint(&rec, &mut pos)?;
                        let size = read_varint(&rec, &mut pos)?;
                        let smallest = read_bytes(&rec, &mut pos)?.to_vec();
                        let largest = read_bytes(&rec, &mut pos)?.to_vec();
                        live.insert(
                            (level, number),
                            TableFile {
                                level,
                                number,
                                size,
                                smallest,
                                largest,
                            },
                        );
                    }
                    9 => m.prev_log_number = Some(read_varint(&rec, &mut pos)?),
                    other => {
                        return Err(WorldError::Corrupt(format!("unknown manifest tag {other}")));
                    }
                }
            }
        }
        m.tables = live.into_values().collect();
        Ok(m)
    }
}

/// Table and log files found in a database folder, by file number.
#[derive(Debug, Default)]
pub struct DbFiles {
    tables: HashMap<u64, PathBuf>,
    logs: Vec<(u64, PathBuf)>,
}

impl DbFiles {
    /// The path of table file `number`, if there is one.
    pub fn table(&self, number: u64) -> Option<&Path> {
        self.tables.get(&number).map(PathBuf::as_path)
    }

    /// Log files sorted by number.
    pub fn logs(&self) -> &[(u64, PathBuf)] {
        &self.logs
    }
}

/// Lists `db_dir` once and maps file numbers to table and log paths.
pub fn find_files(db_dir: &Path) -> Result<DbFiles, WorldError> {
    let mut files = DbFiles::default();
    for entry in std::fs::read_dir(db_dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let Some((stem, ext)) = name.rsplit_once('.') else {
            continue;
        };
        if stem.is_empty() || !stem.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(number) = stem.parse::<u64>() else {
            continue;
        };
        match ext {
            "ldb" | "sst" => {
                files.tables.insert(number, entry.path());
            }
            "log" => files.logs.push((number, entry.path())),
            _ => {}
        }
    }
    files.logs.sort();
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::testutil::{put_bytes, put_varint, write_log};

    fn add(out: &mut Vec<u8>, level: u64, number: u64, size: u64) {
        put_varint(out, 7);
        put_varint(out, level);
        put_varint(out, number);
        put_varint(out, size);
        put_bytes(out, b"small");
        put_bytes(out, b"large");
    }

    fn del(out: &mut Vec<u8>, level: u64, number: u64) {
        put_varint(out, 6);
        put_varint(out, level);
        put_varint(out, number);
    }

    #[test]
    fn replay_add_delete_readd() {
        let mut e1 = Vec::new();
        put_varint(&mut e1, 1);
        put_bytes(&mut e1, b"leveldb.BytewiseComparator");
        put_varint(&mut e1, 2);
        put_varint(&mut e1, 5);
        put_varint(&mut e1, 3);
        put_varint(&mut e1, 40);
        put_varint(&mut e1, 4);
        put_varint(&mut e1, 1000);
        put_varint(&mut e1, 5);
        put_varint(&mut e1, 2);
        put_bytes(&mut e1, b"ptr");
        add(&mut e1, 3, 10, 111);
        add(&mut e1, 0, 12, 222);
        add(&mut e1, 3, 9, 333);

        let mut e2 = Vec::new();
        put_varint(&mut e2, 2);
        put_varint(&mut e2, 7);
        put_varint(&mut e2, 9);
        put_varint(&mut e2, 6);
        del(&mut e2, 3, 10);
        add(&mut e2, 2, 13, 444);

        let mut e3 = Vec::new();
        add(&mut e3, 3, 10, 555);
        put_varint(&mut e3, 4);
        put_varint(&mut e3, 2000);

        let log = write_log(&[e1, e2, e3]);
        let m = Manifest::parse(&log).unwrap();
        assert_eq!(m.comparator.as_deref(), Some("leveldb.BytewiseComparator"));
        assert_eq!(m.log_number, Some(7));
        assert_eq!(m.prev_log_number, Some(6));
        assert_eq!(m.next_file, Some(40));
        assert_eq!(m.last_sequence, Some(2000));
        let keys: Vec<(u32, u64, u64)> = m
            .tables
            .iter()
            .map(|t| (t.level, t.number, t.size))
            .collect();
        assert_eq!(
            keys,
            vec![(0, 12, 222), (2, 13, 444), (3, 9, 333), (3, 10, 555)]
        );
        assert_eq!(m.tables[0].smallest, b"small");
        assert_eq!(m.tables[0].largest, b"large");
    }

    #[test]
    fn bad_tag_and_truncated_edit() {
        let log = write_log(&[vec![8, 1]]);
        assert!(matches!(Manifest::parse(&log), Err(WorldError::Corrupt(_))));
        let mut e = Vec::new();
        add(&mut e, 1, 2, 3);
        e.truncate(e.len() - 2);
        assert!(Manifest::parse(&write_log(&[e])).is_err());
        assert_eq!(Manifest::parse(&[]).unwrap(), Manifest::default());
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("chunkray-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn read_and_find_files() {
        let dir = scratch("manifest");
        let mut e = Vec::new();
        add(&mut e, 1, 22, 9);
        std::fs::write(dir.join("MANIFEST-000017"), write_log(&[e])).unwrap();
        std::fs::write(dir.join("CURRENT"), "MANIFEST-000017\n").unwrap();
        std::fs::write(dir.join("000022.ldb"), b"x").unwrap();
        std::fs::write(dir.join("23.sst"), b"x").unwrap();
        std::fs::write(dir.join("000228.log"), b"x").unwrap();
        std::fs::write(dir.join("000007.log"), b"x").unwrap();
        std::fs::write(dir.join("LOG"), b"x").unwrap();
        std::fs::write(dir.join("LOG.old"), b"x").unwrap();
        std::fs::write(dir.join("LOCK"), b"").unwrap();
        std::fs::create_dir_all(dir.join("lost")).unwrap();

        let m = Manifest::read(&dir).unwrap();
        assert_eq!(m.tables.len(), 1);
        let files = find_files(&dir).unwrap();
        assert!(files.table(22).unwrap().ends_with("000022.ldb"));
        assert!(files.table(23).is_some());
        assert!(files.table(24).is_none());
        let log_numbers: Vec<u64> = files.logs().iter().map(|l| l.0).collect();
        assert_eq!(log_numbers, vec![7, 228]);

        for bad in ["MANIFEST-", "MANIFEST-12x", "../MANIFEST-1", "other"] {
            std::fs::write(dir.join("CURRENT"), bad).unwrap();
            assert!(matches!(Manifest::read(&dir), Err(WorldError::Corrupt(_))));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
