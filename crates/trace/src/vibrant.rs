//! The mood of a finished picture in the look Vibrant, a part of finishing it. The path shader
//! undoes it for the sky and the view shader does it for the live view; both get these numbers.

/// The slope of the contrast curve in the middle.
pub const VIBRANT_CONTRAST: f32 = 1.15;
/// The factor on the distance of a colour from its grey.
pub const VIBRANT_SATURATION: f32 = 1.05;

/// Contrast and saturation on display values of 0 to 1; black stays black and nothing clips by
/// contrast.
pub(crate) fn grade(c: [f32; 3]) -> [f32; 3] {
    let bend = 2.0 * (VIBRANT_CONTRAST - 1.0);
    let grey = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    c.map(|v| {
        let v = (grey + (v - grey) * VIBRANT_SATURATION).clamp(0.0, 1.0);
        v + bend * v * (1.0 - v) * (2.0 * v - 1.0)
    })
}

/// The mood on the bytes of a pixel, as the view shader puts it on a picture.
pub fn vibrant_bytes(rgb: [u8; 3]) -> [u8; 3] {
    grade(rgb.map(|v| f32::from(v) / 255.0)).map(|v| (v * 255.0).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PathSettings, finish_path};

    #[test]
    fn grade_keeps_black_and_white_and_dark_above_black() {
        assert_eq!(grade([0.0; 3]), [0.0; 3]);
        assert!(grade([1.0; 3]).iter().all(|c| (c - 1.0).abs() < 1e-6));
        let dark = grade([0.03; 3])[0];
        assert!(dark > 0.0 && dark < 0.03);
    }

    #[test]
    fn the_bytes_take_the_same_mood() {
        assert_eq!(vibrant_bytes([0; 3]), [0; 3]);
        assert!(vibrant_bytes([60; 3])[0] < 60);
        assert!(vibrant_bytes([200; 3])[0] > 200);
    }

    /// Both depths of the picture take the mood; the light itself does not.
    #[test]
    fn finishing_grades_the_picture_and_not_the_light() {
        let sums = [0.02, 0.02, 0.02];
        let plain = finish_path(1, 1, &sums, 1, &PathSettings::default()).unwrap();
        let vibrant = PathSettings {
            vibrant: true,
            ..PathSettings::default()
        };
        let graded = finish_path(1, 1, &sums, 1, &vibrant).unwrap();
        assert!(graded.image.rgb[0] < plain.image.rgb[0]);
        assert!(graded.rgb16[0] < plain.rgb16[0]);
        assert_eq!(graded.linear, plain.linear);
    }
}
