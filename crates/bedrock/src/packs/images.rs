//! Decoding of block images (`png` and `tga`) to RGBA8.

use std::io::Cursor;

use image::{ImageFormat, ImageReader};

/// An RGBA8 image with row 0 at the top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes: red, green, blue, alpha per pixel, rows from the top.
    pub pixels: Vec<u8>,
}

impl RgbaImage {
    /// Cuts square frame `index` (side = width) from a strip, counting from the top.
    ///
    /// `None` when the frame does not lie fully inside the image.
    pub fn frame(&self, index: u32) -> Option<RgbaImage> {
        let side = self.width;
        let top = u64::from(index) * u64::from(side);
        if side == 0 || top + u64::from(side) > u64::from(self.height) {
            return None;
        }
        let row = side as usize * 4;
        let start = top as usize * row;
        Some(RgbaImage {
            width: side,
            height: side,
            pixels: self.pixels[start..start + row * side as usize].to_vec(),
        })
    }

    /// Encodes the image as a PNG file.
    pub fn encode_png(&self) -> Result<Vec<u8>, String> {
        let image = image::RgbaImage::from_raw(self.width, self.height, self.pixels.clone())
            .ok_or("pixel buffer does not match the image size")?;
        let mut out = Cursor::new(Vec::new());
        image
            .write_to(&mut out, ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        Ok(out.into_inner())
    }
}

/// Decodes a `png` or `tga` file to RGBA8, rows from the top (the TGA origin is honoured).
pub fn decode_image(bytes: &[u8], ext: &str) -> Result<RgbaImage, String> {
    match ext {
        "png" => decode_png(bytes),
        "tga" => decode_tga(bytes),
        _ => Err(format!("cannot decode a .{ext} file")),
    }
}

/// Decodes a PNG of any colour type to RGBA8.
fn decode_png(bytes: &[u8]) -> Result<RgbaImage, String> {
    let image = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png)
        .decode()
        .map_err(|e| e.to_string())?
        .into_rgba8();
    Ok(RgbaImage {
        width: image.width(),
        height: image.height(),
        pixels: image.into_raw(),
    })
}

/// Decodes a TGA file: colour-mapped (type 1), true-colour (2) or grey (3), plain or
/// run-length (types 9, 10, 11), with 8, 24 or 32 bits per pixel.
///
/// The origin bits of the descriptor are honoured: rows are flipped when the file is stored
/// bottom row first, columns when it is stored right to left. A TGA of 24 bits has alpha 255;
/// one of 32 bits keeps its alpha byte. This is written here because the `image` crate
/// refuses some colour-mapped files the game ships.
fn decode_tga(bytes: &[u8]) -> Result<RgbaImage, String> {
    const HEADER: usize = 18;
    if bytes.len() < HEADER {
        return Err("TGA file is shorter than its header".to_string());
    }
    let id_len = bytes[0] as usize;
    let has_map = bytes[1];
    let kind = bytes[2];
    let map_first = u16::from_le_bytes([bytes[3], bytes[4]]) as usize;
    let map_len = u16::from_le_bytes([bytes[5], bytes[6]]) as usize;
    let map_bits = bytes[7];
    let width = u16::from_le_bytes([bytes[12], bytes[13]]) as usize;
    let height = u16::from_le_bytes([bytes[14], bytes[15]]) as usize;
    let bits = bytes[16];
    let descriptor = bytes[17];
    if width == 0 || height == 0 {
        return Err("TGA image is empty".to_string());
    }
    let (mapped, rle) = match kind {
        1 => (true, false),
        2 | 3 => (false, false),
        9 => (true, true),
        10 | 11 => (false, true),
        _ => return Err(format!("TGA image type {kind} is not supported")),
    };
    if mapped != (has_map == 1) {
        return Err("TGA colour map does not match its image type".to_string());
    }
    let grey = kind == 3 || kind == 11;
    // Bytes per stored pixel; a colour-mapped pixel is an index.
    let pixel_bytes = match (bits, mapped, grey) {
        (8, _, _) => 1,
        (24, false, false) => 3,
        (32, false, false) => 4,
        _ => return Err(format!("TGA with {bits} bits per pixel is not supported")),
    };

    let mut at = HEADER + id_len;
    // The colour map, as RGBA entries.
    let mut palette: Vec<[u8; 4]> = Vec::new();
    if has_map == 1 {
        let entry_bytes = match map_bits {
            24 => 3,
            32 => 4,
            _ => {
                return Err(format!(
                    "TGA colour map of {map_bits} bits is not supported"
                ));
            }
        };
        let table = bytes
            .get(at..at + map_len * entry_bytes)
            .ok_or("TGA colour map is cut short")?;
        palette = table
            .chunks_exact(entry_bytes)
            .map(|e| [e[2], e[1], e[0], if entry_bytes == 4 { e[3] } else { 255 }])
            .collect();
        at += map_len * entry_bytes;
    }
    let to_rgba = |p: &[u8]| -> Result<[u8; 4], String> {
        Ok(match (pixel_bytes, mapped, grey) {
            (1, true, _) => {
                let index = (p[0] as usize)
                    .checked_sub(map_first)
                    .and_then(|i| palette.get(i))
                    .ok_or("TGA pixel has a colour index outside the colour map")?;
                *index
            }
            (1, false, _) => [p[0], p[0], p[0], 255],
            (3, ..) => [p[2], p[1], p[0], 255],
            _ => [p[2], p[1], p[0], p[3]],
        })
    };

    // Pixels in file order.
    let total = width * height;
    let mut stored: Vec<[u8; 4]> = Vec::with_capacity(total);
    let data = &bytes[at.min(bytes.len())..];
    let mut pos = 0;
    let cut = || "TGA pixel data is cut short".to_string();
    while stored.len() < total {
        if rle {
            let packet = *data.get(pos).ok_or_else(cut)?;
            pos += 1;
            let count = (packet & 0x7f) as usize + 1;
            if stored.len() + count > total {
                return Err("TGA run goes past the end of the image".to_string());
            }
            if packet & 0x80 != 0 {
                let p = data.get(pos..pos + pixel_bytes).ok_or_else(cut)?;
                pos += pixel_bytes;
                let rgba = to_rgba(p)?;
                stored.extend(std::iter::repeat_n(rgba, count));
            } else {
                for _ in 0..count {
                    let p = data.get(pos..pos + pixel_bytes).ok_or_else(cut)?;
                    pos += pixel_bytes;
                    stored.push(to_rgba(p)?);
                }
            }
        } else {
            let p = data.get(pos..pos + pixel_bytes).ok_or_else(cut)?;
            pos += pixel_bytes;
            stored.push(to_rgba(p)?);
        }
    }

    // Bit 5: the first row stored is the top one. Bit 4: the first column stored is the right
    // one.
    let top_first = descriptor & 0x20 != 0;
    let right_first = descriptor & 0x10 != 0;
    let mut pixels = Vec::with_capacity(total * 4);
    for y in 0..height {
        let src_row = if top_first { y } else { height - 1 - y };
        let row = &stored[src_row * width..(src_row + 1) * width];
        if right_first {
            row.iter().rev().for_each(|p| pixels.extend_from_slice(p));
        } else {
            row.iter().for_each(|p| pixels.extend_from_slice(p));
        }
    }
    Ok(RgbaImage {
        width: width as u32,
        height: height as u32,
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A TGA header for a 2 x 2 image.
    fn tga_header(kind: u8, map: bool, bits: u8, descriptor: u8) -> Vec<u8> {
        let mut h = vec![0u8; 18];
        h[1] = u8::from(map);
        h[2] = kind;
        if map {
            h[5] = 4; // four palette entries
            h[7] = 24; // bits per palette entry
        }
        h[12] = 2; // width
        h[14] = 2; // height
        h[16] = bits;
        h[17] = descriptor;
        h
    }

    // Pixels as (r, g, b), listed top row first: top-left, top-right, bottom-left, bottom-right.
    const RED: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];
    const BLUE: [u8; 3] = [0, 0, 255];
    const WHITE: [u8; 3] = [250, 251, 252];

    fn expected(alpha: u8) -> Vec<u8> {
        [RED, GREEN, BLUE, WHITE]
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], alpha])
            .collect()
    }

    /// Pixel bytes in file order (blue, green, red[, alpha]).
    fn bgr(pixels: &[[u8; 3]], alpha: Option<u8>) -> Vec<u8> {
        pixels
            .iter()
            .flat_map(|p| {
                let mut v = vec![p[2], p[1], p[0]];
                v.extend(alpha);
                v
            })
            .collect()
    }

    #[test]
    fn tga_24_bit_bottom_left_origin() {
        let mut file = tga_header(2, false, 24, 0);
        // Bottom row first.
        file.extend(bgr(&[BLUE, WHITE, RED, GREEN], None));
        let image = decode_image(&file, "tga").unwrap();
        assert_eq!((image.width, image.height), (2, 2));
        assert_eq!(image.pixels, expected(255));
    }

    #[test]
    fn tga_32_bit_bottom_left_origin() {
        let mut file = tga_header(2, false, 32, 8);
        file.extend(bgr(&[BLUE, WHITE, RED, GREEN], Some(77)));
        let image = decode_image(&file, "tga").unwrap();
        assert_eq!(image.pixels, expected(77));
    }

    #[test]
    fn tga_top_left_origin() {
        // Bit 5 set: the top row is stored first.
        let mut file = tga_header(2, false, 24, 0x20);
        file.extend(bgr(&[RED, GREEN, BLUE, WHITE], None));
        let image = decode_image(&file, "tga").unwrap();
        assert_eq!(image.pixels, expected(255));
        let mut file = tga_header(2, false, 32, 0x28);
        file.extend(bgr(&[RED, GREEN, BLUE, WHITE], Some(9)));
        assert_eq!(decode_image(&file, "tga").unwrap().pixels, expected(9));
    }

    #[test]
    fn tga_run_length() {
        let mut file = tga_header(10, false, 32, 8);
        // The bottom row comes first: a raw packet of two pixels, then a run packet of two
        // identical pixels (the top row).
        file.push(0x01); // raw packet, 2 pixels
        file.extend(bgr(&[BLUE, WHITE], Some(255)));
        file.push(0x81); // run packet, 2 pixels
        file.extend(bgr(&[RED], Some(255)));
        let image = decode_image(&file, "tga").unwrap();
        let want: Vec<u8> = [RED, RED, BLUE, WHITE]
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect();
        assert_eq!(image.pixels, want);
    }

    #[test]
    fn tga_colour_mapped() {
        let mut file = tga_header(1, true, 8, 0);
        file.extend(bgr(&[RED, GREEN, BLUE, WHITE], None)); // palette
        file.extend([2, 3, 0, 1]); // bottom row, then top row
        let image = decode_image(&file, "tga").unwrap();
        assert_eq!(image.pixels, expected(255));
    }

    #[test]
    fn tga_colour_mapped_with_alpha_descriptor_and_right_to_left() {
        // A descriptor that announces 8 alpha bits over a 24-bit colour map, as the game's
        // files do; and a file stored right to left, top row first.
        let mut file = tga_header(1, true, 8, 8);
        file.extend(bgr(&[RED, GREEN, BLUE, WHITE], None));
        file.extend([2, 3, 0, 1]);
        assert_eq!(decode_image(&file, "tga").unwrap().pixels, expected(255));
        let mut file = tga_header(1, true, 8, 0x30);
        file.extend(bgr(&[RED, GREEN, BLUE, WHITE], None));
        file.extend([1, 0, 3, 2]);
        assert_eq!(decode_image(&file, "tga").unwrap().pixels, expected(255));
    }

    #[test]
    fn tga_damaged_files() {
        let mut file = tga_header(2, false, 24, 0);
        file.extend(bgr(&[BLUE, WHITE, RED], None)); // one pixel short
        assert!(decode_image(&file, "tga").is_err());
        let mut file = tga_header(1, true, 8, 0);
        file.extend(bgr(&[RED, GREEN, BLUE, WHITE], None));
        file.extend([2, 3, 0, 9]); // index 9 is outside the colour map
        assert!(decode_image(&file, "tga").is_err());
        let mut file = tga_header(10, false, 24, 0);
        file.push(0x83); // a run of four pixels into 2 x 2 is fine ...
        file.extend(bgr(&[RED], None));
        assert!(decode_image(&file, "tga").is_ok());
        let mut file = tga_header(10, false, 24, 0);
        file.push(0x84); // ... five is too many
        file.extend(bgr(&[RED], None));
        assert!(decode_image(&file, "tga").is_err());
        assert!(decode_image(&[0; 5], "tga").is_err());
    }

    #[test]
    fn png_round_trip() {
        let source = RgbaImage {
            width: 2,
            height: 2,
            pixels: expected(200),
        };
        let mut bytes = Cursor::new(Vec::new());
        image::RgbaImage::from_raw(2, 2, source.pixels.clone())
            .unwrap()
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        assert_eq!(decode_image(bytes.get_ref(), "png").unwrap(), source);
        // The encoder of `RgbaImage` gives the same pixels back.
        let again = decode_image(&source.encode_png().unwrap(), "png").unwrap();
        assert_eq!(again, source);
    }

    #[test]
    fn bad_input() {
        assert!(decode_image(b"not an image", "png").is_err());
        assert!(decode_image(b"not an image", "tga").is_err());
        assert!(decode_image(b"", "json").is_err());
    }

    #[test]
    fn frames_of_a_strip() {
        // 2 wide, 5 high: two whole frames and one spare row.
        let pixels: Vec<u8> = (0..5u8).flat_map(|row| [row; 8]).collect();
        let strip = RgbaImage {
            width: 2,
            height: 5,
            pixels,
        };
        let f0 = strip.frame(0).unwrap();
        assert_eq!((f0.width, f0.height), (2, 2));
        assert_eq!(f0.pixels, [[0u8; 8], [1u8; 8]].concat());
        assert_eq!(
            strip.frame(1).unwrap().pixels,
            [[2u8; 8], [3u8; 8]].concat()
        );
        assert!(strip.frame(2).is_none());
        assert!(strip.frame(u32::MAX).is_none());
    }
}
