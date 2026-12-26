//! The picture of a banner's cloth, made from its colour and patterns. The key of the picture
//! says all there is to it: `lumlith:banner/<colour>`, then `/<pattern>:<colour>` for each
//! pattern, bottom first. A shield with patterns is made the same way, `lumlith:shield/` first.

use blocks::image::RgbaImage;

use super::old_pictures;
use crate::GameFiles;

/// The start of the keys of made banner pictures.
pub(crate) const PREFIX: &str = "lumlith:banner/";

/// What the patterns are laid on.
pub(crate) struct Cloth {
    /// The start of the keys of its made pictures.
    pub(crate) prefix: &'static str,
    /// Where each pattern's mask lies.
    masks: &'static str,
    /// The places its own picture has had.
    plain: [&'static str; 2],
}

/// A banner's cloth.
pub(crate) const BANNER: Cloth = Cloth {
    prefix: PREFIX,
    masks: "entity/banner/",
    plain: ["entity/banner_base", "entity/banner/banner_base"],
};

/// The plate of a shield.
pub(crate) const SHIELD: Cloth = Cloth {
    prefix: "lumlith:shield/",
    masks: "entity/shield/",
    plain: ["entity/shield_base", "entity/shield/shield_base"],
};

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
    BANNER.plain.map(str::to_owned)
}

/// The key of the cloth; patterns the game has no mask or colour for are left out.
pub(super) fn key(
    colour: &str,
    patterns: &[(String, String)],
    has: &dyn Fn(&str) -> bool,
) -> String {
    key_on(&BANNER, colour, patterns, has)
}

/// The key of a picture on this cloth.
pub(crate) fn key_on(
    cloth: &Cloth,
    colour: &str,
    patterns: &[(String, String)],
    has: &dyn Fn(&str) -> bool,
) -> String {
    let mut key = format!("{}{colour}", cloth.prefix);
    for (pattern, colour) in patterns {
        if !pattern.contains(['/', ':', '+'])
            && dye(colour).is_some()
            && has(&format!("{}{pattern}", cloth.masks))
        {
            key.push_str(&format!("/{pattern}:{colour}"));
        }
    }
    key
}

/// The layers of a key after its prefix: the mask of each and its colour.
fn layers(cloth: &Cloth, spec: &str) -> Option<Vec<(String, [u8; 3])>> {
    let masks = cloth.masks;
    let mut words = spec.split('/');
    let mut layers = vec![(format!("{masks}base"), dye(words.next()?)?)];
    for word in words {
        let (pattern, colour) = word.split_once(':')?;
        layers.push((format!("{masks}{pattern}"), dye(colour)?));
    }
    Some(layers)
}

/// True when every picture the key is made of is there.
pub(crate) fn has_parts(files: &GameFiles, cloth: &Cloth, spec: &str) -> bool {
    cloth.plain.iter().any(|p| files.has_texture(p))
        && layers(cloth, spec).is_some_and(|l| l.iter().all(|(mask, _)| files.has_texture(mask)))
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

/// The picture of the key after the cloth's prefix.
pub(crate) fn picture(files: &GameFiles, cloth: &Cloth, spec: &str) -> Result<RgbaImage, String> {
    let layers = layers(cloth, spec).ok_or_else(|| format!("{spec}: no such patterns"))?;
    let [older, newer] = cloth.plain;
    let base = if files.has_texture(older) {
        older
    } else {
        newer
    };
    let mut picture = files.texture(base)?;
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
