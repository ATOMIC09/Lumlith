//! One candle: a thin body with a wick on top of it.

use blocks::{Face, Material, ModelFace, Opacity, Part};

/// The parts of the candle `name` (`candle` or `<colour>_candle`) standing with the middle of its
/// underside at `base`.
pub(super) fn candle(name: &str, lit: bool, base: [f32; 3]) -> Vec<Part> {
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
            _ => [0.0, 8.0, 2.0, 14.0],
        }))
    });
    let mut parts = vec![Part::boxed(
        [x - 1.0, y, z - 1.0],
        [x + 1.0, y + 6.0, z + 1.0],
        faces,
        Material::plain(Opacity::Opaque),
    )];
    // Half of the diagonal of a plane one pixel wide.
    let h = 0.5 * std::f32::consts::FRAC_1_SQRT_2;
    let (low, high) = (y + 6.0, y + 7.0);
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
