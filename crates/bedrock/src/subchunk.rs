//! Sub-chunk records: 16 x 16 x 16 blocks in one or two palette layers.

use world::{BlockState, Section, SectionLayer, WorldError};

use crate::nbt::read_block_state;

/// Blocks in a section.
const CELLS: usize = 4096;

fn corrupt<T>(msg: String) -> Result<T, WorldError> {
    Err(WorldError::Corrupt(msg))
}

/// A bounds-checked cursor over the record.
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
                "sub-chunk ends early at byte {}: {what} needs {n} bytes, {} left",
                self.pos,
                self.left()
            ));
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn u8(&mut self, what: &str) -> Result<u8, WorldError> {
        Ok(self.take(1, what)?[0])
    }
}

/// Decodes the value of a sub-chunk record. `key_index` is the section index
/// from the record's key; version 9 records carry it again and must agree.
pub fn decode_subchunk(value: &[u8], key_index: i8) -> Result<Section, WorldError> {
    let mut c = Cursor { buf: value, pos: 0 };
    let version = c.u8("version")?;
    let layer_count = match version {
        1 => 1,
        8 => c.u8("layer count")?,
        9 => {
            let count = c.u8("layer count")?;
            let at = c.pos;
            let y = c.u8("section y")? as i8;
            if y != key_index {
                return corrupt(format!(
                    "sub-chunk y {y} at byte {at} does not match the key index {key_index}"
                ));
            }
            count
        }
        0 | 2..=7 => {
            return Err(WorldError::Unsupported(format!(
                "old sub-chunk version {version}"
            )));
        }
        _ => return corrupt(format!("unknown sub-chunk version {version} at byte 0")),
    };
    if !(1..=2).contains(&layer_count) {
        return corrupt(format!(
            "sub-chunk has {layer_count} layers; expected 1 or 2"
        ));
    }
    let mut layers = Vec::with_capacity(usize::from(layer_count));
    for _ in 0..layer_count {
        layers.push(decode_layer(&mut c)?);
    }
    if c.left() != 0 {
        return corrupt(format!(
            "{} bytes left after the last layer at byte {}",
            c.left(),
            c.pos
        ));
    }
    Ok(Section {
        y: key_index,
        layers,
    })
}

/// Reads one block state at the cursor.
fn read_state(c: &mut Cursor<'_>) -> Result<BlockState, WorldError> {
    let at = c.pos;
    match read_block_state(&c.buf[c.pos..]) {
        Ok((state, used)) => {
            c.pos += used;
            Ok(state)
        }
        Err(WorldError::Corrupt(msg)) => corrupt(format!("block state at byte {at}: {msg}")),
        Err(e) => Err(e),
    }
}

fn decode_layer(c: &mut Cursor<'_>) -> Result<SectionLayer, WorldError> {
    let at = c.pos;
    let header = c.u8("layer header")?;
    if header & 1 == 1 {
        return corrupt(format!(
            "layer at byte {at} uses runtime ids (header {header})"
        ));
    }
    let bits = usize::from(header >> 1);
    if !matches!(bits, 0..=6 | 8 | 16) {
        return corrupt(format!("layer at byte {at} has {bits} bits per block"));
    }
    if bits == 0 {
        let state = read_state(c)?;
        return Ok(SectionLayer {
            palette: vec![state],
            indices: Vec::new(),
        });
    }

    let per_word = 32 / bits;
    let word_count = CELLS.div_ceil(per_word);
    let words_at = c.pos;
    let words = c.take(word_count * 4, "block words")?;

    let count_at = c.pos;
    let raw_count = i32::from_le_bytes(
        c.take(4, "palette count")?
            .try_into()
            .expect("took 4 bytes"),
    );
    if raw_count < 1 || raw_count as usize > c.left() {
        return corrupt(format!(
            "palette count {raw_count} at byte {count_at} is not between 1 and the {} bytes left",
            c.left()
        ));
    }
    let count = raw_count as usize;
    let mut palette = Vec::with_capacity(count.min(256));
    for _ in 0..count {
        palette.push(read_state(c)?);
    }

    // Disk order is x, z, y with y fastest; ours is y, z, x with x fastest.
    let mask = (1u32 << bits) - 1;
    let keep = count > 1;
    let mut indices = if keep { vec![0u16; CELLS] } else { Vec::new() };
    for (at, word) in words.as_chunks::<4>().0.iter().enumerate() {
        let mut word = u32::from_le_bytes(*word);
        let first = at * per_word;
        for disk in first..(first + per_word).min(CELLS) {
            let index = word & mask;
            word >>= bits;
            if index as usize >= count {
                return corrupt(format!(
                    "block index {index} at byte {} is not below the palette count {count}",
                    words_at + at * 4
                ));
            }
            if keep {
                // x, z and y from their places in the disk order to those of ours.
                indices[((disk & 15) << 8) | (disk & 0xf0) | (disk >> 8)] = index as u16;
            }
        }
    }
    Ok(SectionLayer { palette, indices })
}

#[cfg(test)]
mod tests {
    use super::*;
    use world::PropValue;

    fn put_str(v: &mut Vec<u8>, s: &str) {
        v.extend_from_slice(&(s.len() as u16).to_le_bytes());
        v.extend_from_slice(s.as_bytes());
    }

    /// A block state as a named compound with name, states and version fields.
    fn encode_state(state: &BlockState) -> Vec<u8> {
        let mut v = vec![10u8];
        put_str(&mut v, "");
        v.push(8);
        put_str(&mut v, "name");
        put_str(&mut v, &state.name);
        v.push(10);
        put_str(&mut v, "states");
        for (key, value) in &state.properties {
            match value {
                PropValue::Bool(b) => {
                    v.push(1);
                    put_str(&mut v, key);
                    v.push(u8::from(*b));
                }
                PropValue::Int(i) => {
                    v.push(3);
                    put_str(&mut v, key);
                    v.extend_from_slice(&i.to_le_bytes());
                }
                PropValue::Str(s) => {
                    v.push(8);
                    put_str(&mut v, key);
                    put_str(&mut v, s);
                }
            }
        }
        v.push(0);
        v.push(3);
        put_str(&mut v, "version");
        v.extend_from_slice(&18_000_000i32.to_le_bytes());
        v.push(0);
        v
    }

    fn state(name: &str) -> BlockState {
        BlockState::new(name, vec![])
    }

    /// Our order to disk order.
    fn to_disk(ours: &[u16]) -> Vec<u16> {
        let mut disk = vec![0u16; CELLS];
        for y in 0..16 {
            for z in 0..16 {
                for x in 0..16 {
                    disk[(x << 8) | (z << 4) | y] = ours[(y << 8) | (z << 4) | x];
                }
            }
        }
        disk
    }

    /// A layer from indices already in disk order.
    fn encode_layer_disk(bits: usize, palette: &[BlockState], disk: &[u16]) -> Vec<u8> {
        let mut v = vec![(bits as u8) << 1];
        if bits == 0 {
            v.extend_from_slice(&encode_state(&palette[0]));
            return v;
        }
        let per = 32 / bits;
        let mut words = vec![0u32; CELLS.div_ceil(per)];
        for (i, &idx) in disk.iter().enumerate() {
            words[i / per] |= u32::from(idx) << ((i % per) * bits);
        }
        for w in words {
            v.extend_from_slice(&w.to_le_bytes());
        }
        v.extend_from_slice(&(palette.len() as i32).to_le_bytes());
        for s in palette {
            v.extend_from_slice(&encode_state(s));
        }
        v
    }

    fn encode_layer(bits: usize, palette: &[BlockState], ours: &[u16]) -> Vec<u8> {
        encode_layer_disk(bits, palette, &to_disk(ours))
    }

    fn record(version: u8, y: i8, layers: &[Vec<u8>]) -> Vec<u8> {
        let mut v = vec![version];
        match version {
            9 => v.extend_from_slice(&[layers.len() as u8, y as u8]),
            8 => v.push(layers.len() as u8),
            _ => {}
        }
        for l in layers {
            v.extend_from_slice(l);
        }
        v
    }

    fn big_palette(n: usize) -> Vec<BlockState> {
        (0..n).map(|i| state(&format!("minecraft:b{i}"))).collect()
    }

    /// Indices that use the whole palette, including its last entry.
    fn pattern(n: usize) -> Vec<u16> {
        let mut v: Vec<u16> = (0..CELLS).map(|k| ((k * 40503 + 17) % n) as u16).collect();
        v[0] = (n - 1) as u16;
        v
    }

    #[test]
    fn every_bits_value_round_trips() {
        for bits in [1usize, 2, 3, 4, 5, 6, 8, 16] {
            let n = 1usize << bits;
            let palette = big_palette(n);
            let ours = pattern(n);
            let bytes = record(9, -4, &[encode_layer(bits, &palette, &ours)]);
            let section = decode_subchunk(&bytes, -4).unwrap();
            assert_eq!(section.y, -4);
            assert_eq!(section.layers.len(), 1, "bits {bits}");
            assert_eq!(section.layers[0].palette, palette, "bits {bits}");
            assert_eq!(section.layers[0].indices, ours, "bits {bits}");
        }
    }

    #[test]
    fn bits_zero_is_one_state() {
        let air = state("minecraft:air");
        let bytes = record(
            9,
            3,
            &[encode_layer_disk(0, std::slice::from_ref(&air), &[])],
        );
        let section = decode_subchunk(&bytes, 3).unwrap();
        assert_eq!(section.layers[0].palette, vec![air]);
        assert!(section.layers[0].indices.is_empty());
    }

    #[test]
    fn one_entry_palette_stores_no_indices() {
        let stone = state("minecraft:stone");
        let bytes = record(
            9,
            0,
            &[encode_layer(
                1,
                std::slice::from_ref(&stone),
                &vec![0; CELLS],
            )],
        );
        let section = decode_subchunk(&bytes, 0).unwrap();
        assert!(section.layers[0].indices.is_empty());
        assert_eq!(section.layers[0].get(15, 15, 15), &stone);
    }

    #[test]
    fn one_and_two_layers_in_every_version() {
        let p1 = big_palette(2);
        let p2 = big_palette(16);
        let l1 = encode_layer(1, &p1, &pattern(2));
        let l2 = encode_layer(4, &p2, &pattern(16));
        for version in [1u8, 8, 9] {
            let one = decode_subchunk(&record(version, 5, std::slice::from_ref(&l1)), 5).unwrap();
            assert_eq!(one.layers.len(), 1, "version {version}");
            assert_eq!(one.y, 5);
            if version != 1 {
                let two =
                    decode_subchunk(&record(version, 5, &[l1.clone(), l2.clone()]), 5).unwrap();
                assert_eq!(two.layers.len(), 2, "version {version}");
                assert_eq!(two.layers[1].palette, p2);
                assert_eq!(two.layers[1].indices, pattern(16));
            }
        }
    }

    #[test]
    fn disk_order_is_x_then_z_then_y() {
        let palette = vec![state("minecraft:air"), state("minecraft:stone")];
        let mut disk = vec![0u16; CELLS];
        // x 1, y 2, z 3.
        disk[(1 << 8) | (3 << 4) | 2] = 1;
        let bytes = record(9, 0, &[encode_layer_disk(1, &palette, &disk)]);
        let section = decode_subchunk(&bytes, 0).unwrap();
        let layer = &section.layers[0];
        assert_eq!(layer.get(1, 2, 3).name, "minecraft:stone");
        let stones = layer.indices.iter().filter(|&&i| i == 1).count();
        assert_eq!(stones, 1);
        assert_eq!(layer.get(2, 1, 3).name, "minecraft:air");
    }

    #[test]
    fn properties_are_kept() {
        let log = BlockState::new(
            "minecraft:log",
            vec![
                ("axis".into(), PropValue::Str("y".into())),
                ("lit".into(), PropValue::Bool(true)),
                ("level".into(), PropValue::Int(3)),
            ],
        );
        let bytes = record(
            9,
            0,
            &[encode_layer_disk(0, std::slice::from_ref(&log), &[])],
        );
        let section = decode_subchunk(&bytes, 0).unwrap();
        assert_eq!(section.layers[0].palette[0], log);
    }

    fn corrupt_msg(r: Result<Section, WorldError>) -> String {
        match r {
            Err(WorldError::Corrupt(m)) => m,
            other => panic!("expected Corrupt, got {other:?}"),
        }
    }

    fn two_state_layer() -> Vec<u8> {
        encode_layer(1, &big_palette(2), &pattern(2))
    }

    #[test]
    fn runtime_id_layers_are_corrupt() {
        let mut l = two_state_layer();
        l[0] |= 1;
        corrupt_msg(decode_subchunk(&record(9, 0, &[l]), 0));
    }

    #[test]
    fn unsupported_bits_are_corrupt() {
        for bits in [7u8, 9, 10, 12, 15, 17, 31, 127] {
            let mut l = two_state_layer();
            l[0] = bits << 1;
            corrupt_msg(decode_subchunk(&record(9, 0, &[l]), 0));
        }
    }

    #[test]
    fn index_beyond_palette_is_corrupt() {
        // Two bits per block, but a palette of three.
        let palette = big_palette(3);
        let mut ours = pattern(3);
        ours[100] = 3;
        let m = corrupt_msg(decode_subchunk(
            &record(9, 0, &[encode_layer(2, &palette, &ours)]),
            0,
        ));
        assert!(m.contains("palette count 3"), "{m}");
    }

    #[test]
    fn bad_palette_counts_are_corrupt() {
        let mut l = encode_layer(1, &big_palette(2), &pattern(2));
        let count_at = 1 + 128 * 4;
        for bad in [0i32, -1, i32::MAX, 1_000_000] {
            l[count_at..count_at + 4].copy_from_slice(&bad.to_le_bytes());
            corrupt_msg(decode_subchunk(&record(9, 0, std::slice::from_ref(&l)), 0));
        }
    }

    #[test]
    fn y_mismatch_is_corrupt() {
        let bytes = record(9, 2, &[two_state_layer()]);
        let m = corrupt_msg(decode_subchunk(&bytes, 3));
        assert!(m.contains("does not match"), "{m}");
        // Versions 1 and 8 have no y to compare.
        assert!(decode_subchunk(&record(8, 2, &[two_state_layer()]), 3).is_ok());
    }

    #[test]
    fn leftover_bytes_are_corrupt() {
        let mut bytes = record(9, 0, &[two_state_layer()]);
        bytes.extend_from_slice(&[1, 2, 3]);
        let m = corrupt_msg(decode_subchunk(&bytes, 0));
        assert!(m.starts_with("3 bytes left"), "{m}");
    }

    #[test]
    fn layer_counts_other_than_one_or_two_are_corrupt() {
        for count in [0u8, 3, 255] {
            let mut bytes = record(9, 0, &[two_state_layer()]);
            bytes[1] = count;
            corrupt_msg(decode_subchunk(&bytes, 0));
            let mut bytes = record(8, 0, &[two_state_layer()]);
            bytes[1] = count;
            corrupt_msg(decode_subchunk(&bytes, 0));
        }
    }

    #[test]
    fn versions() {
        let l = two_state_layer();
        for v in [0u8, 2, 3, 4, 5, 6, 7] {
            let r = decode_subchunk(&record(v, 0, std::slice::from_ref(&l)), 0);
            assert!(matches!(r, Err(WorldError::Unsupported(_))), "version {v}");
        }
        for v in [10u8, 11, 100, 255] {
            corrupt_msg(decode_subchunk(&record(v, 0, std::slice::from_ref(&l)), 0));
        }
        corrupt_msg(decode_subchunk(&[], 0));
    }

    #[test]
    fn every_truncation_is_an_error() {
        let p3 = big_palette(8);
        let layers = [
            encode_layer(3, &p3, &pattern(8)),
            encode_layer_disk(0, &[state("minecraft:water")], &[]),
        ];
        for version in [8u8, 9] {
            let bytes = record(version, 1, &layers);
            assert!(decode_subchunk(&bytes, 1).is_ok());
            for cut in 0..bytes.len() {
                assert!(
                    decode_subchunk(&bytes[..cut], 1).is_err(),
                    "version {version} cut at {cut}"
                );
            }
        }
        let bytes = record(1, 0, &layers[..1]);
        for cut in 0..bytes.len() {
            assert!(decode_subchunk(&bytes[..cut], 0).is_err(), "cut at {cut}");
        }
    }
}
