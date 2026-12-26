//! Armor stands with what they wear and hold.
//!
//! The shapes are built in their own frame (1/16 block, y down, the ground at 24, the front
//! towards -z), where a part turns about its pivot, and then stood into the cell.

mod tables;
#[cfg(test)]
mod tests;

use crate::GameFiles;
use crate::build::own_model;
use crate::hung::{number, value};
use crate::items::{self, At, LEATHER, block_of, look};
use crate::quad::{Affine, Quad, of_part, quad};
use crate::shine;
use crate::special;
use crate::things::Item;

/// The size of a block, and of a mob's head, that sits on the head.
const BLOCK_ON_HEAD: f32 = 10.0 / 16.0;
const HEAD_ON_HEAD: f32 = 19.0 / 16.0;

/// Four corners and the picture point of each.
type Side = ([[f32; 3]; 4], [[f32; 2]; 4]);

/// One box of a layer.
struct Cube {
    part: &'static str,
    /// The box in its own frame, whose size the picture follows.
    at: [f32; 3],
    size: [f32; 3],
    tex: [f32; 2],
    /// Where it lies at rest, lowest and highest corner, on a stand and on a small one.
    big: [[f32; 3]; 2],
    small: [[f32; 3]; 2],
}

impl Cube {
    fn ends(&self, small: bool) -> [[f32; 3]; 2] {
        if small { self.small } else { self.big }
    }

    /// The point the part turns about: where the origin of its own frame lies.
    fn pivot(&self, small: bool) -> [f32; 3] {
        let scale = if !small {
            1.0
        } else if self.part.starts_with("head") {
            0.75
        } else {
            0.5
        };
        let [low, high] = self.ends(small);
        std::array::from_fn(|k| {
            (low[k] + high[k]) / 2.0 - (self.at[k] + self.size[k] / 2.0) * scale
        })
    }

    /// The six sides at rest: corners going round with the front outside, and the picture
    /// point of each in texels of the picture.
    fn sides(&self, small: bool) -> [Side; 6] {
        let [[mut a, b, c], [mut x, y, z]] = self.ends(small);
        // The left limbs show the picture of the right ones flipped along x.
        let mirror = self.part.starts_with("left_arm") || self.part.starts_with("left_leg");
        if mirror {
            std::mem::swap(&mut a, &mut x);
        }
        let [w, h, d] = self.size;
        let [u, v] = self.tex;
        // The caps at the low and high y, then low x, low z, high x and high z.
        let corners = [
            [[x, b, z], [a, b, z], [a, b, c], [x, b, c]],
            [[x, y, c], [a, y, c], [a, y, z], [x, y, z]],
            [[a, b, c], [a, b, z], [a, y, z], [a, y, c]],
            [[x, b, c], [a, b, c], [a, y, c], [x, y, c]],
            [[x, b, z], [x, b, c], [x, y, c], [x, y, z]],
            [[a, b, z], [x, b, z], [x, y, z], [a, y, z]],
        ];
        // Left, top, width and height of each side's part of the picture.
        let rects = [
            [u + d, v, w, d],
            // The high cap is laid the other way up.
            [u + d + w, v + d, w, -d],
            [u, v + d, d, h],
            [u + d, v + d, w, h],
            [u + d + w, v + d, d, h],
            [u + 2.0 * d + w, v + d, w, h],
        ];
        std::array::from_fn(|i| {
            let [left, top, width, height] = rects[i];
            let (right, bottom) = (left + width, top + height);
            let mut corners = corners[i];
            let mut uvs = [[right, top], [left, top], [left, bottom], [right, bottom]];
            // As listed the front is inside; mirroring has turned it out already.
            if !mirror {
                corners.reverse();
                uvs.reverse();
            }
            (corners, uvs)
        })
    }

    /// The faces of the box in the frame of the shape, posed.
    fn quads(&self, files: &GameFiles, image: &str, small: bool, pose: &Pose) -> Vec<Quad> {
        // The stand's picture is square, those of armor half as high as wide.
        let height = if image.starts_with("entity/armorstand/") {
            64.0
        } else {
            32.0
        };
        let turn = pose.about(self.part, self.pivot(small));
        self.sides(small)
            .into_iter()
            .map(|(corners, uvs)| {
                let uvs = uvs.map(|[u, v]| [u / 64.0 * 16.0, v / height * 16.0]);
                turn.quad(quad(files, image, corners, uvs))
            })
            .collect()
    }
}

/// The angles of head, body, left arm, right arm, left leg and right leg, in degrees.
struct Pose([f32; 18]);

impl Pose {
    fn of(text: &str) -> Pose {
        let mut angles = [0.0; 18];
        let numbers = text.trim_matches(['[', ']']).split(',');
        for (angle, number) in angles.iter_mut().zip(numbers) {
            *angle = number.parse().unwrap_or(0.0);
        }
        Pose(angles)
    }

    /// The turn of a part about its pivot: the turns are stacked z, y, x, so a point is turned
    /// about x first.
    fn about(&self, part: &str, pivot: [f32; 3]) -> Affine {
        let at = if part.starts_with("head") {
            0
        } else if part.ends_with("body") || part.ends_with("stick") {
            1
        } else if part == "left_arm" {
            2
        } else if part == "right_arm" {
            3
        } else if part == "left_leg" {
            4
        } else if part == "right_leg" {
            5
        } else {
            return Affine::shift([0.0; 3]);
        };
        let [x, y, z] = [0, 1, 2].map(|k| self.0[at * 3 + k]);
        Affine::shift(pivot.map(|v| -v))
            .then(Affine::turn(0, x))
            .then(Affine::turn(1, y))
            .then(Affine::turn(2, z))
            .then(Affine::shift(pivot))
    }
}

/// The box of the stand itself of this name.
fn main_part(name: &str) -> Option<&'static Cube> {
    tables::MAIN.iter().find(|c| c.part == name)
}

/// The picture of armor of this material: `legs` for leggings.
fn armor_picture(files: &GameFiles, material: &str, legs: bool, dye: u32) -> Option<String> {
    let names: &[&str] = match material {
        "leather" => &["leather"],
        "golden" => &["gold"],
        "turtle" => &["turtle_scute", "turtle"],
        other => &[other],
    };
    let folder = if legs {
        "humanoid_leggings"
    } else {
        "humanoid"
    };
    let number = if legs { 2 } else { 1 };
    let (picture, overlay) = names.iter().find_map(|name| {
        let new = format!("entity/equipment/{folder}/{name}");
        let old = format!("models/armor/{name}_layer_{number}");
        [new, old]
            .into_iter()
            .find(|p| files.has_texture(p))
            .map(|p| {
                let overlay = format!("{p}_overlay");
                (p, overlay)
            })
    })?;
    if material != "leather" {
        return Some(picture);
    }
    let mut key = format!("{}{picture}:{dye:06x}", items::PREFIX);
    if files.has_texture(&overlay) {
        key.push_str(&format!(";{overlay}"));
    }
    Some(key)
}

/// The boxes of a piece of armor, posed; `None` when the item is none of this kind.
fn armor(files: &GameFiles, item: &Item, end: &str, small: bool, pose: &Pose) -> Option<Vec<Quad>> {
    let (cubes, legs) = match end {
        "_helmet" => (tables::HELMET, false),
        "_chestplate" => (tables::CHESTPLATE, false),
        "_leggings" => (tables::LEGGINGS, true),
        _ => (tables::BOOTS, false),
    };
    let dye = item.colour.unwrap_or(LEATHER);
    let mut picture = armor_picture(files, item.id.strip_suffix(end)?, legs, dye)?;
    if item.enchanted {
        picture = shine::key(files, shine::Of::Armor, &picture);
    }
    Some(
        cubes
            .iter()
            .flat_map(|c| c.quads(files, &picture, small, pose))
            .collect(),
    )
}

/// A block or a mob's head on the head, in the frame of the shape.
fn on_head(files: &GameFiles, id: &str, small: bool, pose: &Pose) -> Vec<Quad> {
    let Some(head) = main_part("head") else {
        return Vec::new();
    };
    let state = block_of(id);
    let mob = id.ends_with("_head") || id.ends_with("_skull");
    let model = if mob {
        special::model(files, &state).map(|(_, m)| m)
    } else {
        Some(own_model(files, &state, 0).1).filter(|m| !m.fallback)
    };
    let Some(model) = model else {
        return Vec::new();
    };
    let scale = if small { 0.75 } else { 1.0 };
    // A head stands on the neck; a block is round the middle of the head.
    let (from, size, lift) = if mob {
        (0.0, HEAD_ON_HEAD, 0.0)
    } else {
        (8.0, BLOCK_ON_HEAD, -4.0)
    };
    let pivot = head.pivot(small);
    // Half a turn about x brings the block's front south to the front of the shape.
    let map = Affine::shift([-8.0, -from, -8.0])
        .then(Affine::scale(size * scale))
        .then(Affine::turn(0, 180.0))
        .then(Affine::shift([pivot[0], pivot[1] + lift * scale, pivot[2]]))
        .then(pose.about("head", pivot));
    map.all(model.parts.iter().flat_map(of_part).collect())
}

/// An item in a hand, hanging from the arm as posed.
fn held(files: &GameFiles, item: &Item, left: bool, small: bool, pose: &Pose) -> Vec<Quad> {
    let part = if left { "left_arm" } else { "right_arm" };
    let (Some(arm), Some(look)) = (main_part(part), look(files, item, At::Hand)) else {
        return Vec::new();
    };
    let mut place = look.hand;
    let side = if left {
        // A left place of its own is mirrored as the right one is.
        place = look.left.unwrap_or(place);
        place.translation[0] = -place.translation[0];
        place.rotation[1] = -place.rotation[1];
        place.rotation[2] = -place.rotation[2];
        -1.0
    } else {
        1.0
    };
    let pivot = arm.pivot(small);
    // The hand is 10 down the arm and 2 before it; x counts the other way after the turns.
    let map = Affine::shift([side, 2.0, -10.0])
        .then(Affine::turn(1, 180.0))
        .then(Affine::turn(0, -90.0))
        .then(Affine::scale(if small { 0.5 } else { 1.0 }))
        .then(Affine::shift(pivot))
        .then(pose.about(part, pivot));
    map.all(place.place(&look.quads))
}

/// The picture of the stand's wood.
fn wood(files: &GameFiles) -> Option<&'static str> {
    ["entity/armorstand/armorstand", "entity/armorstand/wood"]
        .into_iter()
        .find(|p| files.has_texture(p))
}

/// An armor stand in its own cell (0 to 16).
pub(crate) fn stand(files: &GameFiles, properties: &[(String, String)]) -> Vec<Quad> {
    let is = |key| value(properties, key) == Some("true");
    let item = |key| value(properties, key).and_then(Item::from_text);
    let small = is("small");
    let pose = Pose::of(value(properties, "pose").unwrap_or_default());
    let mut body = Vec::new();
    let mut plate = Vec::new();
    if !is("invisible")
        && let Some(picture) = wood(files)
    {
        for cube in tables::MAIN {
            let shown = match cube.part {
                "base_plate" => is("base"),
                "left_arm" | "right_arm" => is("arms"),
                _ => true,
            };
            if !shown {
                continue;
            }
            let quads = cube.quads(files, picture, small, &pose);
            if cube.part == "base_plate" {
                plate.extend(quads);
            } else {
                body.extend(quads);
            }
        }
    }
    for (key, end) in [
        ("head", "_helmet"),
        ("chest", "_chestplate"),
        ("legs", "_leggings"),
        ("feet", "_boots"),
    ] {
        let Some(item) = item(key) else {
            continue;
        };
        if let Some(quads) = armor(files, &item, end, small, &pose) {
            body.extend(quads);
        } else if key == "head" {
            body.extend(on_head(files, &item.id, small, &pose));
        }
    }
    for (key, left) in [("main", false), ("off", true)] {
        if let Some(item) = item(key) {
            body.extend(held(files, &item, left, small, &pose));
        }
    }

    let foot = ["x", "y", "z"].map(|k| number(properties, k) as f32);
    // Upright with the front south, the ground at 0; then into the cell.
    let upright = Affine::turn(0, 180.0).then(Affine::shift([0.0, 24.0, 0.0]));
    // Clockwise seen from above; the plate stays square to the blocks.
    let turned = upright.then(Affine::turn(1, -number(properties, "yaw") as f32));
    let into = Affine::shift(foot);
    let mut out = turned.then(into).all(body);
    out.extend(upright.then(into).all(plate));
    out
}
