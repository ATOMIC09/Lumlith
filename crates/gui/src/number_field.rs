//! A field with a number that is edited after a click, as the height scale and the image size
//! use it.

use eframe::egui::text::CCursorRange;
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{
    self, Align, Align2, CursorIcon, Frame, Key, Margin, Rect, Sense, Stroke, StrokeKind, TextEdit,
    vec2,
};

use crate::focus;
use crate::fonts::semibold;
use crate::{pixels, theme};

/// The background and border of a field.
pub fn frame(painter: &egui::Painter, rect: Rect) {
    let ppp = painter.ctx().pixels_per_point();
    painter.rect(
        pixels::rect(ppp, rect),
        3.0,
        theme::BACKGROUND,
        Stroke::new(pixels::width(ppp, 1.0), theme::BORDER),
        StrokeKind::Inside,
    );
}

/// The number of a field that is not edited; true when it is clicked.
pub fn shown(
    ui: &mut egui::Ui,
    id: egui::Id,
    rect: Rect,
    text: String,
    drawn: &mut Vec<String>,
) -> bool {
    crate::text::line(
        ui.painter(),
        rect.center(),
        Align::Center,
        &text,
        semibold(14.0),
        theme::TEXT,
    );
    drawn.push(text);
    let click = ui.interact(rect, id, Sense::click());
    if click.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Text);
    }
    click.clicked()
}

/// The field while its `text` is edited; `fresh` on the first frame, which selects all of it.
/// Gives whether it was given up with Escape once the editing has ended. Ended by a key, the
/// focus goes back to the field's number, which has the id `shown`.
pub fn edited(
    ui: &mut egui::Ui,
    [id, shown]: [egui::Id; 2],
    rect: Rect,
    text: &mut String,
    fresh: bool,
    drawn: &mut Vec<String>,
) -> Option<bool> {
    let ctx = ui.ctx().clone();
    if fresh {
        let mut state = TextEditState::load(&ctx, id).unwrap_or_default();
        let all = CCursorRange::select_all_str(text);
        state.cursor.set_char_range(Some(all));
        state.store(&ctx, id);
        ctx.memory_mut(|m| m.request_focus(id));
    }
    let down = crate::text::shift(ui.painter(), semibold(14.0));
    let response = ui.put(
        rect.shrink(2.0).translate(vec2(0.0, down)),
        TextEdit::singleline(text)
            .id(id)
            .frame(Frame::NONE)
            .margin(Margin::ZERO)
            .font(semibold(14.0))
            .text_color(theme::TEXT)
            .align(Align2::CENTER_CENTER),
    );
    drawn.push(text.clone());
    if fresh || (response.has_focus() && !response.lost_focus()) {
        return None;
    }
    let (enter, escape) = ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
    let free = ctx.memory(|m| m.focused()).is_none();
    if free && (enter || escape) && focus::by_keys(&ctx) {
        ctx.memory_mut(|m| m.request_focus(shown));
    }
    Some(escape)
}
