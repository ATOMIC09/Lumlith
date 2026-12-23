//! Heads turned and named by their block entity, and shulker boxes turned by theirs.

use blocks::{Face, Medium, Model, Part};
use world::BlockState;

use super::{Detail, Sources, short_name};
use crate::models::{heads, shulker};

/// The head of a `Skull` block entity (stored type and rotation) in place of the cell's own; the
/// water of the cell stays.
pub(super) fn head(
    cell: [i32; 3],
    (skull_type, rotation): (i8, f32),
    states: &[BlockState],
    model: &Model,
    sources: &Sources<'_>,
) -> Option<Detail> {
    let state = states.iter().find(|s| heads::handles(short_name(s)))?;
    let kind = heads::named(short_name(state)).unwrap_or_else(|| heads::stored(skull_type));
    let ground = heads::ground_turn(rotation);
    // The dragon's shape comes with the block model, which the old name `skull` does not have.
    let dragon = (kind == heads::Kind::Dragon)
        .then(|| {
            let named = BlockState::new("minecraft:dragon_head", state.properties.clone());
            (sources.block_model)(&named).1
        })
        .filter(|built| !built.fallback);
    let head = match dragon {
        Some(built) => heads::turned_to(built, state, ground),
        None => heads::model(kind, state, ground),
    };
    let water = model.parts.iter().filter(|p| is_liquid(p)).cloned();
    Some(Detail {
        cell,
        replace: true,
        parts: water.chain(head.parts).collect(),
    })
}

fn is_liquid(part: &Part) -> bool {
    part.material.medium != Medium::None
}

/// A shulker box whose lid points another way than up.
pub(super) fn shulker(
    cell: [i32; 3],
    facing: u8,
    states: &[BlockState],
    model: &Model,
) -> Option<Detail> {
    states
        .iter()
        .find(|s| short_name(s).ends_with("shulker_box"))?;
    // Numbered like `facing_direction`: down, up, north, south, west, east.
    let up = match facing {
        0 => Face::Down,
        2 => Face::North,
        3 => Face::South,
        4 => Face::West,
        5 => Face::East,
        _ => return None,
    };
    Some(Detail {
        cell,
        replace: true,
        parts: shulker::turned(model.clone(), up).parts,
    })
}

#[cfg(test)]
mod tests {
    use blocks::{Material, ModelFace, Opacity, Shape};
    use world::PropValue;

    use super::super::tests::{no_blocks, sources_with};
    use super::*;
    use crate::font::tests::made_up;

    fn state(name: &str, facing: i32) -> BlockState {
        BlockState::new(
            format!("minecraft:{name}"),
            vec![("facing_direction".to_string(), PropValue::Int(facing))],
        )
    }

    fn image(part: &Part) -> String {
        part.model_faces().next().unwrap().image.clone()
    }

    /// The lowest and highest corner of the quads and boxes of parts.
    fn span(parts: &[Part]) -> ([f32; 3], [f32; 3]) {
        let points: Vec<[f32; 3]> = parts
            .iter()
            .flat_map(|p| match &p.shape {
                Shape::Box { min, max, .. } => vec![*min, *max],
                Shape::Quad { corners, .. } => corners.to_vec(),
                Shape::Liquid { .. } => Vec::new(),
            })
            .collect();
        (
            std::array::from_fn(|a| points.iter().fold(f32::MAX, |m, p| m.min(p[a]))),
            std::array::from_fn(|a| points.iter().fold(f32::MIN, |m, p| m.max(p[a]))),
        )
    }

    #[test]
    fn the_entity_names_the_old_skull_and_turns_it() {
        let model = Model::air();
        let mut font = made_up();
        let sources = sources_with(&mut font, &|_| None, &no_blocks);
        let at = |name, skull_type, rotation| {
            let states = [state(name, 1)];
            head([0; 3], (skull_type, rotation), &states, &model, &sources)
                .unwrap()
                .parts
        };
        assert!(image(&at("skull", 2, 0.0)[0]).ends_with("skulls/zombie"));
        assert!(image(&at("skull", -1, 0.0)[0]).ends_with("skulls/skeleton"));
        // The block's own name wins over the stored number.
        assert!(image(&at("creeper_head", 0, 0.0)[0]).ends_with("skulls/creeper"));
        // A turn between the sides makes quads that stay inside the cell.
        let turned = at("skeleton_skull", 0, 45.0);
        assert_eq!(turned.len(), 6);
        let (min, max) = span(&turned);
        assert!(
            min[0] > 2.0 && max[0] < 14.0 && min[1] == 0.0,
            "{min:?} {max:?}"
        );
        let stone = [state("stone", 1)];
        assert!(head([0; 3], (0, 0.0), &stone, &model, &sources).is_none());
    }

    #[test]
    fn a_shulker_box_turns_its_lid() {
        let lid = Part::boxed(
            [0.0, 4.0, 0.0],
            [16.0; 3],
            Face::ALL.map(|_| Some(ModelFace::new("s"))),
            Material::plain(Opacity::Cutout),
        );
        let model = Model {
            parts: vec![lid],
            fallback: false,
        };
        let states = [state("red_shulker_box", 0)];
        let east = shulker([0; 3], 5, &states, &model).unwrap();
        assert!(east.replace);
        assert_eq!(span(&east.parts), ([4.0, 0.0, 0.0], [16.0; 3]));
        assert!(shulker([0; 3], 1, &states, &model).is_none());
    }
}
