//! NBT and region files, on data built here.

mod common;

use common::*;
use java::nbt::read_root;
use java::region::{self, Table};
use java::{JavaWorld, Tag};
use world::{ChunkPos, Dimension, RegionPos, WorldSource};

fn all_types() -> Tag {
    compound(vec![
        ("byte", Tag::Byte(-1)),
        ("short", Tag::Short(-300)),
        ("int", Tag::Int(70_000)),
        ("long", Tag::Long(-5_000_000_000)),
        ("float", Tag::Float(1.5)),
        ("double", Tag::Double(-2.25)),
        ("bytes", Tag::ByteArray(vec![1, 2, 255])),
        ("string", text("caf\u{e9}")),
        (
            "list",
            Tag::List(vec![compound(vec![("a", Tag::Int(1))]), compound(vec![])]),
        ),
        ("empty", Tag::List(vec![])),
        ("ints", Tag::IntArray(vec![-1, 0, 1])),
        ("longs", Tag::LongArray(vec![i64::MIN, i64::MAX])),
    ])
}

#[test]
fn all_twelve_types_are_read_in_order() {
    let tag = all_types();
    assert_eq!(read_root(&nbt(&tag)).unwrap(), (String::new(), tag));
}

#[test]
fn modified_utf8_text() {
    // U+0000 as C0 80, U+1F600 as two surrogates of three bytes each.
    let raw = [0xC0, 0x80, 0xED, 0xA0, 0xBD, 0xED, 0xB8, 0x80];
    let mut bytes = vec![10, 0, 0, 8, 0, 1, b's', 0, raw.len() as u8];
    bytes.extend_from_slice(&raw);
    bytes.push(0);
    let (_, root) = read_root(&bytes).unwrap();
    assert_eq!(root.get("s").unwrap().as_str(), Some("\0\u{1F600}"));
}

#[test]
fn cut_and_random_input_never_panics() {
    let good = nbt(&all_types());
    for n in 0..good.len() {
        assert!(read_root(&good[..n]).is_err(), "cut at {n}");
    }
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..20_000 {
        let mut bad = good.clone();
        for _ in 0..1 + random() % 4 {
            let at = random() as usize % bad.len();
            bad[at] = random() as u8;
        }
        let _ = read_root(&bad);
        let noise: Vec<u8> = (0..random() % 64).map(|_| random() as u8).collect();
        let _ = read_root(&noise);
    }
    // A huge count and very deep nesting.
    assert!(read_root(&[10, 0, 0, 12, 0, 0, 0x7F, 0xFF, 0xFF, 0xFF]).is_err());
    let mut deep = vec![10, 0, 0];
    for _ in 0..100_000 {
        deep.extend_from_slice(&[10, 0, 0]);
    }
    assert!(read_root(&deep).is_err());
}

#[test]
fn all_compressions_and_outside_files() {
    let temp = Temp::new("compression");
    let root = compound(vec![("n", Tag::ByteArray((0..=255).collect()))]);
    let kinds = [1u8, 2, 3, 4, 0x82, 0x84];
    let stored: Vec<Stored> = kinds
        .iter()
        .enumerate()
        .map(|(i, &compression)| Stored {
            x: -32 + i as i32,
            z: 40,
            compression,
            data: nbt(&root),
        })
        .collect();
    let path = write_region(&temp.0, &stored);
    assert_eq!(
        region::find(&temp.0).unwrap(),
        vec![(RegionPos { x: -1, z: 1 }, path.clone())]
    );
    for chunk in &stored {
        let pos = ChunkPos {
            x: chunk.x,
            z: chunk.z,
        };
        let bytes = region::read_chunk(&path, pos).unwrap().unwrap();
        assert_eq!(bytes, chunk.data, "compression {}", chunk.compression);
    }
    let table = Table::read(&path).unwrap().unwrap();
    assert_eq!(table.chunks(RegionPos { x: -1, z: 1 }).count(), kinds.len());
    let absent = ChunkPos { x: -1, z: 40 };
    assert!(region::read_chunk(&path, absent).unwrap().is_none());
}

#[test]
fn short_files_hold_no_chunks_and_damage_stays_in_its_chunk() {
    let temp = Temp::new("damaged");
    write_level(&temp.0, vec![("DataVersion", Tag::Int(3000))]);
    let stone = chunk(vec![section(0, vec![block("minecraft:stone", &[])], None)]);
    let mut bad = Stored::new(1, 0, &stone);
    bad.compression = 3;
    bad.data = vec![10, 0, 0, 99];
    let folder = temp.0.join("region");
    let path = write_region(&folder, &[Stored::new(0, 0, &stone), bad]);
    std::fs::write(folder.join("r.1.0.mca"), []).unwrap();
    std::fs::write(folder.join("r.2.0.mca"), [1; 100]).unwrap();

    let world = JavaWorld::open(&temp.0).unwrap();
    assert_eq!(world.chunks(Dimension::Overworld).unwrap().len(), 2);
    let read = |x| world.read_chunk(Dimension::Overworld, ChunkPos { x, z: 0 });
    assert!(read(0).unwrap().is_some());
    assert!(read(1).is_err());
    assert!(read(32).unwrap().is_none());
    assert!(read(64).unwrap().is_none());

    // A location that points outside the file.
    let mut file = std::fs::read(&path).unwrap();
    file[4..8].copy_from_slice(&0x00FF_FF01u32.to_be_bytes());
    std::fs::write(&path, file).unwrap();
    assert!(read(1).is_err());
    assert!(read(0).unwrap().is_some());
}
