//! What the preview writes: the plate on the picture and the status bar.

use eframe::egui::text::LayoutJob;
use eframe::egui::{self, Align, Color32, CursorIcon, Rect, Sense, pos2, vec2};

use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::menu::coordinates;
use crate::{text, theme};

/// How to move, until a movement key was pressed once.
const HINT: &str = "Drag to look, W A S D to fly, Space and Shift for up and down, Ctrl for faster";
/// The comma after which the hint breaks on a narrow picture.
const BREAK: &str = "to fly, ";

/// Where it is kept, for this run of the program, that a movement key was pressed.
pub fn flown() -> egui::Id {
    egui::Id::unique("flown")
}

/// The plate at the bottom middle of the picture: the block turned around, the speed after the
/// wheel, or else how to move.
pub struct Plate {
    /// Blocks per second.
    pub speed: f64,
    /// The time until which the speed is shown.
    pub until: f64,
    /// The time now.
    pub now: f64,
    /// The block the camera turns around, which is said instead for as long as it does.
    pub around: Option<[i32; 3]>,
}

impl Plate {
    /// Paints the plate on `picture`, if there is something to say.
    pub fn paint(&self, ui: &egui::Ui, picture: Rect, drawn: &mut Vec<String>) {
        let words = if let Some(block) = self.around {
            format!("Turning around {}", coordinates(block))
        } else if self.now < self.until {
            ui.ctx()
                .request_repaint_after_secs((self.until - self.now) as f32 + 0.01);
            speed_text(self.speed)
        } else if ui.ctx().data(|d| d.get_temp::<bool>(flown())).is_none() {
            HINT.to_string()
        } else {
            return;
        };
        let painter = ui.painter().with_clip_rect(picture);
        let lay = |words: String| {
            let mut job = LayoutJob::simple(words, regular(14.0), theme::TEXT, f32::INFINITY);
            job.halign = Align::Center;
            painter.layout_job(job)
        };
        let mut galley = lay(words.clone());
        if galley.size().x + 20.0 > picture.width() {
            galley = lay(words.replace(BREAK, "to fly,\n"));
        }
        let size = galley.size() + vec2(20.0, 12.0);
        let min = pos2(
            picture.center().x - size.x / 2.0,
            picture.bottom() - 12.0 - size.y,
        );
        let plate = Rect::from_min_size(min.round(), size);
        painter.rect_filled(plate, 3.0, Color32::from_black_alpha(160));
        text::galley(&painter, plate.center(), Align::Center, galley, theme::TEXT);
        drawn.push(words);
    }
}

/// With path tracing, the samples so far and their goal or that a render holds them up; and the
/// button that puts the first camera back, true when that is clicked.
pub fn status(
    ui: &mut egui::Ui,
    bar: Rect,
    path: Option<[u32; 2]>,
    paused: bool,
    moved: bool,
    drawn: &mut Vec<String>,
) -> bool {
    let middle = bar.center().y;
    let painter = ui.painter();
    let left = pos2(bar.left() + 16.0, middle);
    if path.is_some() && paused {
        let words = "Paused while a render runs";
        text::line(
            painter,
            left,
            Align::Min,
            words,
            regular(14.0),
            theme::QUIET,
        );
        drawn.push(words.to_string());
    } else if let Some([samples, goal]) = path {
        // Fewer may be asked for than the picture has already.
        let value = format!("{} of {goal}", samples.min(goal));
        let name = text::line(
            painter,
            left,
            Align::Min,
            "Samples",
            regular(14.0),
            theme::QUIET,
        );
        text::line(
            painter,
            pos2(name.right() + 8.0, middle),
            Align::Min,
            &value,
            semibold(14.0),
            theme::TEXT,
        );
        drawn.push(format!("Samples {value}"));
    }
    if !moved {
        return false;
    }
    let words = "Show whole box";
    let galley = painter.layout_no_wrap(words.to_string(), regular(14.0), theme::TEXT);
    let size = vec2(galley.size().x.ceil() + 16.0, 28.0);
    let min = pos2(bar.right() - 8.0 - size.x, middle - size.y / 2.0);
    let rect = Rect::from_min_size(min.round(), size);
    let response = ui.interact(rect, egui::Id::unique("whole box"), Sense::click());
    focus::stop(ui.ctx(), Region::Status, response.id, rect);
    let painter = ui.painter();
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        painter.rect_filled(rect, 3.0, theme::BUTTON);
    }
    text::galley(painter, rect.center(), Align::Center, galley, theme::TEXT);
    drawn.push(words.to_string());
    response.clicked()
}

/// What the picture says after the wheel changed the speed.
fn speed_text(speed: f64) -> String {
    // Under one, a whole number would say nothing.
    if speed < 0.95 {
        return format!("Speed: {speed:.1} blocks per second");
    }
    let speed = speed.round();
    let blocks = if speed == 1.0 { "block" } else { "blocks" };
    format!("Speed: {speed} {blocks} per second")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_the_speed() {
        assert_eq!(speed_text(40.0), "Speed: 40 blocks per second");
        assert_eq!(speed_text(1.2), "Speed: 1 block per second");
        assert_eq!(speed_text(0.98), "Speed: 1 block per second");
        assert_eq!(speed_text(0.512), "Speed: 0.5 blocks per second");
        assert_eq!(speed_text(0.1), "Speed: 0.1 blocks per second");
    }
}
