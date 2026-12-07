//! Little-endian NBT reader, with a fast path for block state compounds.

use world::{BlockState, PropValue, WorldError};

/// Deepest allowed nesting of lists and compounds.
const MAX_DEPTH: usize = 512;

/// The highest tag type number.
const MAX_TYPE: u8 = 12;

const T_BYTE: u8 = 1;
const T_SHORT: u8 = 2;
const T_INT: u8 = 3;
const T_LONG: u8 = 4;
const T_FLOAT: u8 = 5;
const T_DOUBLE: u8 = 6;
const T_BYTE_ARRAY: u8 = 7;
const T_STRING: u8 = 8;
const T_LIST: u8 = 9;
const T_COMPOUND: u8 = 10;
const T_INT_ARRAY: u8 = 11;
const T_LONG_ARRAY: u8 = 12;

/// An NBT value.
#[derive(Debug, Clone, PartialEq)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    String(String),
    List(Vec<Tag>),
    /// Named tags in file order.
    Compound(Vec<(String, Tag)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Tag {
    /// Looks up a field by name; `None` if this is not a compound or the field is missing.
    pub fn get(&self, key: &str) -> Option<&Tag> {
        match self {
            Tag::Compound(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The text of a String tag.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Tag::String(s) => Some(s),
            _ => None,
        }
    }

    /// The value of a Byte, Short or Int tag, widened to `i32`.
    pub fn as_int(&self) -> Option<i32> {
        match self {
            Tag::Byte(v) => Some(i32::from(*v)),
            Tag::Short(v) => Some(i32::from(*v)),
            Tag::Int(v) => Some(*v),
            _ => None,
        }
    }

    /// The fields of a Compound tag, in file order.
    pub fn as_compound(&self) -> Option<&[(String, Tag)]> {
        match self {
            Tag::Compound(entries) => Some(entries),
            _ => None,
        }
    }
}

/// Size in bytes of one element of a fixed-size type, or `None` for variable-size types.
fn fixed_size(ty: u8) -> Option<usize> {
    match ty {
        T_BYTE => Some(1),
        T_SHORT => Some(2),
        T_INT | T_FLOAT => Some(4),
        T_LONG | T_DOUBLE => Some(8),
        _ => None,
    }
}

/// The least number of bytes one element of this type can take in a list.
fn min_size(ty: u8) -> usize {
    match ty {
        T_BYTE | T_COMPOUND => 1,
        T_SHORT | T_STRING => 2,
        T_INT | T_FLOAT | T_BYTE_ARRAY | T_INT_ARRAY | T_LONG_ARRAY => 4,
        T_LONG | T_DOUBLE => 8,
        // A list holds a type byte and a count.
        T_LIST => 5,
        _ => 1,
    }
}

/// A bounds-checked cursor over the input.
struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Reader { buf, pos: 0 }
    }

    fn fail<T>(&self, what: &str) -> Result<T, WorldError> {
        Err(WorldError::Corrupt(format!(
            "NBT: {what} at byte {}",
            self.pos
        )))
    }

    fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], WorldError> {
        if n > self.remaining() {
            return self.fail(&format!(
                "input ends early: need {n} bytes, {} left",
                self.remaining()
            ));
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], WorldError> {
        let s = self.take(N)?;
        let mut a = [0u8; N];
        a.copy_from_slice(s);
        Ok(a)
    }

    fn u8(&mut self) -> Result<u8, WorldError> {
        Ok(self.array::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16, WorldError> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    fn i32(&mut self) -> Result<i32, WorldError> {
        Ok(i32::from_le_bytes(self.array()?))
    }

    /// Reads an element count and checks that `count * min_elem` bytes can still follow.
    fn count(&mut self, min_elem: usize) -> Result<usize, WorldError> {
        let at = self.pos;
        let n = self.i32()?;
        if n < 0 {
            self.pos = at;
            return self.fail(&format!("negative count {n}"));
        }
        let n = n as usize;
        match n.checked_mul(min_elem) {
            Some(bytes) if bytes <= self.remaining() => Ok(n),
            _ => {
                self.pos = at;
                self.fail(&format!(
                    "count {n} does not fit in the {} bytes left",
                    self.remaining().saturating_sub(4)
                ))
            }
        }
    }

    /// Reads a name or string as raw bytes.
    fn name_bytes(&mut self) -> Result<&'a [u8], WorldError> {
        let len = usize::from(self.u16()?);
        self.take(len)
    }

    fn string(&mut self) -> Result<String, WorldError> {
        Ok(String::from_utf8_lossy(self.name_bytes()?).into_owned())
    }

    /// Reads a type byte inside a compound: `None` for End, an error for an unknown type.
    fn next_type(&mut self) -> Result<Option<u8>, WorldError> {
        let at = self.pos;
        let ty = self.u8()?;
        if ty == 0 {
            Ok(None)
        } else if ty > MAX_TYPE {
            self.pos = at;
            self.fail(&format!("unknown tag type {ty}"))
        } else {
            Ok(Some(ty))
        }
    }

    /// Enters a list or compound; returns the new depth.
    fn enter(&self, depth: usize) -> Result<usize, WorldError> {
        if depth >= MAX_DEPTH {
            return self.fail(&format!("nesting deeper than {MAX_DEPTH}"));
        }
        Ok(depth + 1)
    }

    /// Reads the element type and count of a list. Type 0 is only valid with count 0.
    fn list_header(&mut self) -> Result<(u8, usize), WorldError> {
        let at = self.pos;
        let et = self.u8()?;
        if et > MAX_TYPE {
            self.pos = at;
            return self.fail(&format!("unknown list element type {et}"));
        }
        if et == 0 {
            let n = self.i32()?;
            if n != 0 {
                self.pos = at;
                return self.fail(&format!("list of End tags with count {n}"));
            }
            return Ok((0, 0));
        }
        let n = self.count(min_size(et))?;
        Ok((et, n))
    }

    fn payload(&mut self, ty: u8, depth: usize) -> Result<Tag, WorldError> {
        Ok(match ty {
            T_BYTE => Tag::Byte(i8::from_le_bytes(self.array()?)),
            T_SHORT => Tag::Short(i16::from_le_bytes(self.array()?)),
            T_INT => Tag::Int(self.i32()?),
            T_LONG => Tag::Long(i64::from_le_bytes(self.array()?)),
            T_FLOAT => Tag::Float(f32::from_le_bytes(self.array()?)),
            T_DOUBLE => Tag::Double(f64::from_le_bytes(self.array()?)),
            T_BYTE_ARRAY => {
                let n = self.count(1)?;
                Tag::ByteArray(self.take(n)?.to_vec())
            }
            T_STRING => Tag::String(self.string()?),
            T_LIST => {
                let depth = self.enter(depth)?;
                let (et, n) = self.list_header()?;
                // The count is already checked against the input, but keep the
                // up-front allocation small anyway.
                let mut items = Vec::with_capacity(n.min(1024));
                for _ in 0..n {
                    items.push(self.payload(et, depth)?);
                }
                Tag::List(items)
            }
            T_COMPOUND => {
                let depth = self.enter(depth)?;
                let mut entries = Vec::new();
                while let Some(ty) = self.next_type()? {
                    let name = self.string()?;
                    entries.push((name, self.payload(ty, depth)?));
                }
                Tag::Compound(entries)
            }
            T_INT_ARRAY => {
                let n = self.count(4)?;
                let raw = self.take(n * 4)?;
                Tag::IntArray(
                    raw.as_chunks::<4>()
                        .0
                        .iter()
                        .map(|c| i32::from_le_bytes(*c))
                        .collect(),
                )
            }
            T_LONG_ARRAY => {
                let n = self.count(8)?;
                let raw = self.take(n * 8)?;
                Tag::LongArray(
                    raw.as_chunks::<8>()
                        .0
                        .iter()
                        .map(|c| i64::from_le_bytes(*c))
                        .collect(),
                )
            }
            _ => return self.fail(&format!("unknown tag type {ty}")),
        })
    }

    /// Skips a payload without building it.
    fn skip(&mut self, ty: u8, depth: usize) -> Result<(), WorldError> {
        if let Some(size) = fixed_size(ty) {
            self.take(size)?;
            return Ok(());
        }
        match ty {
            T_BYTE_ARRAY => {
                let n = self.count(1)?;
                self.take(n)?;
            }
            T_STRING => {
                self.name_bytes()?;
            }
            T_LIST => {
                let depth = self.enter(depth)?;
                let (et, n) = self.list_header()?;
                if let Some(size) = fixed_size(et) {
                    self.take(n * size)?;
                } else {
                    for _ in 0..n {
                        self.skip(et, depth)?;
                    }
                }
            }
            T_COMPOUND => {
                let depth = self.enter(depth)?;
                while let Some(ty) = self.next_type()? {
                    self.name_bytes()?;
                    self.skip(ty, depth)?;
                }
            }
            T_INT_ARRAY => {
                let n = self.count(4)?;
                self.take(n * 4)?;
            }
            T_LONG_ARRAY => {
                let n = self.count(8)?;
                self.take(n * 8)?;
            }
            _ => return self.fail(&format!("unknown tag type {ty}")),
        }
        Ok(())
    }

    /// Reads the `states` compound straight into properties.
    fn states(&mut self, depth: usize) -> Result<Vec<(String, PropValue)>, WorldError> {
        self.enter(depth)?;
        let mut props = Vec::new();
        while let Some(ty) = self.next_type()? {
            let key = self.string()?;
            let value = match ty {
                T_BYTE => byte_prop(i8::from_le_bytes(self.array()?)),
                T_INT => PropValue::Int(self.i32()?),
                T_STRING => PropValue::Str(self.string()?),
                _ => return self.fail(&format!("state property '{key}' has tag type {ty}")),
            };
            props.push((key, value));
        }
        Ok(props)
    }
}

/// Bytes 0 and 1 are booleans; any other byte is a number.
fn byte_prop(v: i8) -> PropValue {
    match v {
        0 => PropValue::Bool(false),
        1 => PropValue::Bool(true),
        other => PropValue::Int(i32::from(other)),
    }
}

/// Reads one named tag from the start of `bytes`.
///
/// Returns the root name, the value and the number of bytes consumed.
pub fn read_root(bytes: &[u8]) -> Result<(String, Tag, usize), WorldError> {
    let mut r = Reader::new(bytes);
    let at = r.pos;
    let ty = r.u8()?;
    if ty == 0 {
        r.pos = at;
        return r.fail("root tag is End");
    }
    if ty > MAX_TYPE {
        r.pos = at;
        return r.fail(&format!("unknown tag type {ty}"));
    }
    let name = r.string()?;
    let tag = r.payload(ty, 0)?;
    Ok((name, tag, r.pos))
}

/// Reads one block state compound straight into a `BlockState`.
///
/// Returns the state and the number of bytes consumed. Fields other than `name`
/// and `states` (such as `version`) are skipped.
pub fn read_block_state(bytes: &[u8]) -> Result<(BlockState, usize), WorldError> {
    let mut r = Reader::new(bytes);
    let at = r.pos;
    let ty = r.u8()?;
    if ty != T_COMPOUND {
        r.pos = at;
        return r.fail(&format!("block state must be a compound, found type {ty}"));
    }
    r.name_bytes()?;
    let depth = r.enter(0)?;
    let mut name: Option<String> = None;
    let mut props = Vec::new();
    while let Some(ty) = r.next_type()? {
        let key = r.name_bytes()?;
        match (key, ty) {
            (b"name", T_STRING) => name = Some(r.string()?),
            (b"name", _) => return r.fail(&format!("block state 'name' has tag type {ty}")),
            (b"states", T_COMPOUND) => props = r.states(depth)?,
            (b"states", _) => return r.fail(&format!("block state 'states' has tag type {ty}")),
            _ => r.skip(ty, depth)?,
        }
    }
    match name {
        Some(name) => Ok((BlockState::new(name, props), r.pos)),
        None => r.fail("block state has no 'name'"),
    }
}

/// Maps a block state compound tree to a `BlockState` (same rules as `read_block_state`).
pub fn block_state_from_tag(tag: &Tag) -> Result<BlockState, WorldError> {
    let Tag::Compound(_) = tag else {
        return Err(WorldError::Corrupt(
            "NBT: block state is not a compound".into(),
        ));
    };
    let name = match tag.get("name") {
        Some(Tag::String(s)) => s.clone(),
        Some(_) => {
            return Err(WorldError::Corrupt(
                "NBT: block state 'name' is not a string".into(),
            ));
        }
        None => return Err(WorldError::Corrupt("NBT: block state has no 'name'".into())),
    };
    let mut props = Vec::new();
    match tag.get("states") {
        None => {}
        Some(Tag::Compound(entries)) => {
            for (key, value) in entries {
                let value = match value {
                    Tag::Byte(v) => byte_prop(*v),
                    Tag::Int(v) => PropValue::Int(*v),
                    Tag::String(s) => PropValue::Str(s.clone()),
                    _ => {
                        return Err(WorldError::Corrupt(format!(
                            "NBT: state property '{key}' has an unsupported tag type"
                        )));
                    }
                };
                props.push((key.clone(), value));
            }
        }
        Some(_) => {
            return Err(WorldError::Corrupt(
                "NBT: block state 'states' is not a compound".into(),
            ));
        }
    }
    Ok(BlockState::new(name, props))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(v: &mut Vec<u8>, s: &[u8]) {
        v.extend_from_slice(&(s.len() as u16).to_le_bytes());
        v.extend_from_slice(s);
    }

    /// Type byte and name, then the payload.
    fn named(ty: u8, key: &str, payload: &[u8]) -> Vec<u8> {
        let mut v = vec![ty];
        name(&mut v, key.as_bytes());
        v.extend_from_slice(payload);
        v
    }

    fn str_payload(s: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        name(&mut v, s);
        v
    }

    /// A compound body: named tags followed by End.
    fn compound(fields: &[Vec<u8>]) -> Vec<u8> {
        let mut v: Vec<u8> = fields.concat();
        v.push(0);
        v
    }

    #[test]
    fn each_payload_type_round_trips() {
        let mut long_arr = 2i32.to_le_bytes().to_vec();
        long_arr.extend_from_slice(&(-5i64).to_le_bytes());
        long_arr.extend_from_slice(&i64::MAX.to_le_bytes());
        let mut int_arr = 3i32.to_le_bytes().to_vec();
        for v in [1i32, -2, 300] {
            int_arr.extend_from_slice(&v.to_le_bytes());
        }
        let mut byte_arr = 3i32.to_le_bytes().to_vec();
        byte_arr.extend_from_slice(&[1, 2, 255]);
        let mut list = vec![T_SHORT];
        list.extend_from_slice(&2i32.to_le_bytes());
        list.extend_from_slice(&7i16.to_le_bytes());
        list.extend_from_slice(&(-8i16).to_le_bytes());

        let cases: Vec<(u8, Vec<u8>, Tag)> = vec![
            (T_BYTE, vec![0xFE], Tag::Byte(-2)),
            (
                T_SHORT,
                (-1234i16).to_le_bytes().to_vec(),
                Tag::Short(-1234),
            ),
            (T_INT, 70000i32.to_le_bytes().to_vec(), Tag::Int(70000)),
            (
                T_LONG,
                (-1i64 << 40).to_le_bytes().to_vec(),
                Tag::Long(-1i64 << 40),
            ),
            (T_FLOAT, 1.5f32.to_le_bytes().to_vec(), Tag::Float(1.5)),
            (
                T_DOUBLE,
                (-2.25f64).to_le_bytes().to_vec(),
                Tag::Double(-2.25),
            ),
            (T_BYTE_ARRAY, byte_arr, Tag::ByteArray(vec![1, 2, 255])),
            (
                T_STRING,
                str_payload("héllo".as_bytes()),
                Tag::String("héllo".into()),
            ),
            (T_LIST, list, Tag::List(vec![Tag::Short(7), Tag::Short(-8)])),
            (T_COMPOUND, compound(&[]), Tag::Compound(vec![])),
            (T_INT_ARRAY, int_arr, Tag::IntArray(vec![1, -2, 300])),
            (T_LONG_ARRAY, long_arr, Tag::LongArray(vec![-5, i64::MAX])),
        ];
        assert_eq!(cases.len(), 12);
        for (ty, payload, expected) in cases {
            let bytes = named(ty, "x", &payload);
            let (root, tag, used) = read_root(&bytes).unwrap();
            assert_eq!(root, "x", "type {ty}");
            assert_eq!(tag, expected, "type {ty}");
            assert_eq!(used, bytes.len(), "type {ty}");
        }
    }

    #[test]
    fn consumed_length_ignores_trailing_bytes() {
        let mut bytes = named(T_INT, "", &5i32.to_le_bytes());
        let len = bytes.len();
        bytes.extend_from_slice(&[9, 9, 9]);
        let (_, tag, used) = read_root(&bytes).unwrap();
        assert_eq!(tag, Tag::Int(5));
        assert_eq!(used, len);
    }

    #[test]
    fn empty_list_with_end_element_type() {
        let mut payload = vec![0u8];
        payload.extend_from_slice(&0i32.to_le_bytes());
        let (_, tag, _) = read_root(&named(T_LIST, "l", &payload)).unwrap();
        assert_eq!(tag, Tag::List(vec![]));
    }

    #[test]
    fn list_of_end_with_items_is_error() {
        let mut payload = vec![0u8];
        payload.extend_from_slice(&2i32.to_le_bytes());
        payload.extend_from_slice(&[0, 0]);
        assert!(read_root(&named(T_LIST, "l", &payload)).is_err());
    }

    #[test]
    fn list_of_compounds_and_nesting() {
        let item = |v: i8| compound(&[named(T_BYTE, "v", &[v as u8])]);
        let mut list = vec![T_COMPOUND];
        list.extend_from_slice(&2i32.to_le_bytes());
        list.extend_from_slice(&item(1));
        list.extend_from_slice(&item(2));
        let inner = compound(&[named(T_LIST, "items", &list)]);
        let outer = compound(&[
            named(T_COMPOUND, "inner", &inner),
            named(T_INT, "n", &9i32.to_le_bytes()),
        ]);
        let bytes = named(T_COMPOUND, "", &outer);
        let (root, tag, used) = read_root(&bytes).unwrap();
        assert_eq!(root, "");
        assert_eq!(used, bytes.len());
        let items = tag.get("inner").unwrap().get("items").unwrap();
        let Tag::List(items) = items else {
            panic!("not a list")
        };
        assert_eq!(items.len(), 2);
        assert_eq!(items[1].get("v").and_then(Tag::as_int), Some(2));
        assert_eq!(tag.get("n").and_then(Tag::as_int), Some(9));
        assert_eq!(tag.as_compound().unwrap().len(), 2);
        assert!(tag.get("missing").is_none());
        assert!(Tag::Int(1).get("x").is_none());
    }

    #[test]
    fn invalid_utf8_is_decoded_lossily() {
        let bytes = named(T_STRING, "s", &str_payload(&[b'a', 0xFF, b'b']));
        let (_, tag, _) = read_root(&bytes).unwrap();
        assert_eq!(tag.as_str(), Some("a\u{FFFD}b"));
        // Also in a name.
        let raw = [T_BYTE, 1, 0, 0xC0, 5];
        let (root, tag, _) = read_root(&raw).unwrap();
        assert_eq!(root, "\u{FFFD}");
        assert_eq!(tag, Tag::Byte(5));
    }

    /// A compound with many tag types, for truncation tests.
    fn sample() -> Vec<u8> {
        let mut list = vec![T_STRING];
        list.extend_from_slice(&1i32.to_le_bytes());
        list.extend_from_slice(&str_payload(b"q"));
        let mut ints = 1i32.to_le_bytes().to_vec();
        ints.extend_from_slice(&4i32.to_le_bytes());
        let mut longs = 1i32.to_le_bytes().to_vec();
        longs.extend_from_slice(&4i64.to_le_bytes());
        let mut bytes_arr = 2i32.to_le_bytes().to_vec();
        bytes_arr.extend_from_slice(&[7, 8]);
        let body = compound(&[
            named(T_BYTE, "a", &[1]),
            named(T_SHORT, "b", &2i16.to_le_bytes()),
            named(T_INT, "c", &3i32.to_le_bytes()),
            named(T_LONG, "d", &4i64.to_le_bytes()),
            named(T_FLOAT, "e", &5f32.to_le_bytes()),
            named(T_DOUBLE, "f", &6f64.to_le_bytes()),
            named(T_BYTE_ARRAY, "g", &bytes_arr),
            named(T_STRING, "h", &str_payload(b"hi")),
            named(T_LIST, "i", &list),
            named(T_COMPOUND, "j", &compound(&[named(T_BYTE, "k", &[0])])),
            named(T_INT_ARRAY, "l", &ints),
            named(T_LONG_ARRAY, "m", &longs),
        ]);
        named(T_COMPOUND, "", &body)
    }

    #[test]
    fn sample_reads_in_full() {
        let bytes = sample();
        let (_, tag, used) = read_root(&bytes).unwrap();
        assert_eq!(used, bytes.len());
        assert_eq!(tag.as_compound().unwrap().len(), 12);
    }

    #[test]
    fn every_truncation_is_an_error() {
        let bytes = sample();
        for cut in 0..bytes.len() {
            assert!(read_root(&bytes[..cut]).is_err(), "cut at {cut}");
        }
    }

    #[test]
    fn negative_and_huge_counts_are_errors() {
        for ty in [T_BYTE_ARRAY, T_INT_ARRAY, T_LONG_ARRAY] {
            for n in [-1i32, i32::MIN, 1_000_000, i32::MAX] {
                let bytes = named(ty, "x", &n.to_le_bytes());
                assert!(read_root(&bytes).is_err(), "type {ty} count {n}");
            }
        }
        for et in [T_BYTE, T_COMPOUND, T_LIST, T_STRING] {
            for n in [-1i32, 1_000_000, i32::MAX] {
                let mut payload = vec![et];
                payload.extend_from_slice(&n.to_le_bytes());
                assert!(
                    read_root(&named(T_LIST, "x", &payload)).is_err(),
                    "list {et} count {n}"
                );
            }
        }
    }

    #[test]
    fn unknown_type_is_error() {
        assert!(read_root(&named(13, "x", &[0; 8])).is_err());
        assert!(read_root(&named(255, "x", &[0; 8])).is_err());
        // Inside a compound.
        let bytes = named(T_COMPOUND, "", &compound(&[named(13, "x", &[0; 4])]));
        assert!(read_root(&bytes).is_err());
        // As a list element type.
        let mut payload = vec![13u8];
        payload.extend_from_slice(&1i32.to_le_bytes());
        payload.push(0);
        assert!(read_root(&named(T_LIST, "x", &payload)).is_err());
    }

    #[test]
    fn end_as_root_is_error() {
        assert!(read_root(&[0]).is_err());
        assert!(read_root(&[0, 0, 0]).is_err());
        assert!(read_root(&[]).is_err());
    }

    /// `levels` compounds nested in each other, each holding the next.
    fn deep_compounds(levels: usize) -> Vec<u8> {
        let mut v = Vec::new();
        for i in 0..levels {
            v.push(T_COMPOUND);
            name(&mut v, if i == 0 { b"" } else { b"c" });
        }
        v.extend(std::iter::repeat_n(0u8, levels));
        v
    }

    #[test]
    fn depth_limit() {
        assert!(read_root(&deep_compounds(512)).is_ok());
        assert!(read_root(&deep_compounds(513)).is_err());
        // Nested lists: a list of lists of lists...
        let mut v = vec![T_LIST];
        name(&mut v, b"");
        for _ in 0..600 {
            v.push(T_LIST);
            v.extend_from_slice(&1i32.to_le_bytes());
        }
        v.push(T_BYTE);
        v.extend_from_slice(&0i32.to_le_bytes());
        assert!(read_root(&v).is_err());
    }

    /// A block state with unsorted properties and extra fields.
    fn state_bytes() -> Vec<u8> {
        let mut extra_list = vec![T_COMPOUND];
        extra_list.extend_from_slice(&1i32.to_le_bytes());
        extra_list.extend_from_slice(&compound(&[named(T_INT_ARRAY, "ia", &0i32.to_le_bytes())]));
        let states = compound(&[
            named(T_STRING, "z_str", &str_payload(b"north")),
            named(T_INT, "a_int", &7i32.to_le_bytes()),
            named(T_BYTE, "d_five", &[5]),
            named(T_BYTE, "b_zero", &[0]),
            named(T_BYTE, "c_one", &[1]),
        ]);
        let body = compound(&[
            named(T_COMPOUND, "states", &states),
            named(
                T_COMPOUND,
                "extra",
                &compound(&[named(T_LIST, "l", &extra_list)]),
            ),
            named(T_STRING, "name", &str_payload(b"minecraft:test")),
            named(T_INT, "version", &18_000_000i32.to_le_bytes()),
        ]);
        named(T_COMPOUND, "", &body)
    }

    fn expected_state() -> BlockState {
        BlockState::new(
            "minecraft:test",
            vec![
                ("z_str".into(), PropValue::Str("north".into())),
                ("a_int".into(), PropValue::Int(7)),
                ("d_five".into(), PropValue::Int(5)),
                ("b_zero".into(), PropValue::Bool(false)),
                ("c_one".into(), PropValue::Bool(true)),
            ],
        )
    }

    #[test]
    fn block_state_fast_path() {
        let bytes = state_bytes();
        let (state, used) = read_block_state(&bytes).unwrap();
        assert_eq!(used, bytes.len());
        assert_eq!(state, expected_state());
        let keys: Vec<&str> = state.properties.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["a_int", "b_zero", "c_one", "d_five", "z_str"]);
        assert!(!keys.contains(&"version"));
        assert_eq!(state.properties[3].1, PropValue::Int(5));

        let (_, tag, _) = read_root(&bytes).unwrap();
        assert_eq!(block_state_from_tag(&tag).unwrap(), state);
    }

    #[test]
    fn block_states_back_to_back() {
        let one = state_bytes();
        let other = named(
            T_COMPOUND,
            "",
            &compound(&[named(T_STRING, "name", &str_payload(b"minecraft:air"))]),
        );
        let mut both = one.clone();
        both.extend_from_slice(&other);
        let (first, used) = read_block_state(&both).unwrap();
        assert_eq!(first, expected_state());
        assert_eq!(used, one.len());
        let (second, used2) = read_block_state(&both[used..]).unwrap();
        assert!(second.is_air());
        assert!(second.properties.is_empty());
        assert_eq!(used2, other.len());
    }

    #[test]
    fn block_state_errors() {
        // Missing name.
        let no_name = named(
            T_COMPOUND,
            "",
            &compound(&[named(T_INT, "version", &1i32.to_le_bytes())]),
        );
        assert!(read_block_state(&no_name).is_err());
        let (_, tag, _) = read_root(&no_name).unwrap();
        assert!(block_state_from_tag(&tag).is_err());

        // Float and Short in states.
        for (ty, payload) in [
            (T_FLOAT, 1f32.to_le_bytes().to_vec()),
            (T_SHORT, vec![1, 0]),
        ] {
            let states = compound(&[named(ty, "p", &payload)]);
            let bytes = named(
                T_COMPOUND,
                "",
                &compound(&[
                    named(T_STRING, "name", &str_payload(b"minecraft:test")),
                    named(T_COMPOUND, "states", &states),
                ]),
            );
            assert!(read_block_state(&bytes).is_err());
            let (_, tag, _) = read_root(&bytes).unwrap();
            assert!(block_state_from_tag(&tag).is_err());
        }

        // Root that is not a compound.
        assert!(read_block_state(&named(T_INT, "", &0i32.to_le_bytes())).is_err());
        assert!(read_block_state(&[]).is_err());
    }

    #[test]
    fn block_state_truncations_are_errors() {
        let bytes = state_bytes();
        for cut in 0..bytes.len() {
            assert!(read_block_state(&bytes[..cut]).is_err(), "cut at {cut}");
        }
    }

    #[test]
    fn block_state_skips_deep_unknown_fields_safely() {
        // An unknown field nested deeper than the limit must be an error, not a crash.
        let deep = deep_compounds(600);
        // Rebuild as a field of a block state: drop the root header (type + empty name).
        let mut body = named(T_STRING, "name", &str_payload(b"minecraft:test"));
        body.push(T_COMPOUND);
        name(&mut body, b"deep");
        body.extend_from_slice(&deep[3..]);
        body.push(0);
        let mut bytes = vec![T_COMPOUND, 0, 0];
        bytes.extend_from_slice(&body);
        assert!(read_block_state(&bytes).is_err());
    }
}
