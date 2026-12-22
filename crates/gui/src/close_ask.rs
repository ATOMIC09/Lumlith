//! The question asked when the window is closed while renders are not finished.

use eframe::egui::{
    self, Align, Color32, CursorIcon, Event, Frame, Key, Margin, Rect, Sense, ViewportCommand, vec2,
};

use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::theme;

/// What is asked.
const QUESTION: &str = "Renders are not finished. Close anyway?";

/// Whether closing has to be asked about first.
fn asks(close_requested: bool, unfinished: bool, sure: bool) -> bool {
    close_requested && unfinished && !sure
}

/// The state of the question.
#[derive(Default)]
pub struct CloseAsk {
    asking: bool,
    /// The window is to close whatever renders.
    sure: bool,
    /// What had the focus before the question.
    before: Option<egui::Id>,
}

impl CloseAsk {
    /// Whether the question is on screen.
    pub fn asking(&self) -> bool {
        self.asking
    }

    /// Closes the window without a question.
    pub fn close(&mut self, ctx: &egui::Context) {
        self.sure = true;
        self.asking = false;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    /// Holds back a wish to close the window while renders are `unfinished`.
    pub fn check(&mut self, ctx: &egui::Context, unfinished: bool) {
        let requested = ctx.input(|i| i.viewport().close_requested());
        if asks(requested, unfinished, self.sure) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            // So that the question is seen.
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            if !self.asking {
                self.before = ctx.memory(|m| m.focused());
            }
            self.asking = true;
            ctx.request_repaint();
        }
    }

    /// Takes away what the screen under the question must not get: it reads keys and the wheel
    /// by itself.
    pub fn filter(&self, raw: &mut egui::RawInput) {
        if !self.asking {
            return;
        }
        raw.events.retain(|event| match event {
            // Escape, and what presses the focused button.
            Event::Key { key, pressed, .. } => {
                matches!(key, Key::Escape | Key::Enter | Key::Space) || !pressed
            }
            Event::MouseWheel { .. } | Event::Text(_) | Event::Paste(_) => false,
            _ => true,
        });
        raw.dropped_files.clear();
    }

    /// The question in the middle of the darkened window.
    pub fn show(&mut self, ctx: &egui::Context, drawn: &mut Vec<String>) {
        if !self.asking {
            return;
        }
        let frame = Frame::new()
            .fill(theme::SIDE)
            .corner_radius(3.0)
            .inner_margin(Margin::same(20));
        let shade = Color32::from_black_alpha((theme::DROP_SHADE * 255.0).round() as u8);
        let modal = egui::Modal::new(egui::Id::unique("close ask"))
            .backdrop_color(shade)
            .frame(frame)
            .show(ctx, |ui| {
                let galley =
                    ui.painter()
                        .layout_no_wrap(QUESTION.to_string(), regular(14.0), theme::TEXT);
                let width = galley.size().x.ceil().max(260.0);
                let (room, _) = ui.allocate_exact_size(vec2(width, 72.0), Sense::hover());
                ui.painter().galley(room.min.round(), galley, theme::TEXT);
                let close =
                    Rect::from_min_size(room.right_bottom() - vec2(90.0, 36.0), vec2(90.0, 36.0));
                let keep = Rect::from_min_size(close.min - vec2(140.0, 0.0), vec2(132.0, 36.0));
                let answers = (
                    button(ui, keep, "Keep rendering", true),
                    button(ui, close, "Close", false),
                );
                // The focus stays in the question, on the harmless answer at first.
                let held = ui.memory(|m| m.focused());
                if held != Some(id("Keep rendering")) && held != Some(id("Close")) {
                    ui.memory_mut(|m| m.request_focus(id("Keep rendering")));
                    ui.ctx().request_repaint();
                }
                answers
            });
        drawn.extend([QUESTION, "Keep rendering", "Close"].map(String::from));
        let (keep, close) = modal.inner;
        if close {
            self.close(ctx);
        } else if keep || modal.should_close() {
            self.asking = false;
            ctx.memory_mut(|m| match self.before.take() {
                Some(before) => m.request_focus(before),
                None => {
                    if let Some(held) = m.focused() {
                        m.surrender_focus(held);
                    }
                }
            });
            ctx.request_repaint();
        }
    }
}

/// The id of the button that says `text`.
fn id(text: &str) -> egui::Id {
    egui::Id::unique(("close ask", text))
}

/// One of the two buttons; true when clicked.
fn button(ui: &mut egui::Ui, rect: Rect, text: &str, main: bool) -> bool {
    let response = ui.interact(rect, id(text), Sense::click());
    focus::stop(ui.ctx(), Region::Question, response.id, rect);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let (fill, font, colour) = if main {
        (theme::ACCENT, semibold(14.0), theme::DARK)
    } else if response.hovered() {
        (theme::CHOSEN, regular(14.0), theme::TEXT)
    } else {
        (theme::BUTTON, regular(14.0), theme::TEXT)
    };
    ui.painter().rect_filled(rect, 3.0, fill);
    crate::text::line(
        ui.painter(),
        rect.center(),
        Align::Center,
        text,
        font,
        colour,
    );
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::asks;

    #[test]
    fn asks_only_when_renders_would_be_lost() {
        assert!(asks(true, true, false));
        // No wish to close, nothing unfinished, or the answer is given already.
        assert!(!asks(false, true, false));
        assert!(!asks(true, false, false));
        assert!(!asks(true, true, true));
    }
}
