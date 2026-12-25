//! The part of the panel about a newer release: its line with the button, and under it what
//! went wrong with the last try.

use std::sync::Arc;

use eframe::egui::text::LayoutJob;
use eframe::egui::{self, Align, Galley, Painter, Rect, pos2, vec2};

use super::{About, INSET, Outside, control, outward};
use crate::fonts::{regular, semibold};
use crate::newer::Version;
use crate::self_update::Failure;
use crate::{pixels, text, theme};

/// What the button of the line does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Button {
    /// Downloads and installs.
    Update,
    /// Opens the release page.
    Download,
    /// Downloads once more.
    TryAgain,
}

/// Which button there is; `can` when the program can install the release itself.
pub(super) fn button(can: bool, failure: Option<&Failure>) -> Button {
    match failure {
        _ if !can => Button::Download,
        Some(Failure::NotVerified) => Button::Download,
        Some(_) => Button::TryAgain,
        None => Button::Update,
    }
}

/// What is said of a failure.
fn says(failure: &Failure) -> String {
    match failure {
        Failure::NotFinished => "The download did not finish.".to_string(),
        Failure::NoSpace(drive) => {
            let drive = drive.trim_end_matches(':');
            format!("Not enough space on drive {drive}.")
        }
        Failure::NotVerified => {
            "The file could not be verified, so it was not installed.".to_string()
        }
        Failure::NotStarted => "The update could not be started.".to_string(),
    }
}

/// The text of a failure, broken to `width`.
pub(super) fn laid(painter: &Painter, failure: &Failure, width: f32) -> (Arc<Galley>, String) {
    let says = says(failure);
    let mut job = LayoutJob::simple(says.clone(), regular(14.0), theme::TEXT, width);
    job.sections[0].format.line_height = Some(20.0);
    (painter.layout_job(job), says)
}

impl About {
    /// "Version 1.0.2 is available" in `row`, with its button at the right.
    pub(super) fn release_row(
        &mut self,
        ui: &mut egui::Ui,
        row: Rect,
        [major, minor, patch]: Version,
        source: &str,
        drawn: &mut Vec<String>,
    ) {
        let painter = ui.painter().clone();
        let y = row.center().y;
        let line = format!("Version {major}.{minor}.{patch} is available");
        let at = pos2(row.left() + INSET, y);
        text::line(&painter, at, Align::Min, &line, semibold(14.0), theme::TEXT);
        drawn.push(line);

        let does = button(self.can_update, self.failed.as_ref());
        let word = match does {
            Button::Update => "Update",
            Button::Download => "Download",
            Button::TryAgain => "Try again",
        };
        let galley = painter.layout_no_wrap(word.to_string(), semibold(14.0), theme::DARK);
        let arrow = if does == Button::Download { 19.0 } else { 0.0 };
        let size = vec2(
            galley.size().x.ceil() + 28.0 + arrow,
            (row.height() - 2.0).min(32.0),
        );
        let min = pos2(row.right() - INSET - size.x, y - size.y / 2.0);
        let rect = pixels::rect(ui.ctx().pixels_per_point(), Rect::from_min_size(min, size));
        painter.rect_filled(rect, 3.0, theme::ACCENT);
        let response = control(ui, rect, "release", theme::ACCENT_UNDER);
        let at = pos2(rect.left() + 14.0, rect.center().y);
        text::galley(&painter, at, Align::Min, galley, theme::DARK);
        drawn.push(word.to_string());
        if does == Button::Download {
            // The arrow ends 14 from the button's edge.
            let end = rect.with_max_x(rect.right() - 14.0 + INSET);
            outward(&painter, end, theme::DARK);
        }
        if response.clicked() {
            self.press_release(does, source);
        }
    }

    /// What the button for a newer release does.
    pub(super) fn press_release(&mut self, does: Button, source: &str) {
        match does {
            // The address is our own: nothing of the answer is opened.
            Button::Download => self.go(&Outside::Address(format!("{source}/releases/latest"))),
            Button::Update | Button::TryAgain => self.wants_update = true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_of_each_state() {
        use Failure::{NoSpace, NotFinished, NotStarted, NotVerified};
        assert_eq!(button(true, None), Button::Update);
        assert_eq!(button(false, None), Button::Download);
        for failure in [NotFinished, NoSpace("C:".to_string()), NotStarted] {
            assert_eq!(button(true, Some(&failure)), Button::TryAgain);
            assert_eq!(button(false, Some(&failure)), Button::Download);
        }
        assert_eq!(button(true, Some(&NotVerified)), Button::Download);
    }

    #[test]
    fn the_texts_of_the_failures() {
        let no_space = says(&Failure::NoSpace("C:".to_string()));
        assert_eq!(no_space, "Not enough space on drive C.");
        assert_eq!(
            says(&Failure::NotStarted),
            "The update could not be started."
        );
    }
}
