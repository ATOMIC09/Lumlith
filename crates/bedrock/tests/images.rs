//! Decodes the game's block images when `CHUNKRAY_PACKS` is set.

use std::path::PathBuf;

use bedrock::packs::{PackStack, RgbaImage, decode_image, read_pack_file};

fn packs_dir() -> Option<PathBuf> {
    match std::env::var_os("CHUNKRAY_PACKS") {
        Some(dir) => Some(PathBuf::from(dir)),
        None => {
            eprintln!("CHUNKRAY_PACKS is not set; skipping");
            None
        }
    }
}

#[test]
fn every_block_image_decodes() {
    let Some(dir) = packs_dir() else {
        return;
    };
    let stack = PackStack::open(&dir).unwrap();
    let report = stack.decode_block_images();
    println!("{report:?}");
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    // Lower bounds: facts about the installed game. Measured with game 1.26.70: decoded 2636,
    // small 2412, larger squares 42, strips 174, other 8.
    assert!(report.decoded >= 2636);
    assert!(report.small >= 2412);
    assert!(report.larger_squares >= 42);
    // Measured on the installed game. The eight "other" images are the conduit ones: 24 x 12
    // and 32 x 16 (wider than tall) and 8 x 8, so the strips are fewer than first counted.
    assert!(report.strips >= 174);
    assert!(report.other >= 8);

    // A strip cuts into square frames.
    let strip = stack.image("textures/blocks/water_still_grey").unwrap();
    assert!(strip.height > strip.width);
    let frame = strip.frame(0).unwrap();
    assert_eq!((frame.width, frame.height), (strip.width, strip.width));
    assert!(strip.frame(strip.height / strip.width).is_none());
}

/// The RGB bytes of an image (alpha dropped).
fn rgb(image: &RgbaImage) -> Vec<u8> {
    image
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect()
}

#[test]
fn tga_rows_are_in_the_right_order() {
    let Some(dir) = packs_dir() else {
        return;
    };
    // The same face in two packs: a PNG (top row first) and a TGA (bottom-left origin).
    // Alpha differs on purpose, so only RGB is compared.
    let png = read_pack_file(&dir, "vanilla", "textures/blocks/grass_side_snowed.png").unwrap();
    let tga = read_pack_file(
        &dir,
        "vanilla_1.21.90",
        "textures/blocks/grass_side_snowed.tga",
    )
    .unwrap();
    let png = decode_image(&png, "png").unwrap();
    let tga = decode_image(&tga, "tga").unwrap();
    assert_eq!((png.width, png.height), (16, 16));
    assert_eq!((tga.width, tga.height), (16, 16));
    assert_eq!(rgb(&png), rgb(&tga));

    // The check can fail: with the rows reversed the colours no longer match.
    let row = 16 * 4;
    let mut flipped = tga.clone();
    flipped.pixels = tga
        .pixels
        .chunks_exact(row)
        .rev()
        .flatten()
        .copied()
        .collect();
    assert_ne!(rgb(&png), rgb(&flipped));

    // The stack's winner is that TGA.
    let winner = stack_image(&dir, "textures/blocks/grass_side_snowed");
    assert_eq!(winner, tga);
}

fn stack_image(dir: &std::path::Path, key: &str) -> RgbaImage {
    PackStack::open(dir).unwrap().image(key).unwrap()
}
