//! How the render box and its button look.

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2, vec2,
};

use crate::fonts::{regular, semibold};
use crate::render_box::{GRIP, grip_centre, handles, label_places, size_text};
use crate::status::stroke;
use crate::theme;

/// The side of a handle.
const HANDLE: f32 = 12.0;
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
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let clicked = response.clicked();
    // Shows the mode the click leads to.
    let drawing = drawing != clicked;
    let (text, fill, font, colour) = if drawing {
        let font = regular(14.0);
        ("Drag on the map", theme::CHOSEN, font, theme::TEXT)
    } else if has_box {
        ("Draw box", theme::BUTTON, regular(14.0), theme::TEXT)
    } else {
        ("Draw box", theme::ACCENT, semibold(14.0), theme::DARK)
    };
    ui.painter().rect_filled(rect, 3.0, fill);
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, text, font, colour);
    drawn.push(text.to_string());
    clicked
}

/// The button that saves the scene, at the right end of the top bar `bar`, and `note` left of
/// it, not beginning before `least`; returns whether it was clicked and where the world's name has to end.
pub fn save_button(
    ui: &mut egui::Ui,
    bar: Rect,
    least: f32,
    note: Option<(&str, Color32)>,
    drawn: &mut Vec<String>,
) -> (bool, f32) {
    let text = "Save scene";
    let painter = ui.painter();
    let galley = painter.layout_no_wrap(text.to_string(), regular(14.0), theme::TEXT);
    let size = vec2(galley.size().x.ceil() + 2.0 * 12.0, 32.0);
    let at = Pos2::new(bar.right() - 16.0 - size.x, bar.center().y - size.y / 2.0);
    let rect = Rect::from_min_size(at.round(), size);
    painter.rect_filled(rect, 3.0, theme::BUTTON);
    painter.galley(
        (rect.center() - galley.size() / 2.0).round(),
        galley,
        theme::TEXT,
    );
    drawn.push(text.to_string());
    let mut end = rect.left() - 16.0;
    if let Some((note, colour)) = note {
        // A long reason stops short of what is left of it.
        let right = rect.left() - 12.0;
        let room = (right - least).max(0.0);
        let mut job = LayoutJob::simple_singleline(note.to_string(), regular(14.0), colour);
        job.wrap = TextWrapping::truncate_at_width(room);
        let galley = painter.layout_job(job);
        let at = Pos2::new(
            right - galley.size().x,
            bar.center().y - galley.size().y / 2.0,
        );
        end = at.x - 16.0;
        painter.galley(at.round(), galley, colour);
        drawn.push(note.to_string());
    }
    let response = ui.interact(rect, egui::Id::unique("save scene"), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    (response.clicked(), end)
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
    if shape.intersects(area) {
        // The dark stroke shows 1 point wide on both sides of the accent one.
        for (width, colour) in [(4.0, theme::DARK), (2.0, theme::ACCENT)] {
            painter.rect_stroke(shape, 0.0, Stroke::new(width, colour), StrokeKind::Middle);
        }
        for at in handles(shape) {
            let handle = Rect::from_center_size(at, Vec2::splat(HANDLE));
            painter.rect_filled(handle, 0.0, theme::DARK);
            painter.rect_filled(handle.shrink(1.0), 0.0, theme::ACCENT);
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
            painter.galley(place.min + PADDING, galley, theme::ACCENT);
        }
    }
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
    let plate = Rect::from_center_size(at, Vec2::splat(GRIP));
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
