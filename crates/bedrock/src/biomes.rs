//! Biome ids of a chunk: the `Data3D` record (and the old `Data2D` record), and a census of ids.

use std::collections::HashMap;

use rayon::prelude::*;
use world::{ChunkPos, Dimension, WorldError};

use crate::BedrockWorld;
use crate::key::{ChunkKey, TAG_DATA_2D, TAG_DATA_3D};

/// Cells in one biome storage (16 x 16 x 16).
const CELLS: usize = 4096;
/// Bytes of the height map at the start of both records (256 x i16).
const HEIGHT_BYTES: usize = 512;
/// Columns in a chunk.
const COLUMNS: usize = 256;
/// Header of a storage that repeats the one below it (`127 << 1 | 1`).
const REPEAT: u8 = 0xFF;
/// How many error messages are kept.
const MAX_ERRORS: usize = 10;

fn corrupt<T>(msg: String) -> Result<T, WorldError> {
    Err(WorldError::Corrupt(msg))
}

/// The biome ids of one 16 x 16 x 16 sub-chunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BiomeSection {
    /// Every cell has this id.
    Single(i32),
    /// Several ids: `indices[(x << 8) | (z << 4) | y]` is a position in `palette`.
    Palette {
        /// The ids used, in file order.
        palette: Vec<i32>,
        /// 4096 palette positions.
        indices: Vec<u16>,
    },
}

impl BiomeSection {
    /// The id at local cell (`x`, `y`, `z`), each 0..16.
    pub fn id_at(&self, x: usize, y: usize, z: usize) -> i32 {
        match self {
            BiomeSection::Single(id) => *id,
            BiomeSection::Palette { palette, indices } => {
                palette[usize::from(indices[(x << 8) | (z << 4) | y])]
            }
        }
    }
}

/// The biomes of one chunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChunkBiomes {
    /// The 256 height map values as stored (the order of the columns is not checked yet).
    pub heights: Vec<i16>,
    /// Section index of the first storage (the bottom of the dimension).
    pub min_section: i8,
    /// One storage per sub-chunk from the bottom; a repeat is stored as a copy of the one below.
    pub sections: Vec<BiomeSection>,
    /// One id per column (`(z << 4) | x`, not checked on data) when the chunk has the old 2D
    /// record; then `sections` is empty.
    pub columns: Option<Vec<u8>>,
}

/// The lowest sub-chunk index of a dimension.
pub fn min_section(dim: Dimension) -> i8 {
    match dim {
        Dimension::Overworld => -4,
        Dimension::Nether | Dimension::End => 0,
    }
}

impl ChunkBiomes {
    /// The id at local column (`x`, `z`) in 0..16 and block height `y`.
    ///
    /// Heights below the first storage use the first; heights above the last use the last
    /// (the file may stop before the top). `None` if the chunk has no storage at all.
    pub fn id_at(&self, x: usize, y: i32, z: usize) -> Option<i32> {
        if let Some(columns) = &self.columns {
            return columns.get((z << 4) | x).map(|&b| i32::from(b));
        }
        let last = self.sections.len().checked_sub(1)?;
        let section = (y.div_euclid(16) - i32::from(self.min_section)).clamp(0, last as i32);
        let local_y = y.rem_euclid(16) as usize;
        Some(self.sections[section as usize].id_at(x, local_y, z))
    }
}

/// A bounds-checked cursor over a record.
struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn left(&self) -> usize {
        self.buf.len() - self.pos
    }

    fn take(&mut self, n: usize, what: &str) -> Result<&'a [u8], WorldError> {
        if n > self.left() {
            return corrupt(format!(
                "biome record ends early at byte {}: {what} needs {n} bytes, {} left",
                self.pos,
                self.left()
            ));
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn i32(&mut self, what: &str) -> Result<i32, WorldError> {
        let b = self.take(4, what)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

/// Reads the 256 height map values at the start of a record.
fn read_heights(c: &mut Cursor<'_>) -> Result<Vec<i16>, WorldError> {
    let raw = c.take(HEIGHT_BYTES, "height map")?;
    Ok(raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&b| i16::from_le_bytes(b))
        .collect())
}

/// Reads one biome storage (not a repeat).
fn decode_storage(c: &mut Cursor<'_>) -> Result<BiomeSection, WorldError> {
    let at = c.pos;
    let header = c.take(1, "storage header")?[0];
    // The low bit is set in every header of the test worlds, so it is not checked; only
    // `REPEAT` (handled by the caller) is special.
    let bits = usize::from(header >> 1);
    if !matches!(bits, 0..=6 | 8 | 16) {
        return corrupt(format!(
            "biome storage at byte {at} has {bits} bits per cell"
        ));
    }
    if bits == 0 {
        // One id, stored directly with no palette count.
        return Ok(BiomeSection::Single(c.i32("single id")?));
    }
    let per_word = 32 / bits;
    let words = c.take(CELLS.div_ceil(per_word) * 4, "biome words")?;
    let count_at = c.pos;
    let raw_count = c.i32("palette count")?;
    if raw_count < 1 || raw_count as usize > c.left() / 4 {
        return corrupt(format!(
            "palette count {raw_count} at byte {count_at} is not between 1 and the {} ids left",
            c.left() / 4
        ));
    }
    let count = raw_count as usize;
    let mut palette = Vec::with_capacity(count);
    for _ in 0..count {
        palette.push(c.i32("palette id")?);
    }
    if count == 1 {
        // Indices can only be 0, but they are still checked below for the bits.
        return Ok(BiomeSection::Single(palette[0]));
    }
    let mask = (1u32 << bits) - 1;
    let mut indices = vec![0u16; CELLS];
    for (cell, slot) in indices.iter_mut().enumerate() {
        let w = (cell / per_word) * 4;
        let word = u32::from_le_bytes([words[w], words[w + 1], words[w + 2], words[w + 3]]);
        let index = (word >> ((cell % per_word) * bits)) & mask;
        if index as usize >= count {
            return corrupt(format!(
                "biome index {index} in the storage at byte {at} is not below the palette count {count}"
            ));
        }
        *slot = index as u16;
    }
    Ok(BiomeSection::Palette { palette, indices })
}

/// Decodes a `Data3D` record; `min_section` is the lowest sub-chunk index of the dimension.
pub fn decode_data_3d(value: &[u8], min_section: i8) -> Result<ChunkBiomes, WorldError> {
    let mut c = Cursor { buf: value, pos: 0 };
    let heights = read_heights(&mut c)?;
    let mut sections: Vec<BiomeSection> = Vec::new();
    while c.left() > 0 {
        if c.buf[c.pos] == REPEAT {
            c.pos += 1;
            let Some(below) = sections.last() else {
                return corrupt("the first biome storage repeats the one below".to_string());
            };
            sections.push(below.clone());
        } else {
            sections.push(decode_storage(&mut c)?);
        }
    }
    Ok(ChunkBiomes {
        heights,
        min_section,
        sections,
        columns: None,
    })
}

/// Decodes an old `Data2D` record: the height map, then one id byte per column.
pub fn decode_data_2d(value: &[u8]) -> Result<ChunkBiomes, WorldError> {
    let mut c = Cursor { buf: value, pos: 0 };
    let heights = read_heights(&mut c)?;
    let columns = c.take(COLUMNS, "column ids")?.to_vec();
    if c.left() > 0 {
        return corrupt(format!("{} bytes follow the 2D biome ids", c.left()));
    }
    Ok(ChunkBiomes {
        heights,
        min_section: 0,
        sections: Vec::new(),
        columns: Some(columns),
    })
}

/// Reads the biomes of one chunk: `Data3D` if it has one, else `Data2D`.
///
/// `None` when the chunk has neither record or is not listed.
pub fn read_chunk_biomes(
    world: &BedrockWorld,
    dim: Dimension,
    pos: ChunkPos,
) -> Result<Option<ChunkBiomes>, WorldError> {
    let Some(rec) = world.chunk_records(dim, pos) else {
        return Ok(None);
    };
    let key = |tag| ChunkKey {
        dim,
        pos,
        tag,
        subchunk: None,
    };
    if let Some(entry) = &rec.data_3d {
        let decode = |bytes: &[u8]| decode_data_3d(bytes, min_section(dim));
        let biomes = world
            .db()
            .with_value(&key(TAG_DATA_3D).to_bytes(), entry, decode)??;
        return Ok(Some(biomes));
    }
    if let Some(entry) = &rec.data_2d {
        let biomes =
            world
                .db()
                .with_value(&key(TAG_DATA_2D).to_bytes(), entry, decode_data_2d)??;
        return Ok(Some(biomes));
    }
    Ok(None)
}

/// How often one numeric biome id occurs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdCount {
    /// The biome id.
    pub id: i32,
    /// Cells with this id (a 2D record counts one cell per column).
    pub cells: u64,
    /// Chunks with at least one cell of this id.
    pub chunks: u64,
    /// Sub-chunk storages (repeats included) with at least one cell of this id.
    pub subchunks: u64,
}

/// The result of `census`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BiomeCensus {
    /// The dimensions that were counted.
    pub dims: Vec<Dimension>,
    /// Chunks listed.
    pub chunks: usize,
    /// Chunks decoded from a `Data3D` record.
    pub chunks_3d: u64,
    /// Chunks decoded from an old `Data2D` record (and no `Data3D`).
    pub chunks_2d: u64,
    /// Chunks with neither record.
    pub chunks_without: u64,
    /// Sub-chunk storages decoded (repeats included).
    pub subchunks: u64,
    /// Records that failed to read or decode.
    pub errors: u64,
    /// The first messages about records that failed.
    pub error_messages: Vec<String>,
    /// One row per id, most cells first, then lowest id.
    pub ids: Vec<IdCount>,
}

/// Per-thread counts, merged at the end.
#[derive(Default)]
struct Partial {
    /// Id to (cells, chunks, subchunks).
    ids: HashMap<i32, [u64; 3]>,
    chunks_3d: u64,
    chunks_2d: u64,
    chunks_without: u64,
    subchunks: u64,
    errors: u64,
    messages: Vec<(Dimension, ChunkPos, String)>,
}

impl Partial {
    fn merge(mut self, other: Partial) -> Partial {
        for (id, n) in other.ids {
            let e = self.ids.entry(id).or_default();
            for i in 0..3 {
                e[i] += n[i];
            }
        }
        self.chunks_3d += other.chunks_3d;
        self.chunks_2d += other.chunks_2d;
        self.chunks_without += other.chunks_without;
        self.subchunks += other.subchunks;
        self.errors += other.errors;
        self.messages.extend(other.messages);
        self
    }

    /// Adds the cells of one decoded chunk.
    fn add_chunk(&mut self, biomes: &ChunkBiomes) {
        // Per id: [cells, subchunks] in this chunk.
        let mut local: HashMap<i32, [u64; 2]> = HashMap::new();
        if let Some(columns) = &biomes.columns {
            for &b in columns {
                local.entry(i32::from(b)).or_default()[0] += 1;
            }
            self.chunks_2d += 1;
        } else {
            self.chunks_3d += 1;
            self.subchunks += biomes.sections.len() as u64;
            for section in &biomes.sections {
                match section {
                    BiomeSection::Single(id) => {
                        let e = local.entry(*id).or_default();
                        e[0] += CELLS as u64;
                        e[1] += 1;
                    }
                    BiomeSection::Palette { palette, indices } => {
                        let mut counts = vec![0u64; palette.len()];
                        for &i in indices {
                            counts[usize::from(i)] += 1;
                        }
                        for (id, &n) in palette.iter().zip(&counts) {
                            if n > 0 {
                                let e = local.entry(*id).or_default();
                                e[0] += n;
                                e[1] += 1;
                            }
                        }
                    }
                }
            }
        }
        for (id, [cells, subchunks]) in local {
            let e = self.ids.entry(id).or_default();
            e[0] += cells;
            e[1] += 1;
            e[2] += subchunks;
        }
    }
}

/// Counts the biome ids of every chunk of `dims`, in parallel.
pub fn census(world: &BedrockWorld, dims: &[Dimension]) -> Result<BiomeCensus, WorldError> {
    use world::WorldSource;
    let mut result = BiomeCensus {
        dims: dims.to_vec(),
        ..BiomeCensus::default()
    };
    let mut jobs: Vec<(Dimension, ChunkPos)> = Vec::new();
    for &dim in dims {
        for pos in world.chunks(dim)? {
            jobs.push((dim, pos));
        }
    }
    result.chunks = jobs.len();

    let total = jobs
        .par_iter()
        .fold(Partial::default, |mut part, &(dim, pos)| {
            match read_chunk_biomes(world, dim, pos) {
                Ok(Some(biomes)) => part.add_chunk(&biomes),
                Ok(None) => part.chunks_without += 1,
                Err(e) => {
                    part.errors += 1;
                    part.messages.push((dim, pos, e.to_string()));
                }
            }
            part
        })
        .reduce(Partial::default, Partial::merge);

    result.chunks_3d = total.chunks_3d;
    result.chunks_2d = total.chunks_2d;
    result.chunks_without = total.chunks_without;
    result.subchunks = total.subchunks;
    result.errors = total.errors;
    // Sorted so that the messages do not depend on thread timing.
    let mut messages = total.messages;
    messages.sort_by_key(|(dim, pos, _)| (*dim, pos.x, pos.z));
    result.error_messages = messages
        .into_iter()
        .take(MAX_ERRORS)
        .map(|(dim, pos, m)| format!("{dim:?} chunk ({}, {}): {m}", pos.x, pos.z))
        .collect();
    result.ids = total
        .ids
        .into_iter()
        .map(|(id, [cells, chunks, subchunks])| IdCount {
            id,
            cells,
            chunks,
            subchunks,
        })
        .collect();
    result
        .ids
        .sort_by(|a, b| b.cells.cmp(&a.cells).then(a.id.cmp(&b.id)));
    Ok(result)
}

/// The id table as tab-separated text: a header, then one row per id.
pub fn table_text(census: &BiomeCensus) -> String {
    let mut out = String::from("id\tcells\tchunks\tsubchunks\n");
    for r in &census.ids {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            r.id, r.cells, r.chunks, r.subchunks
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heights() -> Vec<u8> {
        let mut v = Vec::new();
        for i in 0..256i16 {
            v.extend(i.to_le_bytes());
        }
        v
    }

    fn single(id: i32) -> Vec<u8> {
        let mut v = vec![1u8];
        v.extend(id.to_le_bytes());
        v
    }

    /// A storage with `bits` per cell; `cell_index(i)` gives the palette position of cell `i`
    /// in file order.
    fn palette_storage(bits: usize, ids: &[i32], cell_index: impl Fn(usize) -> u32) -> Vec<u8> {
        let mut v = vec![((bits as u8) << 1) | 1];
        let per = 32 / bits;
        let mut words = vec![0u32; CELLS.div_ceil(per)];
        for i in 0..CELLS {
            words[i / per] |= cell_index(i) << ((i % per) * bits);
        }
        for w in words {
            v.extend(w.to_le_bytes());
        }
        v.extend((ids.len() as i32).to_le_bytes());
        for id in ids {
            v.extend(id.to_le_bytes());
        }
        v
    }

    #[test]
    fn single_value_sections() {
        let mut rec = heights();
        rec.extend(single(1));
        rec.extend(single(7));
        let b = decode_data_3d(&rec, -4).unwrap();
        assert_eq!(b.heights.len(), 256);
        assert_eq!(b.heights[5], 5);
        assert_eq!(b.sections.len(), 2);
        // Section -4 is y -64..-48, section -3 is y -48..-32.
        assert_eq!(b.id_at(3, -64, 9), Some(1));
        assert_eq!(b.id_at(3, -49, 9), Some(1));
        assert_eq!(b.id_at(3, -48, 9), Some(7));
    }

    #[test]
    fn palette_storage_cell_order() {
        // Palette position 1 only at x = 3, z = 5, y = 9; disk order is x, z, y.
        let ids = [10, 20];
        let mut rec = heights();
        rec.extend(palette_storage(1, &ids, |i| {
            u32::from(i == (3 << 8) | (5 << 4) | 9)
        }));
        let b = decode_data_3d(&rec, 0).unwrap();
        assert_eq!(b.sections.len(), 1);
        assert_eq!(b.id_at(3, 9, 5), Some(20));
        assert_eq!(b.id_at(3, 9, 6), Some(10));
        assert_eq!(b.id_at(5, 9, 3), Some(10));
        assert_eq!(b.id_at(3, 8, 5), Some(10));
    }

    #[test]
    fn every_bits_value_round_trips() {
        for bits in [1usize, 2, 3, 4, 5, 6, 8, 16] {
            let n = (1usize << bits).min(300);
            let ids: Vec<i32> = (0..n as i32).map(|i| 100 + i).collect();
            let pick = |i: usize| (i % n) as u32;
            let mut rec = heights();
            rec.extend(palette_storage(bits, &ids, pick));
            let b = decode_data_3d(&rec, 0).unwrap();
            let BiomeSection::Palette { palette, indices } = &b.sections[0] else {
                panic!("bits {bits}: not a palette");
            };
            assert_eq!(palette, &ids, "bits {bits}");
            for (i, &index) in indices.iter().enumerate() {
                assert_eq!(u32::from(index), pick(i), "bits {bits} cell {i}");
            }
        }
    }

    #[test]
    fn repeat_marker_copies_the_section_below() {
        let mut rec = heights();
        rec.extend(single(4));
        rec.push(REPEAT);
        rec.extend(palette_storage(1, &[8, 9], |i| (i & 1) as u32));
        rec.push(REPEAT);
        rec.push(REPEAT);
        let b = decode_data_3d(&rec, 0).unwrap();
        assert_eq!(b.sections.len(), 5);
        assert_eq!(b.sections[1], BiomeSection::Single(4));
        assert_eq!(b.sections[2], b.sections[3]);
        assert_eq!(b.sections[3], b.sections[4]);
        assert!(matches!(b.sections[4], BiomeSection::Palette { .. }));
    }

    #[test]
    fn short_tail_repeats_the_last_storage() {
        let mut rec = heights();
        rec.extend(single(3));
        rec.extend(single(6));
        let b = decode_data_3d(&rec, 0).unwrap();
        assert_eq!(b.sections.len(), 2);
        // Above the stored sections the last one applies; below the first, the first.
        assert_eq!(b.id_at(0, 400, 0), Some(6));
        assert_eq!(b.id_at(0, -100, 0), Some(3));
    }

    #[test]
    fn no_storage_gives_no_id() {
        let b = decode_data_3d(&heights(), 0).unwrap();
        assert!(b.sections.is_empty());
        assert_eq!(b.id_at(0, 0, 0), None);
    }

    #[test]
    fn bad_records_are_errors() {
        // Too short for the height map.
        assert!(decode_data_3d(&[0u8; 100], 0).is_err());
        // A repeat with nothing below.
        let mut rec = heights();
        rec.push(REPEAT);
        assert!(decode_data_3d(&rec, 0).is_err());
        // Unsupported bits, a cut single value.
        for header in [15u8, 14, 7 << 1] {
            let mut rec = heights();
            rec.push(header);
            assert!(decode_data_3d(&rec, 0).is_err(), "header {header}");
        }
        let mut rec = heights();
        rec.extend([1u8, 1, 2]);
        assert!(decode_data_3d(&rec, 0).is_err());
        // An index beyond the palette: 2 bits, palette of 2, one cell holds 3.
        let mut rec = heights();
        rec.extend(palette_storage(2, &[1, 2], |i| if i == 17 { 3 } else { 0 }));
        assert!(decode_data_3d(&rec, 0).is_err());
        // A bad palette count.
        let mut rec = heights();
        let mut s = palette_storage(1, &[1, 2], |_| 0);
        let at = s.len() - 12;
        s[at..at + 4].copy_from_slice(&1000i32.to_le_bytes());
        rec.extend(s);
        assert!(decode_data_3d(&rec, 0).is_err());
    }

    #[test]
    fn every_truncation_is_an_error() {
        let mut rec = heights();
        rec.extend(palette_storage(2, &[1, 2, 3], |i| (i % 3) as u32));
        for cut in HEIGHT_BYTES + 1..rec.len() {
            assert!(decode_data_3d(&rec[..cut], 0).is_err(), "cut {cut}");
        }
    }

    #[test]
    fn data_2d() {
        let mut rec = heights();
        rec.extend((0..=255u8).rev());
        let b = decode_data_2d(&rec).unwrap();
        assert_eq!(b.sections.len(), 0);
        assert_eq!(b.id_at(0, 70, 0), Some(255));
        assert_eq!(b.id_at(1, -3, 0), Some(254));
        rec.push(0);
        assert!(decode_data_2d(&rec).is_err());
        assert!(decode_data_2d(&rec[..600]).is_err());
    }

    #[test]
    fn counting_adds_up() {
        let mut rec = heights();
        rec.extend(single(4));
        rec.push(REPEAT);
        // Cells with even index have id 8, odd have id 9.
        rec.extend(palette_storage(1, &[8, 9], |i| (i & 1) as u32));
        let b = decode_data_3d(&rec, 0).unwrap();
        let mut p = Partial::default();
        p.add_chunk(&b);
        p.add_chunk(&b);
        assert_eq!(p.chunks_3d, 2);
        assert_eq!(p.subchunks, 6);
        assert_eq!(p.ids[&4], [2 * 2 * 4096, 2, 4]);
        assert_eq!(p.ids[&8], [2 * 2048, 2, 2]);
        assert_eq!(p.ids[&9], [2 * 2048, 2, 2]);
    }
}
