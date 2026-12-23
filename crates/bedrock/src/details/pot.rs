//! What the block entities of the two pots add: the plant of a flower pot, and the pictures and
//! the neck of a decorated pot.

use blocks::{Face, Family, Material, Model, ModelFace, Opacity, Part, Shape, cross};
use world::{BlockState, PropValue};

use super::{Detail, Sources, short_name};

/// The height of the earth in a pot.
const EARTH: f32 = 4.0;

/// The size of a cross plant in a pot.
const SCALE: f32 = 0.75;

/// The plant of the pot in `cell`, or `None` when there is no rule to draw it.
pub(super) fn plant(cell: [i32; 3], plant: &BlockState, sources: &Sources<'_>) -> Option<Detail> {
    let parts = match short_name(plant) {
        "cactus" => cactus(),
        "azalea" => azalea("azalea", sources)?,
        "flowering_azalea" => azalea("flowering_azalea", sources)?,
        _ => shrunk(plant, sources)?,
    };
    Some(Detail {
        cell,
        replace: false,
        parts,
    })
}

const PLAIN_SIDE: &str = "textures/blocks/decorated_pot_side";
const BASE: &str = "textures/blocks/decorated_pot_base";

/// The sides of the cell from the south, clockwise seen from above.
const AROUND: [Face; 4] = [Face::South, Face::West, Face::North, Face::East];

/// The decorated pot in `cell`: the body of `model` with the pictures of its sherds, and the neck.
///
/// `sherds` are item names: entry 0 is the back (away from the state's `direction`), 1 the left,
/// 2 the right and 3 the front, left and right as seen by someone who looks at the front. Back
/// and front are certain; left and right are assumed. A name without a picture (a brick) leaves
/// its side plain.
pub(super) fn decorated(
    cell: [i32; 3],
    sherds: &[String],
    state: &BlockState,
    model: &Model,
    sources: &Sources<'_>,
) -> Detail {
    let front = state
        .properties
        .iter()
        .find_map(|(n, v)| match v {
            PropValue::Int(v) if n == "direction" => Some(v.rem_euclid(4) as usize),
            _ => None,
        })
        .unwrap_or(0);
    // Who looks at the front has the next side clockwise on the left.
    let sides = [2, 1, 3, 0].map(|turn| AROUND[(front + turn) % 4]);
    let pictures: Vec<(Face, String)> = sides
        .into_iter()
        .zip(sherds)
        .filter_map(|(side, item)| {
            let name = item.strip_prefix("minecraft:").unwrap_or(item);
            let name = name.strip_suffix("_sherd")?;
            let image = format!("textures/blocks/{name}_pattern");
            (sources.has_image)(&image).then_some((side, image))
        })
        .collect();
    // Without pictures the cell's own body stays and only the neck is added.
    let replace = !pictures.is_empty();
    let mut parts = Vec::new();
    if replace {
        parts.clone_from(&model.parts);
        for part in &mut parts {
            let Shape::Box { faces, .. } = &mut part.shape else {
                continue;
            };
            for (side, image) in &pictures {
                if let Some(face) = faces[side.index()].as_mut()
                    && face.image == PLAIN_SIDE
                {
                    face.image.clone_from(image);
                }
            }
        }
    }
    parts.extend(neck());
    Detail {
        cell,
        replace,
        parts,
    }
}

/// The neck (6 wide, 1 high) and the rim on it (8 wide, 3 high) above the body. The top of the
/// rim has the dark opening painted on it.
fn neck() -> [Part; 2] {
    // The base image is 32 texels wide: a `uv` unit is two of them.
    let face = |uv| {
        let mut face = ModelFace::new(BASE);
        face.uv = uv;
        Some(face)
    };
    let boxed = |half: f32, y: [f32; 2], v: [f32; 2], lids: bool| {
        let faces = Face::ALL.map(|side| match side {
            Face::Up => lids.then(|| face([4.0, 0.0, 8.0, 4.0])).flatten(),
            Face::Down => lids.then(|| face([8.0, 0.0, 12.0, 4.0])).flatten(),
            _ => {
                let at = AROUND.iter().position(|&a| a == side).unwrap_or(0) as f32;
                face([at * half, v[0], (at + 1.0) * half, v[1]])
            }
        });
        let (min, max) = (8.0 - half, 8.0 + half);
        Part::boxed(
            [min, y[0], min],
            [max, y[1], max],
            faces,
            Material::plain(Opacity::Opaque),
        )
    };
    [
        boxed(3.0, [16.0, 17.0], [5.5, 6.0], false),
        boxed(4.0, [17.0, 20.0], [4.0, 5.5], true),
    ]
}

/// A plant of two crossed planes, smaller and standing on the earth.
fn shrunk(plant: &BlockState, sources: &Sources<'_>) -> Option<Vec<Part>> {
    let (family, model) = (sources.block_model)(plant);
    if family != Family::CrossPlant || model.fallback {
        return None;
    }
    let mut parts = model.parts;
    for part in &mut parts {
        let Shape::Quad { corners, .. } = &mut part.shape else {
            return None;
        };
        *corners = corners.map(|[x, y, z]| {
            let inward = |v: f32| 8.0 + (v - 8.0) * SCALE;
            [inward(x), EARTH + y * SCALE, inward(z)]
        });
    }
    Some(parts)
}

/// A column 4 thick.
fn cactus() -> Vec<Part> {
    let mut part = Part::boxed_placed(
        [6.0, EARTH, 6.0],
        [10.0, 16.0, 10.0],
        Face::ALL.map(|face| {
            let slot = match face {
                Face::Down => return None,
                Face::Up => "top",
                _ => "side",
            };
            Some(ModelFace::new(format!("textures/blocks/cactus_{slot}")))
        }),
        Material::plain(Opacity::Opaque),
    );
    if let Shape::Box { faces, .. } = &mut part.shape
        && let Some(top) = faces[Face::Up.index()].as_mut()
    {
        top.cull = Some(Face::Up);
    }
    vec![part]
}

/// The bush of a potted azalea, from its own images: a lid, four sides and the crossed stem.
fn azalea(name: &str, sources: &Sources<'_>) -> Option<Vec<Part>> {
    let [top, side, stem] =
        ["top", "side", "plant"].map(|p| format!("textures/blocks/potted_{name}_bush_{p}"));
    if ![&top, &side, &stem]
        .into_iter()
        .all(|k| (sources.has_image)(k))
    {
        return None;
    }
    let cutout = Material {
        shade_up: true,
        ..Material::plain(Opacity::Cutout)
    };
    let quad = |image: &str, uv: [f32; 4], corners| {
        let mut face = ModelFace::new(image);
        face.uv = uv;
        Part::quad(corners, face, cutout)
    };
    let part = [4.0, 4.0, 12.0, 12.0];
    let (lo, hi) = (4.0, 12.0);
    let mut parts = vec![quad(
        &top,
        part,
        [
            [lo, 16.0, lo],
            [hi, 16.0, lo],
            [hi, 16.0, hi],
            [lo, 16.0, hi],
        ],
    )];
    for [a, b] in [
        [[lo, hi], [hi, hi]],
        [[hi, lo], [lo, lo]],
        [[hi, hi], [hi, lo]],
        [[lo, lo], [lo, hi]],
    ] {
        parts.push(quad(
            &side,
            part,
            [
                [a[0], 16.0, a[1]],
                [b[0], 16.0, b[1]],
                [b[0], 8.0, b[1]],
                [a[0], 8.0, a[1]],
            ],
        ));
    }
    let mut face = ModelFace::new(stem);
    face.uv = [0.0, 4.0, 16.0, 16.0];
    for mut shape in cross(16.0, &face) {
        if let Shape::Quad { corners, .. } = &mut shape {
            *corners = corners.map(|[x, y, z]| [x, EARTH + y * 0.75, z]);
        }
        parts.push(Part {
            shape,
            material: cutout,
        });
    }
    Some(parts)
}

#[cfg(test)]
mod tests {
    use blocks::Model;

    use super::super::tests::{no_blocks, sources_with};
    use super::*;
    use crate::font::tests::made_up;

    fn crossed(_: &BlockState) -> (Family, Model) {
        let face = ModelFace::new("flower");
        let shapes = cross(16.0, &face);
        let material = Material::plain(Opacity::Cutout);
        (Family::CrossPlant, blocks::model_of(shapes, material))
    }

    fn potted(name: &str, models: &dyn Fn(&BlockState) -> (Family, Model)) -> Option<Detail> {
        let state = BlockState::new(format!("minecraft:{name}"), vec![]);
        let mut font = made_up();
        plant([0; 3], &state, &sources_with(&mut font, &|_| None, models))
    }

    #[test]
    fn sherds_go_to_their_sides_and_every_pot_gets_its_neck() {
        let mut font = made_up();
        let sources = sources_with(&mut font, &|_| None, &no_blocks);
        let body = Model::cube(
            Face::ALL.map(|_| ModelFace::new(PLAIN_SIDE)),
            Material::plain(Opacity::Opaque),
        );
        let sherds = ["back", "left", "right", "front"].map(|n| format!("minecraft:{n}_sherd"));
        // Facing north, who looks at the front looks south and has the east on the left.
        let state = BlockState::new(
            "minecraft:decorated_pot",
            vec![("direction".to_string(), PropValue::Int(2))],
        );
        let detail = decorated([0; 3], &sherds, &state, &body, &sources);
        assert!(detail.replace);
        assert_eq!(detail.parts.len(), 3);
        let Shape::Box { faces, .. } = &detail.parts[0].shape else {
            panic!("a box");
        };
        for (side, name) in [
            (Face::South, "back"),
            (Face::East, "left"),
            (Face::West, "right"),
            (Face::North, "front"),
        ] {
            let image = &faces[side.index()].as_ref().unwrap().image;
            assert_eq!(*image, format!("textures/blocks/{name}_pattern"));
        }
        let bricks = vec!["minecraft:brick".to_string(); 4];
        let plain = decorated([0; 3], &bricks, &state, &body, &sources);
        assert!(!plain.replace);
        assert_eq!(plain.parts, neck());
    }

    #[test]
    fn a_plant_stands_on_the_earth_of_its_pot() {
        for (name, count) in [("poppy", 2), ("cactus", 1), ("azalea", 7)] {
            let detail = potted(name, &crossed).unwrap();
            assert!(!detail.replace);
            assert_eq!(detail.parts.len(), count, "{name}");
            let points = detail.parts.iter().flat_map(|p| match &p.shape {
                Shape::Quad { corners, .. } => corners.to_vec(),
                Shape::Box { min, max, .. } => vec![*min, *max],
                Shape::Liquid { .. } => vec![],
            });
            for [x, y, z] in points {
                assert!((0.0..=16.0).contains(&x) && (0.0..=16.0).contains(&z));
                assert!((EARTH..=16.0).contains(&y), "{name} {y}");
            }
        }
        assert_eq!(potted("bamboo", &no_blocks), None);
    }
}
