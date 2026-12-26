//! The made pictures of enchanted things: the key of such a picture is [`PREFIX`], what it is,
//! a `/` and the key of the picture without the shine.

use blocks::glint::{Shine, enchanted};
use blocks::image::RgbaImage;

use crate::GameFiles;

/// The start of the keys of pictures with the shine.
pub(crate) const PREFIX: &str = "lumlith:shine/";

/// How strong the shine of an item is with a purple glint picture and with a grey one, which the
/// colour darkens.
const STRENGTH: f32 = 0.9;
const GREY_STRENGTH: f32 = 1.5;

/// The colour of a glint picture that has none of its own.
const PURPLE: [u8; 3] = [0x80, 0x40, 0xCC];

fn grey(image: &RgbaImage) -> bool {
    let mut pixels = image.pixels.as_chunks::<4>().0.iter();
    pixels.all(|&[r, g, b, _]| r == g && g == b)
}

/// What a picture is of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Of {
    /// An item, or the shape of one, whose picture is this many units wide.
    Item(u32),
    Armor,
}

/// The glint picture of the game for it; older games have one for both.
fn glint(files: &GameFiles, armor: bool) -> Option<&'static str> {
    let names: &[&str] = if armor {
        &[
            "misc/enchanted_glint_armor",
            "misc/enchanted_glint_entity",
            "misc/enchanted_item_glint",
        ]
    } else {
        &["misc/enchanted_glint_item", "misc/enchanted_item_glint"]
    };
    names.iter().copied().find(|n| files.has_texture(n))
}

/// The key of the picture of `inner` with the shine; `inner` itself when the game has no glint.
pub(crate) fn key(files: &GameFiles, of: Of, inner: &str) -> String {
    if glint(files, of == Of::Armor).is_none() {
        return inner.to_owned();
    }
    match of {
        Of::Item(units) => format!("{PREFIX}{units}/{inner}"),
        Of::Armor => format!("{PREFIX}armor/{inner}"),
    }
}

/// The key without the shine, in what follows [`PREFIX`].
pub(crate) fn inner(spec: &str) -> &str {
    spec.split_once('/').map_or(spec, |(_, inner)| inner)
}

/// The picture of the key after [`PREFIX`].
pub(crate) fn picture(files: &GameFiles, spec: &str) -> Result<RgbaImage, String> {
    let (of, inner) = spec.split_once('/').ok_or("no picture to shine")?;
    let armor = of == "armor";
    let name = glint(files, armor);
    // Newer games have a glint picture of their own for what is worn.
    let dark = name.is_some_and(|n| n.ends_with("_armor") || n.ends_with("_entity"));
    let mut shine = match armor {
        true if dark => Shine::armor(),
        true => Shine::armor_by_item_glint(),
        false => Shine {
            strength: STRENGTH,
            ..Shine::item(of.parse().map_err(|_| "no size of a shine")?)
        },
    };
    let glint = name.and_then(|key| files.image(key).ok());
    // Some games have a grey picture and colour it themselves.
    if glint.as_ref().is_some_and(grey) {
        shine.tint = PURPLE;
        if !armor {
            shine.strength = GREY_STRENGTH;
        }
    }
    Ok(enchanted(&files.texture(inner)?, glint.as_ref(), shine))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Entry, TempDir, archive, rgba_png, version_json};

    fn game(dir: &TempDir, glint: &[&str]) -> GameFiles {
        let png = |name: &str| {
            let path = format!("assets/minecraft/textures/{name}.png");
            Entry::stored(
                &path,
                &rgba_png(2, 1, &[[9, 9, 9, 0], [100, 100, 100, 255]]),
            )
        };
        let mut entries = vec![
            Entry::stored("version.json", &version_json("9.9", 9999, true)),
            png("item/apple"),
        ];
        entries.extend(glint.iter().map(|name| png(name)));
        let jar = dir.path().join("game.jar");
        std::fs::write(&jar, archive(&entries)).unwrap();
        GameFiles::open(&jar).unwrap()
    }

    #[test]
    fn the_made_picture_of_an_item_and_of_armor() {
        let dir = TempDir::new("shine");
        let files = game(&dir, &["misc/enchanted_item_glint"]);
        for of in [Of::Item(16), Of::Armor] {
            let made = key(&files, of, "item/apple");
            assert!(made.starts_with(PREFIX) && files.has_texture(&made));
            let picture = files.texture(&made).unwrap();
            assert_eq!((picture.width, picture.height), (8, 4));
            assert_eq!(picture.pixels[..4], [9, 9, 9, 0]);
        }
        let dir = TempDir::new("shine-none");
        let files = game(&dir, &[]);
        assert_eq!(key(&files, Of::Armor, "item/apple"), "item/apple");
    }
}
