//! "Picture" in the preview's column: the usual flat picture or the one all around.

use eframe::egui::{self, Rect};

use crate::file_row;

/// Whether each is the 360 degree one, and its word.
const KINDS: [(bool, &str, &str); 2] = [(false, "Normal", ""), (true, "360\u{b0}", "")];

/// The label with its left end at `left` and the segments in `rect`, the chosen one being
/// `panorama`; returns the other once it is asked for.
pub fn ui(
    ui: &mut egui::Ui,
    left: f32,
    rect: Rect,
    panorama: bool,
    drawn: &mut Vec<String>,
) -> Option<bool> {
    file_row::segments(ui, left, rect, "Picture", &KINDS, panorama, drawn).0
}
