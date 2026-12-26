//! Shields and tridents as their shapes, and the sheet of a filled map in a hand or on a shelf.
//! The hand's places are in the frame of the stand's geometry, the arms hanging.

use blocks::{Material, ModelFace, Opacity, Part, Shape};

use super::banner::{dye, lay, pattern_name};
use super::geometry::{Affine, Geometry, Library, cube_faces};
use super::items::{self, Images};
use super::{Details, Sources, shine};
use crate::entities::Item;
use crate::packs::{RgbaImage, parse_game_json};

/// The picture of a map that has no readable record, and the sheet of one in a hand.
pub(super) const PAPER: &str = "textures/map/map_background";

const SHIELD: &str = "textures/entity/shield";
const SHIELD_PATTERNS: &str = "textures/entity/shield_patterns";
const TRIDENT: &str = "textures/entity/trident";

/// A geometry file and the name of the shape in it.
type ShapeFile = (&'static str, &'static str);
const SHIELD_SHAPE: ShapeFile = ("models/entity/shield.geo.json", "geometry.shield");
const TRIDENT_SHAPE: ShapeFile = ("models/entity/trident.geo.json", "geometry.trident");

/// The quads of every cube of `shape` with the picture `key`, each point moved by `to`; faces
/// that show nothing are left out.
fn quads(
    shape: &Geometry,
    (key, image): (&str, &RgbaImage),
    material: Material,
    to: impl Fn([f32; 3]) -> [f32; 3],
) -> Vec<Part> {
    let mut parts = Vec::new();
    for bone in &shape.bones {
        let inflate = bone.inflate.unwrap_or(0.0);
        for cube in bone.cubes.iter().flatten() {
            for face in cube_faces(cube, inflate, bone.mirror == Some(true)) {
                if !super::stand::shows(image, shape.texture, face.pixels) {
                    continue;
                }
                let mut shown = ModelFace::new(key);
                shown.uv = std::array::from_fn(|i| face.pixels[i] * 16.0 / shape.texture[i % 2]);
                let corners = face.corners.map(|c| to(Affine::IDENTITY.point(c)));
                parts.push(Part::quad(corners, shown, material));
            }
        }
    }
    parts
}

fn shape(file: ShapeFile, images: &mut Images, sources: &Sources<'_>) -> Option<Geometry> {
    let read = || {
        let bytes = (sources.read)(file.0)?;
        let mut library = Library::default();
        library.add(&parse_game_json(&String::from_utf8_lossy(&bytes)).ok()?);
        library.resolve(file.1)
    };
    images.shapes.entry(file.1).or_insert_with(read).clone()
}

/// The picture of a shield by its key: the plain one, or with its dye and patterns laid over it.
fn shield_picture(
    item: &Item,
    images: &mut Images,
    sources: &Sources<'_>,
    details: &mut Details,
) -> Option<(String, RgbaImage)> {
    let mut image = images.get(SHIELD, sources)?.clone();
    let Some((base, patterns)) = &item.cloth else {
        let of = shine::Of::Item(64);
        let shining = shine::shone(item, of, &image, images, sources, details);
        return Some(shining.unwrap_or_else(|| (SHIELD.to_string(), image)));
    };
    let region = (image.width, image.height);
    let layers = std::iter::once((Some("base"), *base))
        .chain(patterns.iter().map(|p| (pattern_name(&p.code), p.colour)));
    for (name, colour) in layers {
        let mask = name.and_then(|n| images.get(&format!("{SHIELD_PATTERNS}/{n}"), sources));
        if let Some(mask) = mask {
            lay(&mut image, mask, dye(colour), region);
        }
    }
    let shining = shine::shone(item, shine::Of::Item(64), &image, images, sources, details);
    Some(shining.unwrap_or_else(|| (details.image_key(image.clone()), image)))
}

/// The shield's shape with its points moved by `to`; `None` without its shape or picture.
fn shield(
    item: &Item,
    material: Material,
    images: &mut Images,
    sources: &Sources<'_>,
    details: &mut Details,
    to: impl Fn([f32; 3]) -> [f32; 3],
) -> Option<Vec<Part>> {
    let shape = shape(SHIELD_SHAPE, images, sources)?;
    let (key, image) = shield_picture(item, images, sources, details)?;
    Some(quads(&shape, (&key, &image), material, to))
}

/// The shield on the outer side of the right or left hand, its front away from the stand.
pub(super) fn shield_in_hand(
    item: &Item,
    right: bool,
    images: &mut Images,
    sources: &Sources<'_>,
    details: &mut Details,
) -> Option<Vec<Part>> {
    let material = Material::plain(Opacity::Cutout);
    shield(item, material, images, sources, details, |[x, y, z]| {
        if right {
            [z - 9.0, 17.0 - x, 28.0 - y]
        } else {
            [9.0 - z, x + 15.0, 28.0 - y]
        }
    })
}

/// The shield upright about the origin with its front towards +z, its plate `height` tall, and
/// half the plate's depth.
pub(super) fn shield_upright(
    item: &Item,
    height: f32,
    material: Material,
    images: &mut Images,
    sources: &Sources<'_>,
    details: &mut Details,
) -> Option<(Vec<Part>, f32)> {
    // The plate is 22 tall with its middle at x 1, y 28, z -0.5.
    let scale = height / 22.0;
    let parts = shield(item, material, images, sources, details, |[x, y, z]| {
        [(x - 1.0) * scale, (y - 28.0) * scale, -(z + 0.5) * scale]
    })?;
    Some((parts, scale / 2.0))
}

/// The trident held in the right or left hand, pointing forward.
pub(super) fn trident_in_hand(
    item: &Item,
    right: bool,
    images: &mut Images,
    sources: &Sources<'_>,
    details: &mut Details,
) -> Option<Vec<Part>> {
    let shape = shape(TRIDENT_SHAPE, images, sources)?;
    let image = images.get(TRIDENT, sources)?.clone();
    let of = shine::Of::Item(32);
    let (key, image) = shine::shone(item, of, &image, images, sources, details)
        .unwrap_or_else(|| (TRIDENT.to_string(), image));
    // The pole's line, and the turn that sets the spikes' plane: 120 degrees to either side.
    let ([cx, cy], side) = if right {
        ([-6.07, 12.93], 1.0)
    } else {
        ([6.07, 13.07], -1.0)
    };
    let h = side * 0.866_025_4;
    let material = Material::plain(Opacity::Cutout);
    Some(quads(&shape, (&key, &image), material, |[x, y, z]| {
        [cx - 0.5 * x + h * z, cy - h * x - 0.5 * z, 13.0 - y]
    }))
}

/// The paper `size` wide about the origin with the map's own picture on its front (towards +z)
/// or, for `back`, on the other side; `None` without the paper.
pub(super) fn map_sheet(
    id: Option<i64>,
    size: f32,
    back: bool,
    images: &mut Images,
    sources: &Sources<'_>,
) -> Option<Vec<Part>> {
    let picture = id.and_then(|id| images.map(id, sources));
    let paper = images.get(PAPER, sources)?;
    let face = ModelFace::new(PAPER);
    let mut parts = items::slab(&face, paper, size, Material::plain(Opacity::Cutout));
    // The front and the back are the first two quads of a slab.
    let side = &mut parts[usize::from(back)].shape;
    if let (Some(picture), Shape::Quad { corners, face }) = (picture, side) {
        face.image = picture;
        if back {
            // Not mirrored when seen from behind.
            let [a, b, c, d] = *corners;
            *corners = [b, a, d, c];
        }
    }
    Some(parts)
}

#[cfg(test)]
#[path = "held_tests.rs"]
mod tests;
