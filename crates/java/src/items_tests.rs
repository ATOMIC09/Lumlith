use super::*;
use crate::testing::{Entry, TempDir, archive, rgba_png, version_json};

/// The look of an item of this id and dyed colour in a frame.
pub(crate) fn look(files: &GameFiles, id: &str, colour: Option<u32>) -> Option<Look> {
    let item = Item {
        id: id.to_owned(),
        colour,
        ..Item::default()
    };
    super::look(files, &item, At::Frame)
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const CLEAR: [u8; 4] = [0, 0, 0, 0];

/// A game of our own: item files of every kind, flat and box models and their pictures.
pub(crate) fn game(dir: &TempDir) -> GameFiles {
    let model = |path: &str, json: Value| {
        let name = format!("assets/minecraft/models/{path}.json");
        Entry::stored(&name, json.to_string().as_bytes())
    };
    let item = |id: &str, tree: Value| {
        let name = format!("assets/minecraft/items/{id}.json");
        Entry::stored(&name, json!({ "model": tree }).to_string().as_bytes())
    };
    let png = |path: &str, width: u32, height: u32, colour: [u8; 4]| {
        let name = format!("assets/minecraft/textures/{path}.png");
        let pixels = vec![colour; (width * height) as usize];
        Entry::stored(&name, &rgba_png(width, height, &pixels))
    };
    let flat = |picture: &str| json!({"parent": "item/generated", "textures": {"layer0": picture}});
    let named = |m: &str| json!({"type": "minecraft:model", "model": m});
    let faces: serde_json::Map<String, Value> = ["north", "south", "east", "west", "up", "down"]
        .into_iter()
        .map(|side| (side.to_owned(), json!({"texture": "#all"})))
        .collect();
    let entries = [
        Entry::stored("version.json", &version_json("9.9", 9999, true)),
        model(
            "item/generated",
            json!({"parent": "builtin/generated", "display": {
                "fixed": {"rotation": [0, 180, 0]},
                "thirdperson_righthand": {"translation": [0, 3, 1], "scale": [0.5, 0.5, 0.5]}}}),
        ),
        model(
            "block/block",
            json!({"display": {"fixed": {"scale": [0.5, 0.5, 0.5]}}}),
        ),
        model(
            "block/cube",
            json!({"parent": "block/block", "textures": {"all": "block/stone"},
                "elements": [{"from": [0, 0, 0], "to": [16, 16, 16], "faces": faces}]}),
        ),
        model("item/apple", flat("item/apple")),
        model("item/other", flat("item/other")),
        model("item/leather_boots", flat("item/apple")),
        model("item/stone", json!({"parent": "block/cube"})),
        model(
            "item/head_base",
            json!({"display": {"fixed": {"rotation": [0, 180, 0]}}}),
        ),
        item("apple", named("item/apple")),
        item(
            "both",
            json!({"type": "composite", "models": [named("item/apple"), named("item/other")]}),
        ),
        item(
            "condition",
            json!({"type": "condition", "on_true": named("item/apple"),
                "on_false": named("item/other")}),
        ),
        item(
            "select",
            json!({"type": "select", "cases": [{"model": named("item/apple")}],
                "fallback": named("item/other")}),
        ),
        item(
            "first_case",
            json!({"type": "select", "cases": [{"model": named("item/other")}]}),
        ),
        item(
            "range",
            json!({"type": "range_dispatch", "entries": [{"model": named("item/other")}]}),
        ),
        item(
            "creeper_head",
            json!({"type": "minecraft:special", "base": "minecraft:item/head_base",
                "model": {"type": "minecraft:head"}}),
        ),
        item(
            "shield",
            json!({"type": "special", "base": "item/head_base", "model": {"type": "shield"}}),
        ),
        item(
            "dyed",
            json!({"type": "model", "model": "item/apple",
                "tints": [{"type": "minecraft:dye", "default": -6265536}]}),
        ),
        png("item/apple", 16, 16, WHITE),
        png("item/other", 16, 16, CLEAR),
        png("block/stone", 16, 16, WHITE),
        png("entity/creeper/creeper", 64, 32, WHITE),
    ];
    let jar = dir.path().join("game.jar");
    std::fs::write(&jar, archive(&entries)).unwrap();
    GameFiles::open(&jar).unwrap()
}

fn images(look: &Look) -> Vec<&str> {
    look.quads.iter().map(|q| q.face.image.as_str()).collect()
}

#[test]
fn the_kinds_of_item_files() {
    let dir = TempDir::new("item-kinds");
    let files = game(&dir);
    let first = |id: &str| images(&look(&files, id, None).unwrap())[0].to_owned();
    assert_eq!(first("apple"), "lumlith:item/item/apple");
    assert_eq!(first("condition"), "lumlith:item/item/other");
    assert_eq!(first("select"), "lumlith:item/item/other");
    assert_eq!(first("first_case"), "lumlith:item/item/other");
    assert_eq!(first("range"), "lumlith:item/item/other");
    let both = look(&files, "both", None).unwrap();
    assert_eq!(both.quads.len(), 4);
    // A head's shape is that of the block; the base model places it.
    let head = look(&files, "creeper_head", None).unwrap();
    assert!(images(&head).iter().all(|i| *i == "entity/creeper/creeper"));
    assert_eq!(head.fixed.rotation, [0.0, 180.0, 0.0]);
    assert!(look(&files, "shield", None).is_none());
    assert!(look(&files, "nothing", None).is_none());
    // Without an item file the model of the name is taken.
    assert_eq!(look(&files, "stone", None).unwrap().quads.len(), 6);
}

#[test]
fn dyes_and_leather() {
    let dir = TempDir::new("item-dyes");
    let files = game(&dir);
    let first = |id: &str, own| images(&look(&files, id, own).unwrap())[0].to_owned();
    assert_eq!(first("dyed", None), "lumlith:item/item/apple:a06540");
    assert_eq!(
        first("dyed", Some(0x10_2030)),
        "lumlith:item/item/apple:102030"
    );
    assert_eq!(
        first("leather_boots", None),
        "lumlith:item/item/apple:a06540"
    );
    let picture = files
        .texture("lumlith:item/item/apple:102030;item/other")
        .unwrap();
    assert_eq!(picture.pixels[..4], [0x10, 0x20, 0x30, 255]);
    assert!(files.has_texture("lumlith:item/item/apple"));
    assert!(!files.has_texture("lumlith:item/item/none"));
}

#[test]
fn a_left_place_and_a_case_by_place_are_read_for_every_item() {
    let dir = TempDir::new("item-places");
    let jar = dir.path().join("game.jar");
    let file = |path: &str, json: Value| {
        let name = format!("assets/minecraft/{path}.json");
        Entry::stored(&name, json.to_string().as_bytes())
    };
    let named = |m: &str| json!({"type": "model", "model": m});
    let flat = |picture: &str, left: Value| {
        json!({"parent": "item/generated", "textures": {"layer0": picture},
            "display": {"thirdperson_lefthand": left}})
    };
    let pixel = |name: &str| {
        let path = format!("assets/minecraft/textures/item/{name}.png");
        Entry::stored(&path, &rgba_png(1, 1, &[WHITE]))
    };
    let tree = json!({"type": "select", "property": "minecraft:display_context",
        "cases": [{"when": ["fixed", "on_shelf"], "model": named("item/flat")}],
        "fallback": named("item/long")});
    let entries = [
        Entry::stored("version.json", &version_json("9.9", 9999, true)),
        file(
            "models/item/generated",
            json!({"parent": "builtin/generated"}),
        ),
        file("models/item/flat", flat("item/flat", json!({}))),
        file(
            "models/item/long",
            flat("item/long", json!({"rotation": [0, 90, -55]})),
        ),
        file("items/spear", json!({ "model": tree })),
        pixel("flat"),
        pixel("long"),
    ];
    std::fs::write(&jar, archive(&entries)).unwrap();
    let files = GameFiles::open(&jar).unwrap();
    let spear = Item {
        id: "spear".to_owned(),
        ..Item::default()
    };
    for (at, picture) in [(At::Hand, "long"), (At::Frame, "flat"), (At::Shelf, "flat")] {
        let look = super::look(&files, &spear, at).unwrap();
        assert!(images(&look)[0].ends_with(picture), "{at:?}");
    }
    let held = super::look(&files, &spear, At::Hand).unwrap();
    assert_eq!(held.left.unwrap().rotation, [0.0, 90.0, -55.0]);
}

/// The least and most of the corners along an axis.
pub(crate) fn span(quads: &[Quad], axis: usize) -> (f32, f32) {
    let all = quads.iter().flat_map(|q| q.corners.map(|c| c[axis]));
    all.fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)))
}

#[test]
fn the_fixed_place_of_a_flat_item_and_of_a_block() {
    let dir = TempDir::new("item-fixed");
    let files = game(&dir);
    let apple = look(&files, "apple", None).unwrap();
    let placed = apple.fixed.place(&apple.quads);
    // Turned about y by half a turn: the front, listed first, is now at -z.
    assert!((placed[0].corners[0][2] + 0.5).abs() < 1e-4);
    assert_eq!(span(&placed, 0).1.round(), 8.0);
    let stone = look(&files, "stone", None).unwrap();
    let placed = stone.fixed.place(&stone.quads);
    for axis in 0..3 {
        assert_eq!(span(&placed, axis), (-4.0, 4.0));
    }
    assert_eq!(apple.hand.translation, [0.0, 3.0, 1.0]);
}

/// The items of a game: those with an item file, else those with a name and a model.
fn all_items(files: &GameFiles) -> Vec<String> {
    let stem = |name: &str| {
        name.rsplit('/')
            .next()?
            .strip_suffix(".json")
            .map(str::to_owned)
    };
    let listed: Vec<String> = files
        .names("assets/minecraft/items/")
        .filter_map(stem)
        .collect();
    if !listed.is_empty() {
        return listed;
    }
    let names = files.json("assets/minecraft/lang/en_us.json").unwrap();
    files
        .names("assets/minecraft/models/item/")
        .filter_map(stem)
        .filter(|id| {
            ["item", "block"]
                .iter()
                .any(|kind| names.get(format!("{kind}.minecraft.{id}")).is_some())
        })
        .collect()
}

/// Items without a look, and why.
const WITHOUT: [(&str, &str); 3] = [
    ("air", "nothing"),
    (
        "shield",
        "its shape is in the program; shields are left for later",
    ),
    (
        "trident",
        "from 1.21.4 on its file falls back to a shape in the program",
    ),
];

#[test]
fn every_item_of_the_installed_versions_has_a_look() {
    let Some(game) = std::env::var_os("LUMLITH_JAVA") else {
        eprintln!("LUMLITH_JAVA is not set: skipped");
        return;
    };
    let mut wrong = 0;
    for version in ["1.20.4", "1.21.5", "26.4.1"] {
        let jar = std::path::Path::new(&game)
            .join("versions")
            .join(version)
            .join(format!("{version}.jar"));
        if !jar.is_file() {
            eprintln!("{version} is not installed: skipped");
            continue;
        }
        let files = GameFiles::open(&jar).unwrap();
        let items = all_items(&files);
        let (mut without, mut missing) = (Vec::new(), Vec::new());
        for id in &items {
            match look(&files, id, None) {
                None => without.push(id.as_str()),
                Some(look) => {
                    for q in &look.quads {
                        if files.texture(&q.face.image).is_err() {
                            missing.push(format!("{id}: {}", q.face.image));
                        }
                    }
                }
            }
        }
        println!(
            "{version}: {} items, without a look {without:?}, missing pictures {}",
            items.len(),
            missing.len()
        );
        wrong += missing.len();
        wrong += without
            .iter()
            .filter(|id| !WITHOUT.iter().any(|(known, _)| known == *id))
            .count();
        for m in missing.iter().take(10) {
            println!("  {m}");
        }
    }
    assert_eq!(wrong, 0);
}
