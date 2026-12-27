//! A row of the queue as one line, for the lowest window.

use eframe::egui::{self, Align, Rect, Sense, pos2, vec2};
use project::{RenderId, RenderRow, RenderState};

use super::{Action, BAR, BESIDE, Face, Hint, Icon, QueueView, faces, running, title};
use crate::fonts::{regular, semibold};
use crate::{about, text, theme};

/// The field of a row's picture.
pub(super) const PICTURE: egui::Vec2 = vec2(50.0, 28.0);
/// Height of the line, and of its buttons.
const HIGH: f32 = 28.0;
/// From the line to the running row's bar.
const OVER_BAR: f32 = 2.0;

/// Height of a row, `busy` with its bar.
/// Height of the running row.
pub(crate) const RUNNING: f32 = HIGH + OVER_BAR + BAR;

fn height(busy: bool) -> f32 {
    if busy { RUNNING } else { HIGH }
}

impl QueueView {
    /// Draws one row from `at` as a line; returns its height and its words.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn line_row(
        &mut self,
        ui: &mut egui::Ui,
        row: &RenderRow,
        waiting: &[RenderId],
        large: Option<RenderId>,
        [left, top]: [f32; 2],
        list: Rect,
        action: &mut Option<Action>,
    ) -> (f32, Vec<String>) {
        let id = row.id;
        let field = Rect::from_min_size(pos2(left, top).round(), PICTURE);
        self.picture(ui, row, field, large, list, action);
        let middle = field.center().y;
        let x = field.right() + BESIDE;

        let busy = running(&row.state);
        let size = format!("{} x {}", row.size[0], row.size[1]);
        let (says, mut hint) = match &row.state {
            RenderState::Rendering { done, .. } => {
                let says = match row.samples {
                    0 => super::samples_text(0, 0, row.mode),
                    samples => format!("{done} of {samples}"),
                };
                (says, size)
            }
            RenderState::Done { samples, .. } => (
                title(&row.state).to_string(),
                format!(
                    "{size}, {}",
                    super::samples_text(*samples, row.samples, row.mode)
                ),
            ),
            RenderState::Failed(sentence) => (title(&row.state).to_string(), sentence.clone()),
            _ => (title(&row.state).to_string(), size),
        };
        if let Some(error) = self.errors.get(&id) {
            hint = error.clone();
        }
        let font = if busy { regular(14.0) } else { semibold(14.0) };
        let galley = ui.painter().layout_no_wrap(says.clone(), font, theme::TEXT);
        let word = Rect::from_min_size(pos2(x, field.top()), vec2(galley.size().x, HIGH));
        text::galley(
            ui.painter(),
            pos2(x, middle),
            Align::Min,
            galley,
            theme::TEXT,
        );
        let mut words = vec![says];
        let key = egui::Id::unique(("queue words", id));
        let response = ui.interact(word.intersect(list), key, Sense::hover());
        if about::tip_wanted(ui.ctx(), &response) {
            self.hint = Some(Hint::under(word, &hint));
        }

        // The buttons, from the right end; the running row's stand on plates.
        let mut buttons = faces(row, waiting);
        if busy && !matches!(row.state, RenderState::Writing) {
            buttons.push((Face::Icon(Icon::Cross), Action::Remove(id), "cancel"));
            // From the first picture on, which comes with the first sample.
            if matches!(row.state, RenderState::Rendering { done, .. } if done > 0) {
                buttons.push((Face::Word("Finish now"), Action::Finish(id), "finish"));
            }
        }
        let mut right = list.right();
        for (face, asks, part) in buttons {
            let width = match face {
                Face::Icon(_) => HIGH,
                Face::Word(word) => {
                    let painter = ui.painter();
                    let galley =
                        painter.layout_no_wrap(word.to_string(), regular(14.0), theme::TEXT);
                    words.push(word.to_string());
                    galley.size().x.ceil() + 12.0
                }
            };
            let rect = Rect::from_min_size(pos2(right - width, field.top()), vec2(width, HIGH));
            right = rect.left();
            if busy {
                right -= 4.0;
                ui.painter().rect_filled(rect, 3.0, theme::BUTTON);
            }
            let key = egui::Id::unique(("queue button", id, part));
            let response = self.control(ui, key, rect, list, face);
            let folder = matches!(asks, Action::Reveal(_));
            if folder && about::tip_wanted(ui.ctx(), &response) {
                self.hint = Some(Hint::under(rect, super::FOLDER_HINT));
            }
            if response.clicked() {
                *action = Some(asks);
            }
        }

        let share = match &row.state {
            RenderState::Loading(share) => *share,
            RenderState::Rendering { done, .. } => *done as f32 / row.samples.max(1) as f32,
            _ => 1.0,
        };
        if busy {
            let at = pos2(field.left(), field.bottom() + OVER_BAR).round();
            let track = Rect::from_min_size(at, vec2(list.right() - field.left(), BAR));
            ui.painter().rect_filled(track, 0.0, theme::BACKGROUND);
            let done = vec2(track.width() * share.clamp(0.0, 1.0), BAR);
            let done = Rect::from_min_size(track.min, done);
            ui.painter().rect_filled(done, 0.0, theme::ACCENT);
        }
        (height(busy), words)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_running_row_fits_the_smallest_window() {
        // At 800 x 500 the list had 14 points, and the estimate's line of 21 went to it.
        assert!(height(true) <= 14.0 + 21.0, "{}", height(true));
        assert_eq!(height(false), 28.0);
    }
}
