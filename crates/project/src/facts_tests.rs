use std::path::{Path, PathBuf};

use world::Dimension;

use super::*;
use crate::{Counts, Folders, JobState};

/// A temporary folder, removed when dropped.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let name = format!("lumlith-facts-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }

    fn write(&self, path: &str, bytes: &[u8]) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn open(&self) -> OpenWorld {
        let folders = Folders {
            worlds_dir: Some(self.0.join("none")),
            ..Folders::default()
        };
        folders.open_world(self.0.to_str().unwrap()).unwrap()
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_manifest_names_the_bedrock_version() {
    let manifest = |version: &str| {
        format!(
            "<?xml version=\"1.0\"?>\n<Package>\n<Identity Name=\"a.b\" Publisher=\"CN=x\" \
             Version=\"{version}\" />\n<TargetDeviceFamily MinVersion=\"10.0.1.0\" />\n</Package>"
        )
    };
    assert_eq!(
        version_in(&manifest("1.26.7101.0")).as_deref(),
        Some("1.26.71")
    );
    assert_eq!(
        version_in(&manifest("1.26.6301.0")).as_deref(),
        Some("1.26.63")
    );
    assert_eq!(version_in(&manifest("new")), None);
    assert_eq!(version_in("<Package />"), None);

    let game = Temp::new("game");
    let packs = game.0.join("data").join("resource_packs");
    std::fs::create_dir_all(&packs).unwrap();
    assert_eq!(bedrock_version(&packs), None);
    game.write("AppxManifest.XML", manifest("1.26.7101.0").as_bytes());
    assert_eq!(bedrock_version(&packs).as_deref(), Some("1.26.71"));
}

/// An NBT tag of `kind` with its name; the value follows. `le` is Bedrock's byte order.
fn tag(kind: u8, name: &str, le: bool) -> Vec<u8> {
    let mut out = vec![kind];
    out.extend(length(name.len(), le));
    out.extend(name.as_bytes());
    out
}

fn length(n: usize, le: bool) -> [u8; 2] {
    let n = n as u16;
    if le { n.to_le_bytes() } else { n.to_be_bytes() }
}

/// A string value.
fn string(value: &str, le: bool) -> Vec<u8> {
    let mut out = length(value.len(), le).to_vec();
    out.extend(value.as_bytes());
    out
}

/// `data` as a gzip file of one stored block.
fn gzip(data: &[u8]) -> Vec<u8> {
    let mut crc = !0u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    let size = data.len() as u16;
    let mut out = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 0xFF, 1];
    out.extend(size.to_le_bytes());
    out.extend((!size).to_le_bytes());
    out.extend(data);
    out.extend((!crc).to_le_bytes());
    out.extend(u32::from(size).to_le_bytes());
    out
}

/// A Java chunk of one section: the palette, the first long of its indices (the rest are 0) and
/// one biome.
fn java_chunk(status: &str, palette: &[(&str, bool)], first: Option<u64>, biome: &str) -> Vec<u8> {
    let mut out = [tag(10, "", false), tag(3, "DataVersion", false)].concat();
    out.extend(5141i32.to_be_bytes());
    out.extend([tag(8, "Status", false), string(status, false)].concat());
    out.extend(tag(9, "sections", false));
    out.extend([10, 0, 0, 0, 1]);
    out.extend([tag(1, "Y", false), vec![0]].concat());
    out.extend(tag(10, "block_states", false));
    out.extend(tag(9, "palette", false));
    out.push(10);
    out.extend((palette.len() as i32).to_be_bytes());
    for &(name, waterlogged) in palette {
        out.extend([tag(8, "Name", false), string(name, false)].concat());
        if waterlogged {
            out.extend(tag(10, "Properties", false));
            out.extend([tag(8, "waterlogged", false), string("true", false)].concat());
            out.push(0);
        }
        out.push(0);
    }
    if let Some(first) = first {
        out.extend(tag(12, "data", false));
        out.extend(256i32.to_be_bytes());
        out.extend(first.to_be_bytes());
        out.extend([0; 255 * 8]);
    }
    out.push(0);
    out.extend(tag(10, "biomes", false));
    out.extend(tag(9, "palette", false));
    out.extend([8, 0, 0, 0, 1]);
    out.extend(string(biome, false));
    out.extend([0, 0, 0]);
    out
}

/// A region file of unpacked chunks, the first at chunk 0 0, the next at 1 0 and so on.
fn region(chunks: &[Vec<u8>]) -> Vec<u8> {
    let mut file = vec![0; 8192];
    for (at, chunk) in chunks.iter().enumerate() {
        let sector = file.len() / 4096;
        let sectors = (chunk.len() + 5).div_ceil(4096);
        let location = ((sector << 8) | sectors) as u32;
        file[at * 4..at * 4 + 4].copy_from_slice(&location.to_be_bytes());
        file.extend((chunk.len() as u32 + 1).to_be_bytes());
        file.push(3);
        file.extend(chunk);
        file.resize((sector + sectors) * 4096, 0);
    }
    file
}

#[test]
fn a_java_world_with_known_numbers() {
    let dir = Temp::new("java");
    let mut level = [tag(10, "", false), tag(10, "Data", false)].concat();
    level.extend(tag(3, "DataVersion", false));
    level.extend(5141i32.to_be_bytes());
    level.extend(tag(10, "Version", false));
    level.extend([tag(8, "Name", false), string("26.4.1", false), vec![0]].concat());
    level.extend(tag(9, "ServerBrands", false));
    level.extend([8, 0, 0, 0, 1]);
    level.extend(string("fabric", false));
    level.extend([0, 0]);
    dir.write("level.dat", &gzip(&level));
    let mixed = [
        ("minecraft:air", false),
        ("minecraft:oak_stairs", true),
        ("minecraft:cave_air", false),
    ];
    let stone = [("minecraft:stone", false)];
    dir.write(
        "region/r.0.0.mca",
        &region(&[
            // One waterlogged stair and one cave_air cell, the rest air.
            java_chunk("minecraft:full", &mixed, Some(0x21), "minecraft:plains"),
            java_chunk("minecraft:full", &stone, None, "minecraft:desert"),
            java_chunk("minecraft:features", &stone, None, "minecraft:swamp"),
        ]),
    );
    dir.write(
        "DIM-1/region/r.0.0.mca",
        &region(&[java_chunk("full", &stone, None, "minecraft:desert")]),
    );
    let world = dir.open();
    let facts = world.facts();
    assert_eq!(facts.saved_by.as_deref(), Some("26.4.1"));
    assert_eq!(facts.data_version, Some(5141));
    assert_eq!(facts.mods, ["Fabric"]);
    assert_eq!(
        facts.folder,
        Some(std::path::absolute(Path::new(&dir.0)).unwrap())
    );
    let size: u64 = ["level.dat", "region/r.0.0.mca", "DIM-1/region/r.0.0.mca"]
        .iter()
        .map(|f| std::fs::metadata(dir.0.join(f)).unwrap().len())
        .sum();
    assert_eq!(facts.size, Some(size));

    let state = JobState::default();
    let counts = world.count(2, &state).unwrap().unwrap();
    assert_eq!(
        counts,
        Counts {
            chunks: vec![(Dimension::Overworld, 2), (Dimension::Nether, 1)],
            blocks: 1 + 2 * 4096,
            kinds: 2,
            biomes: 2,
        }
    );
    assert_eq!(state.progress(), (4, 4));
}

/// A varint of the database's files.
fn varint(out: &mut Vec<u8>, mut n: usize) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

/// One record of a manifest or log file that stays within its 32 KiB block; the checksum is not
/// read.
fn record(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0; 4];
    out.extend((data.len() as u16).to_le_bytes());
    out.push(1);
    out.extend(data);
    assert!(out.len() < 32768);
    out
}

/// A Bedrock sub-chunk at height 0 of uniform layers.
fn subchunk(layers: &[&str]) -> Vec<u8> {
    let mut out = vec![9, layers.len() as u8, 0];
    for name in layers {
        out.push(0);
        out.extend([tag(10, "", true), tag(8, "name", true)].concat());
        out.extend(string(name, true));
        out.push(0);
    }
    out
}

/// A biome record of one biome.
fn biomes(id: i32) -> Vec<u8> {
    let mut out = vec![0; 512];
    out.push(1);
    out.extend(id.to_le_bytes());
    out
}

/// The key of a chunk record; `rest` is the tag and, for a sub-chunk, its index.
fn key(x: i32, dim: i32, rest: &[u8]) -> Vec<u8> {
    let mut out = [x.to_le_bytes(), 0i32.to_le_bytes()].concat();
    if dim != 0 {
        out.extend(dim.to_le_bytes());
    }
    out.extend(rest);
    out
}

fn bedrock_world(dir: &Temp) {
    let mut level = [tag(10, "", true), tag(9, "lastOpenedWithVersion", true)].concat();
    level.push(3);
    level.extend(5i32.to_le_bytes());
    for n in [1i32, 26, 63, 1, 0] {
        level.extend(n.to_le_bytes());
    }
    level.push(0);
    let header = [10u32.to_le_bytes(), (level.len() as u32).to_le_bytes()].concat();
    dir.write("level.dat", &[header, level].concat());

    let records = [
        // Water beside stairs in one cell is not one more block.
        (
            key(0, 0, &[47, 0]),
            subchunk(&["minecraft:oak_stairs", "minecraft:water"]),
        ),
        (key(0, 0, &[43]), biomes(1)),
        (key(1, 0, &[47, 0]), subchunk(&["minecraft:stone"])),
        (key(1, 0, &[43]), biomes(2)),
        // Unfinished chunks: no blocks yet.
        (key(2, 0, &[44]), vec![40]),
        (key(2, 0, &[43]), biomes(3)),
        (key(3, 0, &[47, 0]), subchunk(&["minecraft:air"])),
        (key(0, 1, &[47, 0]), subchunk(&["minecraft:stone"])),
        (key(0, 1, &[43]), biomes(2)),
    ];
    let mut batch = [0u8; 8].to_vec();
    batch[0] = 1;
    batch.extend((records.len() as u32).to_le_bytes());
    for (key, value) in records {
        batch.push(1);
        for part in [key, value] {
            varint(&mut batch, part.len());
            batch.extend(part);
        }
    }
    dir.write("db/CURRENT", b"MANIFEST-000001\n");
    // The log number.
    dir.write("db/MANIFEST-000001", &record(&[2, 2]));
    dir.write("db/000002.log", &record(&batch));
}

#[test]
fn a_bedrock_world_with_known_numbers_and_stopping() {
    let dir = Temp::new("bedrock");
    bedrock_world(&dir);
    let world = dir.open();
    let facts = world.facts();
    assert_eq!(facts.saved_by.as_deref(), Some("1.26.63"));
    assert_eq!((facts.data_version, facts.mods.len()), (None, 0));

    let counts = world.count(2, &JobState::default()).unwrap().unwrap();
    assert_eq!(
        counts,
        Counts {
            chunks: vec![(Dimension::Overworld, 2), (Dimension::Nether, 1)],
            blocks: 3 * 4096,
            kinds: 2,
            biomes: 2,
        }
    );

    let stopped = JobState::default();
    stopped.cancel();
    assert_eq!(world.count(2, &stopped).unwrap(), None);
}

#[test]
fn the_synthetic_world_has_no_facts_but_counts() {
    let world = Folders::default().open_world("synthetic:demo").unwrap();
    assert_eq!(world.facts(), Facts::default());
    let counts = world.count(1, &JobState::default()).unwrap().unwrap();
    assert!(counts.blocks > 0 && counts.kinds > 0 && !counts.chunks.is_empty());
}
