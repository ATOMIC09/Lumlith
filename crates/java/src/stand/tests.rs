use std::path::Path;

use super::*;
use crate::items::tests::span;
use crate::testing::{Entry, TempDir, archive, rgba_png, version_json};

/// A game with the pictures of a stand and of iron and leather armor in one of the two layouts.
fn game(dir: &TempDir, new: bool) -> GameFiles {
    let png = |path: &str, width: u32, height: u32| {
        let name = format!("assets/minecraft/textures/{path}.png");
        let pixels = vec![[200; 4]; (width * height) as usize];
        Entry::stored(&name, &rgba_png(width, height, &pixels))
    };
    let armor: [String; 3] = if new {
        [
            "entity/equipment/humanoid/iron".into(),
            "entity/equipment/humanoid_leggings/leather".into(),
            "entity/equipment/humanoid_leggings/leather_overlay".into(),
        ]
    } else {
        [
            "models/armor/iron_layer_1".into(),
            "models/armor/leather_layer_2".into(),
            "models/armor/leather_layer_2_overlay".into(),
        ]
    };
    let mut entries = vec![
        Entry::stored("version.json", &version_json("9.9", 9999, true)),
        png("entity/armorstand/wood", 64, 64),
    ];
    entries.extend(armor.iter().map(|path| png(path, 64, 32)));
    let jar = dir.path().join("game.jar");
    std::fs::write(&jar, archive(&entries)).unwrap();
    GameFiles::open(&jar).unwrap()
}

fn properties(extra: &[(&str, &str)]) -> Vec<(String, String)> {
    let usual = [("x", "8"), ("y", "0"), ("z", "8"), ("yaw", "0")];
    extra
        .iter()
        .chain(&usual)
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn an_arm_at_a_pose_worked_out_by_hand() {
    let arm = main_part("right_arm").unwrap();
    assert_eq!(arm.pivot(false), [-5.0, 2.0, 0.0]);
    // The hand's end of the arm's axis: 10 below the pivot, at x -1 from it.
    let end = [-6.0, 12.0, 0.0];
    let posed = |text: &str| {
        Pose::of(text)
            .about("right_arm", arm.pivot(false))
            .apply(end)
    };
    let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-3);
    // A quarter turn about z takes down (+y) to -x and -x to up (-y).
    let p = posed("[0,0,0,0,0,0,0,0,0,0,0,90,0,0,0,0,0,0]");
    assert!(near(p, [-15.0, 1.0, 0.0]), "{p:?}");
    // About x -90 takes down to the front (-z).
    let p = posed("[0,0,0,0,0,0,0,0,0,-90,0,0,0,0,0,0,0,0]");
    assert!(near(p, [-6.0, 2.0, -10.0]), "{p:?}");
    // x first, then z: down goes to the front, where the turn about z leaves it.
    let p = posed("[0,0,0,0,0,0,0,0,0,-90,0,90,0,0,0,0,0,0]");
    assert!(near(p, [-5.0, 1.0, -10.0]), "{p:?}");
}

#[test]
fn a_stand_is_stood_and_turned_and_its_plate_is_not() {
    let dir = TempDir::new("stand");
    let files = game(&dir, false);
    let still = stand(&files, &properties(&[("base", "true")]));
    // The plate is 12 wide and 1 high.
    assert_eq!(span(&still, 1).0, 0.0);
    assert_eq!(span(&still, 0), (2.0, 14.0));
    // Without plate and arms, at a quarter turn the shoulders lie along z.
    let narrow = stand(&files, &properties(&[("yaw", "90")]));
    let (x, z) = (span(&narrow, 0), span(&narrow, 2));
    assert!(z.1 - z.0 > x.1 - x.0);
    let turned = stand(&files, &properties(&[("base", "true"), ("yaw", "45")]));
    assert_eq!(span(&turned, 0), span(&still, 0));
    let arms = stand(&files, &properties(&[("arms", "true")]));
    assert_eq!(arms.len(), stand(&files, &properties(&[])).len() + 12);
}

#[test]
fn armor_in_both_layouts() {
    for new in [false, true] {
        let dir = TempDir::new(if new { "armor-new" } else { "armor-old" });
        let files = game(&dir, new);
        let text = |id: &str| {
            let item = Item {
                id: id.to_owned(),
                map: None,
                colour: None,
                ..Item::default()
            };
            item.to_text()
        };
        let (helmet, legs) = (text("iron_helmet"), text("leather_leggings"));
        let list = [
            ("invisible", "true"),
            ("head", helmet.as_str()),
            ("legs", legs.as_str()),
        ];
        let quads = stand(&files, &properties(&list));
        // Two boxes of the helmet and three of the leggings.
        assert_eq!(quads.len(), 30, "new {new}");
        assert!(quads.iter().all(|q| files.texture(&q.face.image).is_ok()));
        let dyed = &quads[29].face.image;
        assert!(dyed.starts_with(items::PREFIX) && dyed.contains(":a06540;"));
    }
}

/// The tables against the measured faces, when they lie under `out/`.
#[test]
fn the_tables_give_the_measured_faces() {
    let Some(list) = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find_map(|dir| {
            std::fs::read_to_string(dir.join("out/v12/facts/run-26.4.1/shapes.tsv")).ok()
        })
    else {
        eprintln!("no measured list: skipped");
        return;
    };
    let layers = [
        ("main", tables::MAIN),
        ("helmet", tables::HELMET),
        ("chestplate", tables::CHESTPLATE),
        ("leggings", tables::LEGGINGS),
        ("boots", tables::BOOTS),
    ];
    let mut checked = 0;
    for (prefix, small) in [("armor_stand", false), ("armor_stand_small", true)] {
        for (name, cubes) in layers {
            let height = if name == "main" { 64.0 } else { 32.0 };
            let mine: Vec<[[f32; 5]; 4]> = cubes
                .iter()
                .flat_map(|c| c.sides(small))
                .map(|(corners, uvs)| {
                    std::array::from_fn(|i| {
                        let ([x, y, z], [u, v]) = (corners[i], uvs[i]);
                        [x, y, z, u / 64.0, v / height]
                    })
                })
                .collect();
            let layer = format!("{prefix}#{name}");
            for line in list.lines() {
                let fields: Vec<&str> = line.split('\t').collect();
                if fields[0] != layer || (name == "main" && fields[1] == "/head/hat") {
                    continue;
                }
                let theirs: [[f32; 5]; 4] = std::array::from_fn(|i| {
                    let mut numbers = fields[4 + i].split(' ').map(|n| n.parse().unwrap());
                    std::array::from_fn(|_| numbers.next().unwrap())
                });
                let found = mine.iter().any(|m| {
                    theirs
                        .iter()
                        .all(|t| m.iter().any(|p| (0..5).all(|k| (p[k] - t[k]).abs() < 1e-3)))
                });
                assert!(found, "{layer}: {line}");
                checked += 1;
            }
        }
    }
    println!("faces checked {checked}");
}
