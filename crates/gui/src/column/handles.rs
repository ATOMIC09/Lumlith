//! The handles at the ends of the scale's lines, and the "x" in the field of "Hide above".

use eframe::egui::{
    self, CursorIcon, Id, LayerId, Order, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2,
};

use super::{Line, held_line, line_rect};
use crate::about::{tip, tip_wanted};
use crate::box_view::HANDLE;
use crate::focus::{self, Region};
use crate::{pixels, theme};

/// Size of the place of the "x".
const CROSS: Vec2 = vec2(22.0, 24.0);
/// Room between the "x" and the right edge of its field.
const CROSS_IN: f32 = 3.0;
/// What the "x" says.
const ALL_HINT: &str = "Show all blocks";

/// The handle of a line at `at` down the scale: "Hide above" has it at the left end, the lines
/// of the box at the right one.
pub fn handle_rect(ppp: f32, scale: Rect, line: Line, at: f32) -> Rect {
    let x = match line {
        Line::Cut => scale.left(),
        Line::Top | Line::Bottom => scale.right(),
    };
    let middle = line_rect(ppp, scale, at, line.thick()).center().y;
    pixels::around(ppp, pos2(x, middle), Vec2::splat(HANDLE))
}

/// The line a press or the wheel at `at` is for: that of the handle there, else as
/// [`held_line`] says.
pub fn held_at(at: Pos2, ppp: f32, scale: Rect, cut: f32, boxed: Option<[f32; 2]>) -> Option<Line> {
    let on = |line, y| handle_rect(ppp, scale, line, y).contains(at);
    if on(Line::Cut, cut) {
        return Some(Line::Cut);
    }
    match boxed.map(|[t, b]| (on(Line::Top, t), on(Line::Bottom, b))) {
        // Both: as between their lines, with "Hide above" out of the way.
        Some((true, true)) => held_line(at.y, f32::INFINITY, boxed),
        Some((true, false)) => Some(Line::Top),
        Some((false, true)) => Some(Line::Bottom),
        _ => held_line(at.y, cut, boxed),
    }
}

/// The place of the "x" at the right end of `field`.
fn cross_rect(field: Rect) -> Rect {
    let middle = field.right() - CROSS_IN - CROSS.x / 2.0;
    Rect::from_center_size(pos2(middle, field.center().y), CROSS)
}

/// The room of `field` left of the "x", for the number.
pub fn left_of_cross(field: Rect) -> Rect {
    field.with_max_x(cross_rect(field).left())
}

/// The id of the "x".
pub fn cross_id() -> Id {
    Id::unique("show all blocks")
}

/// The "x" in `field`; true when a click, Enter or Space asks for all blocks. A hint that is
/// wanted goes into `drawn` and is painted over the window.
pub fn cross(ui: &mut egui::Ui, field: Rect, drawn: &mut Vec<String>) -> bool {
    let ctx = ui.ctx().clone();
    let ppp = ctx.pixels_per_point();
    let rect = pixels::rect(ppp, cross_rect(field));
    let response = ui.interact(rect, cross_id(), Sense::click());
    focus::stop(&ctx, Region::Side, response.id, rect);
    let colour = if response.hovered() {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
        ui.painter().rect_filled(rect, 3.0, theme::CHOSEN);
        theme::TEXT
    } else {
        theme::QUIET
    };
    let corner = rect.center() - vec2(4.5, 4.5);
    let corner = pos2(pixels::edge(ppp, corner.x), pixels::edge(ppp, corner.y));
    for [from, to] in [[(0.0, 0.0), (9.0, 9.0)], [(9.0, 0.0), (0.0, 9.0)]] {
        let ends = [from, to].map(|(x, y)| corner + vec2(x, y));
        ui.painter().line_segment(ends, Stroke::new(1.4, colour));
        for end in ends {
            ui.painter().circle_filled(end, 0.7, colour);
        }
    }
    if tip_wanted(&ctx, &response) {
        let layer = LayerId::new(Order::Tooltip, Id::unique("show all hint"));
        tip(&ctx.layer_painter(layer), rect, ALL_HINT);
        drawn.push(ALL_HINT.to_string());
    }
    response.clicked()
}
