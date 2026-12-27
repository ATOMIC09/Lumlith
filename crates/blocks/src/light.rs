//! What a block does to the two light levels of the game: what a cell takes from them and which
//! of its sides stop them. Both editions share it; only the names differ.

use world::BlockState;

use crate::{Face, Medium, Model, Opacity, Shape};

/// The loss of a cell nothing gets into.
pub const SOLID: u8 = 15;

/// How far a side may be from the border of the cell and still lie on it, in 1/16 block.
const NEAR: f32 = 0.05;

/// What a model does to light.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BlockLight {
    /// The level (0 to 15) the cell gives off.
    pub emission: u8,
    /// What light loses going into the cell (0, 1 or [`SOLID`]); a step costs at least 1.
    pub loss: u8,
    /// The sides light does not pass, bit [`Face::index`] each.
    pub covered: u8,
    /// True when the block darkens the corners around it.
    pub darkens: bool,
}

/// The light of a model built from `states` (the block first); no states means air.
pub fn light_of(model: &Model, states: &[BlockState]) -> BlockLight {
    let Some(state) = states.first() else {
        return BlockLight::default();
    };
    // A cell that only shows parts of a block beside it is air.
    if state.is_only_parts() && states.len() == 1 {
        return BlockLight::default();
    }
    let name = state.name.strip_prefix("minecraft:").unwrap_or(&state.name);
    // Truncated, so that the faint glow of a painted text counts as none.
    let emission = model
        .parts
        .iter()
        .map(|p| p.material.emission as u8)
        .fold(light_block(name, state), u8::max);
    let wet = model
        .parts
        .iter()
        .any(|p| p.material.medium != Medium::None);
    let opaque = sides(model, true) == 0x3f;
    let leaves = name.ends_with("leaves") || name.starts_with("leaves") || name.contains("leaves_");
    let loss = if opaque || name == "tinted_glass" {
        SOLID
    } else if wet || leaves || name.ends_with("shulker_box") || (whole_box(model) && !clear(name)) {
        1
    } else {
        0
    };
    let covered = if loss < SOLID && shaped(name) {
        sides(model, false)
    } else {
        0
    };
    BlockLight {
        emission: emission.min(15),
        loss,
        covered,
        darkens: opaque || leaves,
    }
}

/// The level of a light block, which shows nothing and so has no part to carry it.
fn light_block(name: &str, state: &BlockState) -> u8 {
    if let Some(level) = name.strip_prefix("light_block_") {
        return level.parse().unwrap_or(0);
    }
    if name != "light" && name != "light_block" {
        return 0;
    }
    state
        .properties
        .iter()
        .find(|(k, _)| k == "level" || k == "block_light_level")
        .and_then(|(_, v)| match v {
            world::PropValue::Int(n) => u8::try_from(*n).ok(),
            world::PropValue::Str(s) => s.parse().ok(),
            world::PropValue::Bool(_) => None,
        })
        .unwrap_or(0)
}

/// Full cubes light goes through without loss.
fn clear(name: &str) -> bool {
    name.contains("glass") || name.ends_with("copper_grate") || name == "cactus"
}

/// The kinds of blocks whose covered sides stop light; all others let it through.
fn shaped(name: &str) -> bool {
    name.contains("slab")
        || name.ends_with("stairs")
        || name.contains("piston")
        || name.starts_with("daylight_detector")
        || name.ends_with("sculk_sensor")
        || matches!(
            name,
            "snow"
                | "snow_layer"
                | "farmland"
                | "grass_path"
                | "dirt_path"
                | "lectern"
                | "enchanting_table"
                | "end_portal_frame"
                | "stonecutter"
                | "stonecutter_block"
        )
}

/// True when one box of the model is the whole cell.
fn whole_box(model: &Model) -> bool {
    model.parts.iter().any(|p| {
        matches!(&p.shape, Shape::Box { min, max, .. }
            if min.iter().all(|&v| v <= NEAR) && max.iter().all(|&v| v >= 16.0 - NEAR))
    })
}

/// The sides of the cell the model covers wholly, a bit each; with `opaque`, only faces that
/// hide what is behind them count.
fn sides(model: &Model, opaque: bool) -> u8 {
    // One bit per sixteenth of each side.
    let mut seen = [[0u16; 16]; 6];
    for part in &model.parts {
        // The water or lava a cell holds covers nothing.
        if part.material.medium != Medium::None
            || (opaque && part.material.opacity != Opacity::Opaque)
        {
            continue;
        }
        match &part.shape {
            Shape::Box { min, max, faces } => {
                for face in Face::ALL {
                    if !opaque || faces[face.index()].is_some() {
                        cover(&mut seen, face, *min, *max);
                    }
                }
            }
            Shape::Quad { corners, .. } => {
                let fold = |f: fn(f32, f32) -> f32| {
                    std::array::from_fn(|a| corners.iter().map(|c| c[a]).reduce(f).unwrap_or(0.0))
                };
                let (min, max): ([f32; 3], [f32; 3]) = (fold(f32::min), fold(f32::max));
                // Only a flat quad along the cell's axes can lie on a side.
                for face in Face::ALL {
                    let axis = crate::surface::plane(face).0;
                    if max[axis] - min[axis] <= NEAR {
                        cover(&mut seen, face, min, max);
                    }
                }
            }
            // Only a liquid has this shape.
            Shape::Liquid { .. } => {}
        }
    }
    (0..6)
        .filter(|&side| seen[side].iter().all(|&row| row == u16::MAX))
        .fold(0, |mask, side| mask | 1 << side)
}

/// Marks what the box from `min` to `max` covers of the side `face`.
fn cover(seen: &mut [[u16; 16]; 6], face: Face, min: [f32; 3], max: [f32; 3]) {
    let (axis, high) = crate::surface::plane(face);
    let on = if high {
        max[axis] >= 16.0 - NEAR
    } else {
        min[axis] <= NEAR
    };
    if !on {
        return;
    }
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let within = |a: usize, i: usize| min[a] <= i as f32 + NEAR && max[a] >= (i + 1) as f32 - NEAR;
    let row = (0..16).fold(0u16, |row, i| row | (u16::from(within(u, i)) << i));
    for (j, bits) in seen[face.index()].iter_mut().enumerate() {
        if within(v, j) {
            *bits |= row;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Material, ModelFace, Part};

    fn boxes(opacity: Opacity, parts: &[([f32; 3], [f32; 3])]) -> Model {
        let faces = || std::array::from_fn(|_| Some(ModelFace::new("t")));
        Model {
            parts: parts
                .iter()
                .map(|&(min, max)| Part::boxed(min, max, faces(), Material::plain(opacity)))
                .collect(),
            fallback: false,
        }
    }

    fn of(name: &str, model: &Model) -> BlockLight {
        light_of(model, &[BlockState::new(name, vec![])])
    }

    const CUBE: ([f32; 3], [f32; 3]) = ([0.0; 3], [16.0; 3]);
    const LOW: ([f32; 3], [f32; 3]) = ([0.0; 3], [16.0, 8.0, 16.0]);
    const BACK: ([f32; 3], [f32; 3]) = ([0.0, 8.0, 0.0], [16.0, 16.0, 8.0]);

    #[test]
    fn cubes() {
        let solid = of("minecraft:stone", &boxes(Opacity::Opaque, &[CUBE]));
        assert_eq!((solid.loss, solid.darkens, solid.covered), (SOLID, true, 0));
        let cut = boxes(Opacity::Cutout, &[CUBE]);
        assert_eq!(of("minecraft:glass", &cut).loss, 0);
        assert_eq!(of("minecraft:tinted_glass", &cut).loss, SOLID);
        let leaves = of("minecraft:oak_leaves", &cut);
        assert_eq!((leaves.loss, leaves.darkens), (1, true));
        let ice = of("minecraft:ice", &boxes(Opacity::Blend, &[CUBE]));
        assert_eq!((ice.loss, ice.darkens), (1, false));
    }

    #[test]
    fn covered_sides() {
        let bit = |f: Face| 1u8 << f.index();
        let slab = of("minecraft:oak_slab", &boxes(Opacity::Opaque, &[LOW]));
        assert_eq!((slab.loss, slab.covered), (0, bit(Face::Down)));
        let stair = of(
            "minecraft:oak_stairs",
            &boxes(Opacity::Opaque, &[LOW, BACK]),
        );
        assert_eq!(stair.covered, bit(Face::Down) | bit(Face::North));
        // Both halves make a full cube.
        let top = ([0.0, 8.0, 0.0], [16.0; 3]);
        let double = of("minecraft:oak_slab", &boxes(Opacity::Opaque, &[LOW, top]));
        assert_eq!(double.loss, SOLID);
        let trapdoor = of("minecraft:oak_trapdoor", &boxes(Opacity::Opaque, &[LOW]));
        assert_eq!((trapdoor.loss, trapdoor.covered), (0, 0));
    }

    #[test]
    fn the_water_in_a_slab_covers_nothing() {
        let mut model = boxes(Opacity::Opaque, &[LOW]);
        let mut water = boxes(Opacity::Blend, &[CUBE]).parts.remove(0);
        water.material.medium = Medium::Water;
        model.parts.push(water);
        let slab = of("minecraft:oak_slab", &model);
        assert_eq!((slab.loss, slab.covered), (1, 1 << Face::Down.index()));
    }

    #[test]
    fn a_light_block_gives_its_level() {
        let state = |name: &str, key: &str, value: i32| {
            BlockState::new(name, vec![(key.into(), world::PropValue::Int(value))])
        };
        let level = |s: BlockState| light_of(&Model::air(), &[s]).emission;
        assert_eq!(level(state("minecraft:light", "level", 15)), 15);
        assert_eq!(level(BlockState::new("minecraft:light_block_7", vec![])), 7);
    }
}
