//! What is drawn around and over the wall: an opened world's screen and the held folder.

use std::path::PathBuf;

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Color32, CursorIcon, FontFamily, FontId, Pos2, Rect, Sense, Stroke, TextFormat, pos2,
    vec2,
};

use crate::fonts::SEMIBOLD;
use crate::opening::{NOT_A_WORLD, ONE_AT_A_TIME, is_world};
use crate::theme;
use crate::wall::dashed;

/// What the top bar of an opened world leaves and tells.
pub struct WorldScreen {
    /// The back arrow was clicked.
    pub back: bool,
    /// The top bar.
    pub bar: Rect,
    /// The room below the bar and its line.
    pub below: Rect,
}

/// The screen of an opened world, but for its name.
pub fn world_screen(ui: &mut egui::Ui) -> WorldScreen {
    let screen = ui.max_rect();
    let button = Rect::from_min_size(screen.min + vec2(8.0, 8.0), vec2(32.0, 32.0));
    let back = ui.interact(button, egui::Id::unique("back"), Sense::click());

    let painter = ui.painter();
    painter.rect_filled(screen, 0.0, theme::BACKGROUND);
    let bar = Rect::from_min_size(screen.min, vec2(screen.width(), theme::BAR_HEIGHT));
    painter.rect_filled(bar, 0.0, theme::BAR);
    let below = Rect::from_min_size(bar.left_bottom(), vec2(bar.width(), 1.0));
    painter.rect_filled(below, 0.0, theme::LINE);
    if back.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        painter.rect_filled(button, 3.0, theme::BUTTON);
    }
    arrow(painter, button.min + vec2(8.0, 8.0));
    WorldScreen {
        back: back.clicked(),
        bar,
        below: Rect::from_min_max(below.left_bottom(), screen.max),
    }
}

/// The world's name in the top bar, beside the back arrow and cut before `end`.
pub fn world_name(ui: &egui::Ui, bar: Rect, name: &str, end: f32, drawn: &mut Vec<String>) {
    let painter = ui.painter();
    // The back arrow and the room around it.
    let left = bar.left() + 48.0;
    let galley = one_line(painter, name, 15.0, end - left);
    let at = pos2(left, (bar.center().y - galley.size().y / 2.0).round());
    painter.galley(at, galley, theme::TEXT);
    drawn.push(name.to_string());
}

/// An arrow to the left in a 16 x 16 field at `at`, with round ends.
fn arrow(painter: &egui::Painter, at: Pos2) {
    let stroke = Stroke::new(1.6, theme::TEXT);
    let point = |x, y| at + vec2(x, y);
    let lines = [
        [point(14.0, 8.0), point(2.0, 8.0)],
        [point(7.0, 3.0), point(2.0, 8.0)],
        [point(2.0, 8.0), point(7.0, 13.0)],
    ];
    for ends in lines {
        painter.line_segment(ends, stroke);
        for end in ends {
            painter.circle_filled(end, stroke.width / 2.0, stroke.color);
        }
    }
}

/// One line of semibold text, cut with `…` at `width`.
fn one_line(
    painter: &egui::Painter,
    text: &str,
    size: f32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let font = FontId::new(size, FontFamily::Name(SEMIBOLD.into()));
    let mut job =
        LayoutJob::single_section(text.to_string(), TextFormat::simple(font, theme::TEXT));
    job.wrap = TextWrapping::truncate_at_width(width.max(0.0));
    painter.layout_job(job)
}

/// What dropping the held folders would do.
fn held_text(held: &[PathBuf]) -> String {
    match held {
        [one] if is_world(one) => {
            let name = one.file_name().unwrap_or(one.as_os_str());
            format!("Open {}", name.to_string_lossy())
        }
        [_] => NOT_A_WORLD.to_string(),
        _ => ONE_AT_A_TIME.to_string(),
    }
}

/// Darkens the window while folders are held over it and says what a drop would do.
pub fn held_folders(ui: &egui::Ui, held: &[PathBuf], drawn: &mut Vec<String>) {
    let screen = ui.max_rect();
    let painter = ui.painter();
    let shade = Color32::from_black_alpha((theme::DROP_SHADE * 255.0).round() as u8);
    painter.rect_filled(screen, 0.0, shade);
    dashed(
        painter,
        screen.shrink(16.0),
        Stroke::new(1.0, theme::ACCENT),
    );
    let text = held_text(held);
    let galley = one_line(painter, &text, 28.0, screen.width() - 64.0);
    let at = screen.center() - galley.size() / 2.0;
    painter.galley(at.round(), galley, theme::TEXT);
    drawn.push(text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_a_drop_would_do() {
        let dir = std::env::temp_dir().join(format!("chunkray-gui-held-{}", std::process::id()));
        let world = dir.join("made-up");
        std::fs::create_dir_all(world.join("db")).unwrap();
        assert_eq!(held_text(std::slice::from_ref(&world)), NOT_A_WORLD);
        std::fs::write(world.join("level.dat"), b"x").unwrap();
        assert_eq!(held_text(std::slice::from_ref(&world)), "Open made-up");
        assert_eq!(held_text(&[world.clone(), world]), ONE_AT_A_TIME);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
