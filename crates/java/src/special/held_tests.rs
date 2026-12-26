use serde_json::{Value, json};

use crate::GameFiles;
use crate::carried;
use crate::items::tests::span;
use crate::items::{At, Look, look};
use crate::nbt::Tag;
use crate::testing::{Entry, TempDir, archive, rgba_png, version_json};
use crate::things::Item;

/// A game of our own with a shield and a trident, with item files or only models.
fn game(dir: &TempDir, item_files: bool) -> GameFiles {
    let file = |path: String, json: Value| Entry::stored(&path, json.to_string().as_bytes());
    let model =
        |name: &str, json: Value| file(format!("assets/minecraft/models/{name}.json"), json);
    let png = |name: &str, side: u32| {
        let path = format!("assets/minecraft/textures/{name}.png");
        let pixels = vec![[255; 4]; (side * side) as usize];
        Entry::stored(&path, &rgba_png(side, side, &pixels))
    };
    let right = json!({"translation": [1, 2, 3]});
    let held = |parent: &str| {
        json!({"parent": parent, "display": {"thirdperson_righthand": right,
            "thirdperson_lefthand": {"translation": [4, 5, 6]},
            "on_shelf": {"scale": [2, 2, 2]}}})
    };
    let mut entries = vec![
        Entry::stored("version.json", &version_json("9.9", 9999, true)),
        model("item/generated", json!({"parent": "builtin/generated"})),
        model("item/shield", held("builtin/entity")),
        model("item/trident_in_hand", held("builtin/entity")),
        model(
            "item/trident",
            json!({"parent": "item/generated", "textures": {"layer0": "item/trident"}}),
        ),
        png("item/trident", 16),
        png("entity/trident", 32),
        png("entity/shield_base_nopattern", 64),
        png("entity/shield_base", 64),
        png("entity/shield/base", 64),
        png("entity/shield/cross", 64),
    ];
    if item_files {
        let flat = json!({"type": "model", "model": "item/trident"});
        let shape = json!({"type": "special", "base": "item/trident_in_hand"});
        let tree = json!({"type": "select", "property": "minecraft:display_context",
            "cases": [{"when": ["fixed", "on_shelf"], "model": flat}], "fallback": shape});
        entries.push(file(
            "assets/minecraft/items/trident.json".to_owned(),
            json!({ "model": tree }),
        ));
    }
    let jar = dir.path().join("game.jar");
    std::fs::write(&jar, archive(&entries)).unwrap();
    GameFiles::open(&jar).unwrap()
}

fn item(id: &str) -> Item {
    Item {
        id: id.to_owned(),
        ..Item::default()
    }
}

fn picture(look: &Look) -> &str {
    &look.quads[0].face.image
}

#[test]
fn a_trident_is_a_shape_in_a_hand_and_a_sheet_elsewhere() {
    for item_files in [false, true] {
        let dir = TempDir::new(if item_files {
            "trident-new"
        } else {
            "trident-old"
        });
        let files = game(&dir, item_files);
        let hand = look(&files, &item("trident"), At::Hand).unwrap();
        // Five boxes, the spikes upwards.
        assert_eq!(hand.quads.len(), 30);
        assert_eq!(span(&hand.quads, 1), (-27.0, 4.0));
        assert_eq!(hand.left.unwrap().translation, [4.0, 5.0, 6.0]);
        for at in [At::Frame, At::Shelf] {
            let hung = look(&files, &item("trident"), at).unwrap();
            assert_eq!(hung.quads.len(), 2, "item files {item_files}");
            assert!(hung.left.is_none() && hung.shelf.is_none());
        }
    }
}

#[test]
fn a_shield_and_its_patterns() {
    let dir = TempDir::new("shield");
    let files = game(&dir, false);
    let mut shield = item("shield");
    let plain = look(&files, &shield, At::Hand).unwrap();
    assert_eq!(plain.quads.len(), 12);
    assert_eq!(picture(&plain), "entity/shield_base_nopattern");
    // The plate stands before the handle.
    assert_eq!(span(&plain.quads[..6], 2), (1.0, 2.0));
    assert_eq!(span(&plain.quads[6..], 2), (-5.0, 1.0));
    assert_eq!(plain.shelf.unwrap().scale, [2.0; 3]);

    shield.patterns = vec![
        ("cross".to_owned(), "red".to_owned()),
        ("unknown".to_owned(), "red".to_owned()),
    ];
    let white = look(&files, &shield, At::Frame).unwrap();
    assert_eq!(picture(&white), "lumlith:shield/white/cross:red");
    shield.base = Some("blue".to_owned());
    let blue = look(&files, &shield, At::Frame).unwrap();
    assert_eq!(picture(&blue), "lumlith:shield/blue/cross:red");
    assert!(files.has_texture(picture(&blue)));
    assert_eq!(files.texture(picture(&blue)).unwrap().width, 64);
}

/// The tag a JSON value stands for.
fn tag(value: &Value) -> Tag {
    match value {
        Value::Object(map) => Tag::Compound(map.iter().map(|(k, v)| (k.clone(), tag(v))).collect()),
        Value::Array(list) => Tag::List(list.iter().map(tag).collect()),
        Value::String(text) => Tag::String(text.clone()),
        other => Tag::Int(other.as_i64().unwrap() as i32),
    }
}

#[test]
fn stored_shields_of_both_forms() {
    let new = json!({"id": "minecraft:shield", "count": 1, "components": {
        "minecraft:base_color": "blue",
        "minecraft:banner_patterns": [{"pattern": "minecraft:cross", "color": "white"}]}});
    let old = json!({"id": "minecraft:shield", "Count": 1, "tag": {"BlockEntityTag": {
        "Base": 11, "Patterns": [{"Pattern": "cr", "Color": 0}]}}});
    for stored in [new, old] {
        let read = carried::item(&tag(&stored), 3000).unwrap();
        assert_eq!(read.base.as_deref(), Some("blue"), "{stored}");
        assert_eq!(read.patterns, [("cross".to_owned(), "white".to_owned())]);
    }
    let plain = json!({"id": "minecraft:shield", "Count": 1});
    let read = carried::item(&tag(&plain), 3000).unwrap();
    assert_eq!(read, item("shield"));
}
