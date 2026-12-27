//! Ctrl+C: the picture on screen goes to the clipboard. A script run prints what would go there
//! instead, as the machine's clipboard is not the script's.

use std::io::Write as _;

use eframe::egui::text_selection::LabelSelectionState;
use eframe::egui::{self, ColorImage, Event};

/// What the window says once it has copied.
pub const COPIED: &str = "Picture copied";
/// Seconds it says so.
pub const SAYS_COPIED: f64 = 2.0;

/// Whether this frame asks for the picture: a copy that no text has a use for.
pub fn wanted(ctx: &egui::Context) -> bool {
    let asked = ctx.input(|i| i.events.iter().any(|e| matches!(e, Event::Copy)));
    asked && !ctx.text_edit_focused() && !ctx.plugin::<LabelSelectionState>().lock().has_selection()
}

/// FNV-1a of the red, green and blue bytes, row by row.
fn checksum(image: &ColorImage) -> u64 {
    let pixels = image.as_raw().as_chunks::<4>().0.iter();
    let bytes = pixels.flat_map(|&[r, g, b, _]| [r, g, b]);
    bytes.fold(0xcbf2_9ce4_8422_2325, |sum, byte| {
        (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Puts `image` on the clipboard, or prints its size and checksum in a script run.
pub fn copy(ctx: &egui::Context, image: ColorImage, scripted: bool) {
    if scripted {
        let [width, height] = [image.width(), image.height()];
        let sum = checksum(&image);
        let _ = writeln!(
            std::io::stdout(),
            "copied picture {width}x{height} {sum:016x}"
        );
    } else {
        ctx.copy_image(image);
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::RawInput;

    use super::*;

    #[test]
    fn the_checksum_is_of_the_colours_alone() {
        let solid = ColorImage::from_rgba_unmultiplied([1, 1], &[0, 0, 0, 255]);
        let other = ColorImage::from_rgb([1, 1], &[0, 0, 0]);
        assert_eq!(checksum(&solid), checksum(&other));
        assert_eq!(checksum(&solid), 0xd94d_1218_6c0f_2fb7);
    }

    #[test]
    fn only_a_copy_asks_for_the_picture() {
        let ctx = egui::Context::default();
        let asks = |events| {
            let raw = RawInput {
                events,
                ..RawInput::default()
            };
            let mut asked = false;
            let mut output = ctx.run_ui(raw, |root| asked = wanted(root.ctx()));
            output.textures_delta.clear();
            asked
        };
        assert!(asks(vec![Event::Copy]));
        assert!(!asks(vec![Event::Cut]));
        assert!(!asks(Vec::new()));
    }
}
