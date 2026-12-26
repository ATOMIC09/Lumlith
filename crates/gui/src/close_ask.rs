//! The question asked when the window is closed while renders are not finished.

use eframe::egui::{
    self, Align, Color32, CursorIcon, Event, Frame, Key, Margin, Rect, Sense, ViewportCommand, vec2,
};

use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::theme;

/// What is asked while renders are not finished, and while only the map is being saved.
const QUESTION: &str = "Renders are not finished. Close anyway?";
const MAP_QUESTION: &str = "The map is not saved yet. Close anyway?";

/// What the end of the program would lose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lost {
    /// Renders, and whatever else there is: one question counts for all.
    #[default]
    Renders,
    /// Only the map being saved.
    Map,
}

impl Lost {
    /// What would be lost with renders unfinished or a map being saved, if anything.
    pub fn of(renders: bool, map: bool) -> Option<Lost> {
        if renders {
            Some(Lost::Renders)
        } else {
            map.then_some(Lost::Map)
        }
    }

    /// The answer that goes on with the work.
    pub fn keep(self) -> &'static str {
        match self {
            Lost::Renders => "Keep rendering",
            Lost::Map => "Keep saving",
        }
    }

    /// The question before closing.
    fn closing(self) -> &'static str {
        match self {
            Lost::Renders => QUESTION,
            Lost::Map => MAP_QUESTION,
        }
    }
}

/// Whether closing has to be asked about first.
fn asks(close_requested: bool, unfinished: bool, sure: bool) -> bool {
    close_requested && unfinished && !sure
}

/// The state of the question.
#[derive(Default)]
pub struct CloseAsk {
    asking: bool,
    /// The window is to close without any question.
    sure: bool,
    /// The user chose to close although work would be lost.
    answered: bool,
    /// What the question is about.
    lost: Lost,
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

    /// Whether the window is to close without any further question.
    pub fn sure(&self) -> bool {
        self.sure
    }

    /// Holds back a wish to close the window while something would be `lost`.
    pub fn check(&mut self, ctx: &egui::Context, lost: Option<Lost>) {
        let requested = ctx.input(|i| i.viewport().close_requested());
        // The answer holds for the one wish it sends; other questions may follow it.
        let answered = requested && std::mem::take(&mut self.answered);
        if asks(requested, lost.is_some(), self.sure || answered) {
            // A question on screen keeps its words.
            if !self.asking {
                self.lost = lost.unwrap_or_default();
            }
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
        if self.asking {
            only_answers(raw);
        }
    }

    /// The question in the middle of the darkened window.
    pub fn show(&mut self, ctx: &egui::Context, drawn: &mut Vec<String>) {
        if !self.asking {
            return;
        }
        let says = self.lost.closing();
        let (keep, close, dismissed) = question(ctx, says, self.lost.keep(), "Close", drawn);
        if close {
            self.answered = true;
            self.asking = false;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else if keep || dismissed {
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

/// Leaves of the input only what a question or a box over the window may get.
pub fn only_answers(raw: &mut egui::RawInput) {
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

/// The frame of a question or a box in the middle of the darkened window.
pub fn modal(id: &str) -> egui::Modal {
    let frame = Frame::new()
        .fill(theme::SIDE)
        .corner_radius(3.0)
        .inner_margin(Margin::same(20));
    let shade = Color32::from_black_alpha((theme::DROP_SHADE * 255.0).round() as u8);
    egui::Modal::new(egui::Id::unique(id))
        .backdrop_color(shade)
        .frame(frame)
}

/// Asks `says` with `harmless`, which has the focus at first, and `other`; true for the
/// one clicked, and last whether Escape or a click beside the question put it away.
pub fn question(
    ctx: &egui::Context,
    says: &str,
    harmless: &str,
    other: &str,
    drawn: &mut Vec<String>,
) -> (bool, bool, bool) {
    let shown = modal("close ask").show(ctx, |ui| {
        let galley = ui.painter().layout_no_wrap(
            crate::text::shown(says).into_owned(),
            regular(14.0),
            theme::TEXT,
        );
        let width = galley.size().x.ceil().max(260.0);
        let (room, _) = ui.allocate_exact_size(vec2(width, 72.0), Sense::hover());
        ui.painter().galley(room.min.round(), galley, theme::TEXT);
        let second = Rect::from_min_size(room.right_bottom() - vec2(90.0, 36.0), vec2(90.0, 36.0));
        let keep = Rect::from_min_size(second.min - vec2(140.0, 0.0), vec2(132.0, 36.0));
        let answers = (
            button(ui, keep, harmless, true, Region::Question),
            button(ui, second, other, false, Region::Question),
        );
        // The focus stays in the question, on the harmless answer at first.
        let held = ui.memory(|m| m.focused());
        if held != Some(id(harmless)) && held != Some(id(other)) {
            ui.memory_mut(|m| m.request_focus(id(harmless)));
            ui.ctx().request_repaint();
        }
        answers
    });
    drawn.extend([says, harmless, other].map(String::from));
    let (keep, second) = shown.inner;
    (keep, second, shown.should_close())
}

/// The id of the button that says `text`.
fn id(text: &str) -> egui::Id {
    egui::Id::unique(("close ask", text))
}

/// A button of a question or a box, in whose `region` it is; true when clicked.
pub fn button(ui: &mut egui::Ui, rect: Rect, text: &str, main: bool, region: Region) -> bool {
    let response = ui.interact(rect, id(text), Sense::click());
    focus::stop(ui.ctx(), region, response.id, rect);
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
    use eframe::egui::{self, ViewportCommand, ViewportEvent, ViewportId};

    use super::{CloseAsk, Lost, asks};

    /// The texts of the question a wish to close gets.
    fn asked(renders: bool, map: bool) -> Vec<String> {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::system_fonts().unwrap());
        let mut raw = egui::RawInput::default();
        let viewport = raw.viewports.entry(ViewportId::ROOT).or_default();
        viewport.events.push(ViewportEvent::Close);
        let mut close = CloseAsk::default();
        let mut drawn = Vec::new();
        let mut output = ctx.run_ui(raw, |ui| {
            close.check(ui.ctx(), Lost::of(renders, map));
            close.show(ui.ctx(), &mut drawn);
        });
        let commands = &output.viewport_output[&ViewportId::ROOT].commands;
        let held = commands.contains(&ViewportCommand::CancelClose);
        assert_eq!(held, renders || map);
        output.textures_delta.clear();
        drawn
    }

    #[test]
    fn the_question_is_about_what_would_be_lost() {
        let renders = [
            "Renders are not finished. Close anyway?",
            "Keep rendering",
            "Close",
        ];
        let map = [
            "The map is not saved yet. Close anyway?",
            "Keep saving",
            "Close",
        ];
        assert_eq!(asked(false, true), map);
        assert_eq!(asked(true, false), renders);
        assert_eq!(asked(true, true), renders, "one question counts for both");
        assert!(asked(false, false).is_empty());
    }

    #[test]
    fn asks_only_when_renders_would_be_lost() {
        assert!(asks(true, true, false));
        // No wish to close, nothing unfinished, or the answer is given already.
        assert!(!asks(false, true, false));
        assert!(!asks(true, false, false));
        assert!(!asks(true, true, true));
    }
}
