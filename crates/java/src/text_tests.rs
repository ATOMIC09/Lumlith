use std::path::Path;

use super::*;
use crate::testing::{Entry, TempDir, archive, rgba_png, version_json};

const INK: [u8; 4] = [255; 4];
const CLEAR: [u8; 4] = [0; 4];
/// A hash of the right form for a made-up asset.
const ZIP: &str = "ab00000000000000000000000000000000000001";
const UNIFONT: &str = "cd00000000000000000000000000000000000002";

/// Two cells of 8 x 8: `A` fills four columns, `B` one.
fn small_picture() -> Vec<u8> {
    let pixels: Vec<[u8; 4]> = (0..16 * 8)
        .map(|i| {
            let x = i % 16;
            if x < 4 || x == 8 { INK } else { CLEAR }
        })
        .collect();
    rgba_png(16, 8, &pixels)
}

fn put(game: &Path, path: &str, bytes: &[u8]) {
    let path = game.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// A game whose wide font lies among the launcher's assets when `unifont` says so.
fn game(dir: &TempDir, unifont: bool) -> GameFiles {
    let default = br#"{"providers":[
        {"type":"space","advances":{" ":4}},
        {"type":"bitmap","file":"minecraft:font/small.png","ascent":7,"chars":["AB"]},
        {"type":"bitmap","file":"minecraft:font/small.png","height":4,"ascent":7,"chars":["ab"]},
        {"type":"reference","id":"minecraft:include/unifont"}]}"#;
    let entries = [
        Entry::stored("version.json", &version_json("t", 4000, true)),
        Entry::stored("assets/minecraft/font/default.json", default),
        Entry::stored(
            "assets/minecraft/font/include/unifont.json",
            br#"{"providers":[]}"#,
        ),
        Entry::stored("assets/minecraft/textures/font/small.png", &small_picture()),
    ];
    let game = dir.path();
    put(game, "versions/t/t.jar", &archive(&entries));
    put(game, "versions/t/t.json", br#"{"assetIndex":{"id":"i"}}"#);
    if unifont {
        let index = format!(
            r#"{{"objects":{{"minecraft/font/include/unifont.json":{{"hash":"{UNIFONT}"}},
                "minecraft/font/unifont.zip":{{"hash":"{ZIP}"}}}}}}"#
        );
        put(game, "assets/indexes/i.json", index.as_bytes());
        // With the commas before closing brackets that the game lets pass.
        let providers = br#"{"providers":[
            {"type":"unihex","hex_file":"minecraft:font/jp.zip","filter":{"jp":true}},
            {"type":"unihex","hex_file":"minecraft:font/unifont.zip","size_overrides":[
                {"__ranges":["x",],"from":"r","to":"s","left":0,"right":5},]}]}"#;
        put(game, &format!("assets/objects/cd/{UNIFONT}"), providers);
        // `q`: 8 wide, columns 1 to 3; U+0E01: 16 wide, columns 0 to 15; `r` as `q`.
        let narrow = "70".repeat(16);
        let wide = "8001".repeat(16);
        let hex = format!("0071:{narrow}\n0E01:{wide}\n0072:{narrow}\n");
        let zip = archive(&[Entry::deflated("all.hex", hex.as_bytes())]);
        put(game, &format!("assets/objects/ab/{ZIP}"), &zip);
    }
    GameFiles::open(&game.join("versions/t/t.jar")).unwrap()
}

fn run(text: &str) -> Run {
    Run {
        text: text.to_owned(),
        ..Run::default()
    }
}

fn side(lines: [Run; 4]) -> Side {
    Side {
        lines: lines.map(|r| vec![r]),
        ..Side::default()
    }
}

fn one(line: Run) -> Side {
    side([line, run(""), run(""), run("")])
}

fn pixel(image: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
    let at = (y * image.width + x) as usize * 4;
    image.pixels[at..at + 4].try_into().unwrap()
}

/// The columns with something in the rows of `rows`.
fn inked(image: &RgbaImage, rows: std::ops::Range<u32>) -> Vec<u32> {
    (0..image.width)
        .filter(|&x| rows.clone().any(|y| pixel(image, x, y)[3] > 0))
        .collect()
}

fn ends(image: &RgbaImage, rows: std::ops::Range<u32>) -> (u32, u32) {
    let columns = inked(image, rows);
    (columns[0], columns[columns.len() - 1])
}

#[test]
fn widths_of_characters() {
    let dir = TempDir::new("text-widths");
    let files = game(&dir, false);
    let advance = |c| files.font().glyph(&files, c).advance;
    assert_eq!(advance('A'), 5.0);
    assert_eq!(advance('B'), 2.0);
    assert_eq!(advance(' '), 4.0);
    // Cells of 8 rows drawn 4 high.
    assert_eq!(advance('a'), 3.0);
    // Nobody has it.
    assert_eq!(advance('Z'), 6.0);
}

#[test]
fn lines_are_centred_and_apart() {
    let dir = TempDir::new("text-centre");
    let files = game(&dir, false);
    let image = draw(&files, Board::Sign, &side(["AA", "B", "", "A"].map(run)));
    assert_eq!((image.width, image.height), (98, 48));
    // 10 wide around column 49, the dots ending one column before the pen's last step.
    assert_eq!(ends(&image, 4..12), (44, 52));
    assert_eq!(ends(&image, 14..22), (48, 48));
    assert_eq!(inked(&image, 24..34), [0u32; 0]);
    assert_eq!(ends(&image, 34..42), (47, 50));
    assert_eq!(pixel(&image, 44, 3)[3], 0);
    let hanging = draw(&files, Board::Hanging, &side(["A", "A", "", ""].map(run)));
    assert_eq!((hanging.width, hanging.height), (68, 44));
    assert_eq!(pixel(&hanging, 32, 13)[3], 255);
}

#[test]
fn long_lines_are_cut() {
    let dir = TempDir::new("text-cut");
    let files = game(&dir, false);
    // 18 of 5 pixels are 90.
    let image = draw(&files, Board::Sign, &one(run(&"A".repeat(30))));
    assert_eq!(ends(&image, 4..12), (4, 92));
    let image = draw(&files, Board::Hanging, &one(run(&"A".repeat(30))));
    assert_eq!(ends(&image, 4..12), (4, 62));
    // Cut before the word that does not fit: 10 `A` are left, 50 wide.
    let words = format!("{} {}", "A".repeat(10), "A".repeat(10));
    let image = draw(&files, Board::Sign, &one(run(&words)));
    assert_eq!(ends(&image, 4..12), (24, 72));
}

#[test]
fn styles() {
    let dir = TempDir::new("text-styles");
    let files = game(&dir, false);
    let styled = |change: fn(&mut Run)| {
        let mut line = run("BB");
        change(&mut line);
        draw(&files, Board::Sign, &one(line))
    };
    assert_eq!(inked(&styled(|_| {}), 4..12), [47, 49]);
    // Each is drawn twice and a pixel wider.
    let bold = styled(|r| r.bold = true);
    assert_eq!(inked(&bold, 4..12), [46, 47, 49, 50]);
    let italic = styled(|r| r.italic = true);
    assert_eq!(inked(&italic, 4..5), [49, 51]);
    assert_eq!(inked(&italic, 11..12), [47, 49]);
    let under = styled(|r| r.underlined = true);
    assert_eq!(inked(&under, 12..13), [47, 48, 49, 50]);
    let struck = styled(|r| r.strikethrough = true);
    assert_eq!(inked(&struck, 7..8), [47, 48, 49, 50]);
}

#[test]
fn colours_of_dyes_glow_and_runs() {
    let mut red = Side {
        colour: "red".to_owned(),
        ..Side::default()
    };
    let plain = run("A");
    let own = Run {
        colour: Some("#102030".to_owned()),
        ..run("A")
    };
    assert_eq!(colours(&red, &plain), ([102, 0, 0], None));
    assert_eq!(colours(&red, &own), ([16, 32, 48], None));
    red.glowing = true;
    assert_eq!(colours(&red, &plain), ([255, 0, 0], Some([102, 0, 0])));
    let black = Side {
        glowing: true,
        ..Side::default()
    };
    assert_eq!(colours(&black, &plain), ([0; 3], Some(BLACK_OUTLINE)));

    let dir = TempDir::new("text-glow");
    let files = game(&dir, false);
    let side = Side {
        lines: [vec![run("B")], vec![], vec![], vec![]],
        ..black
    };
    let image = draw(&files, Board::Sign, &side);
    assert_eq!(inked(&image, 4..12), [47, 48, 49]);
    assert_eq!(pixel(&image, 48, 4), [0, 0, 0, 255]);
    assert_eq!(pixel(&image, 47, 3), [0xF0, 0xEB, 0xCC, 255]);
}

#[test]
fn the_wide_font_from_the_assets() {
    let dir = TempDir::new("text-unihex");
    let files = game(&dir, true);
    let glyph = |c| files.font().glyph(&files, c);
    let q = glyph('q');
    assert_eq!((q.columns, q.rows, q.advance, q.fine), (3, 16, 2.5, true));
    assert_eq!(glyph('\u{e01}').advance, 9.0);
    // The provider's own columns.
    assert_eq!((glyph('r').columns, glyph('r').advance), (6, 4.0));
    assert_eq!(glyph('Z'), glyph('\u{3042}'));
    assert!(!glyph('Z').fine);
    // The bitmap comes first.
    assert_eq!(glyph('A').advance, 5.0);
    // Two pixels for one of the font, and only then.
    let image = draw(&files, Board::Sign, &one(run("q")));
    assert_eq!((image.width, image.height), (196, 96));
    assert_eq!(ends(&image, 8..24), (96, 98));
}

#[test]
fn without_the_wide_font_there_is_a_box() {
    let dir = TempDir::new("text-no-unihex");
    let files = game(&dir, false);
    let image = draw(&files, Board::Sign, &one(run("q")));
    assert_eq!((image.width, image.height), (98, 48));
    assert_eq!(ends(&image, 4..12), (46, 50));
    assert_eq!(pixel(&image, 48, 7)[3], 0);
}

#[test]
fn a_key_makes_its_picture() {
    let dir = TempDir::new("text-key");
    let files = game(&dir, false);
    // Characters that other keys give a meaning.
    let side = one(run("A+B/:"));
    let key = key(Board::Hanging, &side);
    assert!(files.has_texture(&key));
    assert_eq!(
        files.texture(&key).unwrap(),
        draw(&files, Board::Hanging, &side)
    );
    assert!(files.texture("lumlith:text/nothing").is_err());
    assert!(says(&side));
    assert!(!says(&Side::default()));
    assert!(!says(&one(run("  "))));
}

/// A font as before 1.19: no space is named, and the wide letters are pages of pictures.
#[test]
fn the_pages_of_pictures_and_the_space_of_an_older_game() {
    let dir = TempDir::new("font-pages");
    let default = br#"{"providers":[
        {"type":"bitmap","file":"minecraft:font/small.png","ascent":7,"chars":["A "]},
        {"type":"legacy_unicode","sizes":"minecraft:font/glyph_sizes.bin",
         "template":"minecraft:font/unicode_page_%s.png"}]}"#;
    // U+0E01 uses the columns 2 to 5; U+0E02 has no columns and U+0F00 no page.
    let mut sizes = vec![0u8; 0x1_0000];
    (sizes[0x0E01], sizes[0x0F00]) = (0x25, 0x25);
    // Its cell is the second of the first row; one dot at its column 3 and row 4.
    let mut page = vec![CLEAR; 256 * 256];
    page[4 * 256 + 16 + 3] = INK;
    let entries = [
        Entry::stored("version.json", &version_json("t", 2000, true)),
        Entry::stored("assets/minecraft/font/default.json", default),
        Entry::stored("assets/minecraft/font/glyph_sizes.bin", &sizes),
        Entry::stored("assets/minecraft/textures/font/small.png", &small_picture()),
        Entry::deflated(
            "assets/minecraft/textures/font/unicode_page_0e.png",
            &rgba_png(256, 256, &page),
        ),
    ];
    let jar = dir.path().join("game.jar");
    std::fs::write(&jar, archive(&entries)).unwrap();
    let files = GameFiles::open(&jar).unwrap();
    let glyph = |c| files.font().glyph(&files, c);
    let wide = glyph('\u{e01}');
    assert_eq!((wide.columns, wide.rows, wide.advance), (4, 16, 3.0));
    assert!(wide.fine && wide.at(0.5, 2.0) && !wide.at(0.0, 2.0));
    assert_eq!(glyph(' ').advance, 4.0);
    let unknown = glyph('?');
    assert_eq!(glyph('\u{e02}'), unknown);
    assert_eq!(glyph('\u{f00}'), unknown);
}
