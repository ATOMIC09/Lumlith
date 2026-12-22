//! The status bar under the map: the block under the pointer, the length bar and zoom.

use eframe::egui::{self, Align2, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, pos2, vec2};
use map::MapLevel;

use crate::fonts::{regular, semibold};
use crate::theme;

/// Physical pixels of the length bar.
const LENGTH: f32 = 128.0;
/// Width of one of the position's slots.
const SLOT: f32 = 100.0;

/// The block under the pointer.
pub struct Under {
    /// East.
    pub x: i32,
    /// The top block shown, where known.
    pub y: Option<i32>,
    /// South.
    pub z: i32,
}

/// How long the length bar is at a level.
fn length_text(level: MapLevel) -> String {
    let blocks = LENGTH as usize * level.blocks_per_pixel() / level.pixels_per_block();
    format!("{blocks} blocks")
}

/// Draws the bar in `rect`; returns the levels to go closer, negative for farther.
pub fn status(
    ui: &mut egui::Ui,
    rect: Rect,
    level: MapLevel,
    under: Option<Under>,
    drawn: &mut Vec<String>,
) -> i32 {
    let ppp = ui.ctx().pixels_per_point();
    let middle = rect.center().y;
    if let Some(under) = under {
        let values = [("X", Some(under.x)), ("Y", under.y), ("Z", Some(under.z))];
        for (i, (name, value)) in values.into_iter().enumerate() {
            let Some(value) = value else {
                continue;
            };
            let left = rect.left() + 16.0 + SLOT * i as f32;
            let painter = ui.painter();
            painter.text(
                pos2(left, middle),
                Align2::LEFT_CENTER,
                name,
                regular(14.0),
                theme::QUIET,
            );
            painter.text(
                pos2(left + 16.0, middle),
                Align2::LEFT_CENTER,
                value,
                semibold(14.0),
                theme::TEXT,
            );
            drawn.push(format!("{name} {value}"));
        }
    }

    let size = vec2(24.0, 24.0);
    let button =
        |right: f32| Rect::from_min_size(pos2(right - size.x, middle - size.y / 2.0), size);
    let last = MapLevel::ALL.len() - 1;
    let plus = button(rect.right() - 12.0);
    let closer = zoom_button(ui, plus, "plus", level != MapLevel::ALL[0]);

    let start = ((plus.left() - 8.0) * ppp - LENGTH).floor() / ppp;
    let length = LENGTH / ppp;
    let thick = (1.6 * ppp).round().max(1.0) / ppp;
    let y = (middle * ppp).round() / ppp;
    let painter = ui.painter();
    let bar = |min: Pos2, size| Rect::from_min_size(min, size);
    painter.rect_filled(bar(pos2(start, y), vec2(length, thick)), 0.0, theme::TEXT);
    for x in [start, start + length - thick] {
        let tick = bar(pos2(x, y - 4.0), vec2(thick, 8.0 + thick));
        painter.rect_filled(tick, 0.0, theme::TEXT);
    }

    // The room of the longest text, so that the minus button stays where it is.
    let longest = length_text(MapLevel::ALL[last]);
    let room = painter
        .layout_no_wrap(longest, regular(14.0), theme::TEXT)
        .size()
        .x
        .ceil();
    let text = length_text(level);
    painter.text(
        pos2(start - 8.0, middle),
        Align2::RIGHT_CENTER,
        &text,
        regular(14.0),
        theme::TEXT,
    );
    drawn.push(text);

    let minus = button(start - 8.0 - room - 8.0);
    let farther = zoom_button(ui, minus, "minus", level != MapLevel::ALL[last]);
    i32::from(closer) - i32::from(farther)
}

/// A button with a minus or a plus; true when clicked.
fn zoom_button(ui: &mut egui::Ui, rect: Rect, name: &str, enabled: bool) -> bool {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, egui::Id::unique(name), sense);
    let painter = ui.painter();
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        painter.rect_filled(rect, 3.0, theme::BUTTON);
    }
    let colour = if enabled { theme::QUIET } else { theme::LINE };
    let centre = rect.center();
    stroke(
        painter,
        centre - vec2(6.0, 0.0),
        centre + vec2(6.0, 0.0),
        colour,
    );
    if name == "plus" {
        stroke(
            painter,
            centre - vec2(0.0, 6.0),
            centre + vec2(0.0, 6.0),
            colour,
        );
    }
    enabled && response.clicked()
}

/// A line of an icon, with round ends.
fn stroke(painter: &egui::Painter, from: Pos2, to: Pos2, colour: Color32) {
    let line = Stroke::new(1.6, colour);
    painter.line_segment([from, to], line);
    for end in [from, to] {
        painter.circle_filled(end, line.width / 2.0, colour);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_the_length_at_every_level() {
        let got: Vec<String> = MapLevel::ALL.into_iter().map(length_text).collect();
        let want = [8, 16, 32, 64, 128, 256, 512, 1024, 2048].map(|n| format!("{n} blocks"));
        assert_eq!(got, want);
    }
}
