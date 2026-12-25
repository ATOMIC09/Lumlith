//! How the render box and its button look.

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Align, Color32, CursorIcon, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2, vec2,
};

use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::render_box::{GRIP, grip_centre, handles, label_places, size_text};
use crate::status::stroke;
use crate::{pixels, text, theme};

/// The side of a handle.
pub const HANDLE: f32 = 12.0;
/// Room in a size plate around its text.
const PADDING: Vec2 = vec2(8.0, 4.0);

/// The button that begins and ends the draw mode; true when clicked.
pub fn button(
    ui: &mut egui::Ui,
    rect: Rect,
    drawing: bool,
    has_box: bool,
    drawn: &mut Vec<String>,
) -> bool {
    let response = ui.interact(rect, egui::Id::unique("draw box"), Sense::click());
    focus::stop(ui.ctx(), Region::Side, response.id, rect);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let clicked = response.clicked();
    // Shows the mode the click leads to.
    let drawing = drawing != clicked;
    let (words, fill, font, colour) = if drawing {
        let font = regular(14.0);
        ("Drag on the map", theme::CHOSEN, font, theme::TEXT)
    } else if has_box {
        (
            "Draw new box for 3D",
            theme::BUTTON,
            regular(14.0),
            theme::TEXT,
        )
    } else {
        // The first box is the way into 3D, which the words say.
        let font = semibold(14.0);
        ("Draw box for 3D", theme::ACCENT, font, theme::DARK)
    };
    ui.painter().rect_filled(rect, 3.0, fill);
    text::line(
        ui.painter(),
        rect.center(),
        Align::Center,
        words,
        font,
        colour,
    );
    drawn.push(words.to_string());
    clicked
}

/// A button with `words`, `high` high, whose right end and middle are at `at`; returns its
/// rectangle and whether it was clicked.
pub fn text_button(
    ui: &mut egui::Ui,
    at: Pos2,
    high: f32,
    words: &str,
    id: &str,
    region: Region,
    drawn: &mut Vec<String>,
) -> (Rect, bool) {
    let painter = ui.painter();
    let galley = painter.layout_no_wrap(words.to_string(), regular(14.0), theme::TEXT);
    let size = vec2(galley.size().x.ceil() + 2.0 * 12.0, high);
    let min = Pos2::new(at.x - size.x, at.y - size.y / 2.0);
    let rect = Rect::from_min_size(min.round(), size);
    painter.rect_filled(rect, 3.0, theme::BUTTON);
    text::galley(painter, rect.center(), Align::Center, galley, theme::TEXT);
    drawn.push(words.to_string());
    let response = ui.interact(rect, egui::Id::unique(id), Sense::click());
    focus::stop(ui.ctx(), region, response.id, rect);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    (rect, response.clicked())
}

/// "Screenshot" at the right end of the top bar `bar`, "Open scene" left of it while `open` asks
/// for it, and `note` left of them, not beginning before `least`; returns which of the two was
/// clicked.
pub fn screenshot_button(
    ui: &mut egui::Ui,
    bar: Rect,
    open: bool,
    least: f32,
    note: Option<(&str, Color32)>,
    drawn: &mut Vec<String>,
) -> (bool, bool) {
    let at = Pos2::new(bar.right() - 16.0, bar.center().y);
    let (button, shot) = text_button(ui, at, 32.0, "Screenshot", "screenshot", Region::Bar, drawn);
    let mut left = button.left();
    let mut opened = false;
    if open {
        let at = Pos2::new(left - 8.0, bar.center().y);
        let id = "open scene here";
        let (button, clicked) = text_button(ui, at, 32.0, "Open scene", id, Region::Bar, drawn);
        (left, opened) = (button.left(), clicked);
    }
    if let Some((note, colour)) = note {
        // A long reason stops short of what is left of it, and is whole as its hint.
        let right = left - 12.0;
        let room = (right - least).max(0.0);
        let mut job = LayoutJob::simple_singleline(note.to_string(), regular(14.0), colour);
        job.wrap = TextWrapping::truncate_at_width(room);
        let painter = ui.painter();
        let galley = painter.layout_job(job);
        let elided = galley.elided;
        let at = Pos2::new(right, bar.center().y);
        let shown = text::galley(painter, at, Align::Max, galley, colour);
        drawn.push(note.to_string());
        if elided {
            ui.interact(shown, egui::Id::unique("bar note"), Sense::hover())
                .on_hover_text(note);
        }
    }
    (shot, opened)
}

/// The box at `shape`, `size` blocks large, on the map at `area`; `shade` darkens what is
/// outside it. The painter is clipped to the map.
pub fn paint(
    painter: &Painter,
    area: Rect,
    shape: Rect,
    size: [i32; 2],
    shade: bool,
    drawn: &mut Vec<String>,
) {
    if shade {
        darken(painter, area, shape);
    }
    let ppp = painter.ctx().pixels_per_point();
    if shape.intersects(area) {
        // The dark stroke shows 1 point wide on both sides of the accent one.
        let line = pixels::width(ppp, 2.0);
        let edge = pixels::width(ppp, 1.0);
        let inner = pixels::rect(ppp, shape.expand(line / 2.0));
        let outer = inner.expand(edge);
        painter.rect_stroke(
            outer,
            0.0,
            Stroke::new(line + 2.0 * edge, theme::DARK),
            StrokeKind::Inside,
        );
        painter.rect_stroke(
            inner,
            0.0,
            Stroke::new(line, theme::ACCENT),
            StrokeKind::Inside,
        );
        for at in handles(shape) {
            handle(painter, at, theme::ACCENT);
        }
    }
    if let Some(at) = grip_centre(shape, area) {
        grip(painter, at);
    }
    let galleys = size.map(|n| painter.layout_no_wrap(size_text(n), semibold(14.0), theme::ACCENT));
    let sizes = [0, 1].map(|i| galleys[i].size() + PADDING * 2.0);
    let places = label_places(shape, area, sizes);
    for (galley, place) in galleys.into_iter().zip(places) {
        if let Some(place) = place {
            painter.rect_filled(place, 3.0, theme::DARK);
            drawn.push(galley.text().to_string());
            text::galley(
                painter,
                place.center(),
                Align::Center,
                galley,
                theme::ACCENT,
            );
        }
    }
}

/// A square handle of `colour` around `at`, with a dark edge.
pub fn handle(painter: &Painter, at: Pos2, colour: Color32) {
    let ppp = painter.ctx().pixels_per_point();
    let square = pixels::around(ppp, at, Vec2::splat(HANDLE));
    painter.rect_filled(square, 0.0, theme::DARK);
    painter.rect_filled(square.shrink(pixels::width(ppp, 1.0)), 0.0, colour);
}

/// Black over the parts of `area` outside `shape`.
fn darken(painter: &Painter, area: Rect, shape: Rect) {
    let colour = Color32::from_black_alpha((theme::BOX_SHADE * 255.0).round() as u8);
    let hole = Rect::from_min_max(
        shape.min.clamp(area.min, area.max),
        shape.max.clamp(area.min, area.max),
    );
    let part = |x0, y0, x1, y1| Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
    let around = [
        part(area.left(), area.top(), area.right(), hole.top()),
        part(area.left(), hole.bottom(), area.right(), area.bottom()),
        part(area.left(), hole.top(), hole.left(), hole.bottom()),
        part(hole.right(), hole.top(), area.right(), hole.bottom()),
    ];
    for rect in around {
        painter.rect_filled(rect, 0.0, colour);
    }
}

/// The plate with the four-way arrow.
fn grip(painter: &Painter, at: Pos2) {
    let ppp = painter.ctx().pixels_per_point();
    let plate = pixels::around(ppp, at, Vec2::splat(GRIP));
    let at = plate.center();
    painter.rect_filled(plate, 3.0, theme::GRIP_PLATE);
    for out in [
        vec2(1.0, 0.0),
        vec2(-1.0, 0.0),
        vec2(0.0, 1.0),
        vec2(0.0, -1.0),
    ] {
        let tip = at + out * 9.0;
        let across = vec2(out.y, out.x);
        // A gap in the middle and short heads, so that four arrows show and not one shape.
        stroke(painter, at + out * 2.0, tip, theme::ACCENT);
        for side in [across, -across] {
            stroke(painter, tip, tip + (side - out) * 2.5, theme::ACCENT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_says_what_the_box_is_for() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::system_fonts().unwrap());
        for (drawing, has_box, words) in [
            (false, false, "Draw box for 3D"),
            (false, true, "Draw new box for 3D"),
            (true, false, "Drag on the map"),
            (true, true, "Drag on the map"),
        ] {
            let mut drawn = Vec::new();
            let mut output = ctx.run_ui(egui::RawInput::default(), |root| {
                let rect = Rect::from_min_size(Pos2::ZERO, vec2(280.0, 36.0));
                button(root, rect, drawing, has_box, &mut drawn);
            });
            output.textures_delta.clear();
            assert_eq!(drawn, [words]);
        }
    }
}
