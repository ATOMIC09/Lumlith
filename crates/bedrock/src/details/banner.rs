//! Banners in colour: the whole banner of the block model, showing one image made of the cloth
//! in its dye colour and the patterns laid over it.

use blocks::{Model, Shape};

use super::{Detail, Details, Sources};
use crate::entities::BannerPattern;
use crate::packs::RgbaImage;

/// The key of the image the block model gives every banner.
const PLAIN: &str = "textures/entity/banner/banner_base";
/// The image of the ominous banner, complete with its bar and pole.
const OMINOUS: &str = "textures/entity/banner/banner_illager";

/// The cloth box unwraps into this region of a 64 texel image; the wood lies outside it.
const CLOTH: (u32, u32) = (42, 41);

/// The dye colours by the dye number of a banner.
const DYES: [[u8; 3]; 16] = [
    [0x1D, 0x1D, 0x21], // black
    [0xB0, 0x2E, 0x26], // red
    [0x5E, 0x7C, 0x16], // green
    [0x83, 0x54, 0x32], // brown
    [0x3C, 0x44, 0xAA], // blue
    [0x89, 0x32, 0xB8], // purple
    [0x16, 0x9C, 0x9C], // cyan
    [0x9D, 0x9D, 0x97], // light gray
    [0x47, 0x4F, 0x52], // gray
    [0xF3, 0x8B, 0xAA], // pink
    [0x80, 0xC7, 0x1F], // lime
    [0xFE, 0xD8, 0x3D], // yellow
    [0x3A, 0xB3, 0xDA], // light blue
    [0xC7, 0x4E, 0xBD], // magenta
    [0xF9, 0x80, 0x1D], // orange
    [0xF9, 0xFF, 0xFE], // white
];

/// The image name (after `banner_`) of a pattern code.
pub(super) fn pattern_name(code: &str) -> Option<&'static str> {
    Some(match code {
        "bs" => "stripe_bottom",
        "ts" => "stripe_top",
        "ls" => "stripe_left",
        "rs" => "stripe_right",
        "cs" => "stripe_center",
        "ms" => "stripe_middle",
        "drs" => "stripe_downright",
        "dls" => "stripe_downleft",
        "ss" => "small_stripes",
        "cr" => "cross",
        "sc" => "straight_cross",
        "ld" => "diagonal_left",
        "rd" => "diagonal_right",
        "lud" => "diagonal_up_left",
        "rud" => "diagonal_up_right",
        "vh" => "half_vertical",
        "vhr" => "half_vertical_right",
        "hh" => "half_horizontal",
        "hhb" => "half_horizontal_bottom",
        "bl" => "square_bottom_left",
        "br" => "square_bottom_right",
        "tl" => "square_top_left",
        "tr" => "square_top_right",
        "bt" => "triangle_bottom",
        "tt" => "triangle_top",
        "bts" => "triangles_bottom",
        "tts" => "triangles_top",
        "mc" => "circle",
        "mr" => "rhombus",
        "bo" => "border",
        "cbo" => "curly_border",
        "bri" => "bricks",
        "gra" => "gradient",
        "gru" => "gradient_up",
        "cre" => "creeper",
        "sku" => "skull",
        "flo" => "flower",
        "moj" => "mojang",
        "glb" => "globe",
        "pig" => "piglin",
        "flw" => "flow",
        "gus" => "guster",
        _ => return None,
    })
}

pub(super) fn dye(number: i32) -> [u8; 3] {
    usize::try_from(number)
        .ok()
        .and_then(|n| DYES.get(n))
        .copied()
        .unwrap_or(DYES[15])
}

fn times(a: u8, b: u8) -> u8 {
    ((u16::from(a) * u16::from(b) + 127) / 255) as u8
}

/// Lays `mask` in `colour` over the region of `image` from its top left, by the mask's alpha.
pub(super) fn lay(image: &mut RgbaImage, mask: &RgbaImage, colour: [u8; 3], region: (u32, u32)) {
    let (w, h) = (image.width, image.height);
    for y in 0..region.1.min(h) {
        for x in 0..region.0.min(w) {
            let at = ((y * w + x) * 4) as usize;
            let from = ((y * mask.height / h * mask.width + x * mask.width / w) * 4) as usize;
            let alpha = u32::from(mask.pixels[from + 3]);
            for (c, tone) in colour.into_iter().enumerate() {
                let over = u32::from(times(mask.pixels[from + c], tone));
                let under = u32::from(image.pixels[at + c]);
                let blended = (over * alpha + under * (255 - alpha) + 127) / 255;
                image.pixels[at + c] = blended as u8;
            }
        }
    }
}

/// The base image with the cloth dyed `base` and the patterns over it, the lowest first.
/// Patterns with an unknown code or no image are left out.
fn cloth(
    mut image: RgbaImage,
    base: i32,
    patterns: &[BannerPattern],
    sources: &Sources<'_>,
) -> RgbaImage {
    // The region in pixels of this image, which may be larger than 64 texels.
    let (w, h) = (image.width, image.height);
    let region = (CLOTH.0 * w / 64, CLOTH.1 * h / 64);
    let ground = dye(base);
    for y in 0..region.1.min(h) {
        for x in 0..region.0.min(w) {
            let at = ((y * w + x) * 4) as usize;
            for (value, tone) in image.pixels[at..at + 3].iter_mut().zip(ground) {
                *value = times(*value, tone);
            }
        }
    }
    for pattern in patterns {
        let Some(mask) = pattern_name(&pattern.code)
            .and_then(|n| (sources.image)(&format!("textures/entity/banner/banner_{n}")))
        else {
            continue;
        };
        lay(&mut image, &mask, dye(pattern.colour), region);
    }
    image
}

/// The banner of `model` whole, in its colours; `None` without the base image.
pub(super) fn banner(
    pos: [i32; 3],
    (base, ominous, patterns): (i32, bool, &[BannerPattern]),
    model: &Model,
    sources: &Sources<'_>,
    details: &mut Details,
) -> Option<Detail> {
    let key = if ominous {
        OMINOUS.to_string()
    } else {
        let image = (sources.image)(PLAIN)?;
        details.image_key(cloth(image, base, patterns, sources))
    };
    let mut parts = model.parts.clone();
    for part in &mut parts {
        let faces: Vec<_> = match &mut part.shape {
            Shape::Box { faces, .. } | Shape::Liquid { faces, .. } => {
                faces.iter_mut().flatten().collect()
            }
            Shape::Quad { face, .. } => vec![face],
        };
        for face in faces {
            if face.image == PLAIN {
                face.image.clone_from(&key);
            }
        }
    }
    Some(Detail {
        cell: pos,
        replace: true,
        parts,
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{no_blocks, sources_with};
    use super::*;
    use crate::font::tests::made_up;
    use blocks::{Face, Material, ModelFace, Opacity};

    fn flat(rgba: [u8; 4]) -> RgbaImage {
        RgbaImage {
            width: 64,
            height: 64,
            pixels: rgba.repeat(64 * 64),
        }
    }

    fn pixel(image: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * image.width + x) * 4) as usize;
        image.pixels[at..at + 4].try_into().unwrap()
    }

    fn pattern(code: &str, colour: i32) -> BannerPattern {
        BannerPattern {
            code: code.to_string(),
            colour,
        }
    }

    #[test]
    fn patterns_lie_over_the_dyed_cloth_in_their_order() {
        // Every image covers everything.
        let images = |_: &str| Some(flat([255; 4]));
        let mut font = made_up();
        let sources = sources_with(&mut font, &images, &no_blocks);
        let plain = cloth(flat([255; 4]), 1, &[], &sources);
        assert_eq!(pixel(&plain, 5, 5), [0xB0, 0x2E, 0x26, 255]);
        // The wood keeps its colour.
        assert_eq!(pixel(&plain, 50, 5), [255; 4]);
        assert_eq!(pixel(&plain, 5, 50), [255; 4]);
        let two = [pattern("bs", 4), pattern("mc", 11)];
        let image = cloth(flat([255; 4]), 1, &two, &sources);
        assert_eq!(pixel(&image, 5, 5), [0xFE, 0xD8, 0x3D, 255]);
        let unknown = cloth(flat([255; 4]), 1, &[pattern("zz", 4)], &sources);
        assert_eq!(unknown, plain);
    }

    #[test]
    fn a_banner_shows_one_generated_image_and_is_whole_in_two_cells() {
        let images = |_: &str| Some(flat([255; 4]));
        let mut font = made_up();
        let sources = sources_with(&mut font, &images, &no_blocks);
        let part = blocks::Part::boxed(
            [6.0, 0.0, 7.0],
            [10.0, 28.0, 9.0],
            Face::ALL.map(|_| Some(ModelFace::new(PLAIN))),
            Material::plain(Opacity::Cutout),
        );
        let model = Model {
            parts: vec![part],
            fallback: false,
        };
        let mut details = Details::default();
        let a = banner([0; 3], (1, false, &[]), &model, &sources, &mut details).unwrap();
        let b = banner([1, 0, 0], (1, false, &[]), &model, &sources, &mut details).unwrap();
        assert!(a.replace);
        assert_eq!(details.images.len(), 1);
        assert_eq!(a.parts, b.parts);
        let spread: Vec<[i32; 3]> = super::super::spread(&a.parts[0])
            .into_iter()
            .map(|(o, _)| o)
            .collect();
        assert_eq!(spread, [[0, 0, 0], [0, 1, 0]]);
        let ominous = banner([0; 3], (0, true, &[]), &model, &sources, &mut details).unwrap();
        assert!(ominous.parts[0].model_faces().all(|f| f.image == OMINOUS));
        assert_eq!(details.images.len(), 1);
    }
}
