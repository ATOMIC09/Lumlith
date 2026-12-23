//! Looking for texts in a program.

/// How often `needle` is in `haystack`, in any case, as ASCII and as UTF-16.
pub fn count(haystack: &[u8], needle: &str) -> usize {
    // Lowering the bytes lowers the letters of UTF-16 too: their other byte is zero.
    let haystack = haystack.to_ascii_lowercase();
    let needle = needle.to_ascii_lowercase();
    let wide: Vec<u8> = needle.encode_utf16().flat_map(u16::to_le_bytes).collect();
    matches(&haystack, needle.as_bytes()) + matches(&haystack, &wide)
}

fn matches(haystack: &[u8], needle: &[u8]) -> usize {
    let Some(&first) = needle.first() else {
        return 0;
    };
    haystack
        .iter()
        .enumerate()
        .filter(|&(i, &b)| b == first && haystack[i..].starts_with(needle))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_case_and_both_encodings() {
        let mut bytes = b"xx C:\\Users\\Some\\a some".to_vec();
        bytes.extend("SOME".encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(count(&bytes, "Some"), 3);
        assert_eq!(count(&bytes, "c:\\users\\some"), 1);
        assert_eq!(count(&bytes, "other"), 0);
        assert_eq!(count(&bytes, ""), 0);
    }
}
