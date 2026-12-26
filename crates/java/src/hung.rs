//! Item frames, paintings and the items on shelves, each in its own cell (0 to 16).

use blocks::Face;
use blocks::image::RgbaImage;
use world::{BlockState, PropValue};

use crate::GameFiles;
use crate::build::own_model;
use crate::faces::box_corners;
use crate::items::{At, look};
use crate::maps;
use crate::quad::{Affine, Quad, of_part, quad, rect};
use crate::state::property;
use crate::things::Item;

/// The start of the keys of pictures made square: renderers take only the top square of a
/// picture that is taller than wide, as of an animation.
pub(crate) const SQUARE: &str = "lumlith:square/";

/// The picture of the key after [`SQUARE`], widened with clear pixels.
pub(crate) fn squared(files: &GameFiles, path: &str) -> Result<RgbaImage, String> {
    let image = files.texture(path)?;
    let side = image.width.max(image.height);
    let row = image.width as usize * 4;
    let pixels = (0..image.height as usize)
        .flat_map(|y| {
            let mut wide = image.pixels[y * row..(y + 1) * row].to_vec();
            wide.resize(side as usize * 4, 0);
            wide
        })
        .collect();
    Ok(RgbaImage {
        width: side,
        height: image.height,
        pixels,
    })
}

/// The value of a property of a shown thing.
pub(crate) fn value<'a>(properties: &'a [(String, String)], key: &str) -> Option<&'a str> {
    let found = properties.iter().find(|(k, _)| k == key)?;
    Some(&found.1)
}

/// The number a property holds, 0 without one.
pub(crate) fn number(properties: &[(String, String)], key: &str) -> i32 {
    value(properties, key)
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// What has its wall towards +z and looks north, about the middle of the cell, turned to face
/// `facing`; `up` lies on the floor and `down` hangs at the ceiling.
fn towards(facing: &str) -> Affine {
    let (tilt, yaw) = match facing {
        "up" => (-90.0, 0.0),
        "down" => (90.0, 0.0),
        "west" => (0.0, 90.0),
        "north" => (0.0, 180.0),
        "east" => (0.0, 270.0),
        _ => (0.0, 0.0),
    };
    Affine::turn(1, 180.0 - yaw).then(Affine::turn(0, tilt))
}

/// The faces of the block model of the frame itself.
fn frame_model(files: &GameFiles, glow: bool, map: bool) -> Vec<Quad> {
    let name = if glow {
        "glow_item_frame"
    } else {
        "item_frame"
    };
    let state = BlockState::new(
        format!("minecraft:{name}"),
        vec![("map".to_owned(), PropValue::Str(map.to_string()))],
    );
    let (_, model) = own_model(files, &state, 0);
    if model.fallback {
        return Vec::new();
    }
    model.parts.iter().flat_map(of_part).collect()
}

/// An item frame with its item.
pub(crate) fn frame(files: &GameFiles, properties: &[(String, String)]) -> Vec<Quad> {
    let is = |key| value(properties, key) == Some("true");
    let item = value(properties, "item").and_then(Item::from_text);
    let map = item
        .as_ref()
        .filter(|i| i.id == "filled_map")
        .and_then(|i| i.map);
    let invisible = is("invisible");
    let mut quads = Vec::new();
    if !invisible {
        quads = frame_model(files, is("glow"), map.is_some());
    }
    let turn = towards(value(properties, "facing").unwrap_or("north"));
    let about = Affine::shift([-8.0; 3]);
    quads = about.all(quads);
    let rotation = number(properties, "rotation");
    // One sixteenth before the wall, or at it.
    let depth = if invisible { 8.0 } else { 7.0 };
    if let Some(map) = map {
        let key = format!("{}{map}", maps::PREFIX);
        if files.has_texture(&key) {
            // A hair before the wall, which would hide it.
            let z = if invisible { 7.99 } else { depth };
            let corners = box_corners(Face::North, [-8.0, -8.0, z], [8.0, 8.0, z]);
            let face = quad(files, &key, corners, rect([0.0, 0.0, 16.0, 16.0]));
            // Clockwise as seen from the front, which looks along +z.
            let spin = Affine::turn(2, 90.0 * rotation.rem_euclid(4) as f32);
            quads.push(spin.quad(face));
        }
    } else if let Some(item) = item
        && let Some(look) = look(files, &item, At::Frame)
    {
        let place = Affine::scale(0.5)
            .then(Affine::turn(2, 45.0 * rotation as f32))
            .then(Affine::shift([0.0, 0.0, depth]));
        quads.extend(place.all(look.fixed.place(&look.quads)));
    }
    turn.then(Affine::shift([8.0; 3])).all(quads)
}

/// A painting: a box one unit thick at the wall behind it.
pub(crate) fn painting(files: &GameFiles, properties: &[(String, String)]) -> Vec<Quad> {
    let Some(variant) = value(properties, "variant") else {
        return Vec::new();
    };
    let picture = format!("painting/{variant}");
    let back = "painting/back";
    let Ok(image) = files.texture(&picture) else {
        return Vec::new();
    };
    if !files.has_texture(back) {
        return Vec::new();
    }
    // Sixteen pixels are a block, so a pixel is a unit.
    let (width, height) = (image.width as f32, image.height as f32);
    let middle = ["x", "y", "z"].map(|k| number(properties, k) as f32);
    let (front, axis, depth) = match value(properties, "facing") {
        Some("north") => (Face::North, 0, [15.0, 16.0]),
        Some("east") => (Face::East, 2, [0.0, 1.0]),
        Some("west") => (Face::West, 2, [15.0, 16.0]),
        _ => (Face::South, 0, [0.0, 1.0]),
    };
    let (mut min, mut max) = ([0.0; 3], [0.0; 3]);
    let thick = 2 - axis;
    (min[axis], max[axis]) = (middle[axis] - width / 2.0, middle[axis] + width / 2.0);
    (min[1], max[1]) = (middle[1] - height / 2.0, middle[1] + height / 2.0);
    (min[thick], max[thick]) = (depth[0], depth[1]);
    // A tall picture is shown from a square one.
    let (picture, used) = if image.height > image.width {
        let used = 16.0 * width / height;
        (format!("{SQUARE}{picture}"), used)
    } else {
        (picture, 16.0)
    };
    Face::ALL
        .into_iter()
        .map(|side| {
            let corners = box_corners(side, min, max);
            if side == front {
                quad(files, &picture, corners, rect([0.0, 0.0, used, 16.0]))
            } else {
                quad(files, back, corners, rect([0.0, 0.0, 16.0, 16.0]))
            }
        })
        .collect()
}

/// The three items of a shelf at a quarter of their size, in the thirds of its front.
pub(crate) fn shelf(
    files: &GameFiles,
    state: &BlockState,
    items: &[Option<Item>; 3],
    bottom: bool,
) -> Vec<Quad> {
    let turn = towards(&property(state, "facing").unwrap_or("north".into()));
    let mut quads = Vec::new();
    for (slot, item) in items.iter().enumerate() {
        let Some(item) = item else {
            continue;
        };
        let Some(look) = look(files, item, At::Shelf) else {
            continue;
        };
        // Only the turn of the fixed place: the size is the shelf's own. A place made for
        // shelves also says a size, and counts from half a turn about.
        let (turn, size) = match look.shelf {
            Some(on) => (on.turn().then(Affine::turn(1, 180.0)), on.scale[0]),
            None => (look.fixed.turn(), 1.0),
        };
        let turned: Vec<Quad> = Affine::shift([-8.0; 3])
            .then(turn)
            .then(Affine::scale(0.25 * size))
            .all(look.quads);
        let ends = |k: usize| {
            let all = turned.iter().flat_map(|q| q.corners.map(|c| c[k]));
            all.fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)))
        };
        let [x, y, z] = [0, 1, 2].map(ends);
        // Seen from the front, which looks north, left is +x; the board behind is at z 13.
        let at = [
            8.0 + (1.0 - slot as f32) * 16.0 / 3.0,
            if bottom {
                4.0 - y.0 + (y.0 + y.1) / 2.0
            } else {
                8.0
            },
            11.0,
        ];
        let middle = [x, y, z].map(|(a, b)| (a + b) / 2.0);
        let shift = std::array::from_fn(|k| at[k] - 8.0 - middle[k]);
        quads.extend(Affine::shift(shift).all(turned));
    }
    turn.then(Affine::shift([8.0; 3])).all(quads)
}

#[cfg(test)]
#[path = "hung_tests.rs"]
mod tests;
