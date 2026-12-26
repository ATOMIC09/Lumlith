use std::io::Write;

use flate2::Compression;
use flate2::write::GzEncoder;

use super::*;
use crate::faces::normal_of;
use crate::items::tests::{game, span};
use crate::testing::TempDir;

fn properties(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn item(id: &str, map: Option<i32>) -> String {
    let id = id.to_owned();
    Item {
        id,
        map,
        colour: None,
        ..Item::default()
    }
    .to_text()
}

/// The front of the sheet of a flat item in a frame: the first face.
fn front(files: &GameFiles, facing: &str, rotation: &str) -> Quad {
    let apple = item("apple", None);
    let list = [("facing", facing), ("item", &apple), ("rotation", rotation)];
    frame(files, &properties(&list)).swap_remove(0)
}

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() < 1e-3)
}

#[test]
fn frames_in_six_directions() {
    let dir = TempDir::new("frames");
    let files = game(&dir);
    // The middle of the item's front: 1/16 from the wall, less half its thickness of 1/2.
    let out = 1.25;
    let cases = [
        ("north", [0.0, 0.0, -1.0], [8.0, 8.0, 16.0 - out]),
        ("south", [0.0, 0.0, 1.0], [8.0, 8.0, out]),
        ("east", [1.0, 0.0, 0.0], [out, 8.0, 8.0]),
        ("west", [-1.0, 0.0, 0.0], [16.0 - out, 8.0, 8.0]),
        ("up", [0.0, 1.0, 0.0], [8.0, out, 8.0]),
        ("down", [0.0, -1.0, 0.0], [8.0, 16.0 - out, 8.0]),
    ];
    for (facing, normal, middle) in cases {
        let q = front(&files, facing, "0");
        assert!(near(normal_of(&q.corners), normal), "{facing}");
        let have = std::array::from_fn(|k| q.corners.iter().map(|c| c[k]).sum::<f32>() / 4.0);
        assert!(near(have, middle), "{facing}: {have:?}");
    }
    // On the floor the top of the picture points north, at the ceiling south.
    let top = |q: Quad| q.corners[0][2] + q.corners[1][2] - q.corners[2][2] - q.corners[3][2];
    assert!(top(front(&files, "up", "0")) < 0.0);
    assert!(top(front(&files, "down", "0")) > 0.0);
}

#[test]
fn items_turn_by_eighths_and_maps_by_quarters() {
    let dir = TempDir::new("turns");
    let files = game(&dir);
    // Seen from the south, the right is +x: after two steps the top is there.
    let q = front(&files, "south", "2");
    assert!(near(q.corners[0], [12.0, 12.0, 1.25]));
    assert!(near(q.corners[1], [12.0, 4.0, 1.25]));
    let odd = front(&files, "south", "1");
    let r = 4.0 * 2.0_f32.sqrt();
    assert!(near(odd.corners[0], [8.0, 8.0 + r, 1.25]));

    let text = item("filled_map", Some(1));
    let map = |rotation: &str| {
        let list = [
            ("facing", "south"),
            ("invisible", "true"),
            ("item", &text),
            ("rotation", rotation),
        ];
        frame(&files, &properties(&list))
    };
    // This game has no paper, so nothing is drawn.
    assert!(map("0").is_empty());
}

/// A map file: the colours in `data.colors` of a packed root.
fn map_file(colours: &[u8]) -> Vec<u8> {
    let mut bytes = vec![10, 0, 0, 10, 0, 4];
    bytes.extend(b"data");
    bytes.extend([7, 0, 6]);
    bytes.extend(b"colors");
    bytes.extend((colours.len() as u32).to_be_bytes());
    bytes.extend(colours);
    bytes.extend([0, 0]);
    let mut packer = GzEncoder::new(Vec::new(), Compression::default());
    packer.write_all(&bytes).unwrap();
    packer.finish().unwrap()
}

#[test]
fn a_map_of_our_own() {
    let dir = TempDir::new("maps");
    let files = map_game(&dir);
    let mut colours = vec![0u8; 128 * 128];
    // Colour 1 in shade 2 (the colour itself), colour 8 in shade 0, and one that is none.
    colours[1] = 4 + 2;
    colours[128] = 8 * 4;
    colours[2] = 255;
    std::fs::write(dir.path().join("map_3.dat"), map_file(&colours)).unwrap();
    let files = files.with_maps(Some(dir.path().to_owned()));
    let picture = files.texture("lumlith:map/3").unwrap();
    assert_eq!((picture.width, picture.height), (128, 128));
    let at = |x: usize, y: usize| picture.pixels[(y * 128 + x) * 4..][..4].to_vec();
    assert_eq!(at(0, 0), [1, 2, 3, 255]);
    assert_eq!(at(1, 0), [0x7F, 0xB2, 0x38, 255]);
    assert_eq!(at(2, 0), [1, 2, 3, 255]);
    assert_eq!(at(0, 1), [180, 180, 180, 255]);
    let blank = files.texture("lumlith:map/4").unwrap();
    assert_eq!(blank.pixels[4..8], [1, 2, 3, 255]);

    // The map covers the whole face, a sixteenth before the wall.
    let text = item("filled_map", Some(3));
    let map = |rotation: &str| {
        let list = [("facing", "south"), ("item", &text), ("rotation", rotation)];
        let mut quads = frame(&files, &properties(&list));
        quads.pop().unwrap()
    };
    let flat = map("0");
    assert_eq!(flat.face.image, "lumlith:map/3");
    assert!(near(flat.corners[0], [0.0, 16.0, 1.0]));
    assert!(near(flat.corners[2], [16.0, 0.0, 1.0]));
    assert!(near(map("1").corners[0], [16.0, 16.0, 1.0]));
    assert!(near(map("2").corners[0], [16.0, 0.0, 1.0]));
    assert!(near(map("4").corners[0], flat.corners[0]));
}

/// A game with the paper of maps and a painting of 4 x 3.
fn map_game(dir: &TempDir) -> GameFiles {
    use crate::testing::{Entry, archive, rgba_png, version_json};
    let png = |path: &str, width: u32, height: u32| {
        let name = format!("assets/minecraft/textures/{path}.png");
        let pixels = vec![[1, 2, 3, 255]; (width * height) as usize];
        Entry::stored(&name, &rgba_png(width, height, &pixels))
    };
    let entries = [
        Entry::stored("version.json", &version_json("9.9", 9999, true)),
        png("map/map_background", 64, 64),
        png("painting/big", 64, 48),
        png("painting/back", 16, 16),
        png("painting/tall", 16, 32),
    ];
    let jar = dir.path().join("maps.jar");
    std::fs::write(&jar, archive(&entries)).unwrap();
    GameFiles::open(&jar).unwrap()
}

#[test]
fn a_painting_of_four_by_three() {
    let dir = TempDir::new("painting");
    let files = map_game(&dir);
    let list = [
        ("facing", "south"),
        ("variant", "big"),
        ("x", "0"),
        ("y", "8"),
        ("z", "1"),
    ];
    let quads = painting(&files, &properties(&list));
    assert_eq!(span(&quads, 0), (-32.0, 32.0));
    assert_eq!(span(&quads, 1), (-16.0, 32.0));
    assert_eq!(span(&quads, 2), (0.0, 1.0));
    let front: Vec<_> = quads
        .iter()
        .filter(|q| q.face.image == "painting/big")
        .collect();
    assert_eq!(front.len(), 1);
    assert!(near(normal_of(&front[0].corners), [0.0, 0.0, 1.0]));
}

#[test]
fn a_shelf_holds_its_items_in_thirds() {
    let dir = TempDir::new("shelf");
    let files = game(&dir);
    let one = |id: &str| {
        Some(Item {
            id: id.to_owned(),
            map: None,
            colour: None,
            ..Item::default()
        })
    };
    let state = BlockState::new("minecraft:oak_shelf", Vec::new());
    let middle = |quads: &[Quad]| [0, 1, 2].map(|k| (span(quads, k).0 + span(quads, k).1) / 2.0);
    // It looks north, so the left seen from the front is +x.
    let left = shelf(&files, &state, &[one("stone"), None, None], false);
    assert!(near(middle(&left), [8.0 + 16.0 / 3.0, 8.0, 11.0]));
    assert_eq!(span(&left, 1), (6.0, 10.0));
    let low = shelf(&files, &state, &[None, None, one("apple")], true);
    assert!(near(middle(&low), [8.0 - 16.0 / 3.0, 6.0, 11.0]));
    // The front of a flat item looks out of the shelf.
    assert!(near(normal_of(&low[0].corners), [0.0, 0.0, -1.0]));
}

#[test]
fn a_tall_painting_is_shown_from_a_square_picture() {
    let dir = TempDir::new("tall");
    let files = map_game(&dir);
    let list = [
        ("facing", "south"),
        ("variant", "tall"),
        ("x", "8"),
        ("y", "0"),
        ("z", "1"),
    ];
    let quads = painting(&files, &properties(&list));
    let front = quads
        .iter()
        .find(|q| q.face.image != "painting/back")
        .unwrap();
    assert_eq!(front.face.image, "lumlith:square/painting/tall");
    assert_eq!(front.uvs[2], [8.0, 16.0]);
    let picture = files.texture(&front.face.image).unwrap();
    assert_eq!((picture.width, picture.height), (32, 32));
    assert_eq!(picture.pixels[16 * 4 - 4..16 * 4], [1, 2, 3, 255]);
    assert_eq!(picture.pixels[16 * 4..16 * 4 + 4], [0; 4]);
}
