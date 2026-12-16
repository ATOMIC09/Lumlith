//! The sRGB curve, both ways.

/// sRGB byte to linear light, exact curve.
pub(crate) fn to_linear(v: u8) -> f32 {
    let c = f32::from(v) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear light (clamped to 0 to 1) to an sRGB byte, rounded.
pub(crate) fn to_srgb(l: f32) -> u8 {
    let l = l.clamp(0.0, 1.0);
    let c = if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    (c * 255.0).round().clamp(0.0, 255.0) as u8
}

/// The table of [`to_linear`] for every byte.
pub(crate) fn srgb_table() -> [f32; 256] {
    std::array::from_fn(|i| to_linear(i as u8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_spaces_round_trip() {
        let table = srgb_table();
        for v in 0..=255u8 {
            assert_eq!(table[usize::from(v)], to_linear(v));
            assert_eq!(to_srgb(table[usize::from(v)]), v);
        }
        assert_eq!(table[0], 0.0);
        assert!((table[255] - 1.0).abs() < 1e-6);
        // Black and white average to the linear middle, a brighter grey than 127.
        assert_eq!(to_srgb((to_linear(0) + to_linear(255)) / 2.0), 188);
    }
}
