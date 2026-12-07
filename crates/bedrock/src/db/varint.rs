//! Base-128 variable-length integers and length-prefixed byte strings.

use world::WorldError;

/// Reads a u64 varint at `*pos` and advances `*pos` past it.
pub fn read_varint(data: &[u8], pos: &mut usize) -> Result<u64, WorldError> {
    let mut value: u64 = 0;
    let mut p = *pos;
    for i in 0..10u32 {
        let Some(&byte) = data.get(p) else {
            return Err(WorldError::Corrupt("varint is cut short".into()));
        };
        p += 1;
        let low = u64::from(byte & 0x7f);
        // The tenth byte may only carry the top bit of a u64.
        if i == 9 && low > 1 {
            return Err(WorldError::Corrupt("varint overflows 64 bits".into()));
        }
        value |= low << (7 * i);
        if byte & 0x80 == 0 {
            *pos = p;
            return Ok(value);
        }
    }
    Err(WorldError::Corrupt("varint is longer than 10 bytes".into()))
}

/// Reads a varint length and then that many bytes; advances `*pos` past them.
pub fn read_bytes<'a>(data: &'a [u8], pos: &mut usize) -> Result<&'a [u8], WorldError> {
    let mut p = *pos;
    let len = read_varint(data, &mut p)?;
    let len = usize::try_from(len)
        .map_err(|_| WorldError::Corrupt("string length is too large".into()))?;
    let end = p
        .checked_add(len)
        .filter(|&e| e <= data.len())
        .ok_or_else(|| WorldError::Corrupt("string is cut short".into()))?;
    let out = &data[p..end];
    *pos = end;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::testutil::{put_bytes, put_varint};

    fn roundtrip(v: u64) {
        let mut buf = Vec::new();
        put_varint(&mut buf, v);
        let mut pos = 0;
        assert_eq!(read_varint(&buf, &mut pos).unwrap(), v);
        assert_eq!(pos, buf.len());
    }

    #[test]
    fn edge_values() {
        for v in [0, 1, 127, 128, 300, 16383, 16384, u32::MAX as u64, u64::MAX] {
            roundtrip(v);
        }
        let mut buf = Vec::new();
        put_varint(&mut buf, u64::MAX);
        assert_eq!(buf.len(), 10);
        put_varint(&mut buf, 127);
    }

    #[test]
    fn truncated_and_too_long() {
        let mut pos = 0;
        assert!(read_varint(&[], &mut pos).is_err());
        assert!(read_varint(&[0x80], &mut pos).is_err());
        assert_eq!(pos, 0);
        // Eleven continuation bytes.
        assert!(read_varint(&[0x80; 11], &mut pos).is_err());
        // Ten bytes but the last one carries too many bits.
        let mut over = vec![0xff; 9];
        over.push(0x02);
        assert!(read_varint(&over, &mut pos).is_err());
        let mut ok = vec![0xff; 9];
        ok.push(0x01);
        assert_eq!(read_varint(&ok, &mut pos).unwrap(), u64::MAX);
    }

    #[test]
    fn strings() {
        let mut buf = Vec::new();
        put_bytes(&mut buf, b"hello");
        put_bytes(&mut buf, b"");
        let mut pos = 0;
        assert_eq!(read_bytes(&buf, &mut pos).unwrap(), b"hello");
        assert_eq!(read_bytes(&buf, &mut pos).unwrap(), b"");
        assert!(read_bytes(&buf, &mut pos).is_err());
        // Length says 5 but only 2 bytes follow.
        let mut pos = 0;
        assert!(read_bytes(&[5, 1, 2], &mut pos).is_err());
        assert_eq!(pos, 0);
        // Huge length must not overflow.
        let mut big = Vec::new();
        put_varint(&mut big, u64::MAX);
        let mut pos = 0;
        assert!(read_bytes(&big, &mut pos).is_err());
    }
}
