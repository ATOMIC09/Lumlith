//! Entity pictures as games before 1.15 have them: chests are unwrapped the other way up, the
//! two halves of a large one share a picture, and the masks of banners say by their brightness
//! where they show.

use blocks::image::RgbaImage;

use crate::GameFiles;

/// The data version below which the pictures are of this kind; 1.14.4 has 1976, 1.15 has 2225.
const CHANGED: u32 = 2200;

/// The start of the keys of chest pictures made from the older ones.
pub(crate) const CHEST: &str = "lumlith:chest/";

/// The side of the picture of a chest, or of one half.
const SIDE: u32 = 64;

/// True for a game whose entity pictures are of the older kind.
pub(crate) fn before_1_15(files: &GameFiles) -> bool {
    files.version().data_version < CHANGED
}

/// The key of the picture of a chest named `name`, such as `normal_left`.
pub(super) fn chest_key(name: &str, has: &dyn Fn(&str) -> bool) -> String {
    let old = has("entity/chest/normal_double") && !has("entity/chest/normal_left");
    let start = if old { CHEST } else { "entity/chest/" };
    format!("{start}{name}")
}

/// Which half of a large chest a picture is of.
#[derive(Clone, Copy, PartialEq)]
enum Half {
    Neither,
    Left,
    Right,
}

/// The older picture a chest's is made from, and which half of it.
fn source(name: &str) -> (String, Half) {
    let (kind, half) = match name.rsplit_once('_') {
        Some((kind, "left")) => (kind, Half::Left),
        Some((kind, "right")) => (kind, Half::Right),
        _ => return (format!("entity/chest/{name}"), Half::Neither),
    };
    (format!("entity/chest/{kind}_double"), half)
}

/// True when the older picture the chest's is made from is there.
pub(crate) fn has_chest(files: &GameFiles, name: &str) -> bool {
    files.has_texture(&source(name).0)
}

/// One box of a chest: where its unwrapped sides start, its width in the new picture and in
/// the old, its height and its depth.
struct Unwrapped {
    at: [u32; 2],
    width: [u32; 2],
    height: u32,
    depth: u32,
}

/// The lid, the body and the lock of a single chest, and of the half of a large one.
const SINGLE: [Unwrapped; 3] = [
    unwrapped([0, 0], [14, 14], 5, 14),
    unwrapped([0, 19], [14, 14], 10, 14),
    unwrapped([0, 0], [2, 2], 4, 1),
];
const HALVES: [Unwrapped; 3] = [
    unwrapped([0, 0], [15, 30], 5, 14),
    unwrapped([0, 19], [15, 30], 10, 14),
    unwrapped([0, 0], [1, 2], 4, 1),
];

const fn unwrapped(at: [u32; 2], width: [u32; 2], height: u32, depth: u32) -> Unwrapped {
    Unwrapped {
        at,
        width,
        height,
        depth,
    }
}

/// The picture of the chest named after [`CHEST`], in today's form.
pub(crate) fn chest(files: &GameFiles, name: &str) -> Result<RgbaImage, String> {
    let (path, half) = source(name);
    let old = files.texture(&path)?;
    let across = if half == Half::Neither { 1 } else { 2 };
    if (old.width, old.height) != (SIDE * across, SIDE) {
        return Err(format!("{path}: not of the size of a chest"));
    }
    let mut new = RgbaImage {
        width: SIDE,
        height: SIDE,
        pixels: vec![0; (SIDE * SIDE * 4) as usize],
    };
    let boxes = if half == Half::Neither {
        &SINGLE
    } else {
        &HALVES
    };
    for b in boxes {
        turn_over(&old, &mut new, b, half);
    }
    Ok(new)
}

/// Copies one box: it lies turned half around its axis from left to right, so top and bottom
/// change places, mirrored, and every side is upside down, front and back changing places.
fn turn_over(old: &RgbaImage, new: &mut RgbaImage, b: &Unwrapped, half: Half) {
    let ([u, v], [width, was], height, depth) = (b.at, b.width, b.height, b.depth);
    // The left half has the right part of the top and of what was at the back.
    let shift = was - width;
    let left = if half == Half::Left { shift } else { 0 };
    let right = if half == Half::Right { shift } else { 0 };
    // Where a side starts in each picture, its size, and whether it is turned half around.
    let sides = [
        (
            [u + depth, v],
            [u + depth + was + left, v],
            [width, depth],
            false,
        ),
        (
            [u + depth + width, v],
            [u + depth + left, v],
            [width, depth],
            false,
        ),
        ([u, v + depth], [u, v + depth], [depth, height], true),
        (
            [u + depth, v + depth],
            [u + 2 * depth + was + right, v + depth],
            [width, height],
            true,
        ),
        (
            [u + depth + width, v + depth],
            [u + depth + was, v + depth],
            [depth, height],
            true,
        ),
        (
            [u + 2 * depth + width, v + depth],
            [u + depth + left, v + depth],
            [width, height],
            true,
        ),
    ];
    for (to, from, [w, h], around) in sides {
        for y in 0..h {
            for x in 0..w {
                let across = if around { w - 1 - x } else { x };
                let source = ((from[1] + h - 1 - y) * old.width + from[0] + across) * 4;
                let target = ((to[1] + y) * new.width + to[0] + x) * 4;
                let (source, target) = (source as usize, target as usize);
                new.pixels[target..target + 4].copy_from_slice(&old.pixels[source..source + 4]);
            }
        }
    }
}

/// Lays a mask of the older kind in a colour over the picture: the mask's brightness says how
/// much of the colour shows, and the `cloth` itself shades it.
pub(super) fn lay(picture: &mut RgbaImage, cloth: &RgbaImage, mask: &RgbaImage, colour: [u8; 3]) {
    let pixels = picture.pixels.as_chunks_mut::<4>().0;
    let shades = cloth.pixels.as_chunks::<4>().0;
    let masks = mask.pixels.as_chunks::<4>().0;
    for ((p, s), m) in pixels.iter_mut().zip(shades).zip(masks) {
        let a = u32::from(m[0]) * u32::from(m[3]) / 255;
        for k in 0..3 {
            let new = u32::from(s[k]) * u32::from(colour[k]) / 255;
            p[k] = ((new * a + u32::from(p[k]) * (255 - a)) / 255) as u8;
        }
    }
}
