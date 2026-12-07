//! Log framing: 32 KiB blocks of fragments, used by manifests and `.log` files.

const BLOCK_SIZE: usize = 32768;
const HEADER_SIZE: usize = 7;

const FULL: u8 = 1;
const FIRST: u8 = 2;
const MIDDLE: u8 = 3;
const LAST: u8 = 4;

/// Splits a log file into its records.
///
/// A cut tail ends the file quietly, and fragments in the wrong order drop
/// the partial record. Checksums are not verified. Never panics.
pub fn read_records(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut records = Vec::new();
    // A record being joined from first, middle and last fragments.
    let mut partial: Option<Vec<u8>> = None;
    let mut pos = 0usize;

    loop {
        let left_in_block = BLOCK_SIZE - pos % BLOCK_SIZE;
        if left_in_block < HEADER_SIZE {
            // Padding at the end of a block.
            pos += left_in_block;
            continue;
        }
        let Some(header) = bytes.get(pos..pos + HEADER_SIZE) else {
            break;
        };
        let length = usize::from(u16::from_le_bytes([header[4], header[5]]));
        let kind = header[6];
        if kind == 0 && length == 0 {
            break;
        }
        let start = pos + HEADER_SIZE;
        let Some(data) = bytes.get(start..start + length) else {
            break;
        };
        if HEADER_SIZE + length > left_in_block {
            // A fragment cannot cross a block: drop the partial record and
            // go on at the next block.
            partial = None;
            pos += left_in_block;
            continue;
        }
        pos = start + length;

        match kind {
            FULL => {
                partial = None;
                records.push(data.to_vec());
            }
            FIRST => partial = Some(data.to_vec()),
            MIDDLE => {
                if let Some(p) = partial.as_mut() {
                    p.extend_from_slice(data);
                }
            }
            LAST => {
                if let Some(mut p) = partial.take() {
                    p.extend_from_slice(data);
                    records.push(p);
                }
            }
            _ => partial = None,
        }
    }
    records
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::testutil::write_log;

    fn rec(len: usize, seed: u8) -> Vec<u8> {
        (0..len)
            .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
            .collect()
    }

    #[test]
    fn full_records() {
        let records = vec![rec(10, 1), rec(0, 2), rec(500, 3)];
        let log = write_log(&records);
        assert_eq!(read_records(&log), records);
    }

    #[test]
    fn record_split_over_three_blocks() {
        let big = rec(70000, 7);
        let records = vec![rec(5, 1), big, rec(9, 2)];
        let log = write_log(&records);
        assert!(log.len() > 2 * BLOCK_SIZE);
        assert_eq!(read_records(&log), records);
    }

    #[test]
    fn padding_of_fewer_than_seven_bytes() {
        // First record leaves exactly 3 bytes in the block.
        let first = rec(BLOCK_SIZE - HEADER_SIZE - 3, 4);
        let records = vec![first, rec(20, 5)];
        let log = write_log(&records);
        assert_eq!(log.len(), BLOCK_SIZE + HEADER_SIZE + 20);
        assert_eq!(&log[BLOCK_SIZE - 3..BLOCK_SIZE], &[0, 0, 0]);
        assert_eq!(read_records(&log), records);
    }

    #[test]
    fn cut_tail_is_quiet() {
        let records = vec![rec(100, 1), rec(200, 2)];
        let log = write_log(&records);
        // Cut inside the second record's data.
        assert_eq!(
            read_records(&log[..log.len() - 10]),
            vec![records[0].clone()]
        );
        // Cut inside the second header.
        let cut = HEADER_SIZE + 100 + 3;
        assert_eq!(read_records(&log[..cut]), vec![records[0].clone()]);
        assert!(read_records(&[]).is_empty());
    }

    #[test]
    fn type_zero_ends_the_file() {
        let records = vec![rec(10, 1)];
        let mut log = write_log(&records);
        log.extend_from_slice(&[0; 20]);
        log.extend_from_slice(&write_log(&[rec(5, 9)]));
        assert_eq!(read_records(&log), records);
    }

    #[test]
    fn wrong_order_drops_partial() {
        // Middle and last with no first, then a good record.
        let mut log = Vec::new();
        for (kind, data) in [(MIDDLE, &b"aa"[..]), (LAST, b"bb"), (FULL, b"ok")] {
            log.extend_from_slice(&[0; 4]);
            log.extend_from_slice(&(data.len() as u16).to_le_bytes());
            log.push(kind);
            log.extend_from_slice(data);
        }
        assert_eq!(read_records(&log), vec![b"ok".to_vec()]);
        // A first followed by a full: the first is dropped.
        let mut log = Vec::new();
        for (kind, data) in [(FIRST, &b"aa"[..]), (FULL, b"ok")] {
            log.extend_from_slice(&[0; 4]);
            log.extend_from_slice(&(data.len() as u16).to_le_bytes());
            log.push(kind);
            log.extend_from_slice(data);
        }
        assert_eq!(read_records(&log), vec![b"ok".to_vec()]);
    }

    #[test]
    fn never_panics_on_junk() {
        let log = write_log(&[rec(300, 1), rec(40000, 2)]);
        for cut in 0..log.len().min(2000) {
            let _ = read_records(&log[..cut]);
        }
        let mut junk = log.clone();
        for b in junk.iter_mut().take(3000) {
            *b = 0xff;
        }
        let _ = read_records(&junk);
    }
}
