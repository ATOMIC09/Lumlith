//! Where texts stand: the middle of the capital letters goes on the middle asked for, so that
//! words in bars, buttons and fields look centred and share a line.

use std::sync::Arc;

use eframe::egui::{Align, Color32, FontId, Galley, Painter, Pos2, Rect, pos2};

use crate::pixels;

/// How far below the top of a row of `font` the middle of a capital letter lies.
fn cap_middle(painter: &Painter, font: FontId) -> f32 {
    let capital = painter.layout_no_wrap("H".to_string(), font, Color32::WHITE);
    let row = &capital.rows[0];
    let glyph = &row.glyphs[0];
    glyph.pos.y + glyph.uv_rect.offset.y + glyph.uv_rect.size.y / 2.0
}

/// How far below its top the optical middle of a laid out text lies: halfway between the
/// middles of the capitals of its first and last row.
fn middle(painter: &Painter, galley: &Galley) -> f32 {
    let (Some(first), Some(last)) = (galley.rows.first(), galley.rows.last()) else {
        return galley.size().y / 2.0;
    };
    let font = galley.job.sections[0].format.font_id.clone();
    (first.pos.y + last.pos.y) / 2.0 + cap_middle(painter, font)
}

/// Where the top of `galley` goes for its optical middle to be at the height `at`.
pub fn top(painter: &Painter, galley: &Galley, at: f32) -> f32 {
    pixels::edge(
        painter.ctx().pixels_per_point(),
        at - middle(painter, galley),
    )
}

/// Draws `galley` with its optical middle at `at.y`; `at.x` is its left edge, middle or right
/// edge as `align` says. Returns where it was drawn.
pub fn galley(
    painter: &Painter,
    at: Pos2,
    align: Align,
    galley: Arc<Galley>,
    colour: Color32,
) -> Rect {
    let size = galley.size();
    let left = match align {
        Align::Min => at.x,
        Align::Center => at.x - size.x / 2.0,
        Align::Max => at.x - size.x,
    };
    let ppp = painter.ctx().pixels_per_point();
    let min = pos2(pixels::edge(ppp, left), top(painter, &galley, at.y));
    // A centred or right aligned job has its own left edge.
    let shift = galley.rect.left();
    painter.galley(min - eframe::egui::vec2(shift, 0.0), galley, colour);
    Rect::from_min_size(min, size)
}

/// Draws one line of text, placed as [`galley`] places it.
pub fn line(
    painter: &Painter,
    at: Pos2,
    align: Align,
    text: impl ToString,
    font: FontId,
    colour: Color32,
) -> Rect {
    let laid = painter.layout_no_wrap(text.to_string(), font, colour);
    galley(painter, at, align, laid, colour)
}

/// How far a box of one line, centred by its row, is to be moved down for the letters of
/// `font` to be in the optical middle; negative is up.
pub fn shift(painter: &Painter, font: FontId) -> f32 {
    let row = painter.layout_no_wrap("H".to_string(), font.clone(), Color32::WHITE);
    let ppp = painter.ctx().pixels_per_point();
    pixels::edge(ppp, row.size().y / 2.0 - cap_middle(painter, font))
}
