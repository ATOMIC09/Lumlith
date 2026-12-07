//! Scans every live table of the test worlds when `CHUNKRAY_DATA` is set.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use bedrock::db::manifest::{Manifest, find_files};
use bedrock::db::table::{Kind, Table};

struct Totals {
    tables: usize,
    levels: BTreeMap<u32, usize>,
    records: u64,
    deletions: u64,
    bad_blocks: u64,
    size_mismatches: u64,
    order_errors: u64,
    manifest: Manifest,
}

fn scan_world(world: &str, db: &Path) -> Totals {
    let start = Instant::now();
    let manifest = Manifest::read(db).unwrap();
    let files = find_files(db).unwrap();

    let mut levels = BTreeMap::new();
    let (mut records, mut deletions, mut bad_blocks) = (0u64, 0u64, 0u64);
    let (mut size_mismatches, mut order_errors) = (0u64, 0u64);

    for t in &manifest.tables {
        *levels.entry(t.level).or_insert(0) += 1;
        let Some(path) = files.table(t.number) else {
            size_mismatches += 1;
            continue;
        };
        if std::fs::metadata(path).unwrap().len() != t.size {
            size_mismatches += 1;
        }
        let table = Table::open(path).unwrap();
        let mut prev: Vec<u8> = Vec::new();
        let mut first = true;
        let stats = table
            .scan(|r| {
                if !first && r.user_key < prev.as_slice() {
                    order_errors += 1;
                }
                first = false;
                prev.clear();
                prev.extend_from_slice(r.user_key);
                if r.kind == Kind::Delete {
                    deletions += 1;
                }
            })
            .unwrap();
        records += stats.records;
        bad_blocks += stats.bad_blocks;
    }

    let log_number = manifest.log_number;
    let live_logs = files
        .logs()
        .iter()
        .filter(|(n, _)| *n >= log_number.unwrap_or(0))
        .count();
    let level_text: Vec<String> = levels.iter().map(|(l, c)| format!("{l}:{c}")).collect();
    let log_text = log_number.map_or("none".to_string(), |n| n.to_string());
    println!(
        "{world}: {} live tables (levels {}), log number {log_text}, live logs {live_logs}, \
         records {records}, deletions {deletions}, bad blocks {bad_blocks}, \
         size mismatches {size_mismatches}, order errors {order_errors}, {} ms",
        manifest.tables.len(),
        level_text.join(", "),
        start.elapsed().as_millis()
    );

    Totals {
        tables: manifest.tables.len(),
        levels,
        records,
        deletions,
        bad_blocks,
        size_mismatches,
        order_errors,
        manifest,
    }
}

#[test]
fn live_tables_of_test_worlds() {
    let Some(dir) = std::env::var_os("CHUNKRAY_DATA") else {
        println!("CHUNKRAY_DATA is not set: skipping db table test");
        return;
    };
    let data = PathBuf::from(dir);
    for world in ["big-town", "test-blocks", "4-chunks"] {
        let t = scan_world(world, &data.join(world).join("db"));
        assert_eq!(t.bad_blocks, 0, "{world}");
        assert_eq!(t.size_mismatches, 0, "{world}");
        assert_eq!(t.order_errors, 0, "{world}");
        assert_eq!(
            t.manifest.comparator.as_deref(),
            Some("leveldb.BytewiseComparator"),
            "{world}"
        );
        match world {
            "big-town" => {
                assert_eq!(t.tables, 151);
                assert_eq!(t.levels, BTreeMap::from([(0, 1), (2, 3), (3, 147)]));
                assert_eq!(t.records, 913_155);
                assert_eq!(t.deletions, 853);
            }
            "test-blocks" => {
                assert_eq!(t.tables, 2);
                assert_eq!(t.records, 1_387);
                assert_eq!(t.deletions, 93);
            }
            _ => assert_eq!(t.tables, 1),
        }
    }
}
