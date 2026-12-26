//! Where texts stand: the middle of the capital letters goes on the middle asked for, so that
//! words in bars, buttons and fields look centred and share a line.

use std::borrow::Cow;
use std::sync::Arc;

use eframe::egui::{Align, Color32, FontId, Galley, Painter, Pos2, Rect, pos2};
use unicode_general_category::{GeneralCategory, get_general_category};

use crate::pixels;

/// Draws nothing and ends the cluster before it.
const APART: char = '\u{2060}';

/// `words` as they are to be laid out, for everything that may hold a name the user gave; never
/// for paths, files or the clipboard.
///
/// A mark after a space, or first of all, is one cluster with it, and a cluster takes its font
/// from its first character: a space's font need not have the mark, which is then not seen.
pub fn shown(words: &str) -> Cow<'_, str> {
    let mut out = String::new();
    // How much of `words` is in `out`.
    let mut taken = 0;
    let mut open = true;
    for (at, c) in words.char_indices() {
        if open && joins(c) {
            out += &words[taken..at];
            out.push(APART);
            taken = at;
        }
        open = c.is_whitespace();
    }
    if taken == 0 && out.is_empty() {
        return Cow::Borrowed(words);
    }
    out += &words[taken..];
    Cow::Owned(out)
}

/// Whether `c` joins the cluster before it.
fn joins(c: char) -> bool {
    // The Thai and Lao vowel "am" counts as a letter and joins all the same.
    matches!(c, '\u{0e33}' | '\u{0eb3}')
        || matches!(
            get_general_category(c),
            GeneralCategory::NonspacingMark
                | GeneralCategory::SpacingMark
                | GeneralCategory::EnclosingMark
        )
}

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
    let laid = painter.layout_no_wrap(shown(&text.to_string()).into_owned(), font, colour);
    galley(painter, at, align, laid, colour)
}

/// How far a box of one line, centred by its row, is to be moved down for the letters of
/// `font` to be in the optical middle; negative is up.
pub fn shift(painter: &Painter, font: FontId) -> f32 {
    let row = painter.layout_no_wrap("H".to_string(), font.clone(), Color32::WHITE);
    let ppp = painter.ctx().pixels_per_point();
    pixels::edge(ppp, row.size().y / 2.0 - cap_middle(painter, font))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_that_stands_alone_is_set_apart() {
        // A space between all letters, and the mark first of all.
        assert_eq!(shown("ห ิ น ำ"), "ห \u{2060}ิ น \u{2060}ำ");
        assert_eq!(shown("ี แ"), "\u{2060}ี แ");
        // Only the first of two marks is set apart from the space.
        assert_eq!(shown(" ิ่"), " \u{2060}ิ่");
        for plain in ["", "หินสีแดง น้ำ ผู้ใหญ่", "My World 1", "a\u{301}"]
        {
            assert!(matches!(shown(plain), Cow::Borrowed(s) if s == plain));
        }
    }
}
