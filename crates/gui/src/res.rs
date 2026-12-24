//! Writing a `.res` file: the icon and the version details Windows shows of a program.
//!
//! The build scripts of `gui` and `cli` take this file in.

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const RT_MANIFEST: u16 = 24;
/// English (United States).
const LANGUAGE: u16 = 0x0409;
/// The code page of the version strings: Unicode.
const UNICODE: u16 = 1200;

/// One image of the icon.
pub struct IconImage {
    /// Pixels a side, up to 256.
    pub size: u32,
    /// A bitmap from [`bitmap`], or a PNG file.
    pub data: Vec<u8>,
}

/// What the version entry says.
pub struct Version<'a> {
    /// Major, minor and patch number.
    pub number: [u16; 3],
    /// The version as text.
    pub text: &'a str,
    /// The product's name.
    pub product: &'a str,
    /// What the program is.
    pub description: &'a str,
    /// The program's file name.
    pub file: &'a str,
    /// The copyright line.
    pub copyright: &'a str,
}

/// An icon image as Windows stores a 32-bit bitmap, from RGBA rows.
#[allow(dead_code)] // The command line has no icon.
pub fn bitmap(size: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    // The header of a bitmap; the height counts the mask too.
    for v in [40, size, size * 2] {
        out.extend(v.to_le_bytes());
    }
    for v in [1u16, 32] {
        out.extend(v.to_le_bytes());
    }
    out.extend([0u8; 24]);
    let row = size as usize * 4;
    // Rows from the bottom, as blue, green, red, alpha.
    for line in rgba.chunks_exact(row).rev() {
        for p in line.as_chunks::<4>().0 {
            out.extend([p[2], p[1], p[0], p[3]]);
        }
    }
    // The mask: one bit per clear pixel, each row a whole number of 32-bit words.
    let mask_row = size.div_ceil(32) as usize * 4;
    for line in rgba.chunks_exact(row).rev() {
        let mut bits = vec![0u8; mask_row];
        for (x, p) in line.as_chunks::<4>().0.iter().enumerate() {
            if p[3] == 0 {
                bits[x / 8] |= 0x80 >> (x % 8);
            }
        }
        out.extend(bits);
    }
    out
}

/// The whole `.res` file: the icon (none if `icons` is empty) and the version.
pub fn file(icons: &[IconImage], version: &Version) -> Vec<u8> {
    let mut out = Vec::new();
    // Every `.res` file starts with an empty entry.
    entry(&mut out, 0, 0, 0, &[]);
    let mut group = Vec::new();
    for v in [0, 1, icons.len() as u16] {
        group.extend(v.to_le_bytes());
    }
    for (image, id) in icons.iter().zip(1u16..) {
        entry(&mut out, RT_ICON, id, LANGUAGE, &image.data);
        // 256 is written as 0.
        let side = image.size as u8;
        group.extend([side, side, 0, 0]);
        for v in [1u16, 32] {
            group.extend(v.to_le_bytes());
        }
        group.extend((image.data.len() as u32).to_le_bytes());
        group.extend(id.to_le_bytes());
    }
    if !icons.is_empty() {
        entry(&mut out, RT_GROUP_ICON, 1, LANGUAGE, &group);
    }
    entry(&mut out, RT_VERSION, 1, LANGUAGE, &version_info(version));
    out
}

/// Adds a manifest to a `.res` file under this number.
#[allow(dead_code)] // The command line has none.
pub fn add_manifest(file: &mut Vec<u8>, id: u16, text: &str) {
    entry(file, RT_MANIFEST, id, LANGUAGE, text.as_bytes());
}

/// Adds one entry: its header, the data, and zeros up to a multiple of four.
fn entry(out: &mut Vec<u8>, kind: u16, name: u16, language: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    // Type and name as numbers, not texts.
    for v in [0xFFFF, kind, 0xFFFF, name] {
        out.extend(v.to_le_bytes());
    }
    out.extend(0u32.to_le_bytes());
    // Memory flags, which only the empty first entry leaves at zero.
    let flags: u16 = if kind == 0 { 0 } else { 0x1030 };
    out.extend(flags.to_le_bytes());
    out.extend(language.to_le_bytes());
    out.extend([0u8; 8]);
    out.extend_from_slice(data);
    pad(out);
}

fn pad(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// One block of a version entry: lengths, type (1 for text), key, value and child blocks.
fn block(key: &str, text: bool, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    // The length of a text value counts characters, not bytes.
    let length = if text { value.len() / 2 } else { value.len() };
    let mut out = vec![0, 0];
    out.extend((length as u16).to_le_bytes());
    out.extend(u16::from(text).to_le_bytes());
    out.extend(wide(key));
    pad(&mut out);
    out.extend_from_slice(value);
    for child in children {
        pad(&mut out);
        out.extend_from_slice(child);
    }
    let all = (out.len() as u16).to_le_bytes();
    out[..2].copy_from_slice(&all);
    out
}

fn version_info(v: &Version) -> Vec<u8> {
    let high = u32::from(v.number[0]) << 16 | u32::from(v.number[1]);
    let low = u32::from(v.number[2]) << 16;
    // The fixed part: signature, structure version, file and product version, flags, system
    // (Windows NT), kind (program), and no date.
    let fixed: Vec<u8> = [
        0xFEEF_04BD,
        0x0001_0000,
        high,
        low,
        high,
        low,
        0x3F,
        0,
        0x0004_0004,
        1,
        0,
        0,
        0,
    ]
    .iter()
    .flat_map(|n: &u32| n.to_le_bytes())
    .collect();
    let strings: Vec<Vec<u8>> = [
        ("FileDescription", v.description),
        ("FileVersion", v.text),
        ("LegalCopyright", v.copyright),
        ("OriginalFilename", v.file),
        ("ProductName", v.product),
        ("ProductVersion", v.text),
    ]
    .iter()
    .map(|(key, value)| block(key, true, &wide(value), &[]))
    .collect();
    let table = block(&format!("{LANGUAGE:04x}{UNICODE:04x}"), true, &[], &strings);
    let translation: Vec<u8> = [LANGUAGE, UNICODE]
        .iter()
        .flat_map(|n| n.to_le_bytes())
        .collect();
    let children = [
        block("StringFileInfo", true, &[], &[table]),
        block(
            "VarFileInfo",
            true,
            &[],
            &[block("Translation", false, &translation, &[])],
        ),
    ];
    block("VS_VERSION_INFO", false, &fixed, &children)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(b: &[u8], at: usize) -> usize {
        u32::from_le_bytes(b[at..at + 4].try_into().expect("four bytes")) as usize
    }

    /// The entries of a `.res` file as type, name and data.
    fn entries(b: &[u8]) -> Vec<(u16, u16, Vec<u8>)> {
        let mut found = Vec::new();
        let mut at = 0;
        while at < b.len() {
            let (data, header) = (number(b, at), number(b, at + 4));
            let word = |i: usize| u16::from_le_bytes([b[at + i], b[at + i + 1]]);
            found.push((word(10), word(14), b[at + header..][..data].to_vec()));
            at += (header + data).next_multiple_of(4);
        }
        found
    }

    #[test]
    fn entries_read_back() {
        let icons = [16, 256].map(|size| IconImage {
            size,
            data: bitmap(size, &vec![0; (size * size * 4) as usize]),
        });
        let version = Version {
            number: [1, 2, 3],
            text: "1.2.3",
            product: "P",
            description: "D",
            file: "p.exe",
            copyright: "C",
        };
        let found = entries(&file(&icons, &version));
        let kinds: Vec<_> = found.iter().map(|e| (e.0, e.1)).collect();
        assert_eq!(
            kinds,
            [(0, 0), (3, 1), (3, 2), (14, 1), (16, 1)],
            "types and names"
        );
        // Header, pixels and mask of the 16 pixel image.
        assert_eq!(found[1].2.len(), 40 + 16 * 16 * 4 + 16 * 4);
        let group = &found[3].2;
        assert_eq!(group.len(), 6 + 2 * 14);
        assert_eq!((group[6], group[20]), (16, 0));
        assert_eq!(number(group, 14), found[1].2.len());
        let info = &found[4].2;
        assert_eq!(u16::from_le_bytes([info[0], info[1]]) as usize, info.len());
        assert!(info.windows(10).any(|w| w == wide("1.2.3")[..10].to_vec()));
        assert_eq!(entries(&file(&[], &version)).len(), 2);
        let mut with = file(&[], &version);
        add_manifest(&mut with, 2, "<assembly/>");
        assert_eq!(
            entries(&with).last(),
            Some(&(24, 2, b"<assembly/>".to_vec()))
        );
    }
}
