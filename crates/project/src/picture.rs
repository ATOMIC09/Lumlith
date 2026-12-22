//! Reading the picture of a world.

use std::io::Cursor;
use std::path::Path;

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};

use crate::{Error, other};

/// The most pixels on a side of a picture that is decoded.
const MAX_SIDE: u32 = 4096;

/// A decoded picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Pixels in a row.
    pub width: u32,
    /// Rows.
    pub height: u32,
    /// Four bytes per pixel, row by row from the top.
    pub rgba: Vec<u8>,
}

/// Reads a JPEG or PNG, told apart by its content.
pub fn load_picture(path: &Path) -> Result<Picture, Error> {
    let bytes = std::fs::read(path).map_err(other)?;
    let reader = ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(other)?;
    match reader.format() {
        Some(ImageFormat::Png) => {}
        // The decoder fills in what a cut-off JPEG lacks, so that is checked here.
        Some(ImageFormat::Jpeg) if jpeg_is_whole(&bytes) => {}
        Some(ImageFormat::Jpeg) => {
            return Err(Error::Other("the JPEG picture is cut off".to_string()));
        }
        _ => {
            return Err(Error::Other(
                "the picture is neither a JPEG nor a PNG".to_string(),
            ));
        }
    }
    let decoder = reader.into_decoder().map_err(other)?;
    let (width, height) = decoder.dimensions();
    if width > MAX_SIDE || height > MAX_SIDE {
        return Err(Error::Other(format!(
            "the picture is {width}x{height}; the limit is {MAX_SIDE} pixels on a side"
        )));
    }
    let rgba = DynamicImage::from_decoder(decoder)
        .map_err(other)?
        .into_rgba8()
        .into_raw();
    Ok(Picture {
        width,
        height,
        rgba,
    })
}

/// True when the markers of a JPEG lead to its end marker.
fn jpeg_is_whole(bytes: &[u8]) -> bool {
    let mut at = 2;
    while let Some(&[first, marker]) = bytes.get(at..at + 2) {
        match marker {
            // Image data, and the fill bytes and stuffed zeros inside it.
            _ if first != 0xFF => at += 1,
            0x00 | 0xFF => at += 1,
            0xD9 => return true,
            // Markers without a length.
            0x01 | 0xD0..=0xD8 => at += 2,
            // A segment, skipped whole: an embedded thumbnail has an end marker of its own.
            _ => {
                let Some(&[high, low]) = bytes.get(at + 2..at + 4) else {
                    return false;
                };
                at += 2 + usize::from(u16::from_be_bytes([high, low]));
            }
        }
    }
    false
}
