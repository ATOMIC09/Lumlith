//! Chunk keys of the world database.

use world::{ChunkPos, Dimension};

/// Tag of the 3D data record (heights and biomes).
pub const TAG_DATA_3D: u8 = 43;
/// Tag of the old 2D data record (heights and one biome id per column).
pub const TAG_DATA_2D: u8 = 45;
/// Tag of the chunk version record.
pub const TAG_VERSION: u8 = 44;
/// Tag of a sub-chunk record.
pub const TAG_SUBCHUNK: u8 = 47;
/// Tag of the block entity record.
pub const TAG_BLOCK_ENTITIES: u8 = 49;
/// Tag of the entity record of older worlds.
pub const TAG_ENTITIES: u8 = 50;

/// Start of the key that lists the entities of a chunk.
const ENTITY_LIST_PREFIX: &[u8] = b"digp";
/// Start of the key of one entity; its 8-byte id follows.
pub const ACTOR_PREFIX: &[u8] = b"actorprefix";

/// Every tag known to belong to a chunk record.
const CHUNK_TAGS: [u8; 17] = [
    43, 44, 45, 47, 48, 49, 50, 51, 53, 54, 57, 58, 63, 64, 65, 118, 119,
];

/// A parsed chunk key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkKey {
    /// The dimension the chunk belongs to.
    pub dim: Dimension,
    /// Chunk coordinates.
    pub pos: ChunkPos,
    /// The record tag.
    pub tag: u8,
    /// Sub-chunk index (section y), present only on sub-chunk records.
    pub subchunk: Option<i8>,
}

/// Reads a little-endian i32 at `at`; the caller has checked the length.
fn i32_at(key: &[u8], at: usize) -> i32 {
    i32::from_le_bytes([key[at], key[at + 1], key[at + 2], key[at + 3]])
}

/// Parses a database key as a chunk key; `None` for anything that is not one.
pub fn parse_chunk_key(key: &[u8]) -> Option<ChunkKey> {
    let len = key.len();
    if !matches!(len, 9 | 10 | 13 | 14) {
        return None;
    }
    let dim = if len >= 13 {
        match i32_at(key, 8) {
            1 => Dimension::Nether,
            2 => Dimension::End,
            _ => return None,
        }
    } else {
        Dimension::Overworld
    };
    let tag_at = if len >= 13 { 12 } else { 8 };
    let tag = key[tag_at];
    if !CHUNK_TAGS.contains(&tag) {
        return None;
    }
    let has_index = len == 10 || len == 14;
    if has_index && tag != TAG_SUBCHUNK {
        return None;
    }
    let subchunk = if has_index {
        Some(key[tag_at + 1] as i8)
    } else {
        None
    };
    Some(ChunkKey {
        dim,
        pos: ChunkPos {
            x: i32_at(key, 0),
            z: i32_at(key, 4),
        },
        tag,
        subchunk,
    })
}

/// The key bytes of a chunk record that is not a sub-chunk.
pub fn chunk_key(dim: Dimension, pos: ChunkPos, tag: u8) -> Vec<u8> {
    ChunkKey {
        dim,
        pos,
        tag,
        subchunk: None,
    }
    .to_bytes()
}

/// Parses the key that lists the entities of a chunk.
pub fn parse_entity_list_key(key: &[u8]) -> Option<(Dimension, ChunkPos)> {
    let rest = key.strip_prefix(ENTITY_LIST_PREFIX)?;
    let dim = match rest.len() {
        8 => Dimension::Overworld,
        12 => match i32_at(rest, 8) {
            1 => Dimension::Nether,
            2 => Dimension::End,
            _ => return None,
        },
        _ => return None,
    };
    let pos = ChunkPos {
        x: i32_at(rest, 0),
        z: i32_at(rest, 4),
    };
    Some((dim, pos))
}

/// The key that lists the entities of a chunk.
pub fn entity_list_key(dim: Dimension, pos: ChunkPos) -> Vec<u8> {
    let mut out = ENTITY_LIST_PREFIX.to_vec();
    out.extend_from_slice(&chunk_key(dim, pos, 0));
    out.pop();
    out
}

impl ChunkKey {
    /// The key bytes; overworld keys use the short form.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(14);
        out.extend_from_slice(&self.pos.x.to_le_bytes());
        out.extend_from_slice(&self.pos.z.to_le_bytes());
        match self.dim {
            Dimension::Overworld => {}
            Dimension::Nether => out.extend_from_slice(&1i32.to_le_bytes()),
            Dimension::End => out.extend_from_slice(&2i32.to_le_bytes()),
        }
        out.push(self.tag);
        if let Some(index) = self.subchunk {
            out.push(index as u8);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(x: i32, z: i32, dim: Option<i32>, tag: u8, index: Option<i8>) -> Vec<u8> {
        let mut k = Vec::new();
        k.extend_from_slice(&x.to_le_bytes());
        k.extend_from_slice(&z.to_le_bytes());
        if let Some(d) = dim {
            k.extend_from_slice(&d.to_le_bytes());
        }
        k.push(tag);
        if let Some(i) = index {
            k.push(i as u8);
        }
        k
    }

    #[test]
    fn nine_byte_key() {
        let k = parse_chunk_key(&raw(-5, 7, None, TAG_VERSION, None)).unwrap();
        assert_eq!(k.dim, Dimension::Overworld);
        assert_eq!(k.pos, ChunkPos { x: -5, z: 7 });
        assert_eq!(k.tag, TAG_VERSION);
        assert_eq!(k.subchunk, None);
        let k = parse_chunk_key(&raw(3, -9, None, TAG_DATA_3D, None)).unwrap();
        assert_eq!(k.pos, ChunkPos { x: 3, z: -9 });
    }

    #[test]
    fn ten_byte_key() {
        let k = parse_chunk_key(&raw(12, -300, None, TAG_SUBCHUNK, Some(-4))).unwrap();
        assert_eq!(k.dim, Dimension::Overworld);
        assert_eq!(k.pos, ChunkPos { x: 12, z: -300 });
        assert_eq!(k.subchunk, Some(-4));
        let k = parse_chunk_key(&raw(-12, 300, None, TAG_SUBCHUNK, Some(19))).unwrap();
        assert_eq!(k.pos, ChunkPos { x: -12, z: 300 });
        assert_eq!(k.subchunk, Some(19));
    }

    #[test]
    fn thirteen_byte_key() {
        let k = parse_chunk_key(&raw(-1, -2, Some(1), TAG_VERSION, None)).unwrap();
        assert_eq!(k.dim, Dimension::Nether);
        assert_eq!(k.pos, ChunkPos { x: -1, z: -2 });
        let k = parse_chunk_key(&raw(100, 200, Some(2), TAG_DATA_3D, None)).unwrap();
        assert_eq!(k.dim, Dimension::End);
        assert_eq!(k.pos, ChunkPos { x: 100, z: 200 });
    }

    #[test]
    fn fourteen_byte_key() {
        let k = parse_chunk_key(&raw(-40, 41, Some(1), TAG_SUBCHUNK, Some(3))).unwrap();
        assert_eq!(k.dim, Dimension::Nether);
        assert_eq!(k.pos, ChunkPos { x: -40, z: 41 });
        assert_eq!(k.subchunk, Some(3));
        let k = parse_chunk_key(&raw(40, -41, Some(2), TAG_SUBCHUNK, Some(-1))).unwrap();
        assert_eq!(k.dim, Dimension::End);
        assert_eq!(k.subchunk, Some(-1));
    }

    #[test]
    fn text_keys_are_rejected() {
        for text in [
            "Overworld",
            "BiomeData",
            "mobevents",
            "scoreboard",
            "~local_player",
        ] {
            assert_eq!(parse_chunk_key(text.as_bytes()), None, "{text}");
        }
    }

    #[test]
    fn wrong_shapes_are_rejected() {
        // Index byte on a tag that has none.
        assert_eq!(
            parse_chunk_key(&raw(0, 0, None, TAG_VERSION, Some(0))),
            None
        );
        // Dimensions other than 1 and 2.
        assert_eq!(
            parse_chunk_key(&raw(0, 0, Some(0), TAG_VERSION, None)),
            None
        );
        assert_eq!(
            parse_chunk_key(&raw(0, 0, Some(3), TAG_VERSION, None)),
            None
        );
        assert_eq!(
            parse_chunk_key(&raw(0, 0, Some(3), TAG_SUBCHUNK, Some(0))),
            None
        );
        // Unknown tag.
        assert_eq!(parse_chunk_key(&raw(0, 0, None, 99, None)), None);
        // Other lengths.
        assert_eq!(parse_chunk_key(&[]), None);
        assert_eq!(parse_chunk_key(&[0; 8]), None);
        assert_eq!(parse_chunk_key(&[0; 11]), None);
        assert_eq!(parse_chunk_key(&[0; 15]), None);
    }

    #[test]
    fn entity_list_keys() {
        for dim in [Dimension::Overworld, Dimension::Nether, Dimension::End] {
            let pos = ChunkPos { x: -9, z: 31 };
            let key = entity_list_key(dim, pos);
            let len = if dim == Dimension::Overworld { 12 } else { 16 };
            assert_eq!(key.len(), len);
            assert_eq!(parse_entity_list_key(&key), Some((dim, pos)));
            assert_eq!(parse_chunk_key(&key), None);
        }
        assert_eq!(parse_entity_list_key(b"digp"), None);
        assert_eq!(parse_entity_list_key(&raw(0, 0, None, 47, None)), None);
    }

    #[test]
    fn to_bytes_round_trips() {
        for dim in [Dimension::Overworld, Dimension::Nether, Dimension::End] {
            for (tag, subchunk) in [
                (TAG_VERSION, None),
                (TAG_DATA_3D, None),
                (TAG_SUBCHUNK, Some(-4)),
                (TAG_SUBCHUNK, Some(19)),
            ] {
                let key = ChunkKey {
                    dim,
                    pos: ChunkPos { x: -123, z: 456 },
                    tag,
                    subchunk,
                };
                let bytes = key.to_bytes();
                let expected_len = match (dim, subchunk) {
                    (Dimension::Overworld, None) => 9,
                    (Dimension::Overworld, Some(_)) => 10,
                    (_, None) => 13,
                    (_, Some(_)) => 14,
                };
                assert_eq!(bytes.len(), expected_len);
                assert_eq!(parse_chunk_key(&bytes), Some(key));
            }
        }
    }
}
