//! Builds the merged view of the test worlds when `CHUNKRAY_DATA` is set and
//! compares it with a single-threaded oracle that does not use `Db::index`.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::Instant;

use bedrock::db::batch::read_batch;
use bedrock::db::logfile::read_records;
use bedrock::db::manifest::{Manifest, find_files};
use bedrock::db::table::{Kind, Table};
use bedrock::db::{Db, DbStats};

/// Newest record of a key as the oracle sees it: sequence, kind, value hash.
type Newest = (u64, Kind, u64);

fn hash_of(value: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

fn offer(map: &mut HashMap<Vec<u8>, Newest>, key: &[u8], seq: u64, kind: Kind, value: &[u8]) {
    match map.get_mut(key) {
        Some(old) if old.0 >= seq => {}
        Some(old) => *old = (seq, kind, hash_of(value)),
        None => {
            map.insert(key.to_vec(), (seq, kind, hash_of(value)));
        }
    }
}

/// Alive keys of a world, found the slow way.
fn oracle(db_dir: &Path) -> HashMap<Vec<u8>, Newest> {
    let manifest = Manifest::read(db_dir).unwrap();
    let files = find_files(db_dir).unwrap();
    let mut map = HashMap::new();
    for t in &manifest.tables {
        let table = Table::open(files.table(t.number).unwrap()).unwrap();
        table
            .scan(|r| offer(&mut map, r.user_key, r.sequence, r.kind, r.value))
            .unwrap();
    }
    for (number, path) in files.logs() {
        if *number < manifest.log_number.unwrap_or(0) {
            continue;
        }
        for batch in read_records(&std::fs::read(path).unwrap()) {
            let _ = read_batch(&batch, |seq, kind, key, value| {
                offer(&mut map, key, seq, kind, value)
            });
        }
    }
    map.retain(|_, v| v.1 == Kind::Put);
    map
}

struct Result {
    stats: DbStats,
    value_mismatches: u64,
    key_set_differences: u64,
}

fn check_world(world: &str, db_dir: &Path) -> Result {
    let start = Instant::now();
    let db = Db::open(db_dir).unwrap();
    let (index, stats) = db.index().unwrap();
    let ms = start.elapsed().as_millis();

    let expected = oracle(db_dir);
    let mut diffs = 0u64;
    for (key, e) in index.iter() {
        match expected.get(key) {
            Some(o) if o.0 == e.sequence => {}
            _ => diffs += 1,
        }
    }
    diffs += expected.keys().filter(|k| index.get(k).is_none()).count() as u64;
    diffs += index.len().abs_diff(expected.len()) as u64;

    let mut keys: Vec<&[u8]> = index.iter().map(|(k, _)| k).collect();
    keys.sort();
    let step = if world == "big-town" { 97 } else { 1 };
    let (mut checked, mut mismatches) = (0u64, 0u64);
    for key in keys.into_iter().step_by(step) {
        let entry = index.get(key).unwrap();
        checked += 1;
        let ok = db
            .value(key, entry)
            .ok()
            .is_some_and(|v| expected.get(key).is_some_and(|o| o.2 == hash_of(&v)));
        if !ok {
            mismatches += 1;
        }
    }
    println!(
        "{world}: tables {}, logs {}, records {}, deletions {}, distinct {}, alive {}, \
         bad blocks {}, bad batches {}, sequence ties {}, index {ms} ms, \
         values checked {checked}, value mismatches {mismatches}, key set differences {diffs}",
        stats.tables,
        stats.logs,
        stats.records,
        stats.deletions,
        stats.distinct_keys,
        stats.alive_keys,
        stats.bad_blocks,
        stats.bad_batches,
        stats.sequence_ties,
    );
    Result {
        stats,
        value_mismatches: mismatches,
        key_set_differences: diffs,
    }
}

#[test]
fn merged_view_of_test_worlds() {
    let Some(dir) = std::env::var_os("CHUNKRAY_DATA") else {
        println!("CHUNKRAY_DATA is not set: skipping db merged test");
        return;
    };
    let data = PathBuf::from(dir);
    for (world, records, deletions, distinct, alive) in [
        ("big-town", 913_155, 853, 910_468, 909_645),
        ("4-chunks", 3_670, 118, 3_345, 3_237),
        ("test-blocks", 1_387, 93, 834, 775),
    ] {
        let r = check_world(world, &data.join(world).join("db"));
        let s = r.stats;
        assert_eq!(s.records, records, "{world} records");
        assert_eq!(s.deletions, deletions, "{world} deletions");
        assert_eq!(s.distinct_keys, distinct, "{world} distinct");
        assert_eq!(s.alive_keys, alive, "{world} alive");
        assert_eq!(s.bad_blocks, 0, "{world}");
        assert_eq!(s.bad_batches, 0, "{world}");
        assert_eq!(s.sequence_ties, 0, "{world}");
        assert_eq!(r.value_mismatches, 0, "{world}");
        assert_eq!(r.key_set_differences, 0, "{world}");
        if world == "4-chunks" {
            assert_eq!(s.logs, 1);
        }
    }
}
