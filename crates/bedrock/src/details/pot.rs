//! The plant in a flower pot, which the pot's block entity names.

use blocks::{Face, Family, Material, ModelFace, Opacity, Part, Shape, cross};
use world::BlockState;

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
