//! Heads and skulls. The block state gives the place; the kind of the old name `skull` and the
//! turn of a head on the ground are in the block entity.

use blocks::{Face, Material, Model, ModelFace, Opacity, Part};
use world::BlockState;

use super::{DROPPER_FACES, box_unwrap, entity_box, facing_in, spin};
use crate::details::geometry::{Geometry, Library, cube_faces};
use crate::packs::parse_game_json;

/// Whose head it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Skeleton,
    Wither,
    Zombie,
    Player,
    Creeper,
    Dragon,
    Piglin,
}

/// The kind a head block's name gives; `None` for the old name `skull`, which tells nothing.
pub(crate) fn named(name: &str) -> Option<Kind> {
    Some(match name {
        "skeleton_skull" => Kind::Skeleton,
        "wither_skeleton_skull" => Kind::Wither,
        "zombie_head" => Kind::Zombie,
        "player_head" => Kind::Player,
        "creeper_head" => Kind::Creeper,
        "dragon_head" => Kind::Dragon,
        "piglin_head" => Kind::Piglin,
        _ => return None,
    })
}

/// True for the names of head blocks, old and new.
pub(crate) fn handles(name: &str) -> bool {
    name == "skull" || named(name).is_some()
}

/// The kind of the block entity's stored type number; the skeleton for any other.
pub(crate) fn stored(skull_type: i8) -> Kind {
    match skull_type {
        1 => Kind::Wither,
        2 => Kind::Zombie,
        3 => Kind::Player,
        4 => Kind::Creeper,
        5 => Kind::Dragon,
        6 => Kind::Piglin,
        _ => Kind::Skeleton,
    }
}

/// The turn (in sixteenths, clockwise from south) of a head on the ground whose block entity
/// holds this rotation in degrees: the head looks back at who placed it.
pub(crate) fn ground_turn(rotation: f32) -> i32 {
    ((rotation + 180.0) / 22.5).round() as i32
}

/// The turn of a head on the ground without a block entity.
pub(crate) const UNSTORED_TURN: i32 = 8;

/// The wall face a head hangs from; `None` for one on the ground.
fn wall_face(state: &BlockState) -> Option<Face> {
    facing_in(state, &DROPPER_FACES).filter(|face| !matches!(face, Face::Up | Face::Down))
}

/// The turn of a head state: its wall's, else `ground`.
fn turn_of(wall: Option<Face>, ground: i32) -> i32 {
    match wall {
        Some(Face::West) => 4,
        Some(Face::North) => 8,
        Some(Face::East) => 12,
        Some(_) => 0,
        None => ground,
    }
}

/// The model of a head state; `ground` is the turn of one that stands on the ground. The
/// dragon's is a plain box here: its shape is in the game's files, see [`dragon`].
pub(crate) fn model(kind: Kind, state: &BlockState, ground: i32) -> Model {
    let wall = wall_face(state);
    // Built looking south; one on a wall hangs 4 up against the north side.
    spin(vec![head(kind, wall.is_some())], turn_of(wall, ground))
}

/// A head model built with [`UNSTORED_TURN`], turned to `ground` if it stands on the ground.
pub(crate) fn turned_to(model: Model, state: &BlockState, ground: i32) -> Model {
    match wall_face(state) {
        Some(_) => model,
        None => spin(model.parts, ground - UNSTORED_TURN),
    }
}

/// A head that is one box.
fn head(kind: Kind, wall: bool) -> Part {
    let (image, height, width) = match kind {
        Kind::Wither => ("skulls/wither_skeleton", 32.0, 8.0),
        Kind::Zombie => ("skulls/zombie", 32.0, 8.0),
        Kind::Creeper => ("skulls/creeper", 32.0, 8.0),
        Kind::Player => ("steve", 64.0, 8.0),
        Kind::Piglin => ("piglin/piglin", 64.0, 10.0),
        _ => ("skulls/skeleton", 32.0, 8.0),
    };
    let (y, z) = if wall { (4.0, 0.0) } else { (0.0, 4.0) };
    let image = format!("textures/entity/{image}");
    entity_box(
        (
            [8.0 - width / 2.0, y, z],
            [8.0 + width / 2.0, y + 8.0, z + 8.0],
        ),
        &box_unwrap(0.0, 0.0, width, 8.0, 8.0),
        (&image, (64.0, height)),
        (Face::South, Face::Up),
        &|_| true,
    )
}

/// The game's file with the dragon's head, and its name there.
const DRAGON_FILE: &str = "models/mobs.json";
const DRAGON_GEOMETRY: &str = "geometry.dragon_head";

/// The dragon head's geometry; `read` gives the bytes of a game file by its path in a pack.
pub(crate) fn dragon_shape(read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Geometry> {
    let bytes = read(DRAGON_FILE)?;
    let mut library = Library::default();
    library.add(&parse_game_json(&String::from_utf8_lossy(&bytes)).ok()?);
    library.resolve(DRAGON_GEOMETRY)
}

/// The model of a dragon head state from the game's geometry, at half size, which makes its
/// skull as large as the other heads and keeps the snout inside the cell.
pub(crate) fn dragon(shape: &Geometry, state: &BlockState) -> Model {
    let wall = wall_face(state);
    let cubes = || shape.bones.iter().flat_map(|b| b.cubes.iter().flatten());
    // The lowest point of the geometry rests on the ground.
    let bottom = cubes().fold(f32::MAX, |low, c| low.min(c.origin[1]));
    // Model coordinates have the front towards -z and are mirrored in x against the world, so a
    // head looking south only needs z turned over.
    let (y, z) = if wall.is_some() {
        (4.0, 3.0)
    } else {
        (0.0, 3.5)
    };
    let place = |p: [f32; 3]| [8.0 + p[0] / 2.0, y + (p[1] - bottom) / 2.0, z - p[2] / 2.0];
    let mut parts = Vec::new();
    for bone in &shape.bones {
        let inflate = bone.inflate.unwrap_or(0.0);
        let mirror = bone.mirror.unwrap_or(false);
        for cube in bone.cubes.iter().flatten() {
            for face in cube_faces(cube, inflate, mirror) {
                let mut shown = ModelFace::new("textures/entity/dragon/dragon");
                let [w, h] = shape.texture;
                let [u0, v0, u1, v1] = face.pixels;
                shown.uv = [u0 / w, v0 / h, u1 / w, v1 / h].map(|v| v * 16.0);
                parts.push(Part::quad(
                    face.corners.map(place),
                    shown,
                    Material::plain(Opacity::Cutout),
                ));
            }
        }
    }
    spin(parts, turn_of(wall, UNSTORED_TURN))
}

#[cfg(test)]
mod tests {
    use blocks::Shape;
    use world::PropValue;

    use super::*;

    /// A made-up head with a snout towards the front.
    const FILE: &str = r#"{"geometry.dragon_head": {"texturewidth": 64, "textureheight": 32,
        "bones": [
            {"name": "head", "cubes": [{"origin": [-4, 2, -4], "size": [8, 8, 8], "uv": [0, 0]}]},
            {"name": "snout", "cubes": [{"origin": [-2, 2, -12], "size": [4, 2, 8], "uv": [0, 0]}]}
        ]}}"#;

    fn span(model: &Model) -> ([f32; 3], [f32; 3]) {
        let points: Vec<[f32; 3]> = model
            .parts
            .iter()
            .flat_map(|p| match &p.shape {
                Shape::Quad { corners, .. } => corners.to_vec(),
                _ => Vec::new(),
            })
            .collect();
        (
            std::array::from_fn(|a| points.iter().fold(f32::MAX, |m, p| m.min(p[a]))),
            std::array::from_fn(|a| points.iter().fold(f32::MIN, |m, p| m.max(p[a]))),
        )
    }

    #[test]
    fn the_dragon_head_comes_from_the_file() {
        let shape = dragon_shape(&|path| (path == DRAGON_FILE).then(|| FILE.into())).unwrap();
        assert!(dragon_shape(&|_| None).is_none());
        let state = |facing| {
            let facing = ("facing_direction".to_string(), PropValue::Int(facing));
            BlockState::new("minecraft:dragon_head", vec![facing])
        };
        // Half size, on the ground, looking north without a block entity.
        let ground = dragon(&shape, &state(1));
        assert_eq!(ground.parts.len(), 12);
        let (min, max) = span(&ground);
        assert_eq!((min[1], max[1]), (0.0, 4.0));
        assert_eq!((min[2], max[2]), (6.5, 14.5));
        let south = turned_to(ground, &state(1), 0);
        let (min, max) = span(&south);
        assert_eq!((min[2], max[2]), (1.5, 9.5));
        // On a wall it hangs 4 up.
        assert_eq!(span(&dragon(&shape, &state(2))).0[1], 4.0);
    }
}
