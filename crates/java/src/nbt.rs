//! Big-endian NBT reader that keeps everything it reads.

use world::WorldError;

/// Deepest allowed nesting of lists and compounds.
const MAX_DEPTH: usize = 512;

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
        self.as_compound()?
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    /// The fields of a Compound tag, in file order.
    pub fn as_compound(&self) -> Option<&[(String, Tag)]> {
        match self {
            Tag::Compound(entries) => Some(entries),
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

    /// The items of a List tag.
    pub fn as_list(&self) -> Option<&[Tag]> {
        match self {
            Tag::List(items) => Some(items),
            _ => None,
        }
    }

    /// The numbers of an IntArray tag.
    pub fn as_int_array(&self) -> Option<&[i32]> {
        match self {
            Tag::IntArray(v) => Some(v),
            _ => None,
        }
    }

    /// The numbers of a LongArray tag.
    pub fn as_long_array(&self) -> Option<&[i64]> {
        match self {
            Tag::LongArray(v) => Some(v),
            _ => None,
        }
    }
}

/// Reads one named root compound; bytes after it are ignored.
pub fn read_root(bytes: &[u8]) -> Result<(String, Tag), WorldError> {
    let mut r = Reader { buf: bytes, pos: 0 };
    let ty = r.u8()?;
    if ty != 10 {
        return Err(r.fail(&format!("the root has type {ty}, not compound")));
    }
    let name = r.string()?;
    let root = r.payload(ty, 0)?;
    Ok((name, root))
}

/// The least number of bytes one element of this type can take.
fn min_size(ty: u8) -> usize {
    match ty {
        2 | 8 => 2,
        3 | 5 | 7 | 11 | 12 => 4,
        4 | 6 => 8,
        // A list holds a type byte and a count.
        9 => 5,
        _ => 1,
    }
}

/// Decodes "modified UTF-8": U+0000 as C0 80 and characters above U+FFFF as two surrogates of
/// three bytes each. Bytes that are neither become U+FFFD.
fn modified_utf8(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        // Plain UTF-8 text reads the same in both, except for four-byte forms, which the game
        // never writes.
        return s.to_owned();
    }
    let mut units: Vec<u16> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let tail = |at: usize| {
        bytes
            .get(at)
            .filter(|b| *b & 0xC0 == 0x80)
            .map(|b| u16::from(b & 0x3F))
    };
    while i < bytes.len() {
        let b = bytes[i];
        let (unit, used) = match b {
            0..=0x7F => (Some(u16::from(b)), 1),
            0xC0..=0xDF => (tail(i + 1).map(|c| (u16::from(b & 0x1F) << 6) | c), 2),
            0xE0..=0xEF => (
                tail(i + 1)
                    .zip(tail(i + 2))
                    .map(|(c, d)| (u16::from(b & 0x0F) << 12) | (c << 6) | d),
                3,
            ),
            _ => (None, 1),
        };
        match unit {
            Some(u) => {
                units.push(u);
                i += used;
            }
            None => {
                units.push(0xFFFD);
                i += 1;
            }
        }
    }
    String::from_utf16_lossy(&units)
}

/// An element of a list as it was meant. A list of mixed kinds is stored as compounds, and
/// what is none of them is wrapped in one under the empty name.
fn unwrapped(element: Tag) -> Tag {
    match element {
        Tag::Compound(mut entries) if entries.len() == 1 && entries[0].0.is_empty() => {
            entries.remove(0).1
        }
        other => other,
    }
}

/// A bounds-checked cursor over the input.
struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn fail(&self, what: &str) -> WorldError {
        WorldError::Corrupt(format!("NBT: {what} at byte {}", self.pos))
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], WorldError> {
        if n > self.buf.len() - self.pos {
            return Err(self.fail("input ends early"));
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], WorldError> {
        let mut a = [0u8; N];
        a.copy_from_slice(self.take(N)?);
        Ok(a)
    }

    fn u8(&mut self) -> Result<u8, WorldError> {
        Ok(self.array::<1>()?[0])
    }

    fn i32(&mut self) -> Result<i32, WorldError> {
        Ok(i32::from_be_bytes(self.array()?))
    }

    fn string(&mut self) -> Result<String, WorldError> {
        let len = usize::from(u16::from_be_bytes(self.array()?));
        Ok(modified_utf8(self.take(len)?))
    }

    /// Reads an element count and checks that so many elements can still follow, so damaged
    /// input cannot ask for a huge allocation.
    fn count(&mut self, min_elem: usize) -> Result<usize, WorldError> {
        let n = usize::try_from(self.i32()?).map_err(|_| self.fail("negative count"))?;
        match n.checked_mul(min_elem) {
            Some(bytes) if bytes <= self.buf.len() - self.pos => Ok(n),
            _ => Err(self.fail("count does not fit in the input")),
        }
    }

    /// Reads `count` numbers of `N` bytes.
    fn numbers<const N: usize, T>(&mut self, from: fn([u8; N]) -> T) -> Result<Vec<T>, WorldError> {
        let n = self.count(N)?;
        Ok(self
            .take(n * N)?
            .as_chunks::<N>()
            .0
            .iter()
            .map(|c| from(*c))
            .collect())
    }

    fn payload(&mut self, ty: u8, depth: usize) -> Result<Tag, WorldError> {
        Ok(match ty {
            1 => Tag::Byte(i8::from_be_bytes(self.array()?)),
            2 => Tag::Short(i16::from_be_bytes(self.array()?)),
            3 => Tag::Int(self.i32()?),
            4 => Tag::Long(i64::from_be_bytes(self.array()?)),
            5 => Tag::Float(f32::from_be_bytes(self.array()?)),
            6 => Tag::Double(f64::from_be_bytes(self.array()?)),
            7 => {
                let n = self.count(1)?;
                Tag::ByteArray(self.take(n)?.to_vec())
            }
            8 => Tag::String(self.string()?),
            9 => {
                if depth >= MAX_DEPTH {
                    return Err(self.fail("nesting is too deep"));
                }
                let element = self.u8()?;
                if element > 12 {
                    return Err(self.fail("unknown list element type"));
                }
                let n = self.count(min_size(element))?;
                if element == 0 && n != 0 {
                    return Err(self.fail("list of End tags with elements"));
                }
                let mut items = Vec::with_capacity(n.min(1024));
                for _ in 0..n {
                    items.push(unwrapped(self.payload(element, depth + 1)?));
                }
                Tag::List(items)
            }
            10 => {
                if depth >= MAX_DEPTH {
                    return Err(self.fail("nesting is too deep"));
                }
                let mut entries = Vec::new();
                loop {
                    let ty = self.u8()?;
                    if ty == 0 {
                        break;
                    }
                    let name = self.string()?;
                    entries.push((name, self.payload(ty, depth + 1)?));
                }
                Tag::Compound(entries)
            }
            11 => Tag::IntArray(self.numbers(i32::from_be_bytes)?),
            12 => Tag::LongArray(self.numbers(i64::from_be_bytes)?),
            _ => return Err(self.fail("unknown tag type")),
        })
    }
}
