//! The texture atlas of a world: every image its models use, packed once.

use std::collections::{BTreeMap, BTreeSet};

use blocks::atlas::{Atlas, AtlasBuilder};
use blocks::{ModelId, Registry};

use crate::packs::{PackStack, RgbaImage};

/// The border, in pixels, around every image of the atlas.
pub const PAD: u32 = 4;

/// An atlas and the keys that could not be added to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldAtlas {
    /// The atlas of the textures that were read.
    pub atlas: Atlas,
    /// The keys that could not be read or decoded, sorted.
    pub missing: Vec<String>,
}

/// Every distinct non-empty face image key used by the models in `registry`, sorted.
pub fn model_image_keys(registry: &Registry) -> BTreeSet<String> {
    let all: Vec<ModelId> = (0..registry.len()).map(|i| ModelId(i as u32)).collect();
    models_image_keys(registry, &all)
}

/// Every distinct non-empty face image key used by `models`, sorted.
pub fn models_image_keys(registry: &Registry, models: &[ModelId]) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    for &id in models {
        for part in &registry.get(id).parts {
            for face in part.model_faces() {
                if !face.image.is_empty() {
                    keys.insert(face.image.clone());
                }
            }
        }
    }
    keys
}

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
    let mut builder = AtlasBuilder::new();
    let mut missing = Vec::new();
    for key in keys {
        let image = match generated.get(key) {
            Some(img) => Ok(img.clone()),
            None => load_texture(stack, key),
        };
        match image {
            Ok(img) => {
                if builder.add(key, img.width, img.height, img.pixels).is_err() {
                    missing.push(key.clone());
                }
            }
            Err(_) => missing.push(key.clone()),
        }
    }
    WorldAtlas {
        atlas: builder.build(PAD),
        missing,
    }
}

/// The atlas as an image: level 0.
pub fn level0_image(atlas: &Atlas) -> RgbaImage {
    RgbaImage {
        width: atlas.width,
        height: atlas.height,
        pixels: atlas.levels[0].clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blocks::{Family, Material, Model, ModelFace, Opacity};
    use world::BlockState;

    #[test]
    fn keys_are_distinct_and_non_empty() {
        let mut registry = Registry::new();
        let faces = |a: &str, b: &str| [a, a, a, b, b, ""].map(ModelFace::new);
        let state = |n: &str| BlockState::new(format!("minecraft:{n}"), vec![]);
        registry.model(&state("a"), |_| {
            (
                Family::Cube,
                Model::cube(
                    faces("textures/blocks/x", "textures/blocks/y"),
                    Material::plain(Opacity::Opaque),
                ),
            )
        });
        registry.model(&state("b"), |_| {
            (
                Family::Cube,
                Model::cube(
                    faces("textures/blocks/y", "textures/blocks/z"),
                    Material::plain(Opacity::Opaque),
                ),
            )
        });
        let keys: Vec<String> = model_image_keys(&registry).into_iter().collect();
        assert_eq!(
            keys,
            [
                "textures/blocks/x",
                "textures/blocks/y",
                "textures/blocks/z"
            ]
        );
    }
}
