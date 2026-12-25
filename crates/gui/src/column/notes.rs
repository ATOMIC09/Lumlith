//! What the scale says about itself: two short texts while nothing is hidden, and the hints at
//! the bars and at "Hide above".

use eframe::egui::{self, Align, Id, LayerId, Order, Pos2, Rect, Stroke, pos2};

use super::{edge, place, row_heights};
use crate::about::{tip, tip_plate};
use crate::fonts::regular;
use crate::{pixels, text, theme};

/// Points from the middle of one line of a text to the middle of the next.
const LEADING: f32 = 18.0;
/// Points from the middle of the field to the middle of the first text's first line.
const UNDER_FIELD: f32 = 34.0;
/// The first text.
const DRAG: [&str; 2] = ["Drag the line down", "to look under roofs"];
/// What "Hide above" says.
pub const CUT_HINT: &str = "Hides all blocks above this height";

/// The height with the most counted columns, the higher one of equals; `min` is that of the
/// first count.
fn most_common(counts: &[u32], min: i32) -> Option<i32> {
    let counted = counts.iter().enumerate().filter(|c| *c.1 > 0);
    // The last of equals is taken, and that is the higher one.
    counted.max_by_key(|c| c.1).map(|c| min + c.0 as i32)
}

/// The index of the height a hint is about at the pixel `row` below the top of a scale `pixels`
/// high; `None` where there is no land.
pub fn pointed(counts: &[u32], pixels: u32, row: u32) -> Option<usize> {
    let n = counts.len();
    if n == 0 || row >= pixels {
        return None;
    }
    let index = if pixels as usize >= n {
        let k = (0..n).find(|&k| edge(k + 1, n, pixels) > row as f32)?;
        n - 1 - k
    } else {
        // The one with the most columns of those the row stands for, the higher one of equals.
        let (first, end) = row_heights(row, n, pixels);
        (n - end..n - first).max_by_key(|&i| counts[i])?
    };
    (counts[index] > 0).then_some(index)
}

/// What the bar of the height `y` says, with `columns` of `total` there.
pub fn share(y: i32, columns: u32, total: u64) -> Option<String> {
    if columns == 0 || total == 0 {
        return None;
    }
    let rounded = |whole: u64| (u64::from(columns) * whole + total / 2) / total;
    let tenths = rounded(1000);
    let part = match tenths {
        0 => "less than 0.1%".to_string(),
        1..100 => format!("{}.{}%", tenths / 10, tenths % 10),
        _ => format!("{}%", rounded(100)),
    };
    Some(format!("Height {y}: {part} of the land in view"))
}

/// Where the two texts stand, as the middles between their two lines: the first under the field
/// whose middle and bottom are `field`, the second as near as it may be to `bar`, the place of
/// the longest bar. A text without room is left out.
fn places(scale: Rect, field: [f32; 2], bar: Option<f32>) -> [Option<f32>; 2] {
    let [middle, mut taken] = field;
    let half = LEADING;
    let first = Some(middle + UNDER_FIELD + LEADING / 2.0).filter(|at| at + half <= scale.bottom());
    if let Some(at) = first {
        taken = at + half;
    }
    let second = bar
        .filter(|_| scale.height() >= 2.0 * half)
        .map(|at| at.clamp(scale.top() + half, scale.bottom() - half))
        .filter(|at| at - half > taken);
    [first, second]
}

/// Paints the two texts, starting at `left`, under `field` and beside the longest bar of
/// `counts`, whose first height and last are `range`.
pub fn texts(
    painter: &egui::Painter,
    scale: Rect,
    left: f32,
    field: Rect,
    range: (i32, i32),
    counts: &[u32],
    drawn: &mut Vec<String>,
) {
    let common = most_common(counts, range.0);
    let bar = common.map(|y| scale.top() + place(y, range, scale.height()));
    let [first, second] = places(scale, [field.center().y, field.bottom()], bar);
    let mut say = |middle: f32, lines: [&str; 2]| {
        for (line, off) in lines.iter().zip([-0.5, 0.5]) {
            let at = pos2(left, middle + off * LEADING);
            text::line(painter, at, Align::Min, line, regular(13.0), theme::QUIET);
        }
        drawn.push(lines.join(" "));
    };
    if let Some(middle) = first {
        say(middle, DRAG);
    }
    if let (Some(middle), Some(bar), Some(y)) = (second, bar, common) {
        let number = format!("in view: {y}");
        say(middle, ["Most common height", &number]);
        let ppp = painter.ctx().pixels_per_point();
        let thin = pixels::width(ppp, 1.0);
        // The middle of a line that covers whole pixels.
        let on = |y: f32| pixels::edge(ppp, y - thin / 2.0) + thin / 2.0;
        let from = pos2(pixels::edge(ppp, scale.right() + 4.0), on(bar));
        let to = pos2(pixels::edge(ppp, left - 4.0), on(middle));
        painter.line_segment([from, to], Stroke::new(thin, theme::QUIET));
    }
}

/// What a hint for the pointer at `at` hangs under: the pointer's row, ending at `right`, or
/// the field where the plate would touch one of `keep`, the label and the field of
/// "Hide above".
fn anchor(painter: &egui::Painter, at: Pos2, right: f32, keep: [Rect; 2], says: &str) -> Rect {
    // The row, with the room the pointer's picture takes below it.
    let row = Rect::from_min_max(pos2(at.x, at.y - 4.0), pos2(right, at.y + 12.0));
    let (plate, _) = tip_plate(painter, row, says);
    let [_, field] = keep;
    if keep.iter().any(|r| plate.intersects(*r)) {
        field
    } else {
        row
    }
}

/// Paints a hint for the pointer at `at` over the window, under its row and ending at `right`,
/// leaving `keep` free as [`anchor`] says.
pub fn hint(
    ctx: &egui::Context,
    at: Pos2,
    right: f32,
    keep: Option<[Rect; 2]>,
    says: &str,
    drawn: &mut Vec<String>,
) {
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("scale hint")));
    // Without anything to keep free, a place of no size far away is never touched.
    let keep = keep.unwrap_or([Rect::NOTHING; 2]);
    let under = anchor(&painter, at, right, keep, says);
    tip(&painter, under, says);
    drawn.push(says.to_string());
}

#[cfg(test)]
mod tests;
