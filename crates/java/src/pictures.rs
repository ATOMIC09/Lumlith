//! The pictures of the game: PNG decoding, frames of animated strips and layered faces.

use std::io::Cursor;

use blocks::image::RgbaImage;
use image::{ImageFormat, ImageReader, Limits};
use serde_json::Value;

/// Far above any picture of the game; a damaged one must not reserve more.
const MAX_SIDE: u32 = 8192;

/// Decodes a PNG of any colour type to RGBA8.
pub(crate) fn decode(bytes: &[u8]) -> Result<RgbaImage, String> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    reader.limits(limits);
    let image = reader.decode().map_err(|e| e.to_string())?.into_rgba8();
    Ok(RgbaImage {
        width: image.width(),
        height: image.height(),
        pixels: image.into_raw(),
    })
}

/// A part of `image` of the given size with its top left corner at `left`, `top`.
fn cut(image: &RgbaImage, left: u32, top: u32, width: u32, height: u32) -> RgbaImage {
    let row = image.width as usize * 4;
    let span = width as usize * 4;
    let pixels = (top..top + height)
        .flat_map(|y| {
            let at = y as usize * row + left as usize * 4;
            &image.pixels[at..at + span]
        })
        .copied()
        .collect();
    RgbaImage {
        width,
        height,
        pixels,
    }
}

/// The first frame of `image`, as the content of its `.mcmeta` file describes the frames.
pub(crate) fn first_frame(image: RgbaImage, meta: &Value) -> Result<RgbaImage, String> {
    let Some(animation) = meta.get("animation") else {
        return Ok(image);
    };
    let square = image.width.min(image.height);
    let side = |name: &str| match animation.get(name) {
        Some(v) => v
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| format!("the frame {name} is not a number")),
        None => Ok(square),
    };
    let (width, height) = (side("width")?, side("height")?);
    if width == 0 || height == 0 || width > image.width || height > image.height {
        return Err("the frames do not fit the picture".to_string());
    }
    // An entry of the list is a number, or an object with the number as `index`.
    let index = match animation.get("frames").and_then(|f| f.get(0)) {
        Some(entry) => entry
            .get("index")
            .unwrap_or(entry)
            .as_u64()
            .ok_or("the first frame has no number")?,
        None => 0,
    };
    // Frames are counted along the rows of the picture.
    let (columns, rows) = (image.width / width, image.height / height);
    if index >= u64::from(columns) * u64::from(rows) {
        return Err(format!("frame {index} lies outside the picture"));
    }
    let index = index as u32;
    Ok(cut(
        &image,
        index % columns * width,
        index / columns * height,
        width,
        height,
    ))
}

/// `image` scaled up by the same whole number in both directions to `width` x `height`.
fn scaled(image: RgbaImage, width: u32, height: u32) -> Result<RgbaImage, String> {
    if (image.width, image.height) == (width, height) {
        return Ok(image);
    }
    let step = width.checked_div(image.width).unwrap_or(0);
    if step == 0 || image.width * step != width || image.height.checked_mul(step) != Some(height) {
        return Err("the two pictures have sizes that do not fit each other".to_string());
    }
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let at = ((y / step) * image.width + x / step) as usize * 4;
            pixels.extend_from_slice(&image.pixels[at..at + 4]);
        }
    }
    Ok(RgbaImage {
        width,
        height,
        pixels,
    })
}

/// One picture for a face with a layer `over` a plain one: where `over` shows, its colour with
/// alpha 255; elsewhere the colour of `under` with alpha 0. The alpha so marks what to tint.
pub(crate) fn layered(under: RgbaImage, over: RgbaImage) -> Result<RgbaImage, String> {
    let width = under.width.max(over.width);
    let height = under.height.max(over.height);
    let mut out = scaled(under, width, height)?;
    let over = scaled(over, width, height)?;
    for (p, o) in out
        .pixels
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(over.pixels.as_chunks::<4>().0)
    {
        if o[3] > 0 {
            *p = [o[0], o[1], o[2], 255];
        } else {
            p[3] = 0;
        }
    }
    Ok(out)
}
