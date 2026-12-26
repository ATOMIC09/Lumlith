//! The picture of a filled map: its colours on the paper. The key is `lumlith:map/<number>`.

use std::io::Read;
use std::path::Path;

use blocks::image::RgbaImage;
use flate2::read::GzDecoder;

use crate::GameFiles;
use crate::items::resized;
use crate::nbt::{Tag, read_root};

/// The start of the keys of map pictures.
pub(crate) const PREFIX: &str = "lumlith:map/";
/// The blank paper of a map.
const PAPER: &str = "map/map_background";
/// Pixels along one side of a map.
const SIDE: u32 = 128;
/// The most bytes a map file is unpacked to.
const MOST: u64 = 1 << 22;
/// How bright the four shades of a colour are, of 255.
const SHADES: [u32; 4] = [180, 220, 255, 135];
/// The colours 1 to 61; colour 0 is clear.
const COLOURS: [u32; 61] = [
    0x7FB238, 0xF7E9A3, 0xC7C7C7, 0xFF0000, 0xA0A0FF, 0xA7A7A7, 0x007C00, 0xFFFFFF, 0xA4A8B8,
    0x976D4D, 0x707070, 0x4040FF, 0x8F7748, 0xFFFCF5, 0xD87F33, 0xB24CD8, 0x6699D8, 0xE5E533,
    0x7FCC19, 0xF27FA5, 0x4C4C4C, 0x999999, 0x4C7F99, 0x7F3FB2, 0x334CB2, 0x664C33, 0x667F33,
    0x993333, 0x191919, 0xFAEE4D, 0x5CDBD5, 0x4A80FF, 0x00D93A, 0x815631, 0x700200, 0xD1B1A1,
    0x9F5224, 0x95576C, 0x706C8A, 0xBA8524, 0x677535, 0xA04D4E, 0x392923, 0x876B62, 0x575C5C,
    0x7A4958, 0x4C3E5C, 0x4C3223, 0x4C522A, 0x8E3C2E, 0x251610, 0xBD3031, 0x943F61, 0x5C191D,
    0x167E86, 0x3A8E8C, 0x562C3E, 0x14B485, 0x646464, 0xD8AF93, 0x7FA796,
];

/// The colours of the map of this number, row by row from the north-west.
fn colours(folder: &Path, number: i32) -> Option<Vec<u8>> {
    // Both ways the game has named the files.
    let packed = [format!("map_{number}.dat"), format!("{number}.dat")]
        .iter()
        .find_map(|name| std::fs::read(folder.join(name)).ok())?;
    let mut bytes = Vec::new();
    GzDecoder::new(packed.as_slice())
        .take(MOST)
        .read_to_end(&mut bytes)
        .ok()?;
    let (_, root) = read_root(&bytes).ok()?;
    match root.get("data")?.get("colors")? {
        Tag::ByteArray(c) if c.len() == (SIDE * SIDE) as usize => Some(c.clone()),
        _ => None,
    }
}

/// True when a map can be pictured: the paper is there.
pub(crate) fn has_parts(files: &GameFiles) -> bool {
    files.has_texture(PAPER)
}

/// The picture of the key after [`PREFIX`]; a map without its file shows the paper alone.
pub(crate) fn picture(files: &GameFiles, spec: &str) -> Result<RgbaImage, String> {
    let number: i32 = spec.parse().map_err(|_| format!("{spec} is not a map"))?;
    let mut picture = resized(&files.texture(PAPER)?, SIDE, SIDE);
    let Some(found) = files.maps().and_then(|f| colours(f, number)) else {
        return Ok(picture);
    };
    for (pixel, byte) in picture.pixels.as_chunks_mut::<4>().0.iter_mut().zip(found) {
        let Some(&colour) = usize::from(byte / 4)
            .checked_sub(1)
            .and_then(|i| COLOURS.get(i))
        else {
            continue;
        };
        let [_, r, g, b] = colour.to_be_bytes();
        let shade = SHADES[usize::from(byte % 4)];
        let [r, g, b] = [r, g, b].map(|c| (u32::from(c) * shade / 255) as u8);
        *pixel = [r, g, b, 255];
    }
    Ok(picture)
}
