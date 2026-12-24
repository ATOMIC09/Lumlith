//! The icon file of the package: the window's icon, drawn by the same code.

// The window's icon and its bitmaps.
#[path = "../../../gui/src/icon.rs"]
mod icon;
#[allow(dead_code)] // Only the bitmaps are used here, not the `.res` file.
#[path = "../../../gui/src/res.rs"]
mod res;

/// The sizes of the icon, those of the window's program.
const SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];

/// The icon of the program as the bytes of an `.ico` file.
pub fn program_icon() -> Vec<u8> {
    ico(&SIZES)
}

/// An `.ico` file: a header, a list of the images and the images, all as 32-bit bitmaps.
fn ico(sizes: &[u32]) -> Vec<u8> {
    let images: Vec<(u32, Vec<u8>)> = sizes
        .iter()
        .map(|&size| (size, res::bitmap(size, &icon::rgba(size))))
        .collect();
    let mut out = Vec::new();
    // Reserved, the kind (icon) and the number of images.
    for v in [0, 1, images.len() as u16] {
        out.extend(v.to_le_bytes());
    }
    let mut at = 6 + 16 * images.len() as u32;
    for (size, data) in &images {
        // 256 is written as 0.
        let side = *size as u8;
        out.extend([side, side, 0, 0]);
        // Planes and bits per pixel.
        for v in [1u16, 32] {
            out.extend(v.to_le_bytes());
        }
        for v in [data.len() as u32, at] {
            out.extend(v.to_le_bytes());
        }
        at += data.len() as u32;
    }
    for (_, data) in images {
        out.extend(data);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_file_structure() {
        let number = |b: &[u8], at: usize| {
            u32::from_le_bytes(b[at..at + 4].try_into().expect("four bytes")) as usize
        };
        let sizes = [16, 256];
        let file = ico(&sizes);
        assert_eq!(file[..6], [0, 0, 1, 0, 2, 0]);
        let mut at = 6 + 16 * sizes.len();
        for (i, size) in sizes.into_iter().enumerate() {
            let entry = &file[6 + 16 * i..][..16];
            assert_eq!(entry[..2], [size as u8; 2]);
            assert_eq!(entry[4..8], [1, 0, 32, 0]);
            assert_eq!(number(entry, 12), at);
            // Header, pixels and mask.
            let pixels = (size * size * 4) as usize;
            let length = 40 + pixels + (size.div_ceil(32) * 4 * size) as usize;
            assert_eq!(number(entry, 8), length);
            assert_eq!(number(&file, at), 40);
            at += length;
        }
        assert_eq!(file.len(), at);
    }
}
