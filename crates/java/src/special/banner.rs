//! The picture of a banner's cloth, made from its colour and patterns. The key of the picture
//! says all there is to it: `lumlith:banner/<colour>`, then `/<pattern>:<colour>` for each
//! pattern, bottom first.

use blocks::image::RgbaImage;

use super::old_pictures;
use crate::GameFiles;

/// The start of the keys of made banner pictures.
pub(crate) const PREFIX: &str = "lumlith:banner/";

/// The cloth's shape and weave, and where each pattern's mask lies.
const MASKS: &str = "entity/banner/";

/// The colour of a dye.
pub(super) fn dye(name: &str) -> Option<[u8; 3]> {
    let rgb: u32 = match name {
        "white" => 0xF9FFFE,
        "orange" => 0xF9801D,
        "magenta" => 0xC74EBD,
        "light_blue" => 0x3AB3DA,
        "yellow" => 0xFED83D,
        "lime" => 0x80C71F,
        "pink" => 0xF38BAA,
        "gray" => 0x474F52,
        "light_gray" => 0x9D9D97,
        "cyan" => 0x169C9C,
        "purple" => 0x8932B8,
        "blue" => 0x3C44AA,
        "brown" => 0x835432,
        "green" => 0x5E7C16,
        "red" => 0xB02E26,
        "black" => 0x1D1D21,
        _ => return None,
    };
    let [_, r, g, b] = rgb.to_be_bytes();
    Some([r, g, b])
}

/// The places the banner's own picture has had.
pub(super) fn plain_pictures() -> [String; 2] {
    [
        "entity/banner_base".to_string(),
        "entity/banner/banner_base".to_string(),
    ]
}

/// The key of the cloth; patterns the game has no mask or colour for are left out.
pub(super) fn key(
    colour: &str,
    patterns: &[(String, String)],
    has: &dyn Fn(&str) -> bool,
) -> String {
    let mut key = format!("{PREFIX}{colour}");
    for (pattern, colour) in patterns {
        if !pattern.contains(['/', ':', '+'])
            && dye(colour).is_some()
            && has(&format!("{MASKS}{pattern}"))
        {
            key.push_str(&format!("/{pattern}:{colour}"));
        }
    }
    key
}

/// The layers of a key after [`PREFIX`]: the mask of each and its colour.
fn layers(spec: &str) -> Option<Vec<(String, [u8; 3])>> {
    let mut words = spec.split('/');
    let mut layers = vec![(format!("{MASKS}base"), dye(words.next()?)?)];
    for word in words {
        let (pattern, colour) = word.split_once(':')?;
        layers.push((format!("{MASKS}{pattern}"), dye(colour)?));
    }
    Some(layers)
}

/// True when every picture the key is made of is there.
pub(crate) fn has_parts(files: &GameFiles, spec: &str) -> bool {
    plain_pictures().iter().any(|p| files.has_texture(p))
        && layers(spec).is_some_and(|l| l.iter().all(|(mask, _)| files.has_texture(mask)))
}

/// Lays the mask in a colour over the picture: the colour is shaded by the mask's own, and the
/// mask's alpha says how much of it shows.
fn lay(picture: &mut RgbaImage, mask: &RgbaImage, colour: [u8; 3]) {
    let pixels = picture.pixels.as_chunks_mut::<4>().0;
    for (p, m) in pixels.iter_mut().zip(mask.pixels.as_chunks::<4>().0) {
        let a = u32::from(m[3]);
        for k in 0..3 {
            let new = u32::from(m[k]) * u32::from(colour[k]) / 255;
            p[k] = ((new * a + u32::from(p[k]) * (255 - a)) / 255) as u8;
        }
        p[3] = (a + u32::from(p[3]) * (255 - a) / 255) as u8;
    }
}

/// The picture of the key after [`PREFIX`].
pub(crate) fn picture(files: &GameFiles, spec: &str) -> Result<RgbaImage, String> {
    let layers = layers(spec).ok_or_else(|| format!("{spec} is not a banner"))?;
    let [older, newer] = plain_pictures();
    let base = if files.has_texture(&older) {
        older
    } else {
        newer
    };
    let mut picture = files.texture(&base)?;
    let old = old_pictures::before_1_15(files);
    let cloth = picture.clone();
    for (mask, colour) in layers {
        let mask = files.texture(&mask)?;
        if (mask.width, mask.height) != (picture.width, picture.height) {
            return Err(format!("{spec}: the pictures differ in size"));
        }
        if old {
            old_pictures::lay(&mut picture, &cloth, &mask, colour);
        } else {
            lay(&mut picture, &mask, colour);
        }
    }
    Ok(picture)
}
