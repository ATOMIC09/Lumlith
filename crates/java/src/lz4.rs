//! The LZ4 stream as Java writes it: blocks with their own headers, holding LZ4 block data.

use world::WorldError;

const MAGIC: &[u8] = b"LZ4Block";
/// Magic, token, two lengths and a checksum.
const HEADER: usize = 8 + 1 + 3 * 4;

fn fail(what: &str) -> WorldError {
    WorldError::Corrupt(format!("LZ4: {what}"))
}

/// Unpacks a whole stream of at most `limit` bytes. Checksums are not checked.
pub(crate) fn unpack(mut input: &[u8], limit: usize) -> Result<Vec<u8>, WorldError> {
    let mut out = Vec::new();
    loop {
        if input.len() < HEADER || !input.starts_with(MAGIC) {
            return Err(fail("bad block header"));
        }
        let number =
            |at: usize| u32::from_le_bytes(input[at..at + 4].try_into().expect("4")) as usize;
        let (method, packed, plain) = (input[8] & 0xF0, number(9), number(13));
        if plain == 0 {
            return Ok(out);
        }
        if plain > limit - out.len() || packed > input.len() - HEADER {
            return Err(fail("block length out of range"));
        }
        let data = &input[HEADER..HEADER + packed];
        match method {
            0x10 if packed == plain => out.extend_from_slice(data),
            0x20 => block(data, plain, &mut out)?,
            _ => return Err(fail("unknown block method")),
        }
        input = &input[HEADER + packed..];
    }
}

/// Appends one LZ4 block of exactly `plain` bytes to `out`.
fn block(data: &[u8], plain: usize, out: &mut Vec<u8>) -> Result<(), WorldError> {
    let start = out.len();
    let end = start + plain;
    let mut at = 0;
    let mut next = || {
        let b = data
            .get(at)
            .copied()
            .ok_or_else(|| fail("block ends early"));
        at += 1;
        b
    };
    // A length of 15 in the token goes on in bytes of 255 up to the first smaller one.
    fn length(
        nibble: u8,
        next: &mut impl FnMut() -> Result<u8, WorldError>,
    ) -> Result<usize, WorldError> {
        let mut n = usize::from(nibble);
        if nibble == 15 {
            loop {
                let b = next()?;
                n += usize::from(b);
                if b != 255 {
                    break;
                }
            }
        }
        Ok(n)
    }
    loop {
        let token = next()?;
        for _ in 0..length(token >> 4, &mut next)? {
            if out.len() == end {
                return Err(fail("block is longer than stated"));
            }
            out.push(next()?);
        }
        // The last sequence has literals only.
        if out.len() == end {
            return Ok(());
        }
        let offset = usize::from(u16::from_le_bytes([next()?, next()?]));
        let copy = length(token & 0x0F, &mut next)? + 4;
        if offset == 0 || offset > out.len() - start || copy > end - out.len() {
            return Err(fail("bad match"));
        }
        // Byte by byte, as a match may overlap what it writes.
        for _ in 0..copy {
            out.push(out[out.len() - offset]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(method: u8, data: &[u8], plain: u32) -> Vec<u8> {
        let mut s = MAGIC.to_vec();
        s.push(method);
        s.extend_from_slice(&(data.len() as u32).to_le_bytes());
        s.extend_from_slice(&plain.to_le_bytes());
        s.extend_from_slice(&[0; 4]);
        s.extend_from_slice(data);
        s.extend_from_slice(MAGIC);
        s.push(0x10);
        s.extend_from_slice(&[0; 12]);
        s
    }

    #[test]
    fn stored_and_compressed_blocks() {
        assert_eq!(unpack(&stream(0x10, b"abc", 3), 100).unwrap(), b"abc");
        // "ab", then 20 bytes from 2 back (15 + 1 + 4), then "z".
        let data = [0x2F, b'a', b'b', 2, 0, 1, 0x10, b'z'];
        let out = unpack(&stream(0x20, &data, 23), 100).unwrap();
        assert_eq!(out, b"ababababababababababab\x7a");
    }

    #[test]
    fn damaged_streams_are_errors() {
        let good = stream(0x20, &[0x2F, b'a', b'b', 2, 0, 1, 0x10, b'z'], 23);
        for n in 0..good.len() {
            assert!(unpack(&good[..n], 100).is_err(), "cut at {n}");
        }
        for i in 0..good.len() {
            for value in [0, 1, 0x7F, 0xFF] {
                let mut bad = good.clone();
                bad[i] = value;
                let _ = unpack(&bad, 100);
            }
        }
        assert!(unpack(&good, 10).is_err());
    }
}
