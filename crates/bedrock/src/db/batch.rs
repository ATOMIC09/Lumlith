//! Write batches: the records of a `.log` file.

use world::WorldError;

use super::table::Kind;
use super::varint::read_bytes;

fn corrupt(msg: &str) -> WorldError {
    WorldError::Corrupt(msg.to_string())
}

/// Walks the operations of a batch and returns their count. `f` gets the
/// sequence number, kind, key and value (empty for a delete) of each.
fn walk(bytes: &[u8], mut f: impl FnMut(u64, Kind, &[u8], &[u8])) -> Result<u32, WorldError> {
    if bytes.len() < 12 {
        return Err(corrupt("batch is shorter than its header"));
    }
    let mut first = [0u8; 8];
    first.copy_from_slice(&bytes[..8]);
    let first = u64::from_le_bytes(first);
    let count = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    let mut pos = 12;
    for i in 0..count {
        let sequence = first
            .checked_add(u64::from(i))
            .ok_or_else(|| corrupt("batch sequence number overflows"))?;
        let Some(&tag) = bytes.get(pos) else {
            return Err(corrupt("batch has fewer operations than its count"));
        };
        pos += 1;
        let kind = match tag {
            0 => Kind::Delete,
            1 => Kind::Put,
            other => {
                return Err(WorldError::Corrupt(format!(
                    "batch operation has unknown kind {other}"
                )));
            }
        };
        let key = read_bytes(bytes, &mut pos)?;
        let value: &[u8] = if kind == Kind::Put {
            read_bytes(bytes, &mut pos)?
        } else {
            &[]
        };
        f(sequence, kind, key, value);
    }
    if pos != bytes.len() {
        return Err(corrupt("batch has bytes left after its operations"));
    }
    Ok(count)
}

/// Calls `f(sequence, kind, key, value)` for every operation of a batch and
/// returns the operation count. The whole batch is checked first: a damaged
/// batch is an error and `f` is never called.
pub fn read_batch(bytes: &[u8], f: impl FnMut(u64, Kind, &[u8], &[u8])) -> Result<u32, WorldError> {
    walk(bytes, |_, _, _, _| {})?;
    walk(bytes, f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::testutil::build_batch;

    type Op = (u64, Kind, Vec<u8>, Vec<u8>);

    fn collect(bytes: &[u8]) -> (Result<u32, WorldError>, Vec<Op>) {
        let mut ops = Vec::new();
        let r = read_batch(bytes, |s, k, key, v| {
            ops.push((s, k, key.to_vec(), v.to_vec()))
        });
        (r, ops)
    }

    #[test]
    fn puts_and_deletes_are_numbered() {
        let b = build_batch(
            1 << 40,
            &[(1, b"one", b"first"), (0, b"two", b""), (1, b"", b"")],
        );
        let (r, ops) = collect(&b);
        assert_eq!(r.unwrap(), 3);
        assert_eq!(
            ops,
            vec![
                ((1 << 40), Kind::Put, b"one".to_vec(), b"first".to_vec()),
                ((1 << 40) + 1, Kind::Delete, b"two".to_vec(), Vec::new()),
                ((1 << 40) + 2, Kind::Put, Vec::new(), Vec::new()),
            ]
        );
        let (r, ops) = collect(&build_batch(7, &[]));
        assert_eq!(r.unwrap(), 0);
        assert!(ops.is_empty());
    }

    #[test]
    fn damaged_batches_call_nothing() {
        let good = build_batch(5, &[(1, b"a", b"b"), (0, b"c", b""), (1, b"d", b"e")]);
        let mut cases: Vec<Vec<u8>> = Vec::new();
        // Every truncation is bad (the full length is the only good one).
        for len in 0..good.len() {
            cases.push(good[..len].to_vec());
        }
        // Unknown kind in the last operation.
        let mut unknown = good.clone();
        let n = unknown.len();
        unknown[n - 5] = 2;
        cases.push(unknown);
        // Extra bytes.
        let mut extra = good.clone();
        extra.push(0);
        cases.push(extra);
        // Count larger and smaller than the operations present.
        let mut more = good.clone();
        more[8] = 4;
        cases.push(more);
        let mut fewer = good.clone();
        fewer[8] = 2;
        cases.push(fewer);
        // Sequence overflow.
        cases.push(build_batch(u64::MAX, &[(1, b"a", b"b"), (1, b"c", b"d")]));
        for c in cases {
            let (r, ops) = collect(&c);
            assert!(matches!(r, Err(WorldError::Corrupt(_))), "{c:?}");
            assert!(ops.is_empty(), "{c:?}");
        }
        assert!(collect(&good).0.is_ok());
    }
}
