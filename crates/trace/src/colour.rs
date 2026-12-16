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

/// How linear light above the display range is brought into it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Clamp to 0 to 1.
    None,
    /// Untouched up to [`SHOULDER_START`], then a smooth roll-off towards 1.
    Shoulder,
}

/// Where the shoulder curve leaves the identity.
pub const SHOULDER_START: f32 = 0.8;

/// The shoulder curve: the identity up to `s`, then `s + (1 - s) * (1 - exp(-(v - s) / (1 - s)))`,
/// which is continuous with slope 1 at `s` and approaches 1. Negative values give 0.
pub fn shoulder(v: f32) -> f32 {
    let s = SHOULDER_START;
    if v <= s {
        v.max(0.0)
    } else {
        s + (1.0 - s) * (1.0 - (-(v - s) / (1.0 - s)).exp())
    }
}

/// Applies the tone curve; the result is in 0 to 1.
pub(crate) fn tone_map(v: f32, tone: Tone) -> f32 {
    match tone {
        Tone::None => v.clamp(0.0, 1.0),
        Tone::Shoulder => shoulder(v).clamp(0.0, 1.0),
    }
}

/// Linear light (clamped to 0 to 1) to the sRGB value in 0 to 1, exact curve.
pub(crate) fn srgb_encode(l: f32) -> f32 {
    let l = l.clamp(0.0, 1.0);
    if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    }
}

/// Linear light (clamped to 0 to 1) to an sRGB byte, rounded.
pub(crate) fn to_srgb(l: f32) -> u8 {
    (srgb_encode(l) * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Linear light (clamped to 0 to 1) to a 16-bit sRGB value, rounded.
pub(crate) fn to_srgb16(l: f32) -> u16 {
    (srgb_encode(l) * 65535.0).round().clamp(0.0, 65535.0) as u16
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

    #[test]
    fn shoulder_is_continuous_slope_one_and_below_one() {
        let s = SHOULDER_START;
        for v in [0.0, 0.1, 0.5, 0.79, s] {
            assert_eq!(shoulder(v), v);
        }
        let e = 1e-3;
        assert!((shoulder(s + e) - s - e).abs() < 1e-5);
        // The slope on both sides of s is 1.
        let slope = (shoulder(s + e) - shoulder(s)) / e;
        assert!((slope - 1.0).abs() < 1e-2, "{slope}");
        let mut last = 0.0;
        for i in 0..2000 {
            let v = i as f32 * 0.01;
            let t = shoulder(v);
            assert!(t < 1.0 + 1e-7 && t >= last);
            if v <= 3.0 {
                assert!(t < 1.0);
            }
            last = t;
        }
        assert_eq!(tone_map(5.0, Tone::None), 1.0);
        assert!(tone_map(2.0, Tone::Shoulder) < 1.0);
    }
}
