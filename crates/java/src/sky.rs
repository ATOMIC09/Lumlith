//! The pictures of the sky and the fog of the Nether.

use blocks::image::RgbaImage;
use serde_json::Value;

use crate::biomes::id_of;
use crate::files::GameFiles;
use crate::tints::{BIOME_DIR, colour};

/// The biomes of the Nether, with the fog the game gives them.
const NETHER: [(&str, [u8; 3]); 5] = [
    ("nether_wastes", [0x33, 0x08, 0x08]),
    ("soul_sand_valley", [0x1B, 0x47, 0x45]),
    ("crimson_forest", [0x33, 0x03, 0x03]),
    ("warped_forest", [0x1A, 0x05, 0x1A]),
    ("basalt_deltas", [0x68, 0x5F, 0x70]),
];

/// A square picture of the sky, `None` if the game has none of this name.
fn square(game: &GameFiles, name: &str) -> Option<RgbaImage> {
    let image = game.image(&format!("environment/{name}")).ok()?;
    (image.width == image.height).then_some(image)
}

/// The sun.
pub fn sun(game: &GameFiles) -> Option<RgbaImage> {
    square(game, "celestial/sun").or_else(|| square(game, "sun"))
}

/// The full moon; older versions have all phases on one picture, four across and two down.
pub fn full_moon(game: &GameFiles) -> Option<RgbaImage> {
    if let Some(moon) = square(game, "celestial/moon/full_moon") {
        return Some(moon);
    }
    let phases = game.image("environment/moon_phases").ok()?;
    let side = phases.width / 4;
    if side == 0 || phases.height != side * 2 {
        return None;
    }
    // The full moon is the first one, at the top left.
    let row = phases.width as usize * 4;
    let pixels = phases
        .pixels
        .chunks_exact(row)
        .take(side as usize)
        .flat_map(|line| &line[..side as usize * 4])
        .copied()
        .collect();
    Some(RgbaImage {
        width: side,
        height: side,
        pixels,
    })
}

/// The clouds, seen from above.
pub fn clouds(game: &GameFiles) -> Option<RgbaImage> {
    square(game, "clouds")
}

/// The sky of the End.
pub fn end_sky(game: &GameFiles) -> Option<RgbaImage> {
    square(game, "end_sky")
}

/// The flash of the End, which only newer versions have.
pub fn end_flash(game: &GameFiles) -> Option<RgbaImage> {
    square(game, "celestial/end_flash")
}

/// The fog colour of a biome file, in the older or the newer place.
fn fog(json: &Value) -> Option<[u8; 3]> {
    if let Some(old) = json["effects"].get("fog_color") {
        return colour(old);
    }
    let new = json["attributes"].get("minecraft:visual/fog_color")?;
    // The newer value may be wrapped in an object that says how to apply it.
    colour(
        new.get("argument")
            .or_else(|| new.get("value"))
            .unwrap_or(new),
    )
}

/// The ids and fog colours of the biomes of the Nether.
pub fn nether_fogs(game: &GameFiles) -> Vec<(i32, [u8; 3])> {
    NETHER
        .iter()
        .map(|&(name, usual)| {
            let json = game.json(&format!("{BIOME_DIR}{name}.json")).ok();
            let found = json.as_ref().and_then(fog);
            (i32::from(id_of(name)), found.unwrap_or(usual))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Entry, TempDir, archive, rgba_png, version_json};

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    fn picture(name: &str, width: u32, height: u32, pixels: &[[u8; 4]]) -> Entry {
        let path = format!("assets/minecraft/textures/environment/{name}.png");
        Entry::deflated(&path, &rgba_png(width, height, pixels))
    }

    fn game(dir: &TempDir, mut entries: Vec<Entry>) -> GameFiles {
        entries.push(Entry::stored(
            "version.json",
            &version_json("9.9", 9999, true),
        ));
        let jar = dir.path().join("game.jar");
        std::fs::write(&jar, archive(&entries)).unwrap();
        GameFiles::open(&jar).unwrap()
    }

    #[test]
    fn the_old_layout() {
        let dir = TempDir::new("old-sky");
        // Eight phases of 2 x 2; only the first one is red.
        let phases: Vec<[u8; 4]> = (0..32)
            .map(|i| if i % 8 < 2 && i < 16 { RED } else { BLUE })
            .collect();
        let game = game(
            &dir,
            vec![
                picture("sun", 2, 2, &[RED; 4]),
                picture("moon_phases", 8, 4, &phases),
                picture("clouds", 2, 2, &[BLUE; 4]),
                picture("end_sky", 2, 1, &[BLUE; 2]),
            ],
        );
        assert_eq!(sun(&game).unwrap().pixels, [RED; 4].concat());
        let moon = full_moon(&game).unwrap();
        assert_eq!((moon.width, moon.height), (2, 2));
        assert_eq!(moon.pixels, [RED; 4].concat());
        assert!(clouds(&game).is_some());
        // Not square, and not there.
        assert!(end_sky(&game).is_none());
        assert!(end_flash(&game).is_none());
    }

    #[test]
    fn the_new_layout() {
        let dir = TempDir::new("new-sky");
        let game = game(
            &dir,
            vec![
                picture("celestial/sun", 1, 1, &[RED]),
                picture("celestial/moon/full_moon", 1, 1, &[BLUE]),
                picture("celestial/end_flash", 1, 1, &[RED]),
                picture("clouds", 1, 1, &[BLUE]),
                picture("end_sky", 1, 1, &[BLUE]),
            ],
        );
        assert_eq!(sun(&game).unwrap().pixels, RED);
        assert_eq!(full_moon(&game).unwrap().pixels, BLUE);
        assert_eq!(end_flash(&game).unwrap().pixels, RED);
        assert!(clouds(&game).is_some() && end_sky(&game).is_some());
    }

    #[test]
    fn fog_of_old_and_new_files() {
        let dir = TempDir::new("fog");
        let biome = |name: &str, text: &str| {
            Entry::stored(&format!("{BIOME_DIR}{name}.json"), text.as_bytes())
        };
        let game = game(
            &dir,
            vec![
                biome("nether_wastes", r#"{"effects":{"fog_color":66051}}"#),
                biome(
                    "soul_sand_valley",
                    r##"{"effects":{},"attributes":{"minecraft:visual/fog_color":"#040506"}}"##,
                ),
                biome(
                    "crimson_forest",
                    r##"{"attributes":{"minecraft:visual/fog_color":{"argument":"#070809"}}}"##,
                ),
                biome(
                    "warped_forest",
                    r##"{"attributes":{"minecraft:visual/fog_color":{"value":"#0a0b0c"}}}"##,
                ),
            ],
        );
        let fogs = nether_fogs(&game);
        let colours: Vec<[u8; 3]> = fogs.iter().map(|f| f.1).collect();
        assert_eq!(
            colours,
            [[1, 2, 3], [4, 5, 6], [7, 8, 9], [10, 11, 12], NETHER[4].1]
        );
        assert_eq!(fogs[0].0, i32::from(id_of("nether_wastes")));
    }
}
