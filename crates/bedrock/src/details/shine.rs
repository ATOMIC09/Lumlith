//! The shine of enchanted things, laid into made pictures of their own.

use blocks::glint::{Shine, enchanted};

use super::items::Images;
use super::{Details, Sources, short_name_of};
use crate::entities::Item;
use crate::packs::RgbaImage;

/// The grey glint picture and the colour over it. The game's own picture for what is worn is
/// mostly black, so armor takes the one of items too.
const GLINT: &str = "textures/misc/enchanted_item_glint";
const PURPLE: [u8; 3] = [0x80, 0x40, 0xCC];

/// How strong the shine of an item is.
const ITEM_STRENGTH: f32 = 1.5;

/// The items that shine without an enchantment.
const SHINING: [&str; 6] = [
    "enchanted_book",
    "enchanted_golden_apple",
    "nether_star",
    "experience_bottle",
    "written_book",
    "end_crystal",
];

/// Where an enchanted thing is pictured.
#[derive(Debug, Clone, Copy)]
pub(super) enum Of {
    /// An item, or the shape of one, whose picture is this many units wide.
    Item(u32),
    Armor,
}

/// The key and the picture of `image` with the shine; `None` when the item does not shine or the
/// packs have no glint picture.
pub(super) fn shone(
    item: &Item,
    of: Of,
    image: &RgbaImage,
    images: &mut Images,
    sources: &Sources<'_>,
    details: &mut Details,
) -> Option<(String, RgbaImage)> {
    if !item.enchanted && !SHINING.contains(&short_name_of(&item.name)) {
        return None;
    }
    let mut shine = match of {
        Of::Item(units) => Shine {
            strength: ITEM_STRENGTH,
            ..Shine::item(units)
        },
        Of::Armor => Shine::armor_by_item_glint(),
    };
    shine.tint = PURPLE;
    let made = enchanted(image, Some(images.get(GLINT, sources)?), shine);
    Some((details.image_key(made.clone()), made))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{no_blocks, sources_with};
    use super::*;
    use crate::font::tests::made_up;

    fn item(name: &str, enchanted: bool) -> Item {
        Item {
            name: format!("minecraft:{name}"),
            damage: 0,
            count: 1,
            block: None,
            map_id: None,
            custom_colour: None,
            trim: None,
            enchanted,
            cloth: None,
        }
    }

    #[test]
    fn only_what_shines_gets_a_made_picture() {
        let grey = |_: &str| {
            Some(RgbaImage {
                width: 1,
                height: 1,
                pixels: vec![100, 100, 100, 255],
            })
        };
        let own = RgbaImage {
            width: 1,
            height: 1,
            pixels: vec![10, 10, 10, 255],
        };
        let mut font = made_up();
        let sources = sources_with(&mut font, &grey, &no_blocks);
        let mut details = Details::default();
        let mut of = |item: &Item| {
            let images = &mut Images::default();
            shone(item, Of::Armor, &own, images, &sources, &mut details)
        };
        assert!(of(&item("stick", false)).is_none());
        assert!(of(&item("nether_star", false)).is_some());
        let (key, made) = of(&item("stick", true)).unwrap();
        // More blue than red: the grey glint is purple.
        assert!(made.pixels[2] > made.pixels[0] && made.pixels[0] > 10);
        assert_eq!(details.images[&key], made);
    }
}
