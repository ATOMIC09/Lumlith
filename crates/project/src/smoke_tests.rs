use std::time::Instant;

use blocks::{Family, Shape};
use scene::RenderBox;
use world::Dimension;

use super::*;

fn state(name: &str, properties: &[(&str, &str)]) -> BlockState {
    BlockState {
        name: format!("minecraft:{name}"),
        properties: properties
            .iter()
            .map(|&(k, v)| (k.to_string(), PropValue::Str(v.to_string())))
            .collect(),
    }
}

fn pictures() -> Option<Vec<RgbaImage>> {
    let white = RgbaImage {
        width: 16,
        height: 16,
        pixels: vec![255; 16 * 16 * 4],
    };
    Some(vec![white; FRAMES])
}

/// A scene of `size` with the blocks `at` gives, and the same after the smoke of Java.
fn smoked(size: [i32; 3], at: impl Fn([i32; 3]) -> Option<BlockState>) -> (Scene, Scene, Registry) {
    let bbox = RenderBox::new(Dimension::Overworld, [0; 3], size).unwrap();
    let mut registry = Registry::new();
    let mut names: Vec<BlockState> = Vec::new();
    let mut models = Vec::new();
    let mut cells = BTreeMap::new();
    for y in 0..size[1] {
        for z in 0..size[2] {
            for x in 0..size[0] {
                let Some(block) = at([x, y, z]) else { continue };
                let index = names.iter().position(|n| *n == block).unwrap_or_else(|| {
                    names.push(block.clone());
                    let model = if block.name.ends_with("glass") {
                        let faces = std::array::from_fn(|_| ModelFace::new("glass"));
                        Model::cube(faces, Material::plain(Opacity::Blend))
                    } else {
                        Model::air()
                    };
                    models.push(registry.add(Family::Special, model, vec![block.clone()]));
                    names.len() - 1
                });
                cells.insert([x, y, z], index as u16 + 1);
            }
        }
    }
    let make = || {
        let cell = |x, y, z| cells.get(&[x, y, z]).copied().unwrap_or(0);
        Scene::from_cells(bbox, models.clone(), cell).unwrap()
    };
    let mut images = BTreeMap::new();
    let after = add(make(), &mut registry, true, pictures, &mut images).unwrap();
    (make(), after, registry)
}

fn fire(lit: &str) -> BlockState {
    state("campfire", &[("lit", lit)])
}

/// The height in blocks of the highest point of any smoke, if there is smoke.
fn highest(scene: &Scene, registry: &Registry) -> Option<f32> {
    let size = scene.size().map(|v| v as i32);
    let mut top: Option<f32> = None;
    for y in 0..size[1] {
        for z in 0..size[2] {
            for x in 0..size[0] {
                let Some(id) = scene.model_id(scene.cell(x, y, z)) else {
                    continue;
                };
                for part in &registry.get(id).parts {
                    if let Shape::Quad { corners, .. } = &part.shape {
                        let h = y as f32 + corners[0][1] / 16.0;
                        top = Some(top.map_or(h, |t| t.max(h)));
                    }
                }
            }
        }
    }
    top
}

fn one(extra: impl Fn([i32; 3]) -> Option<BlockState>, height: i32) -> Option<f32> {
    let (_, after, registry) = smoked([5, height, 5], |p| {
        if p == [2, 1, 2] {
            Some(fire("true"))
        } else {
            extra(p)
        }
    });
    highest(&after, &registry)
}

#[test]
fn lit_campfires_smoke_and_others_do_not() {
    let top = one(|_| None, 32).unwrap();
    assert!((9.0..11.5).contains(&top), "{top}");
    let (before, after, _) = smoked([5, 16, 5], |p| (p == [2, 1, 2]).then(|| fire("false")));
    assert_eq!(before.checksum(), after.checksum());
    assert_eq!(before.models(), after.models());
}

#[test]
fn bedrock_campfires_smoke_unless_extinguished() {
    let camp = |out| BlockState {
        name: "minecraft:soul_campfire".to_string(),
        properties: vec![("extinguished".to_string(), PropValue::Bool(out))],
    };
    assert!(lit(&camp(false), false));
    assert!(!lit(&camp(true), false));
}

#[test]
fn a_hay_bale_makes_the_smoke_tall() {
    let top = one(|p| (p == [2, 0, 2]).then(|| state("hay_block", &[])), 32).unwrap();
    assert!((22.0..24.0).contains(&top), "{top}");
}

#[test]
fn a_roof_and_the_top_of_the_box_end_the_smoke() {
    // A roof over the whole box, its foot at height 5.
    let top = one(|p| (p[1] == 5).then(|| state("stone", &[])), 32).unwrap();
    assert!((3.0..=5.0).contains(&top), "{top}");
    let top = one(|p| (p[1] == 2).then(|| state("stone", &[])), 32).unwrap();
    assert!(top <= 2.0, "{top}");
    let (_, after, registry) = smoked([5, 4, 5], |p| (p == [2, 1, 2]).then(|| fire("true")));
    assert_eq!(after.size()[1], 4);
    assert!(highest(&after, &registry).unwrap() < 5.5);
}

#[test]
fn glass_beside_a_campfire_is_left_alone() {
    let (before, after, registry) = smoked([5, 16, 5], |p| match p {
        [2, 1, 2] => Some(fire("true")),
        [3, _, _] => Some(state("glass", &[])),
        _ => None,
    });
    for y in 0..16 {
        for z in 0..5 {
            let id = after.model_id(after.cell(3, y, z)).unwrap();
            assert_eq!(registry.get(id).parts.len(), 1);
            assert_eq!(before.model_id(before.cell(3, y, z)), Some(id));
        }
    }
}

#[test]
fn the_same_scene_gives_the_same_bytes() {
    let build = || {
        smoked([9, 16, 9], |p| {
            (p[1] == 0 && p[0] % 3 == 1).then(|| fire("true"))
        })
    };
    let ((_, a, ra), (_, b, rb)) = (build(), build());
    assert_eq!(a.checksum(), b.checksum());
    assert_eq!(ra.len(), rb.len());
    for (&x, &y) in a.models().iter().zip(b.models()) {
        assert_eq!(ra.get(x), rb.get(y));
    }
}

#[test]
fn many_campfires() {
    let start = Instant::now();
    // 1,000 campfires with a free block between them.
    let (before, after, _) = smoked([80, 32, 50], |[x, y, z]| {
        (y == 0 && x % 2 == 0 && z % 2 == 0).then(|| fire("true"))
    });
    let added = after.models().len() - before.models().len();
    println!("1,000 campfires: {:?}, {added} models", start.elapsed());
    assert!(added > 0 && added < 20_000, "{added}");
}
