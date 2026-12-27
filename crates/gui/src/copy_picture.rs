//! Ctrl+C: the picture on screen goes to the clipboard. A script run prints what would go there
//! instead, as the machine's clipboard is not the script's.

use std::io::Write as _;

use eframe::egui::text_edit::TextEditState;
use eframe::egui::text_selection::LabelSelectionState;
use eframe::egui::{self, ColorImage, Event};

/// What the window says once it has copied.
pub const COPIED: &str = "Picture copied";
/// Seconds it says so.
pub const SAYS_COPIED: f64 = 2.0;

/// Whether this frame asks for the picture: a copy that no text has a use for.
pub fn wanted(ctx: &egui::Context) -> bool {
    let asked = ctx.input(|i| i.events.iter().any(|e| matches!(e, Event::Copy)));
    asked && !field_selection(ctx) && !ctx.plugin::<LabelSelectionState>().lock().has_selection()
}

/// Whether the field with the keyboard has text selected; a caret alone has nothing to copy.
fn field_selection(ctx: &egui::Context) -> bool {
    let focused = ctx.memory(|m| m.focused());
    let state = focused.and_then(|id| TextEditState::load(ctx, id));
    let range = state.and_then(|state| state.cursor.char_range());
    range.is_some_and(|range| !range.is_empty())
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

    /// A frame with a copy and a text field, which has the keyboard or not and all of its text
    /// selected or only a caret: whether the picture is asked for, and the text that goes to the
    /// clipboard.
    fn copy_beside_a_field(focused: bool, select: bool) -> (bool, Option<String>) {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("a field");
        let mut text = "Old mill".to_string();
        let mut frame = |events| {
            let raw = RawInput {
                events,
                ..RawInput::default()
            };
            let mut asked = false;
            let mut output = ctx.run_ui(raw, |ui| {
                asked = wanted(ui.ctx());
                ui.add(egui::TextEdit::singleline(&mut text).id(id));
                if focused {
                    ui.memory_mut(|m| m.request_focus(id));
                } else {
                    ui.memory_mut(|m| m.surrender_focus(id));
                }
            });
            output.textures_delta.clear();
            let copied = output.platform_output.commands.into_iter().find_map(|c| {
                let egui::OutputCommand::CopyText(text) = c else {
                    return None;
                };
                Some(text)
            });
            (asked, copied)
        };
        frame(Vec::new());
        if select {
            frame(vec![Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }]);
        }
        frame(vec![Event::Copy])
    }

    #[test]
    fn selected_text_of_a_field_is_copied_and_not_the_picture() {
        let selected = copy_beside_a_field(true, true);
        assert_eq!(selected, (false, Some("Old mill".to_string())));
    }

    #[test]
    fn a_field_with_only_a_caret_leaves_the_copy_to_the_picture() {
        assert_eq!(copy_beside_a_field(true, false), (true, None));
        assert_eq!(copy_beside_a_field(false, false), (true, None));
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
