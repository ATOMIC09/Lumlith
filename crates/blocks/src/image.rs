//! An image in memory: what the atlas and the edition crates hand to each other.

use std::io::Cursor;

use image::ImageFormat;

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

#[cfg(test)]
mod tests {
    use super::*;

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
