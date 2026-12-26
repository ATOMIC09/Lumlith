//! How much of the part of a picture that a face shows is wholly transparent.

use std::sync::Arc;

use blocks::image::RgbaImage;

use crate::GameFiles;

/// What the alphas of a part of a picture say about the holes in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Holes {
    /// No texel with alpha 0; also the answer where it cannot be told.
    None,
    /// Some texels with alpha 0.
    Some,
    /// Every texel has alpha 0.
    All,
}

/// The holes in the rectangle round these picture points (fractions of the picture). A picture
/// that is missing or moves counts as having none: a later frame may show what the first does not.
pub(crate) fn holes(files: &GameFiles, key: &str, uvs: &[[f32; 2]; 4]) -> Holes {
    let Some(picture) = still(files, key) else {
        return Holes::None;
    };
    // The texels the rectangle covers along one axis, at least one.
    let span = |axis: usize, side: u32| {
        let values = uvs.map(|p| p[axis]);
        let low = values.into_iter().fold(f32::MAX, f32::min);
        let high = values.into_iter().fold(f32::MIN, f32::max);
        // Outside the picture it is not known what is shown.
        if low < -1e-4 || high > 1.0 + 1e-4 || side == 0 {
            return None;
        }
        let first = ((low * side as f32 + 1e-3).floor().max(0.0) as u32).min(side - 1);
        let end = (high * side as f32 - 1e-3).ceil() as u32;
        Some(first..end.clamp(first + 1, side))
    };
    let (Some(columns), Some(rows)) = (span(0, picture.width), span(1, picture.height)) else {
        return Holes::None;
    };
    let (mut clear, mut shown) = (false, false);
    for y in rows {
        for x in columns.clone() {
            let at = (y as usize * picture.width as usize + x as usize) * 4;
            if picture.pixels[at + 3] == 0 {
                clear = true;
            } else {
                shown = true;
            }
        }
    }
    match (clear, shown) {
        (true, false) => Holes::All,
        (true, true) => Holes::Some,
        _ => Holes::None,
    }
}

/// The picture of the key, read once, when it is there and does not move.
fn still(files: &GameFiles, key: &str) -> Option<Arc<RgbaImage>> {
    if key.is_empty() {
        return None;
    }
    files.parsed.stills.get(key, || {
        if files.moves(key) {
            return None;
        }
        files.texture(key).ok().map(Arc::new)
    })
}
