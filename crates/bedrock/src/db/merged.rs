//! The merged view of a database: the newest record of every key.

use std::collections::HashMap;
use std::collections::hash_map::Entry as MapEntry;
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use world::WorldError;

use super::batch::read_batch;
use super::block_cache::BlockCache;
use super::logfile::read_records;
use super::manifest::{Manifest, find_files};
use super::table::{BlockHandle, Kind, Table};
use crate::snapshot::Hold;

/// Where a record is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Location {
    /// In a data block of a live table.
    Table {
        /// Index into the database's live tables (manifest order).
        file: u32,
        /// The data block.
        block: BlockHandle,
        /// Index of the record within the block.
        entry: u32,
    },
    /// In a live log.
    Log {
        /// Index into the database's live logs (sorted by file number).
        file: u32,
        /// Operation number among the operations of good batches in that log.
        op: u32,
    },
}

/// The newest record of a key and where to find it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    /// Sequence number of the record.
    pub sequence: u64,
    /// Put or delete.
    pub kind: Kind,
    /// Where the record is stored.
    pub loc: Location,
}

/// Counts from building the index.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DbStats {
    /// Live table files.
    pub tables: usize,
    /// Live log files.
    pub logs: usize,
    /// Records read from tables and logs, before merging.
    pub records: u64,
    /// Of those, deletions.
    pub deletions: u64,
    /// Table data blocks skipped because they are damaged.
    pub bad_blocks: u64,
    /// Log batches skipped because they are damaged.
    pub bad_batches: u64,
    /// Pairs of records of one key that share a sequence number.
    pub sequence_ties: u64,
    /// Keys with at least one record, deleted ones included.
    pub distinct_keys: u64,
    /// Keys whose newest record is a put.
    pub alive_keys: u64,
}

/// One operation of a live log, kept in memory.
struct LogOp {
    sequence: u64,
    kind: Kind,
    key: Vec<u8>,
    value: Vec<u8>,
}

/// A database opened for reading.
pub struct Db {
    tables: Vec<PathBuf>,
    logs: Vec<Vec<LogOp>>,
    bad_batches: u64,
    blocks: BlockCache,
    /// Keeps the folder read from, when it is a snapshot copy. Last, so that all that reads it
    /// is dropped before the copy is deleted.
    hold: Option<Hold>,
}

/// What scanning one table gives.
struct TableScan {
    records: Vec<(Vec<u8>, Entry)>,
    deletions: u64,
    bad_blocks: u64,
}

impl Db {
    /// Opens the database in `db_dir`: reads the manifest, finds the live
    /// tables and reads the live logs. Tables are not read yet.
    pub fn open(db_dir: &Path) -> Result<Db, WorldError> {
        let manifest = Manifest::read(db_dir)?;
        let files = find_files(db_dir)?;

        let mut tables = Vec::with_capacity(manifest.tables.len());
        for t in &manifest.tables {
            let path = files.table(t.number).ok_or_else(|| {
                WorldError::Corrupt(format!("live table {} is missing", t.number))
            })?;
            tables.push(path.to_path_buf());
        }

        let first_live = manifest.log_number.unwrap_or(0);
        let mut logs = Vec::new();
        let mut bad_batches = 0u64;
        for (number, path) in files.logs() {
            if *number < first_live {
                continue;
            }
            let bytes = std::fs::read(path)?;
            let mut ops = Vec::new();
            for batch in read_records(&bytes) {
                let first_op = ops.len();
                let read = read_batch(&batch, |sequence, kind, key, value| {
                    ops.push(LogOp {
                        sequence,
                        kind,
                        key: key.to_vec(),
                        value: value.to_vec(),
                    });
                });
                if read.is_err() {
                    // read_batch calls nothing for a damaged batch.
                    debug_assert_eq!(ops.len(), first_op);
                    bad_batches += 1;
                }
            }
            logs.push(ops);
        }
        Ok(Db {
            tables,
            logs,
            bad_batches,
            blocks: BlockCache::default(),
            hold: None,
        })
    }

    /// Takes over the hold of the snapshot copy this database is read from.
    pub(crate) fn keep(&mut self, hold: Hold) {
        self.hold = Some(hold);
    }

    /// Number of live tables.
    pub fn tables(&self) -> usize {
        self.tables.len()
    }

    /// Number of live logs.
    pub fn logs(&self) -> usize {
        self.logs.len()
    }

    /// Paths of the live tables, in manifest order (the order `Location::Table::file` counts in).
    pub fn table_paths(&self) -> &[PathBuf] {
        &self.tables
    }

    /// Calls `f(location, sequence, kind, key, value)` for every operation of
    /// the live logs, in log order.
    pub fn for_each_log_op(&self, mut f: impl FnMut(Location, u64, Kind, &[u8], &[u8])) {
        for (file, ops) in self.logs.iter().enumerate() {
            for (op, o) in ops.iter().enumerate() {
                let loc = Location::Log {
                    file: file as u32,
                    op: op as u32,
                };
                f(loc, o.sequence, o.kind, &o.key, &o.value);
            }
        }
    }

    /// Builds the index of alive keys. Tables are scanned in parallel, one
    /// task per file; the newest record of each key wins.
    pub fn index(&self) -> Result<(KeyIndex, DbStats), WorldError> {
        let scans: Vec<TableScan> = self
            .tables
            .par_iter()
            .enumerate()
            .map(|(i, path)| scan_table(i, path))
            .collect::<Result<_, _>>()?;

        let mut stats = DbStats {
            tables: self.tables.len(),
            logs: self.logs.len(),
            bad_batches: self.bad_batches,
            ..DbStats::default()
        };
        let mut map: HashMap<Vec<u8>, Entry> = HashMap::new();
        for scan in scans {
            stats.records += scan.records.len() as u64;
            stats.deletions += scan.deletions;
            stats.bad_blocks += scan.bad_blocks;
            for (key, entry) in scan.records {
                merge(&mut map, &mut stats, key, entry);
            }
        }
        for (file, ops) in self.logs.iter().enumerate() {
            for (op, o) in ops.iter().enumerate() {
                stats.records += 1;
                if o.kind == Kind::Delete {
                    stats.deletions += 1;
                }
                let entry = Entry {
                    sequence: o.sequence,
                    kind: o.kind,
                    loc: Location::Log {
                        file: file as u32,
                        op: op as u32,
                    },
                };
                merge(&mut map, &mut stats, o.key.clone(), entry);
            }
        }
        stats.distinct_keys = map.len() as u64;
        map.retain(|_, e| e.kind == Kind::Put);
        stats.alive_keys = map.len() as u64;
        Ok((KeyIndex { map }, stats))
    }

    /// Reads the value stored at `entry`. The record found there must have
    /// the given key, and the entry's sequence and kind.
    pub fn value(&self, key: &[u8], entry: &Entry) -> Result<Vec<u8>, WorldError> {
        self.with_value(key, entry, <[u8]>::to_vec)
    }

    /// Like [`Db::value`], but hands the value to `f` without copying it.
    pub fn with_value<R>(
        &self,
        key: &[u8],
        entry: &Entry,
        f: impl FnOnce(&[u8]) -> R,
    ) -> Result<R, WorldError> {
        let block;
        let (user_key, sequence, kind, value) = match entry.loc {
            Location::Table {
                file,
                block: handle,
                entry: n,
            } => {
                let path = self
                    .tables
                    .get(file as usize)
                    .ok_or_else(|| WorldError::Corrupt("entry names an unknown table".into()))?;
                block = self.blocks.get(file, path, handle).inspect_err(|_| {
                    // The only read of a snapshot copy after it is opened.
                    if let Some(hold) = &self.hold {
                        hold.wait_out_the_end();
                    }
                })?;
                block.record(n)?
            }
            Location::Log { file, op } => {
                let o = self
                    .logs
                    .get(file as usize)
                    .and_then(|l| l.get(op as usize))
                    .ok_or_else(|| WorldError::Corrupt("entry names an unknown log op".into()))?;
                (&o.key[..], o.sequence, o.kind, &o.value[..])
            }
        };
        if user_key != key || sequence != entry.sequence || kind != entry.kind {
            return Err(WorldError::Corrupt(
                "record at the entry's location is not the one expected".into(),
            ));
        }
        Ok(f(value))
    }
}

/// Scans table number `index` into a list of (key, entry).
fn scan_table(index: usize, path: &Path) -> Result<TableScan, WorldError> {
    let table = Table::open(path)?;
    let mut records = Vec::new();
    let mut deletions = 0u64;
    let stats = table.scan(|r| {
        if r.kind == Kind::Delete {
            deletions += 1;
        }
        records.push((
            r.user_key.to_vec(),
            Entry {
                sequence: r.sequence,
                kind: r.kind,
                loc: Location::Table {
                    file: index as u32,
                    block: r.block,
                    entry: r.entry,
                },
            },
        ));
    })?;
    Ok(TableScan {
        records,
        deletions,
        bad_blocks: stats.bad_blocks,
    })
}

/// Keeps the record with the higher sequence; on a tie keeps the first seen.
fn merge(map: &mut HashMap<Vec<u8>, Entry>, stats: &mut DbStats, key: Vec<u8>, entry: Entry) {
    match map.entry(key) {
        MapEntry::Vacant(v) => {
            v.insert(entry);
        }
        MapEntry::Occupied(mut o) => {
            let old = o.get().sequence;
            if entry.sequence > old {
                o.insert(entry);
            } else if entry.sequence == old {
                stats.sequence_ties += 1;
            }
        }
    }
}

/// The newest record of every alive key.
pub struct KeyIndex {
    map: HashMap<Vec<u8>, Entry>,
}

impl KeyIndex {
    /// The entry of an alive key.
    pub fn get(&self, key: &[u8]) -> Option<&Entry> {
        self.map.get(key)
    }

    /// Number of alive keys.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// True when no key is alive.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// All alive keys with their entries, in no particular order.
    pub fn iter(&self) -> impl Iterator<Item = (&[u8], &Entry)> {
        self.map.iter().map(|(k, e)| (k.as_slice(), e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::testutil::{
        build_batch, build_table, internal_key, put_bytes, put_varint, write_log,
    };

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lumlith-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(key: &[u8], seq: u64, value: &[u8]) -> (Vec<u8>, Vec<u8>) {
        (internal_key(key, seq, 1), value.to_vec())
    }

    /// Writes a database: tables 5 (older) and 6 (newer), live log 8 and an
    /// old log 3 that the manifest no longer needs.
    fn make_db(dir: &Path) {
        // Table 5 in two blocks.
        let t5 = build_table(&[
            (0, vec![put(b"k1", 1, b"v1"), put(b"k2", 2, b"v2")]),
            (2, vec![put(b"k3", 3, b"v3"), put(b"k4", 4, b"v4")]),
        ]);
        // Table 6 has higher sequences and overrides k1.
        let t6 = build_table(&[(4, vec![put(b"k1", 10, b"v1-new"), put(b"k5", 11, b"v5")])]);
        std::fs::write(dir.join("000005.ldb"), t5).unwrap();
        std::fs::write(dir.join("000006.ldb"), t6).unwrap();

        let mut edit = Vec::new();
        put_varint(&mut edit, 2);
        put_varint(&mut edit, 8);
        for (level, number) in [(1u64, 5u64), (0, 6)] {
            put_varint(&mut edit, 7);
            put_varint(&mut edit, level);
            put_varint(&mut edit, number);
            put_varint(&mut edit, 100);
            put_bytes(&mut edit, b"a");
            put_bytes(&mut edit, b"z");
        }
        std::fs::write(dir.join("MANIFEST-000001"), write_log(&[edit])).unwrap();
        std::fs::write(dir.join("CURRENT"), "MANIFEST-000001\n").unwrap();

        // Live log: override k2, delete k3, add k6, plus one damaged batch.
        let log = write_log(&[
            build_batch(
                20,
                &[(1, b"k2", b"v2-log"), (0, b"k3", b""), (1, b"k6", b"v6")],
            ),
            vec![1, 2, 3],
            build_batch(30, &[(1, b"k7", b"v7")]),
        ]);
        std::fs::write(dir.join("000008.log"), log).unwrap();
        // An old log must be ignored.
        let old = write_log(&[build_batch(100, &[(1, b"k4", b"old-log")])]);
        std::fs::write(dir.join("000003.log"), old).unwrap();
    }

    #[test]
    fn merged_view() {
        let dir = scratch("merged");
        make_db(&dir);
        let db = Db::open(&dir).unwrap();
        assert_eq!((db.tables(), db.logs()), (2, 1));
        let (index, stats) = db.index().unwrap();
        assert_eq!(
            stats,
            DbStats {
                tables: 2,
                logs: 1,
                records: 4 + 2 + 3 + 1,
                deletions: 1,
                bad_blocks: 0,
                bad_batches: 1,
                sequence_ties: 0,
                distinct_keys: 7,
                alive_keys: 6,
            }
        );
        assert_eq!(index.len(), 6);
        assert!(!index.is_empty());
        assert!(index.get(b"k3").is_none());
        assert!(index.get(b"missing").is_none());

        let expected: [(&[u8], u64, &[u8]); 6] = [
            (b"k1", 10, b"v1-new"),
            (b"k2", 20, b"v2-log"),
            (b"k4", 4, b"v4"),
            (b"k5", 11, b"v5"),
            (b"k6", 22, b"v6"),
            (b"k7", 30, b"v7"),
        ];
        for (key, seq, value) in expected {
            let e = index.get(key).unwrap();
            assert_eq!((e.sequence, e.kind), (seq, Kind::Put));
            assert_eq!(db.value(key, e).unwrap(), value);
        }
        // Tables are in manifest order, so table 5 is file 1. k4 is in its second block; k2 comes from the log.
        assert!(matches!(
            index.get(b"k4").unwrap().loc,
            Location::Table {
                file: 1,
                entry: 1,
                ..
            }
        ));
        assert!(matches!(
            index.get(b"k2").unwrap().loc,
            Location::Log { file: 0, op: 0 }
        ));
        let mut keys: Vec<&[u8]> = index.iter().map(|(k, _)| k).collect();
        keys.sort();
        assert_eq!(keys, [b"k1", b"k2", b"k4", b"k5", b"k6", b"k7"]);

        // Wrong key, sequence or kind is corrupt.
        for (key, name) in [(&b"k4"[..], "k1"), (b"k1", "k2"), (b"k2", "k1")] {
            let e = *index.get(name.as_bytes()).unwrap();
            assert!(matches!(db.value(key, &e), Err(WorldError::Corrupt(_))));
        }
        for name in [&b"k1"[..], b"k2"] {
            let e = *index.get(name).unwrap();
            let bad_seq = Entry {
                sequence: e.sequence + 1,
                ..e
            };
            assert!(matches!(
                db.value(name, &bad_seq),
                Err(WorldError::Corrupt(_))
            ));
            let bad_kind = Entry {
                kind: Kind::Delete,
                ..e
            };
            assert!(matches!(
                db.value(name, &bad_kind),
                Err(WorldError::Corrupt(_))
            ));
        }
        // Swapped locations.
        let e1 = *index.get(b"k1").unwrap();
        let e4 = *index.get(b"k4").unwrap();
        let swapped = Entry { loc: e4.loc, ..e1 };
        assert!(matches!(
            db.value(b"k1", &swapped),
            Err(WorldError::Corrupt(_))
        ));
        let past = Entry {
            loc: Location::Log { file: 0, op: 99 },
            ..e1
        };
        assert!(db.value(b"k1", &past).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn equal_sequences_are_counted() {
        let dir = scratch("ties");
        make_db(&dir);
        // A second log batch reusing the sequence of k5 in table 6.
        let log = write_log(&[build_batch(11, &[(1, b"k5", b"other")])]);
        std::fs::write(dir.join("000009.log"), log).unwrap();
        let db = Db::open(&dir).unwrap();
        let (index, stats) = db.index().unwrap();
        assert_eq!(stats.sequence_ties, 1);
        // The table record was seen first and stays.
        let e = index.get(b"k5").unwrap();
        assert!(matches!(e.loc, Location::Table { .. }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_live_table_is_an_error() {
        let dir = scratch("missing");
        make_db(&dir);
        std::fs::remove_file(dir.join("000006.ldb")).unwrap();
        assert!(matches!(Db::open(&dir), Err(WorldError::Corrupt(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_log_number_means_every_log_is_live() {
        let dir = scratch("alllogs");
        make_db(&dir);
        let mut edit = Vec::new();
        put_varint(&mut edit, 7);
        put_varint(&mut edit, 1);
        put_varint(&mut edit, 5);
        put_varint(&mut edit, 100);
        put_bytes(&mut edit, b"a");
        put_bytes(&mut edit, b"z");
        std::fs::write(dir.join("MANIFEST-000001"), write_log(&[edit])).unwrap();
        let db = Db::open(&dir).unwrap();
        assert_eq!((db.tables(), db.logs()), (1, 2));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
