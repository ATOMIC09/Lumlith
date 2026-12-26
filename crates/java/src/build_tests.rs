use blocks::surface::unrotate;
use blocks::{Face, Family, Model, ModelFace, Opacity, Part, Shape, Tint};
use serde_json::{Value, json};
use world::{BlockState, PropValue};

use super::{choices, is_full_cube, model};
use crate::GameFiles;
use crate::testing::{Entry, TempDir, archive, rgba_png, version_json};

/// A game of the given block state files, model files and pictures of 2 x 2 pixels.
pub(crate) fn game(
    name: &str,
    states: &[(&str, Value)],
    models: &[(&str, Value)],
    pictures: &[(&str, [u8; 4])],
) -> (TempDir, GameFiles) {
    let dir = TempDir::new(name);
    let mut entries = vec![Entry::stored(
        "version.json",
        &version_json("9.9", 9999, true),
    )];
    for (folder, list) in [("blockstates", states), ("models", models)] {
        for (file, value) in list {
            let path = format!("assets/minecraft/{folder}/{file}.json");
            entries.push(Entry::stored(&path, value.to_string().as_bytes()));
        }
    }
    for (file, alpha) in pictures {
        let pixels: Vec<[u8; 4]> = alpha.iter().map(|&a| [200, 100, 50, a]).collect();
        let path = format!("assets/minecraft/textures/{file}.png");
        entries.push(Entry::stored(&path, &rgba_png(2, 2, &pixels)));
    }
    let jar = dir.path().join("game.jar");
    std::fs::write(&jar, archive(&entries)).unwrap();
    let files = GameFiles::open(&jar).unwrap();
    (dir, files)
}

pub(crate) fn state(name: &str, properties: &[(&str, &str)]) -> BlockState {
    let properties = properties
        .iter()
        .map(|(k, v)| (k.to_string(), PropValue::Str(v.to_string())))
        .collect();
    BlockState::new(format!("minecraft:{name}"), properties)
}

const SOLID: [u8; 4] = [255; 4];
const HOLES: [u8; 4] = [255, 0, 0, 255];
const SIDES: [&str; 6] = ["up", "down", "north", "south", "east", "west"];

/// An element with the same picture name on every face.
fn cuboid(from: [f32; 3], to: [f32; 3], texture: &str) -> Value {
    let faces: serde_json::Map<String, Value> = SIDES
        .iter()
        .map(|s| (s.to_string(), json!({"texture": texture})))
        .collect();
    json!({"from": from, "to": to, "faces": faces})
}

fn box_of(part: &Part) -> ([f32; 3], [f32; 3], &[Option<ModelFace>; 6]) {
    let Shape::Box { min, max, faces } = &part.shape else {
        panic!("not a box: {part:?}");
    };
    (*min, *max, faces)
}

fn face_of(part: &Part, side: Face) -> &ModelFace {
    box_of(part).2[side.index()].as_ref().unwrap()
}

/// The picture points at the corners top left, top right, bottom right, bottom left of a face.
fn points(face: &ModelFace) -> [[f32; 2]; 4] {
    [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(a, b)| {
        let (u, v) = unrotate(a, b, face.rotation);
        let [u0, v0, u1, v1] = face.uv;
        [u0 + u * (u1 - u0), v0 + v * (v1 - v0)]
    })
}

fn images(part: &Part) -> Vec<&str> {
    part.model_faces().map(|f| f.image.as_str()).collect()
}

#[test]
fn every_kind_of_condition() {
    let part =
        |from: u32, when: Value| json!({"when": when, "apply": {"model": format!("at{from}")}});
    let states = [(
        "a",
        json!({"multipart": [
            {"apply": {"model": "at0"}},
            part(1, json!({"side": "low|tall"})),
            part(2, json!({"lit": true, "age": 3})),
            part(3, json!({"OR": [{"side": "tall"}, {"age": "1"}]})),
            part(4, json!({"AND": [{"lit": "true"}, {"OR": [{"age": "1"}, {"age": "3"}]}]})),
        ]}),
    )];
    let slab = |y: f32| {
        json!({"textures": {"t": "block/t"},
            "elements": [cuboid([0.0, y, 0.0], [16.0, y + 1.0, 16.0], "#t")]})
    };
    let models = [
        ("at0", slab(0.0)),
        ("at1", slab(1.0)),
        ("at2", slab(2.0)),
        ("at3", slab(3.0)),
        ("at4", slab(4.0)),
    ];
    let (_dir, files) = game("when", &states, &models, &[("block/t", SOLID)]);
    let applied = |side: &str, lit: &str, age: &str| {
        let s = state("a", &[("side", side), ("lit", lit), ("age", age)]);
        let (_, built) = model(&files, &s, 0);
        let heights = built.parts.iter().map(|p| box_of(p).0[1] as u32);
        heights.collect::<Vec<_>>()
    };
    assert_eq!(applied("none", "false", "0"), [0]);
    assert_eq!(applied("low", "false", "1"), [0, 1, 3]);
    assert_eq!(applied("tall", "true", "3"), [0, 1, 2, 3, 4]);
    assert_eq!(applied("none", "true", "1"), [0, 3, 4]);
}

#[test]
fn parents_and_texture_names() {
    let states = [
        (
            "a",
            json!({"variants": {"": {"model": "minecraft:block/child"}}}),
        ),
        ("loop", json!({"variants": {"": {"model": "block/loop"}}})),
        ("lost", json!({"variants": {"": {"model": "block/orphan"}}})),
        ("damaged", json!({"variants": 3})),
    ];
    let models = [
        (
            "block/base",
            json!({"textures": {"all": "block/base", "side": "#all", "end": "block/base"},
                "elements": [cuboid([0.0; 3], [8.0; 3], "#side")]}),
        ),
        (
            "block/middle",
            json!({"parent": "block/base", "textures": {"all": "minecraft:block/middle"},
            "elements": [{"from": [0, 0, 0], "to": [16, 16, 16], "faces": {
                "up": {"texture": "#side"},
                "down": {"texture": "end"},
                "north": {"texture": "#glass"},
                "south": {"texture": "#missing"},
            }}]}),
        ),
        (
            "block/child",
            json!({"parent": "minecraft:block/middle", "textures": {
                "glass": {"sprite": "block/base", "force_translucent": true}}}),
        ),
        ("block/loop", json!({"parent": "block/loop"})),
        ("block/orphan", json!({"parent": "block/nothing"})),
    ];
    let pictures = [("block/base", SOLID), ("block/middle", SOLID)];
    let (_dir, files) = game("parents", &states, &models, &pictures);
    let (_, built) = model(&files, &state("a", &[]), 0);
    // The child's elements replace the parent's; its `all` wins over the parent's.
    let opaque = &built.parts[0];
    assert_eq!(face_of(opaque, Face::Up).image, "block/middle");
    assert_eq!(face_of(opaque, Face::Down).image, "block/base");
    assert_eq!(face_of(opaque, Face::South).image, "");
    assert_eq!(opaque.material.opacity, Opacity::Opaque);
    let blend = &built.parts[1];
    assert_eq!(blend.material.opacity, Opacity::Blend);
    assert_eq!(face_of(blend, Face::North).image, "block/base");
    for name in ["loop", "lost", "damaged", "none"] {
        assert!(model(&files, &state(name, &[]), 0).1.fallback, "{name}");
    }
    let (family, air) = model(&files, &state("cave_air", &[]), 0);
    assert_eq!((family, air), (Family::Air, Model::air()));
}

#[test]
fn an_element_turned_by_45_degrees() {
    let plane = |rescale: bool| {
        json!({"textures": {"t": "block/t"}, "elements": [{
            "from": [0, 0, 8], "to": [16, 16, 8],
            "rotation": {"origin": [8, 8, 8], "axis": "y", "angle": 45, "rescale": rescale},
            "faces": {"north": {"texture": "#t"}, "south": {"texture": "#t"}}}]})
    };
    let states = [
        ("plain", json!({"variants": {"": {"model": "plain"}}})),
        ("wide", json!({"variants": {"": {"model": "wide"}}})),
    ];
    let models = [("plain", plane(false)), ("wide", plane(true))];
    let (_dir, files) = game("turned", &states, &models, &[("block/t", HOLES)]);
    let corners = |name: &str| {
        let (_, built) = model(&files, &state(name, &[]), 0);
        let [part] = built.parts.as_slice() else {
            panic!("one quad: {built:?}");
        };
        assert!(part.material.shade_up);
        assert_eq!(part.material.opacity, Opacity::Cutout);
        match &part.shape {
            Shape::Quad { corners, .. } => *corners,
            other => panic!("{other:?}"),
        }
    };
    let close = |got: [[f32; 3]; 4], want: [[f32; 3]; 4]| {
        for (g, w) in got.iter().flatten().zip(want.iter().flatten()) {
            assert!((g - w).abs() < 1e-3, "{got:?} against {want:?}");
        }
    };
    // Half the width times cos 45.
    let (a, b) = (8.0 - 5.656_854, 8.0 + 5.656_854);
    close(
        corners("plain"),
        [[a, 16.0, b], [b, 16.0, a], [b, 0.0, a], [a, 0.0, b]],
    );
    close(
        corners("wide"),
        [
            [0.0, 16.0, 16.0],
            [16.0, 16.0, 0.0],
            [16.0, 0.0, 0.0],
            [0.0, 0.0, 16.0],
        ],
    );
}

#[test]
fn a_stair_turned_with_and_without_uvlock() {
    // The high half is at the east; x 180 and y 90 put it upside down facing south.
    let stair = json!({"textures": {"t": "block/t"}, "elements": [
        cuboid([0.0, 0.0, 0.0], [16.0, 8.0, 16.0], "#t"),
        cuboid([8.0, 8.0, 0.0], [16.0, 16.0, 16.0], "#t"),
    ]});
    let choice = |uvlock: bool| json!({"variants": {"": {"model": "stair", "x": 180, "y": 90, "uvlock": uvlock}}});
    let states = [("free", choice(false)), ("locked", choice(true))];
    let pictures = [("block/t", SOLID)];
    let (_dir, files) = game("stair", &states, &[("stair", stair)], &pictures);
    let high = |name: &str| {
        let (_, built) = model(&files, &state(name, &[]), 0);
        assert_eq!(built.parts.len(), 2);
        let (min, max, _) = box_of(&built.parts[0]);
        assert_eq!((min, max), ([0.0, 8.0, 0.0], [16.0; 3]));
        let (min, max, _) = box_of(&built.parts[1]);
        assert_eq!((min, max), ([0.0, 0.0, 8.0], [16.0, 8.0, 16.0]));
        built.parts[1].clone()
    };
    let free = high("free");
    // The element's up face is now below, its east face in the south.
    assert_eq!(
        points(face_of(&free, Face::Down)),
        [[8.0, 16.0], [8.0, 0.0], [16.0, 0.0], [16.0, 16.0]]
    );
    assert_eq!(
        points(face_of(&free, Face::South)),
        [[16.0, 8.0], [0.0, 8.0], [0.0, 0.0], [16.0, 0.0]]
    );
    let locked = high("locked");
    assert_eq!(
        points(face_of(&locked, Face::Down)),
        [[16.0, 8.0], [0.0, 8.0], [0.0, 0.0], [16.0, 0.0]]
    );
    assert_eq!(
        points(face_of(&locked, Face::South)),
        [[0.0, 8.0], [16.0, 8.0], [16.0, 16.0], [0.0, 16.0]]
    );
}

#[test]
fn a_log_lying_and_the_bottom_face() {
    let face = |name: &str| json!({"texture": name});
    let log = json!({"textures": {"end": "block/end", "side": "block/side"}, "elements": [{
        "from": [0, 0, 0], "to": [16, 16, 16], "faces": {
            "up": face("#end"), "down": face("#end"), "north": face("#side"),
            "south": face("#side"), "east": face("#side"), "west": face("#side")}}]});
    let states = [(
        "log",
        json!({"variants": {
            "axis=y": {"model": "log"},
            "axis=z": {"model": "log", "x": 90},
            "axis=x": {"model": "log", "x": 90, "y": 90},
        }}),
    )];
    let pictures = [("block/end", SOLID), ("block/side", SOLID)];
    let (_dir, files) = game("log", &states, &[("log", log)], &pictures);
    let lying = |axis: &str| model(&files, &state("log", &[("axis", axis)]), 0).1;

    // Seen from below, with north at the top: u runs east and v north. Our corners of a bottom
    // face are (east, north), (west, north), (west, south), (east, south).
    let upright = lying("y");
    assert_eq!(
        points(face_of(&upright.parts[0], Face::Down)),
        [[16.0, 16.0], [0.0, 16.0], [0.0, 0.0], [16.0, 0.0]]
    );

    for (axis, ends) in [
        ("z", [Face::North, Face::South]),
        ("x", [Face::East, Face::West]),
    ] {
        let built = lying(axis);
        assert!(is_full_cube(&built));
        for side in Face::ALL {
            let end = face_of(&built.parts[0], side).image == "block/end";
            assert_eq!(end, ends.contains(&side), "{axis} {side:?}");
        }
    }
    // The bark of a log along z runs along it: the picture's top points north.
    let along_z = lying("z");
    assert_eq!(face_of(&along_z.parts[0], Face::East).rotation, 90);
    assert_eq!(face_of(&along_z.parts[0], Face::West).rotation, 270);
}

#[test]
fn the_overlay_of_the_grass_block() {
    let sides = ["north", "south", "east", "west"];
    let element = |texture: &str, tinted: bool, ends: bool| {
        let mut faces = serde_json::Map::new();
        for side in sides {
            let mut face = json!({"texture": texture, "cullface": side});
            if tinted {
                face["tintindex"] = json!(0);
            }
            faces.insert(side.to_string(), face);
        }
        if ends {
            faces.insert("up".into(), json!({"texture": "#top", "tintindex": 0}));
            faces.insert("down".into(), json!({"texture": "#bottom"}));
        }
        json!({"from": [0, 0, 0], "to": [16, 16, 16], "faces": faces})
    };
    let grass = json!({
        "textures": {"top": "block/top", "bottom": "block/dirt", "side": "block/side",
            "overlay": "block/over"},
        "elements": [element("#side", false, true), element("#overlay", true, false)]});
    let states = [("grass_block", json!({"variants": {"": {"model": "grass"}}}))];
    let pictures = [
        ("block/top", SOLID),
        ("block/dirt", SOLID),
        ("block/side", SOLID),
        ("block/over", HOLES),
    ];
    let (_dir, files) = game("grass", &states, &[("grass", grass)], &pictures);
    let (_, built) = model(&files, &state("grass_block", &[]), 0);
    assert!(is_full_cube(&built), "{built:?}");
    let part = &built.parts[0];
    for side in [Face::North, Face::South, Face::East, Face::West] {
        let face = face_of(part, side);
        assert_eq!(face.image, "block/side+block/over");
        assert!(face.overlay.is_some());
        assert_eq!((face.tint, face.cull), (Tint::Grass, Some(side)));
    }
    let up = face_of(part, Face::Up);
    assert_eq!(
        (up.tint, up.overlay, up.cull),
        (Tint::Grass, None, Some(Face::Up))
    );
}

#[test]
fn six_flat_sheets_make_a_cube() {
    let sheet = json!({"textures": {"t": "block/t"}, "elements": [{
        "from": [0, 0, 0], "to": [16, 16, 0], "faces": {"north": {"texture": "#t"}}}]});
    let apply = |x: i32, y: i32| json!({"apply": {"model": "sheet", "x": x, "y": y}});
    let states = [(
        "a",
        json!({"multipart": [
            apply(0, 0), apply(0, 90), apply(0, 180), apply(0, 270), apply(90, 0), apply(270, 0),
        ]}),
    )];
    let pictures = [("block/t", SOLID)];
    let (_dir, files) = game("sheets", &states, &[("sheet", sheet)], &pictures);
    assert!(is_full_cube(&model(&files, &state("a", &[]), 0).1));
}

#[test]
fn faces_in_the_same_place() {
    let pair = |a: &str, b: &str| {
        json!({"textures": {"s": "block/solid", "h": "block/holes", "o": "block/other"},
            "elements": [cuboid([0.0; 3], [16.0; 3], a), cuboid([0.0; 3], [16.0; 3], b)]})
    };
    let states = [
        ("plain", json!({"variants": {"": {"model": "plain"}}})),
        ("cut", json!({"variants": {"": {"model": "cut"}}})),
    ];
    let models = [("plain", pair("#s", "#h")), ("cut", pair("#h", "#o"))];
    let pictures = [
        ("block/solid", SOLID),
        ("block/holes", HOLES),
        ("block/other", HOLES),
    ];
    let (_dir, files) = game("same-place", &states, &models, &pictures);
    // Without a tint the upper picture is shown over the lower one.
    let (_, built) = model(&files, &state("plain", &[]), 0);
    assert!(is_full_cube(&built));
    assert_eq!(images(&built.parts[0]), ["block/solid+block/holes"; 6]);
    assert!(face_of(&built.parts[0], Face::Up).overlay.is_none());
    // Of two cut-out faces the lower goes behind, each in a flat box of its own.
    let (_, built) = model(&files, &state("cut", &[]), 0);
    assert_eq!(built.parts.len(), 7);
    let under: Vec<&Part> = built
        .parts
        .iter()
        .filter(|p| images(p) == ["block/holes"])
        .collect();
    assert_eq!(under.len(), 6);
    let (min, max, _) = box_of(under[0]);
    assert_eq!((min[1], max[1]), (15.99, 15.99));
}

/// The heights of the faces of a flat block of two layers, looking up and looking down.
fn flat_layers(name: &str, upper: [u8; 4]) -> [Vec<(String, f32)>; 2] {
    let layer = |texture: &str| {
        json!({"from": [0, 0.25, 0], "to": [16, 0.25, 16],
            "faces": {"up": {"texture": texture}, "down": {"texture": texture}}})
    };
    let wire = json!({"textures": {"line": "block/line", "over": "block/over"},
        "elements": [layer("#line"), layer("#over")]});
    let states = [("wire", json!({"variants": {"": {"model": "wire"}}}))];
    let pictures = [("block/line", HOLES), ("block/over", upper)];
    let (_dir, files) = game(name, &states, &[("wire", wire)], &pictures);
    let (_, built) = model(&files, &state("wire", &[]), 0);
    [Face::Up, Face::Down].map(|side| {
        let mut found: Vec<(String, f32)> = built
            .parts
            .iter()
            .filter_map(|part| {
                let (min, max, faces) = box_of(part);
                assert_eq!(min[1], max[1]);
                let face = faces[side.index()].as_ref()?;
                Some((face.image.clone(), min[1]))
            })
            .collect();
        found.sort_by(|a, b| a.1.total_cmp(&b.1));
        found
    })
}

#[test]
fn a_clear_layer_is_not_made() {
    for side in flat_layers("clear-layer", [0; 4]) {
        assert_eq!(side, [("block/line".to_string(), 0.25)]);
    }
}

#[test]
fn flat_layers_never_pass_through_their_opposite() {
    let [up, down] = flat_layers("two-layers", HOLES);
    let at = |image: &str, y: f32| (image.to_string(), y);
    assert_eq!(up, [at("block/line", 0.25), at("block/over", 0.26)]);
    assert_eq!(down, [at("block/over", 0.24), at("block/line", 0.25)]);
}

#[test]
fn light_of_single_elements_and_a_missing_waterlogged() {
    let mut bright = cuboid([4.0; 3], [12.0; 3], "#t");
    bright["light_emission"] = json!(15);
    let glow = json!({"textures": {"t": "block/t"},
        "elements": [cuboid([0.0; 3], [2.0; 3], "#t"), bright]});
    let dry = json!({"textures": {"t": "block/t"},
        "elements": [cuboid([0.0; 3], [1.0; 3], "#t")]});
    let states = [
        ("firefly_bush", json!({"variants": {"": {"model": "glow"}}})),
        (
            "sea_pickle",
            json!({"variants": {
                "pickles=1,waterlogged=false": {"model": "dry"},
                "pickles=1,waterlogged=true": [{"model": "glow"}, {"model": "glow", "y": 90}],
            }}),
        ),
    ];
    let models = [("glow", glow), ("dry", dry)];
    let (_dir, files) = game("light", &states, &models, &[("block/t", SOLID)]);
    let (_, built) = model(&files, &state("firefly_bush", &[]), 0);
    let emission: Vec<f32> = built.parts.iter().map(|p| p.material.emission).collect();
    assert_eq!(emission, [0.0, 15.0]);
    let pickle = state("sea_pickle", &[("pickles", "1")]);
    assert_eq!(choices(&files, &pickle), 2);
    assert!(!model(&files, &pickle, 0).1.fallback);
    // A number past the last choice starts again at the first.
    assert_eq!(model(&files, &pickle, 3), model(&files, &pickle, 1));
}
