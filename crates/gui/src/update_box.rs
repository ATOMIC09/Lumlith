//! The box in the middle of the window while an update is downloaded, and the question that
//! comes before it while renders are not finished.

use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Color32, Key, Rect, Sense, pos2, vec2};

use crate::close_ask::{Lost, button, modal, question};
use crate::focus::Region;
use crate::fonts::{regular, semibold};
use crate::newer::Version;
use crate::queue_view::BAR;
use crate::{pixels, text, theme};

/// What is asked while renders are not finished, and while only the map is being saved.
const QUESTION: &str = "Renders are not finished. Update anyway?";
const MAP_QUESTION: &str = "The map is not saved yet. Update anyway?";
/// What the box says of what comes after the download.
const RESTARTS: &str = "Lumlith will restart when the download is done.";
/// The box's button.
const CANCEL: &str = "Cancel";
/// The least width of what is in the box.
const WIDTH: f32 = 280.0;
/// The height of what is in the box.
const HEIGHT: f32 = 182.0;
/// How long a speed stands before another is written.
const SPEED_STANDS: Duration = Duration::from_millis(500);

/// The answer to the question about what would be `lost`, if there is one: true to update,
/// false to go on with the work.
pub fn ask(ctx: &egui::Context, lost: Lost, drawn: &mut Vec<String>) -> Option<bool> {
    let says = match lost {
        Lost::Renders => QUESTION,
        Lost::Map => MAP_QUESTION,
    };
    let (keep, update, dismissed) = question(ctx, says, lost.keep(), "Update", drawn);
    (keep || update || dismissed).then_some(update)
}

/// The share of the bytes that have come, in whole percent, rounded down.
fn percent(bytes: u64, total: Option<u64>) -> Option<u64> {
    let total = total.filter(|&t| t > 0)?;
    Some((u128::from(bytes.min(total)) * 100 / u128::from(total)) as u64)
}

/// MB as Windows counts them, with one digit.
fn megabytes(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / f64::from(1 << 20))
}

/// What has come, of how much if that is known.
fn amount(bytes: u64, total: Option<u64>) -> String {
    match total {
        Some(total) => format!("{} of {} MB", megabytes(bytes), megabytes(total)),
        None => format!("{} MB", megabytes(bytes)),
    }
}

/// MB per second, and KB per second below one.
fn speed(per_second: u64) -> String {
    if per_second >= 1 << 20 {
        format!("{} MB/s", megabytes(per_second))
    } else {
        format!("{} KB/s", per_second >> 10)
    }
}

/// How far the download is.
#[derive(Clone, Copy, Default)]
pub struct Numbers {
    /// The bytes that have come.
    pub bytes: u64,
    /// All bytes, if known.
    pub total: Option<u64>,
    /// Bytes per second.
    pub per_second: u64,
}

/// What the box remembers from one frame to the next.
#[derive(Default)]
pub struct UpdateBox {
    last: Numbers,
    /// The speed on screen and since when.
    speed: Option<(Instant, u64)>,
}

impl UpdateBox {
    /// Forgets what was on screen, when there is no box.
    pub fn forget(&mut self) {
        *self = UpdateBox::default();
    }

    /// The speed to write at `now`, which changes at most twice a second.
    fn held_speed(&mut self, now: Instant, per_second: u64) -> u64 {
        match self.speed {
            Some((since, held)) if now.duration_since(since) < SPEED_STANDS => held,
            _ => {
                self.speed = Some((now, per_second));
                per_second
            }
        }
    }

    /// Draws the box; `numbers` is `None` once all is there, and the last ones stay. True when
    /// the download is to be cancelled.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        [major, minor, patch]: Version,
        numbers: Option<Numbers>,
        drawn: &mut Vec<String>,
    ) -> bool {
        self.last = numbers.unwrap_or(self.last);
        let Numbers {
            bytes,
            total,
            per_second,
        } = self.last;
        let per_second = self.held_speed(Instant::now(), per_second);
        let title = format!("Downloading version {major}.{minor}.{patch}");
        let share = percent(bytes, total);
        let done = share.map(|share| format!("{share}%"));
        let came = amount(bytes, total);
        let rate = speed(per_second);
        let cancel = egui::Id::unique(("close ask", CANCEL));
        // A click beside the box does nothing, so its own wish to close is not asked for.
        let clicked = modal("update box").show(ctx, |ui| {
            let painter = ui.painter().clone();
            let ppp = ui.ctx().pixels_per_point();
            let width = |says: &str| {
                let galley = painter.layout_no_wrap(says.to_string(), regular(14.0), theme::TEXT);
                galley.size().x.ceil()
            };
            let wide = width(RESTARTS).max(WIDTH);
            let button_width = width(CANCEL) + 28.0;
            let (room, _) = ui.allocate_exact_size(vec2(wide, HEIGHT), Sense::hover());
            let line = |x: f32, y: f32, align, says: &str, font, colour: Color32| {
                let at = pos2(x, room.top() + y);
                text::line(&painter, at, align, says, font, colour);
            };
            let (left, right) = (room.left(), room.right());
            line(left, 10.0, Align::Min, &title, regular(14.0), theme::TEXT);
            if let Some(done) = &done {
                line(right, 10.0, Align::Max, done, semibold(14.0), theme::TEXT);
            }
            let track = Rect::from_min_size(pos2(left, room.top() + 34.0), vec2(wide, BAR));
            let track = pixels::rect(ppp, track);
            painter.rect_filled(track, 0.0, theme::BACKGROUND);
            let full = share.map_or(0.0, |share| share as f32 / 100.0);
            let filled = vec2(track.width() * full, track.height());
            painter.rect_filled(Rect::from_min_size(track.min, filled), 0.0, theme::ACCENT);
            line(left, 59.0, Align::Min, &came, regular(14.0), theme::QUIET);
            line(right, 59.0, Align::Max, &rate, regular(14.0), theme::QUIET);
            line(left, 97.0, Align::Min, RESTARTS, regular(14.0), theme::TEXT);
            let rect = Rect::from_min_size(
                room.right_bottom() - vec2(button_width, 36.0),
                vec2(button_width, 36.0),
            );
            let clicked = button(ui, rect, CANCEL, false, Region::Box);
            if ui.memory(|m| m.focused()) != Some(cancel) {
                ui.memory_mut(|m| m.request_focus(cancel));
                ui.ctx().request_repaint();
            }
            clicked
        });
        drawn.push(title);
        drawn.extend(done);
        drawn.extend([came, rate]);
        drawn.extend([RESTARTS, CANCEL].map(String::from));
        clicked.inner || ctx.input(|i| i.key_pressed(Key::Escape))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    #[test]
    fn the_question_before_an_update_is_about_what_would_be_lost() {
        let asked = |renders, map| {
            let ctx = egui::Context::default();
            ctx.set_fonts(crate::fonts::system_fonts().unwrap());
            let mut drawn = Vec::new();
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                ask(ui.ctx(), Lost::of(renders, map).unwrap(), &mut drawn);
            });
            output.textures_delta.clear();
            drawn
        };
        let renders = [
            "Renders are not finished. Update anyway?",
            "Keep rendering",
            "Update",
        ];
        let map = [
            "The map is not saved yet. Update anyway?",
            "Keep saving",
            "Update",
        ];
        assert_eq!(asked(false, true), map);
        assert_eq!(asked(true, false), renders);
        assert_eq!(asked(true, true), renders);
    }

    #[test]
    fn percent_is_rounded_down() {
        assert_eq!(percent(0, Some(100)), Some(0));
        assert_eq!(percent(999, Some(1000)), Some(99));
        assert_eq!(percent(1000, Some(1000)), Some(100));
        assert_eq!(percent(2000, Some(1000)), Some(100));
        assert_eq!(percent(5, None), None);
        assert_eq!(percent(0, Some(0)), None);
    }

    #[test]
    fn sizes_and_speeds_as_text() {
        let total = Some(96 * MB / 10);
        assert_eq!(amount(0, total), "0.0 of 9.6 MB");
        assert_eq!(amount(4 * MB, total), "4.0 of 9.6 MB");
        assert_eq!(amount(MB - 1, None), "1.0 MB");
        assert_eq!(amount(4 * MB, None), "4.0 MB");
        assert_eq!(speed(0), "0 KB/s");
        assert_eq!(speed(640 << 10), "640 KB/s");
        assert_eq!(speed(MB - 1), "1023 KB/s");
        assert_eq!(speed(MB), "1.0 MB/s");
        assert_eq!(speed(MB + 1), "1.0 MB/s");
        assert_eq!(speed(23 * MB / 10), "2.3 MB/s");
    }

    #[test]
    fn the_speed_changes_at_most_twice_a_second() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut update = UpdateBox::default();
        assert_eq!(update.held_speed(at(0), 1), 1);
        assert_eq!(update.held_speed(at(499), 2), 1);
        assert_eq!(update.held_speed(at(500), 3), 3);
        assert_eq!(update.held_speed(at(900), 4), 3);
    }
}
