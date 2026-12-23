//! Campfires and soul campfires: two logs on the ground, two across on top of them, an ash bed
//! between the lower ones and, while lit, two crossed flames.
//!
//! The model is built facing north (the upper logs run along x, the lower ones along z) and
//! turned to the state's `minecraft:cardinal_direction`.
//!
//! The log image holds, in texels: the bark in rows 0 to 4, the cut end at columns 0 to 4 of rows
//! 4 to 8, the ash bed in rows 8 to 14 and the end of the bed in row 15. The lit image holds bark
//! with a few embers in rows 0 to 4, more embers in rows 4 to 8 and a glowing bed in rows 8 to 14.

use blocks::{Face, Material, Model, ModelFace, Opacity, Part, cross};
use world::BlockState;

use super::{face_named, frame_turn, parts_model, slot_image, str_property, turn_model};
use crate::blockdata::{ResolvedBlock, TextureError};
use crate::light::light_level;

/// A face showing the region `uv` of `image`, turned by `rotation` degrees.
fn face(image: &str, uv: [f32; 4], rotation: u16) -> ModelFace {
    let mut f = ModelFace::new(image);
    f.uv = uv;
    f.rotation = rotation;
    f
}

/// A box whose faces are given by `faces`; those on the edge of the cell are culled by the
/// neighbour there.
fn part(
    min: [f32; 3],
    max: [f32; 3],
    faces: impl Fn(Face) -> Option<ModelFace>,
    material: Material,
) -> Part {
    let faces = Face::ALL.map(|side| {
        let mut f = faces(side)?;
        let on_edge = match side {
            Face::Up => max[1] == 16.0,
            Face::Down => min[1] == 0.0,
            Face::North => min[2] == 0.0,
            Face::South => max[2] == 16.0,
            Face::East => max[0] == 16.0,
            Face::West => min[0] == 0.0,
        };
        f.cull = on_edge.then_some(side);
        Some(f)
    });
    Part::boxed(min, max, faces, material)
}

/// The images of a campfire: the flames, the bark and ash, and the same with embers.
struct Images {
    flame: String,
    log: String,
    lit_log: String,
}

/// The parts of a campfire facing north; `level` is the light it gives, 0 for one that is out.
fn parts(images: &Images, level: u8) -> Vec<Part> {
    let lit = level > 0;
    let Images { log, lit_log, .. } = images;
    let wood = Material::plain(Opacity::Opaque);
    // Only the bed and the flames give off light.
    let glow = Material {
        emission: f32::from(level),
        ..wood
    };
    let bark = |rotation| face(log, [0.0, 0.0, 16.0, 4.0], rotation);
    let cut_end = || face(log, [0.0, 4.0, 4.0, 8.0], 0);
    // The long sides of the upper logs: a few embers show low down in the middle. The image is
    // mirrored on the South side, so that both sides show the same texel at the same x.
    let upper_side = |side| {
        let image = if lit { lit_log } else { log };
        let uv = if side == Face::South {
            [16.0, 0.0, 0.0, 4.0]
        } else {
            [0.0, 0.0, 16.0, 4.0]
        };
        face(image, uv, 0)
    };
    // The sides of the lower logs and the undersides of the upper ones that look at the fire.
    let towards_fire = |rotation| {
        if lit {
            face(lit_log, [0.0, 4.0, 16.0, 8.0], rotation)
        } else {
            bark(rotation)
        }
    };

    let mut parts = Vec::new();
    for (x0, inner) in [(1.0, Face::East), (11.0, Face::West)] {
        parts.push(part(
            [x0, 0.0, 0.0],
            [x0 + 4.0, 4.0, 16.0],
            |side| {
                Some(match side {
                    Face::North | Face::South => cut_end(),
                    Face::Up | Face::Down => bark(90),
                    s if s == inner => towards_fire(0),
                    _ => bark(0),
                })
            },
            wood,
        ));
    }
    for z0 in [1.0, 11.0] {
        parts.push(part(
            [0.0, 3.0, z0],
            [16.0, 7.0, z0 + 4.0],
            |side| {
                Some(match side {
                    Face::East | Face::West => cut_end(),
                    Face::Up => bark(0),
                    Face::Down => towards_fire(0),
                    Face::North | Face::South => upper_side(side),
                })
            },
            wood,
        ));
    }
    // The sides of the bed lie against the lower logs, so it has none there.
    let bed = if lit { lit_log } else { log };
    parts.push(part(
        [5.0, 0.0, 0.0],
        [11.0, 1.0, 16.0],
        |side| match side {
            Face::Up | Face::Down => Some(face(bed, [0.0, 8.0, 16.0, 14.0], 90)),
            Face::North | Face::South => Some(face(log, [0.0, 15.0, 6.0, 16.0], 0)),
            Face::East | Face::West => None,
        },
        if lit { glow } else { wood },
    ));
    if lit {
        let material = Material {
            opacity: Opacity::Cutout,
            ..glow
        };
        for shape in cross(16.0, &ModelFace::new(&images.flame)) {
            parts.push(Part { shape, material });
        }
    }
    parts
}

/// The model of a campfire state.
pub(super) fn model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
    state: &BlockState,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    // In the game's block table the flame is the Up texture, the lit log the side one and the
    // unlit log the Down one.
    let images = Images {
        flame: slot_image(&entry, Face::Up, 0)?,
        log: slot_image(&entry, Face::Down, 0)?,
        lit_log: slot_image(&entry, Face::North, 0)?,
    };
    let front = str_property(state, "minecraft:cardinal_direction")
        .and_then(face_named)
        .unwrap_or(Face::North);
    let turn = frame_turn((Face::North, Face::Up), (front, Face::Up))?;
    let model = parts_model(parts(&images, light_level(state)));
    Some(turn_model(model, &turn))
}

#[cfg(test)]
mod tests {
    use blocks::Shape;
    use world::PropValue;

    use super::super::test_support::{bounds, resolve, state};
    use super::*;

    fn built(name: &str, out: bool, direction: &str) -> Model {
        let state = state(
            name,
            &[
                ("extinguished", PropValue::Bool(out)),
                (
                    "minecraft:cardinal_direction",
                    PropValue::Str(direction.to_string()),
                ),
            ],
        );
        model(&resolve, name, &state).unwrap()
    }

    #[test]
    fn flames_and_light_only_when_lit() {
        let out = built("campfire", true, "north");
        assert_eq!(out.parts.len(), 5);
        assert!(out.parts.iter().all(|p| p.material.emission == 0.0));
        for (name, level) in [("campfire", 15.0), ("soul_campfire", 10.0)] {
            let lit = built(name, false, "north");
            assert_eq!(lit.parts.len(), 7);
            // The four logs give no light; the bed and the two flames do.
            let emission: Vec<f32> = lit.parts.iter().map(|p| p.material.emission).collect();
            assert_eq!(emission, [0.0, 0.0, 0.0, 0.0, level, level, level]);
        }
    }

    #[test]
    fn the_parts_stay_inside_the_block() {
        for direction in ["north", "east", "south", "west"] {
            for part in &built("campfire", false, direction).parts {
                let (min, max) = bounds(part);
                assert!(min.iter().all(|v| *v >= 0.0), "{min:?}");
                assert!(max.iter().all(|v| *v <= 16.0), "{max:?}");
            }
        }
    }

    #[test]
    fn the_direction_turns_the_logs() {
        // The first part is a lower log: it runs along z for north and south, along x else.
        let log = |direction| bounds(&built("campfire", true, direction).parts[0]);
        assert_eq!(log("north"), ([1.0, 0.0, 0.0], [5.0, 4.0, 16.0]));
        assert_eq!(log("east"), ([0.0, 0.0, 1.0], [16.0, 4.0, 5.0]));
        assert_eq!(log("south"), ([11.0, 0.0, 0.0], [15.0, 4.0, 16.0]));
        assert_eq!(log("west"), ([0.0, 0.0, 11.0], [16.0, 4.0, 15.0]));
        // Embers follow the turn: the inner side of that log faces the middle.
        for (direction, inner) in [
            ("north", Face::East),
            ("east", Face::South),
            ("south", Face::West),
            ("west", Face::North),
        ] {
            let Shape::Box { faces, .. } = &built("campfire", false, direction).parts[0].shape
            else {
                panic!("a box");
            };
            assert_eq!(faces[inner.index()].as_ref().unwrap().uv[1], 4.0);
        }
    }
}
