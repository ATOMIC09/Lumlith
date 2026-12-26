//! Folder layouts, `level.dat`, entities and discovery, on data built here.

mod common;

use std::path::Path;

use common::*;
use java::{JavaWorld, Tag, discover};
use world::{ChunkPos, Dimension, WorldSource};

const AT: ChunkPos = ChunkPos { x: 0, z: 0 };

fn stone() -> Stored {
    let root = chunk(vec![section(0, vec![block("minecraft:stone", &[])], None)]);
    Stored::new(0, 0, &root)
}

#[test]
fn both_layouts() {
    let old = Temp::new("old-layout");
    write_level(
        &old.0,
        vec![
            ("DataVersion", Tag::Int(1976)),
            ("LevelName", text("\u{a7}6Test\u{a7}r world")),
            ("Version", compound(vec![("Name", text("1.14.4"))])),
            ("SpawnX", Tag::Int(5)),
            ("SpawnY", Tag::Int(64)),
            ("SpawnZ", Tag::Int(-7)),
        ],
    );
    for folder in ["region", "DIM-1/region", "DIM1/region"] {
        write_region(&old.0.join(folder), &[stone()]);
    }
    let world = JavaWorld::open(&old.0).unwrap();
    assert_eq!(world.name(), Some("Test world"));
    assert_eq!(world.version_name(), Some("1.14.4"));
    assert_eq!(world.data_version(), 1976);
    assert_eq!(world.spawn(), Some([5, -7]));
    assert_eq!(
        world.dimensions(),
        [Dimension::Overworld, Dimension::Nether, Dimension::End]
    );
    let y = |dim| {
        let b = world.bounds(dim).unwrap().unwrap();
        (b.min_y, b.max_y)
    };
    assert_eq!(y(Dimension::Overworld), (0, 256));
    assert_eq!(y(Dimension::Nether), (0, 128));
    assert_eq!(y(Dimension::End), (0, 256));

    let new = Temp::new("new-layout");
    let spawn = compound(vec![
        ("pos", Tag::IntArray(vec![8, -60, 9])),
        ("dimension", text("minecraft:overworld")),
    ]);
    write_level(
        &new.0,
        vec![("DataVersion", Tag::Int(4903)), ("spawn", spawn)],
    );
    let base = new.0.join("dimensions/minecraft");
    write_region(&base.join("overworld/region"), &[stone()]);
    write_region(&base.join("the_end/region"), &[stone()]);
    let world = JavaWorld::open(&new.0).unwrap();
    assert_eq!(world.spawn(), Some([8, 9]));
    assert_eq!(world.dimensions(), [Dimension::Overworld, Dimension::End]);
    let b = world.bounds(Dimension::Overworld).unwrap().unwrap();
    assert_eq!((b.min_y, b.max_y), (-64, 320));
    assert!(world.bounds(Dimension::Nether).unwrap().is_none());
    assert!(world.read_chunk(Dimension::End, AT).unwrap().is_some());
}

#[test]
fn stamp_follows_the_data_not_the_folder() {
    let make = |tag: &str, x: i32| {
        let temp = Temp::new(tag);
        write_level(&temp.0, vec![("DataVersion", Tag::Int(3000))]);
        let mut chunk = stone();
        chunk.x = x;
        write_region(&temp.0.join("region"), &[chunk]);
        JavaWorld::open(&temp.0).unwrap().stamp().unwrap()
    };
    assert_eq!(make("stamp-a", 0), make("stamp-b", 0));
    assert_ne!(make("stamp-c", 0), make("stamp-d", 1));
}

#[test]
fn entities_of_both_forms() {
    let temp = Temp::new("entities");
    write_level(&temp.0, vec![("DataVersion", Tag::Int(2586))]);
    let list = Tag::List(vec![compound(vec![("id", text("minecraft:cow"))])]);
    let old = old_chunk(2586, vec![], vec![("Entities", list.clone())]);
    write_region(&temp.0.join("region"), &[Stored::new(0, 0, &old)]);
    let world = JavaWorld::open(&temp.0).unwrap();
    let found = world
        .entities_nbt(Dimension::Overworld, AT)
        .unwrap()
        .unwrap();
    assert_eq!(found.get("Entities"), Some(&list));
    assert_eq!(found.get("Position"), Some(&Tag::IntArray(vec![0, 0])));

    let own = compound(vec![("Entities", Tag::List(vec![]))]);
    write_region(&temp.0.join("entities"), &[Stored::new(0, 0, &own)]);
    let found = world.entities_nbt(Dimension::Overworld, AT).unwrap();
    assert_eq!(found, Some(own));
}

fn fake(dir: &Path, name: Option<&str>) {
    match name {
        Some(name) => write_level(dir, vec![("LevelName", text(name))]),
        None => {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("level.dat"), b"x").unwrap();
        }
    }
    std::fs::create_dir_all(dir.join("region")).unwrap();
}

#[test]
fn worlds_are_listed() {
    let temp = Temp::new("list");
    fake(&temp.0.join("bbb"), Some("Alpha"));
    fake(&temp.0.join("aaa"), None);
    std::fs::write(temp.0.join("bbb").join("icon.png"), b"x").unwrap();
    std::fs::create_dir_all(temp.0.join("ccc/region")).unwrap();
    let worlds = discover::list_worlds(&temp.0).unwrap();
    let summary: Vec<_> = worlds
        .iter()
        .map(|w| (w.folder.as_str(), w.name.as_deref(), w.picture.is_some()))
        .collect();
    assert_eq!(
        summary,
        [("aaa", None, false), ("bbb", Some("Alpha"), true)]
    );
    assert!(discover::is_world(&temp.0.join("aaa")));
    assert!(!discover::is_world(&temp.0.join("ccc")));
    assert!(discover::list_worlds(&temp.0.join("nope")).is_err());
}

#[test]
fn a_locked_session_means_open_in_the_game() {
    let temp = Temp::new("lock");
    let path = temp.0.join("session.lock");
    assert!(!discover::open_in_game(&temp.0));
    std::fs::write(&path, "\u{2603}").unwrap();
    assert!(!discover::open_in_game(&temp.0));
    let holder = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    holder.lock().unwrap();
    assert_eq!(discover::open_in_game(&temp.0), cfg!(windows));
    holder.unlock().unwrap();
    assert!(!discover::open_in_game(&temp.0));
}
