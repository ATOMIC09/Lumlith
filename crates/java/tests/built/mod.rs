//! Chunks and worlds with block entities and entities, and how the tests look into them.

// Every test file uses its own part of this.
#![allow(dead_code)]

use java::things::{DATA, Data, SHOWS, Shown, shown_from_text};
use java::{JavaWorld, Tag};
use world::{BlockState, Chunk, ChunkPos, Dimension, PropValue, WorldSource};

use crate::common::*;

pub const NEW: i32 = 4400;
pub const OLD: i32 = 2586;

pub fn int(v: i32) -> Tag {
    Tag::Int(v)
}

pub fn byte(v: i8) -> Tag {
    Tag::Byte(v)
}

pub fn list(items: Vec<Tag>) -> Tag {
    Tag::List(items)
}

pub fn doubles(v: [f64; 3]) -> Tag {
    list(v.map(Tag::Double).to_vec())
}

/// A section whose cells are air except those given by local x, y, z.
pub fn blocks_at(y: i8, placed: &[([usize; 3], Tag)]) -> Tag {
    let mut palette = vec![block("minecraft:air", &[])];
    let mut values = vec![0u16; 4096];
    for ([x, y, z], state) in placed {
        palette.push(state.clone());
        values[(y << 8) | (z << 4) | x] = (palette.len() - 1) as u16;
    }
    let bits = (usize::BITS - (palette.len() - 1).leading_zeros()).max(4) as usize;
    section(y, palette, Some(pack(&values, bits, false)))
}

/// A finished chunk from 1.18 on.
pub fn chunk_of(version: i32, sections: Vec<Tag>, block_entities: Vec<Tag>) -> Tag {
    compound(vec![
        ("DataVersion", int(version)),
        ("Status", text("minecraft:full")),
        ("sections", list(sections)),
        ("block_entities", list(block_entities)),
    ])
}

pub fn block_entity(id: &str, at: [i32; 3], mut rest: Vec<(&str, Tag)>) -> Tag {
    let mut entries = vec![
        ("id", text(id)),
        ("x", int(at[0])),
        ("y", int(at[1])),
        ("z", int(at[2])),
    ];
    entries.append(&mut rest);
    compound(entries)
}

/// A world of the data version `version` with these chunks and, from 1.17 on, entity files.
pub fn world_of(
    tag: &str,
    version: i32,
    chunks: &[(i32, i32, Tag)],
    entities: &[(i32, i32, Vec<Tag>)],
) -> (Temp, JavaWorld) {
    let temp = Temp::new(tag);
    write_level(&temp.0, vec![("DataVersion", int(version))]);
    let write = |folder: &str, stored: Vec<Stored>| {
        for rx in -1..=0 {
            for rz in -1..=0 {
                let part: Vec<Stored> = stored
                    .iter()
                    .filter(|s| (s.x >> 5, s.z >> 5) == (rx, rz))
                    .map(|s| Stored {
                        x: s.x,
                        z: s.z,
                        compression: s.compression,
                        data: s.data.clone(),
                    })
                    .collect();
                if !part.is_empty() {
                    write_region(&temp.0.join(folder), &part);
                }
            }
        }
    };
    write(
        "region",
        chunks
            .iter()
            .map(|(x, z, root)| Stored::new(*x, *z, root))
            .collect(),
    );
    write(
        "entities",
        entities
            .iter()
            .map(|(x, z, found)| {
                let root = compound(vec![
                    ("DataVersion", int(version)),
                    ("Entities", list(found.clone())),
                ]);
                Stored::new(*x, *z, &root)
            })
            .collect(),
    );
    let world = JavaWorld::open(&temp.0).unwrap();
    (temp, world)
}

pub fn read(world: &JavaWorld, x: i32, z: i32) -> Chunk {
    world
        .read_chunk(Dimension::Overworld, ChunkPos { x, z })
        .unwrap()
        .unwrap()
}

/// The state at local x, z and world y of layer 0.
pub fn at(chunk: &Chunk, [x, y, z]: [i32; 3]) -> Option<&BlockState> {
    chunk.block(0, x as usize, y, z as usize)
}

pub fn property<'a>(state: &'a BlockState, key: &str) -> Option<&'a str> {
    state.properties.iter().find_map(|(k, v)| match v {
        PropValue::Str(v) if k == key => Some(v.as_str()),
        _ => None,
    })
}

pub fn data_at(chunk: &Chunk, cell: [i32; 3]) -> Option<Data> {
    Data::from_text(property(at(chunk, cell)?, DATA)?)
}

pub fn shows_at(chunk: &Chunk, cell: [i32; 3]) -> Vec<Shown> {
    at(chunk, cell)
        .and_then(|s| property(s, SHOWS))
        .map(|t| shown_from_text(t).unwrap())
        .unwrap_or_default()
}

pub fn value<'a>(shown: &'a Shown, key: &str) -> Option<&'a str> {
    shown
        .properties
        .iter()
        .find(|p| p.0 == key)
        .map(|p| p.1.as_str())
}
