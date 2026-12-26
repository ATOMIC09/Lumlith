//! The texture atlas of a world: every image its models use, packed once.

use std::collections::{BTreeMap, BTreeSet};

use blocks::atlas::pack_images;
pub use blocks::atlas::{PAD, WorldAtlas, level0_image, model_image_keys, models_image_keys};

use crate::packs::{PackStack, RgbaImage};

/// The first frame of an animated texture: the first entry of `frames` of the flipbook whose
/// `flipbook_texture` is `key`, else 0.
fn first_frame(stack: &PackStack, key: &str) -> u32 {
    stack
        .flipbooks
        .values()
        .find(|f| f.get("flipbook_texture").and_then(|v| v.as_str()) == Some(key))
        .and_then(|f| f.get("frames")?.as_array()?.first()?.as_u64())
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0)
}

/// Reads the image of `key` for the atlas: a strip (taller than wide) is cut to one square frame,
/// anything else is returned whole.
pub fn load_texture(stack: &PackStack, key: &str) -> Result<RgbaImage, String> {
    // A picture made for a block with data of its own is whole, never a strip of frames.
    if let Some(made) = stack.view.image(key) {
        return Ok(made);
    }
    let image = stack.image(key).map_err(|e| e.to_string())?;
    if image.width == 0 || image.height == 0 {
        return Err(format!("{key}: the image is empty"));
    }
    if image.height > image.width {
        let index = first_frame(stack, key);
        return image
            .frame(index)
            .ok_or_else(|| format!("{key}: frame {index} lies outside the strip"));
    }
    Ok(image)
}

/// Packs the images of `keys` into an atlas with [`PAD`] pixels of border; keys that cannot be
/// read are listed in `missing`.
pub fn build_atlas(stack: &PackStack, keys: &BTreeSet<String>) -> WorldAtlas {
    build_atlas_with(stack, keys, &BTreeMap::new())
}

/// Like [`build_atlas`], with the image of a key in `generated` taken from there.
pub fn build_atlas_with(
    stack: &PackStack,
    keys: &BTreeSet<String>,
    generated: &BTreeMap<String, RgbaImage>,
) -> WorldAtlas {
    pack_images(keys, &mut |key| match generated.get(key) {
        Some(img) => Ok(img.clone()),
        None => load_texture(stack, key),
    })
}
