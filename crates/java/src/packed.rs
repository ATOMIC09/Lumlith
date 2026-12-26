//! Numbers of a few bits each, packed into longs.

/// The bits needed to write `highest`.
pub(crate) fn bits_for(highest: usize) -> u32 {
    usize::BITS - highest.leading_zeros()
}

/// Longs that hold `count` values of `bits` bits; `spanning` values run on across longs,
/// others leave the rest of a long unused.
pub(crate) fn long_count(count: usize, bits: u32, spanning: bool) -> usize {
    if spanning {
        (count * bits as usize).div_ceil(64)
    } else {
        count.div_ceil(64 / bits as usize)
    }
}

/// Unpacks `count` values, low bits first. `longs` must have [`long_count`] entries and `bits`
/// be 1 to 16.
pub(crate) fn unpack(longs: &[i64], bits: u32, count: usize, spanning: bool) -> Vec<u16> {
    let mask = (1u64 << bits) - 1;
    let per_long = 64 / bits as usize;
    (0..count)
        .map(|i| {
            let (at, shift) = if spanning {
                let bit = i * bits as usize;
                (bit / 64, (bit % 64) as u32)
            } else {
                (i / per_long, (i % per_long) as u32 * bits)
            };
            let mut value = longs[at] as u64 >> shift;
            if shift + bits > 64 {
                value |= (longs[at + 1] as u64) << (64 - shift);
            }
            (value & mask) as u16
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_of_longs() {
        assert_eq!(long_count(4096, 4, false), 256);
        assert_eq!(long_count(4096, 4, true), 256);
        assert_eq!(long_count(4096, 5, false), 342);
        assert_eq!(long_count(4096, 5, true), 320);
        assert_eq!(long_count(4096, 6, false), 410);
        assert_eq!(long_count(4096, 6, true), 384);
        assert_eq!([bits_for(0), bits_for(1), bits_for(16)], [0, 1, 5]);
    }
}
