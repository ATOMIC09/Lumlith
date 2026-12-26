//! The model of a block state, made from the game's files.

use blocks::surface::TintColours;
use blocks::{Face, Family, Material, Medium, Model, ModelFace, Opacity, Part, Rgb, Shape, Tint};
use world::BlockState;

use crate::GameFiles;
use crate::blockstates::definition;
use crate::clear::{Holes, holes};
use crate::faces::{Placed, normal_of, place, region, turned};
use crate::models::model as block_model;
use crate::nudge;
use crate::state::short_name;
use crate::{light, shown, special, tint_kinds};

/// Blocks that show nothing although the files give them no boxes.
const UNSEEN: [&str; 7] = [
    "air",
    "cave_air",
    "void_air",
    "barrier",
    "light",
    "structure_void",
    "moving_piston",
];

/// How far a face goes behind another that lies in the same place, in 1/16 block.
const BEHIND: f32 = 0.01;

/// One face of the model while its parts are being put together.
#[derive(Debug, Clone)]
struct Drawn {
    placed: Placed,
    image: String,
    tint: Tint,
    overlay: bool,
    cull: Option<Face>,
    opacity: Opacity,
    emission: u8,
    shade_up: bool,
    /// How many faces in the same place lie over this one.
    depth: u32,
}

/// How many numbers [`model`] tells apart for the state; 1 when the state has one look.
pub fn choices(files: &GameFiles, state: &BlockState) -> u32 {
    definition(files, state).map_or(1, |d| d.count(state))
}

/// The model of a state with the choice of this number (taken modulo how many there are; 0 is
/// the first).
pub fn model(files: &GameFiles, state: &BlockState, choice: u32) -> (Family, Model) {
    shown::joined(files, state, 0, || own_model(files, state, choice))
}

/// The model of the state's own block, without what else shows in its cell. Above
/// [`nudge::SHIFT`], `choice` says where a plant stands.
pub(crate) fn own_model(files: &GameFiles, state: &BlockState, choice: u32) -> (Family, Model) {
    let (choice, moved) = (choice & nudge::LOOK, choice >> nudge::SHIFT);
    let name = short_name(state);
    if UNSEEN.contains(&name) {
        return (Family::Air, Model::air());
    }
    // A state without boxes may have a shape that only the game's program holds.
    let fallback =
        || special::model(files, state).unwrap_or_else(|| (Family::Special, Model::fallback()));
    let Some(definition) = definition(files, state) else {
        return fallback();
    };
    if definition.lists(state).is_none() {
        return fallback();
    }
    let applied: Vec<_> = definition
        .picked(state, choice)
        .into_iter()
        .filter_map(|c| Some((c, block_model(files, &c.model)?)))
        .collect();
    if applied.iter().all(|(_, m)| m.elements.is_empty()) {
        // A state that shows nothing although other states of its block have boxes (the top of a
        // young pitcher crop, a wall without post and arms) is empty, not unknown.
        let has_boxes = definition
            .any_model(|name| block_model(files, name).is_some_and(|m| !m.elements.is_empty()));
        return if has_boxes {
            (Family::Special, Model::air())
        } else {
            fallback()
        };
    }

    let level = light::level(state);
    // Some elements say how bright they are; then only they give light.
    let by_element = applied
        .iter()
        .any(|(_, m)| m.elements.iter().any(|e| e.light > 0));
    let plant = !["bars", "chain", "lantern", "campfire"]
        .iter()
        .any(|end| name.ends_with(end));
    let mut faces: Vec<Drawn> = Vec::new();
    for (chosen, model) in &applied {
        for element in &model.elements {
            let emission = match (by_element, element.light) {
                (false, _) => level,
                (true, 0) => 0,
                (true, own) => own.max(level),
            };
            for (source, placed) in place(element, chosen.turn, chosen.uvlock) {
                let (image, forced) = model.texture(&source.texture).unwrap_or(("", false));
                // A face that shows nothing is left out, so nothing lies behind it either.
                let points = placed.uvs.map(|p| p.map(|v| v / 16.0));
                if holes(files, image, &points) == Holes::All {
                    continue;
                }
                let opacity = if forced {
                    Opacity::Blend
                } else {
                    opacity(files, image)
                };
                let cull = source
                    .cull
                    .map(|c| turned(c, chosen.turn))
                    .filter(|_| placed.in_box.is_some());
                let add = Drawn {
                    shade_up: plant && is_upright_inside(&placed),
                    image: image.to_string(),
                    tint: source
                        .tintindex
                        .map_or(Tint::None, |i| tint_kinds::kind(state, i)),
                    overlay: false,
                    cull,
                    opacity,
                    emission,
                    depth: 0,
                    placed,
                };
                join(&mut faces, add);
            }
        }
    }
    let mut built = assemble(faces, ior(name));
    special::add(files, state, &mut built);
    nudge::apply(&mut built, name, moved);
    (Family::Special, built)
}

/// The opacity the picture's own alpha asks for; opaque when there is no picture.
fn opacity(files: &GameFiles, image: &str) -> Opacity {
    if image.is_empty() {
        return Opacity::Opaque;
    }
    files.parsed.opacities.get(image, || {
        let Ok(picture) = files.texture(image) else {
            return Opacity::Opaque;
        };
        let mut found = Opacity::Opaque;
        for p in picture.pixels.as_chunks::<4>().0 {
            match p[3] {
                255 => {}
                0 => found = Opacity::Cutout,
                _ => return Opacity::Blend,
            }
        }
        found
    })
}

/// The index of refraction of glass and ice.
fn ior(name: &str) -> f32 {
    if name == "glass"
        || name.ends_with("stained_glass")
        || name == "glass_pane"
        || name.ends_with("stained_glass_pane")
        || name == "tinted_glass"
    {
        1.5
    } else if name == "ice" {
        1.31
    } else {
        0.0
    }
}

/// True for a face of a flat element that stands upright away from the sides of the cell, as the
/// planes of a plant do.
fn is_upright_inside(placed: &Placed) -> bool {
    let normal = normal_of(&placed.corners);
    if !placed.thin || normal[1].abs() > 0.5 {
        return false;
    }
    let middle: [f32; 3] =
        std::array::from_fn(|k| placed.corners.iter().map(|c| c[k]).sum::<f32>() / 4.0);
    let axis = if normal[0].abs() > normal[2].abs() {
        0
    } else {
        2
    };
    // A plane within one unit of a side belongs to that side, as vines and ladders do.
    let square = normal[axis].abs() > 0.99;
    !(square && (middle[axis] <= 1.0 || middle[axis] >= 15.0))
}

/// The corners of a face in a fixed order, to compare places.
fn place_key(f: &Drawn) -> ([[i32; 3]; 4], [i32; 3]) {
    let mut corners = f
        .placed
        .corners
        .map(|c| c.map(|v| (v * 1000.0).round() as i32));
    corners.sort_unstable();
    let normal = normal_of(&f.placed.corners).map(|v| (v * 100.0).round() as i32);
    (corners, normal)
}

/// The corners with their picture points in a fixed order: equal for the same picture part.
fn part_key(f: &Drawn) -> [([i32; 3], [i32; 2]); 4] {
    let mut pairs: [_; 4] = std::array::from_fn(|i| {
        (
            f.placed.corners[i].map(|v| (v * 1000.0).round() as i32),
            f.placed.uvs[i].map(|v| (v * 1000.0).round() as i32),
        )
    });
    pairs.sort_unstable();
    pairs
}

/// Adds a face, which lies over every face added before it that shares its place.
fn join(faces: &mut Vec<Drawn>, mut add: Drawn) {
    let key = (place_key(&add), part_key(&add));
    let mut i = 0;
    while i < faces.len() {
        let low = &mut faces[i];
        if (place_key(low), part_key(low)) != key {
            i += 1;
            continue;
        }
        let same = low.image == add.image
            && low.tint == add.tint
            && low.overlay == add.overlay
            && low.opacity == add.opacity
            && low.emission == add.emission;
        if add.opacity == Opacity::Opaque || (same && add.opacity != Opacity::Blend) {
            faces.remove(i);
            continue;
        }
        let can_layer = low.opacity == Opacity::Opaque
            && add.opacity == Opacity::Cutout
            && !low.overlay
            && !low.image.contains('+')
            && !low.image.is_empty()
            && !add.image.is_empty()
            && (low.tint == add.tint || low.tint == Tint::None);
        if can_layer {
            low.image = format!("{}+{}", low.image, add.image);
            // With a tint on the upper face alone, the picture's alpha marks where it goes.
            low.overlay = low.tint != add.tint;
            low.tint = add.tint;
            low.emission = low.emission.max(add.emission);
            return;
        }
        low.depth += 1;
        i += 1;
    }
    add.depth = 0;
    faces.push(add);
}

/// How far each face goes back from its place to keep it apart from the others there; a
/// negative number brings it forward.
fn setbacks(faces: &[Drawn]) -> Vec<f32> {
    let keys: Vec<_> = faces.iter().map(|f| (place_key(f), part_key(f))).collect();
    faces
        .iter()
        .zip(&keys)
        .map(|(f, key)| {
            let ((corners, normal), _) = key;
            let opposite = normal.map(|v| -v);
            let both_ways = f.placed.thin
                && keys
                    .iter()
                    .any(|((c, n), _)| c == corners && *n == opposite);
            if !both_ways {
                return f.depth as f32 * BEHIND;
            }
            // A face put behind would pass through the back of its opposite, so of a flat box
            // the deepest face stays and those over it come forward.
            let deepest = faces
                .iter()
                .zip(&keys)
                .filter(|(_, other)| *other == key)
                .fold(0, |most, (g, _)| most.max(g.depth));
            -((deepest - f.depth) as f32) * BEHIND
        })
        .collect()
}

/// The faces of one box part as they are gathered.
struct Group {
    min: [f32; 3],
    max: [f32; 3],
    faces: [Option<ModelFace>; 6],
    material: Material,
}

/// Where each side of the cell is wholly covered by an opaque face, puts those faces into one
/// box, the full cube, even when the model makes it of flat sheets (the mushroom blocks).
fn close_cube(faces: &mut [Drawn]) {
    let covers = |f: &Drawn, side: Face| {
        let (axis, high) = blocks::surface::plane(side);
        let border = if high { 16.0 } else { 0.0 };
        f.opacity == Opacity::Opaque
            && f.depth == 0
            && matches!(f.placed.in_box, Some((s, min, max)) if s == side
                && (if high { max[axis] } else { min[axis] }) == border
                && (0..3).all(|k| k == axis || (min[k] == 0.0 && max[k] == 16.0)))
    };
    let found = Face::ALL.map(|side| faces.iter().position(|f| covers(f, side)));
    if found.iter().any(Option::is_none) {
        return;
    }
    for (side, at) in Face::ALL.into_iter().zip(found.into_iter().flatten()) {
        faces[at].placed.in_box = Some((side, [0.0; 3], [16.0; 3]));
    }
}

fn assemble(mut faces: Vec<Drawn>, ior: f32) -> Model {
    close_cube(&mut faces);
    enum Entry {
        Box(Group),
        Quad(Part),
    }
    let mut entries: Vec<Entry> = Vec::new();
    let backs = setbacks(&faces);
    for (f, back) in faces.into_iter().zip(backs) {
        let material = Material {
            opacity: f.opacity,
            emission: f32::from(f.emission),
            medium: Medium::None,
            shade_up: f.shade_up,
            ior,
        };
        let (uv, rotation) = region(&f.placed.uvs);
        let mut face = ModelFace::new(f.image);
        face.uv = uv;
        face.rotation = rotation;
        face.tint = f.tint;
        face.overlay = f
            .overlay
            .then(|| Rgb(TintColours::default().colour(f.tint)));
        face.cull = f.cull;
        match f.placed.in_box {
            Some((side, mut min, mut max)) => {
                if back != 0.0 {
                    let (axis, high) = blocks::surface::plane(side);
                    let at = if high {
                        max[axis] - back
                    } else {
                        min[axis] + back
                    };
                    (min[axis], max[axis]) = (at, at);
                }
                let slot = side.index();
                let open = entries.iter_mut().find_map(|e| match e {
                    Entry::Box(g)
                        if g.min == min
                            && g.max == max
                            && g.material == material
                            && g.faces[slot].is_none() =>
                    {
                        Some(g)
                    }
                    _ => None,
                });
                match open {
                    Some(group) => group.faces[slot] = Some(face),
                    None => {
                        let mut group = Group {
                            min,
                            max,
                            faces: Default::default(),
                            material,
                        };
                        group.faces[slot] = Some(face);
                        entries.push(Entry::Box(group));
                    }
                }
            }
            None => {
                let normal = normal_of(&f.placed.corners);
                let corners = f
                    .placed
                    .corners
                    .map(|c| std::array::from_fn(|k| c[k] - normal[k] * back));
                entries.push(Entry::Quad(Part::quad(corners, face, material)));
            }
        }
    }
    let parts = entries
        .into_iter()
        .map(|entry| match entry {
            Entry::Quad(part) => part,
            Entry::Box(mut g) => {
                // A full cube of opaque faces must be the one the renderers hide things behind.
                if g.material.opacity == Opacity::Opaque
                    && g.min == [0.0; 3]
                    && g.max == [16.0; 3]
                    && g.faces.iter().all(Option::is_some)
                {
                    for side in Face::ALL {
                        if let Some(face) = g.faces[side.index()].as_mut() {
                            face.cull = Some(side);
                        }
                    }
                }
                Part {
                    shape: Shape::Box {
                        min: g.min,
                        max: g.max,
                        faces: g.faces,
                    },
                    material: g.material,
                }
            }
        })
        .collect();
    Model {
        parts,
        fallback: false,
    }
}

/// True when the model is one whole opaque cube, which hides everything behind it.
pub(crate) fn is_full_cube(model: &Model) -> bool {
    let [part] = model.parts.as_slice() else {
        return false;
    };
    !model.fallback
        && part.material.opacity == Opacity::Opaque
        && matches!(&part.shape, Shape::Box { min, max, faces }
            if *min == [0.0; 3] && *max == [16.0; 3] && faces.iter().all(Option::is_some))
}

#[cfg(test)]
#[path = "build_tests.rs"]
pub(crate) mod tests;
