//! One candle: a thin body with a wick on top of it.

use blocks::{Face, Material, Model, ModelFace, Opacity, Part};
use world::BlockState;

use super::{bool_property, int_property, parts_model};

/// The middle (x, z) and the height of the candles of a cell that holds one to four.
const CANDLES: [&[([f32; 2], f32)]; 4] = [
    &[([8.0, 8.0], 6.0)],
    &[([6.0, 8.0], 6.0), ([10.0, 7.0], 5.0)],
    &[([8.0, 6.0], 6.0), ([6.0, 9.0], 5.0), ([10.0, 9.0], 3.0)],
    &[
        ([7.0, 6.0], 6.0),
        ([10.0, 7.0], 5.0),
        ([6.0, 9.0], 5.0),
        ([9.0, 10.0], 3.0),
    ],
];

/// The candles of a candle block.
pub(super) fn model(name: &str, state: &BlockState) -> Model {
    let count = int_property(state, "candles", 0).clamp(0, 3) as usize;
    let lit = bool_property(state, "lit");
    let parts = CANDLES[count]
        .iter()
        .flat_map(|&([x, z], height)| candle(name, lit, [x, 0.0, z], height));
    parts_model(parts.collect())
}

/// The parts of the candle `name` (`candle` or `<colour>_candle`) standing with the middle of its
/// underside at `base`, `height` high without its wick.
pub(super) fn candle(name: &str, lit: bool, base: [f32; 3], height: f32) -> Vec<Part> {
    let suffix = if lit { "_lit" } else { "" };
    let image = format!("textures/blocks/candles/{name}{suffix}");
    let [x, y, z] = base;
    let face = |uv: [f32; 4]| {
        let mut f = ModelFace::new(image.clone());
        f.uv = uv;
        f
    };
    // The image holds the wick in rows 5 and 6, the cap in rows 6 to 8 and the sides below.
    let faces = Face::ALL.map(|side| {
        Some(face(match side {
            Face::Up => [0.0, 6.0, 2.0, 8.0],
            Face::Down => [0.0, 12.0, 2.0, 14.0],
            _ => [0.0, 8.0, 2.0, 8.0 + height],
        }))
    });
    let mut parts = vec![Part::boxed(
        [x - 1.0, y, z - 1.0],
        [x + 1.0, y + height, z + 1.0],
        faces,
        Material::plain(Opacity::Opaque),
    )];
    // Half of the diagonal of a plane one pixel wide.
    let h = 0.5 * std::f32::consts::FRAC_1_SQRT_2;
    let (low, high) = (y + height, y + height + 1.0);
    for dz in [h, -h] {
        let corners = [
            [x - h, high, z - dz],
            [x + h, high, z + dz],
            [x + h, low, z + dz],
            [x - h, low, z - dz],
        ];
        parts.push(Part::quad(
            corners,
            face([0.0, 5.0, 1.0, 6.0]),
            Material::plain(Opacity::Cutout),
        ));
    }
    parts
}

#[cfg(test)]
mod tests {
    use world::PropValue;

    use super::super::test_support::{bounds, image_of, state};
    use super::*;

    #[test]
    fn one_to_four_candles_stand_apart_in_the_cell() {
        for count in 0..4 {
            for lit in [false, true] {
                let state = state(
                    "red_candle",
                    &[
                        ("candles", PropValue::Int(count)),
                        ("lit", PropValue::Bool(lit)),
                    ],
                );
                let model = model("red_candle", &state);
                assert_eq!(model.parts.len(), 3 * (count as usize + 1));
                let image = if lit {
                    "textures/blocks/candles/red_candle_lit"
                } else {
                    "textures/blocks/candles/red_candle"
                };
                for (i, part) in model.parts.iter().enumerate() {
                    let (min, max) = bounds(part);
                    assert!(min.iter().all(|v| *v >= 0.0) && max.iter().all(|v| *v <= 16.0));
                    assert_eq!(image_of(part, Face::North), image);
                    // No two bodies overlap.
                    for other in model.parts.iter().skip(i + 3).step_by(3) {
                        if i % 3 == 0 {
                            let (a, b) = bounds(other);
                            assert!(
                                a[0] >= max[0]
                                    || b[0] <= min[0]
                                    || a[2] >= max[2]
                                    || b[2] <= min[2]
                            );
                        }
                    }
                }
            }
        }
    }
}
