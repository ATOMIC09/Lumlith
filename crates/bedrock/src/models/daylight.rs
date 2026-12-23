//! Daylight detectors: a slab 6 high; the inverted one has another top.

use blocks::{Face, Material, Model, Opacity};

use super::{parts_model, placed, slot_image};
use crate::blockdata::{ResolvedBlock, TextureError};

/// The model of a daylight detector, normal or inverted.
pub(super) fn model(
    resolve: &dyn Fn(&str) -> Result<ResolvedBlock, TextureError>,
    name: &str,
) -> Option<Model> {
    let entry = resolve(name).ok()?;
    // The top's terrain key holds both images: normal first, inverted second.
    let variant = usize::from(name == "daylight_detector_inverted");
    let images =
        Face::ALL.map(|face| slot_image(&entry, face, if face == Face::Up { variant } else { 0 }));
    if images.iter().any(Option::is_none) {
        return None;
    }
    Some(parts_model(vec![placed(
        [0.0; 3],
        [16.0, 6.0, 16.0],
        |face| images[face.index()].clone(),
        Material::plain(Opacity::Opaque),
    )]))
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{bounds, image_of, resolve_variants};
    use super::*;

    #[test]
    fn the_inverted_one_has_the_second_top() {
        let resolve = |name: &str| resolve_variants(name, 2);
        for (name, top) in [
            ("daylight_detector", "daylight_detector_up_0"),
            (
                "daylight_detector_inverted",
                "daylight_detector_inverted_up_1",
            ),
        ] {
            let model = model(&resolve, name).unwrap();
            assert_eq!(model.parts.len(), 1);
            assert_eq!(bounds(&model.parts[0]), ([0.0; 3], [16.0, 6.0, 16.0]));
            assert_eq!(image_of(&model.parts[0], Face::Up), top);
            assert_eq!(
                image_of(&model.parts[0], Face::North),
                format!("{name}_north_0")
            );
        }
    }
}
