//! Deleting the copies before the process ends (needs `LUMLITH_DATA`). On its own, as it takes
//! every copy the process holds.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bedrock::BedrockWorld;
use bedrock::snapshot::{delete_held_before_exit, snapshot_held};
use world::{Dimension, WorldSource};

#[test]
fn a_reader_of_a_deleted_snapshot_gets_no_answer() {
    let Some(data) = std::env::var_os("LUMLITH_DATA") else {
        eprintln!("LUMLITH_DATA is not set; skipping");
        return;
    };
    let tmp = std::env::temp_dir().join(format!("lumlith-bedrock-exit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let source = tmp.join("worlds").join("w");
    std::fs::create_dir_all(source.join("db")).unwrap();
    let from = Path::new(&data).join("test-blocks");
    std::fs::copy(from.join("level.dat"), source.join("level.dat")).unwrap();
    for file in std::fs::read_dir(from.join("db")).unwrap() {
        let file = file.unwrap();
        std::fs::copy(file.path(), source.join("db").join(file.file_name())).unwrap();
    }

    let (copy, hold) = snapshot_held(&source, &tmp.join("snaps")).unwrap();
    let world = Arc::new(BedrockWorld::open_snapshot(&copy, hold).unwrap());
    delete_held_before_exit();
    assert!(!copy.exists() && !tmp.join("snaps").join("w.lock").exists());

    // The reader neither fails nor gets chunks with holes; it waits for the end of the process,
    // which is the end of this test.
    let theirs = Arc::clone(&world);
    let reader = std::thread::spawn(move || {
        let dim = Dimension::Overworld;
        for pos in theirs.chunks(dim).unwrap() {
            theirs.read_chunk(dim, pos).unwrap();
        }
    });
    std::thread::sleep(Duration::from_millis(500));
    assert!(!reader.is_finished());
    drop(world);
    std::fs::remove_dir_all(tmp).unwrap();
}
