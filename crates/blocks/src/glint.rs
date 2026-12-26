//! The shine of an enchanted thing, laid into a made picture of it.

use crate::image::RgbaImage;

/// The turn of the glint picture against the thing's own, in degrees.
const TURN: f32 = 10.0;
/// The widest picture that is made.
const WIDEST: u32 = 512;

/// How the glint lies over a picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shine {
    /// The width of the picture in the game's units, which says how fine it already is.
    pub units: u32,
    /// The part of the glint picture that the picture's width covers.
    pub cover: f32,
    /// Where in the glint picture it is taken from, in parts of its width and height, added
    /// after the turn.
    pub at: [f32; 2],
    /// How much of the squared glint is added.
    pub strength: f32,
    /// The colour that multiplies the glint.
    pub tint: [u8; 3],
}

impl Shine {
    /// The shine of an item whose picture is `units` wide: a quarter of the glint per 16.
    pub fn item(units: u32) -> Shine {
        Shine {
            units,
            cover: units as f32 / 64.0,
            at: [0.0; 2],
            strength: 0.75,
            tint: [255; 3],
        }
    }

    /// The shine of the picture of armor, which is 64 units wide, with a glint picture made for
    /// armor or entities. An armor piece covers little of its picture, so much of the glint is
    /// laid over it, from a place that lights every piece.
    pub fn armor() -> Shine {
        Shine {
            units: 64,
            cover: 2.0,
            at: [0.144, 0.996],
            strength: 3.0,
            tint: [255; 3],
        }
    }

    /// The shine of the picture of armor with the glint picture made for items, which is
    /// brighter and has its light elsewhere.
    pub fn armor_by_item_glint() -> Shine {
        Shine {
            at: [0.882, 0.635],
            strength: 1.2,
            ..Shine::armor()
        }
    }
}

/// The colour of the repeated picture at (`u`, `v`), 0 to 1 across it, read smoothly; each
/// channel 0 to 1 and weighed by the alpha.
fn smooth(image: &RgbaImage, u: f32, v: f32) -> [f32; 3] {
    let (w, h) = (i64::from(image.width), i64::from(image.height));
    let (x, y) = (u * w as f32 - 0.5, v * h as f32 - 0.5);
    let (left, top) = (x.floor(), y.floor());
    let (right_share, low_share) = (x - left, y - top);
    let mut out = [0.0; 3];
    for (dx, share_x) in [(0, 1.0 - right_share), (1, right_share)] {
        for (dy, share_y) in [(0, 1.0 - low_share), (1, low_share)] {
            let column = (left as i64 + dx).rem_euclid(w);
            let row = (top as i64 + dy).rem_euclid(h);
            let at = (row * w + column) as usize * 4;
            let texel = &image.pixels[at..at + 4];
            let weight = share_x * share_y * f32::from(texel[3]) / (255.0 * 255.0);
            for (sum, &c) in out.iter_mut().zip(texel) {
                *sum += f32::from(c) * weight;
            }
        }
    }
    out
}

/// `own`, each pixel enlarged to 4 x 4 (less when it is fine already), with the glint added over
/// the pixels that are not clear; `own` itself without a glint picture.
pub fn enchanted(own: &RgbaImage, glint: Option<&RgbaImage>, shine: Shine) -> RgbaImage {
    let Some(glint) = glint.filter(|g| g.width > 0 && g.height > 0) else {
        return own.clone();
    };
    let fine = own.width * 16 >= 64 * shine.units;
    let times = if fine { 1 } else { 4 };
    let times = times.min(WIDEST / own.width.max(1)).max(1);
    let (width, height) = (own.width * times, own.height * times);
    let (sin, cos) = TURN.to_radians().sin_cos();
    let step = shine.cover / width as f32;
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let at = ((y / times * own.width + x / times) * 4) as usize;
            let mut pixel = [0; 4];
            pixel.copy_from_slice(&own.pixels[at..at + 4]);
            if pixel[3] > 0 {
                let (s, t) = ((x as f32 + 0.5) * step, (y as f32 + 0.5) * step);
                let [u, v] = shine.at;
                let light = smooth(glint, s * cos - t * sin + u, s * sin + t * cos + v);
                for ((channel, light), tint) in pixel.iter_mut().zip(light).zip(shine.tint) {
                    let light = light * f32::from(tint) / 255.0;
                    let added = shine.strength * light * light * 255.0;
                    *channel = (f32::from(*channel) + added).round().min(255.0) as u8;
                }
            }
            pixels.extend(pixel);
        }
    }
    RgbaImage {
        width,
        height,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, pixels: &[[u8; 4]]) -> RgbaImage {
        RgbaImage {
            width,
            height: pixels.len() as u32 / width,
            pixels: pixels.concat(),
        }
    }

    #[test]
    fn clear_pixels_stay_clear_and_the_others_get_lighter() {
        let own = picture(2, &[[10, 20, 30, 0], [10, 20, 250, 128]]);
        let glint = picture(1, &[[255, 0, 255, 255]]);
        let made = enchanted(&own, Some(&glint), Shine::item(16));
        assert_eq!((made.width, made.height), (8, 4));
        assert_eq!(made.pixels[..4], [10, 20, 30, 0]);
        // Three quarters of the glint are added and cut at full.
        assert_eq!(made.pixels[16..20], [201, 20, 255, 128]);
        let dim = Shine {
            tint: [128, 255, 255],
            ..Shine::item(16)
        };
        let made = enchanted(&own, Some(&glint), dim);
        assert_eq!(made.pixels[16], 10 + 48);
    }

    #[test]
    fn a_fine_or_wide_picture_is_enlarged_less() {
        let glint = picture(1, &[[0; 4]]);
        let width = |pixels: u32, shine| {
            let own = picture(pixels, &vec![[1; 4]; pixels as usize]);
            enchanted(&own, Some(&glint), shine).width
        };
        assert_eq!(width(32, Shine::item(16)), 128);
        assert_eq!(width(64, Shine::item(16)), 64);
        assert_eq!(width(64, Shine::armor()), 256);
        assert_eq!(width(256, Shine::item(128)), 512);
        assert_eq!(width(600, Shine::armor()), 600);
    }

    #[test]
    fn the_glint_is_taken_from_the_given_place() {
        let own = picture(1, &[[0, 0, 0, 255]]);
        // Dark on the left half, light on the right one.
        let glint = picture(4, &[[0; 4], [0; 4], [255; 4], [255; 4]]);
        let red = |at| {
            let shine = Shine {
                at,
                cover: 0.01,
                ..Shine::item(16)
            };
            enchanted(&own, Some(&glint), shine).pixels[0]
        };
        assert_eq!(red([0.25, 0.0]), 0);
        assert_eq!(red([0.75, 0.0]), 191);
    }

    #[test]
    fn without_a_glint_picture_the_own_one_stays() {
        let own = picture(1, &[[1, 2, 3, 255]]);
        assert_eq!(enchanted(&own, None, Shine::armor()), own);
    }
}
