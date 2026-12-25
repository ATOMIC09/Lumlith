//! The status bar under the map: block and biome under the pointer, the length bar and zoom.

use eframe::egui::{self, Align, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, pos2, vec2};
use map::MapLevel;

use crate::block_name::Named;
use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::{pixels, text, theme};

/// Physical pixels of the length bar.
const LENGTH: f32 = 128.0;
/// Width of one of the position's slots.
const SLOT: f32 = 100.0;
/// Where what follows the position's three slots begins, from the bar's left edge.
pub const AFTER_POSITION: f32 = 16.0 + 3.0 * SLOT;

/// Room left of the zoom group: the position's margin, its three slots and a gap.
const POSITION: f32 = AFTER_POSITION + 8.0;

/// Where the zoom group goes, in points from the bar's left edge.
#[derive(Debug, PartialEq)]
struct Zoom {
    /// The right edge of the minus button.
    minus: f32,
    /// The left end of the length line; `None` where the bar is too narrow for it and its text.
    line: Option<f32>,
    /// The left edge of the plus button.
    plus: f32,
}

/// Places the zoom group in a bar `width` wide, with `room` for the length text.
fn zoom_places(width: f32, ppp: f32, room: f32) -> Zoom {
    let plus = width - 12.0 - 24.0;
    let line = ((plus - 8.0) * ppp - LENGTH).floor() / ppp;
    let minus = line - 8.0 - room - 8.0;
    if minus - 24.0 < POSITION {
        Zoom {
            minus: plus - 8.0,
            line: None,
            plus,
        }
    } else {
        Zoom {
            minus,
            line: Some(line),
            plus,
        }
    }
}

/// The block under the pointer.
pub struct Under {
    /// East.
    pub x: i32,
    /// The top block shown, where known.
    pub y: Option<i32>,
    /// South.
    pub z: i32,
}

/// Whether a name `width` wide has room between the position and the zoom group. It goes before
/// the length bar does.
fn name_fits(zoom: &Zoom, width: f32) -> bool {
    zoom.line.is_some() && POSITION + width + 8.0 <= zoom.minus - 24.0
}

/// The fullest text of `named` that has room, by the width `measure` gives; none is cut off.
fn name_text(zoom: &Zoom, named: &Named, measure: impl Fn(&str) -> f32) -> Option<String> {
    named.texts().find(|text| name_fits(zoom, measure(text)))
}

/// How long the length bar is at a level.
fn length_text(level: MapLevel) -> String {
    // A power of two, so it is exact, also below 1.
    let blocks =
        f64::from(LENGTH) * level.blocks_per_pixel() as f64 / level.pixels_per_block() as f64;
    let unit = if blocks == 1.0 { "block" } else { "blocks" };
    format!("{blocks} {unit}")
}

/// Writes X, Y and Z at the left end of the status bar `rect`, each in a place of its own.
pub fn position(ui: &egui::Ui, rect: Rect, block: [Option<i32>; 3], drawn: &mut Vec<String>) {
    let middle = rect.center().y;
    for (i, (name, value)) in ["X", "Y", "Z"].into_iter().zip(block).enumerate() {
        let Some(value) = value else {
            continue;
        };
        let left = rect.left() + 16.0 + SLOT * i as f32;
        let painter = ui.painter();
        text::line(
            painter,
            pos2(left, middle),
            Align::Min,
            name,
            regular(14.0),
            theme::QUIET,
        );
        text::line(
            painter,
            pos2(left + 16.0, middle),
            Align::Min,
            value,
            semibold(14.0),
            theme::TEXT,
        );
        drawn.push(format!("{name} {value}"));
    }
}

/// Draws the bar in `rect`, with what is under the pointer; returns the levels to go closer, negative for farther.
pub fn status_named(
    ui: &mut egui::Ui,
    rect: Rect,
    level: MapLevel,
    under: Option<Under>,
    name: Option<Named>,
    drawn: &mut Vec<String>,
) -> i32 {
    let ppp = ui.ctx().pixels_per_point();
    let middle = rect.center().y;
    if let Some(under) = under {
        position(ui, rect, [Some(under.x), under.y, Some(under.z)], drawn);
    }

    let size = vec2(24.0, 24.0);
    let button =
        |right: f32| Rect::from_min_size(pos2(right - size.x, middle - size.y / 2.0), size);
    let last = MapLevel::ALL.len() - 1;
    // The room of the longest text, so that the minus button stays where it is.
    let longest = length_text(MapLevel::ALL[last]);
    let room = ui
        .painter()
        .layout_no_wrap(longest, regular(14.0), theme::TEXT)
        .size()
        .x
        .ceil();
    let places = zoom_places(rect.width(), ppp, room);
    if let Some(name) = name {
        let painter = ui.painter();
        let lay =
            |text: &str| painter.layout_no_wrap(text.to_string(), semibold(14.0), theme::TEXT);
        if let Some(words) = name_text(&places, &name, |t| lay(t).size().x.ceil()) {
            let at = pos2(rect.left() + AFTER_POSITION, middle);
            text::galley(painter, at, Align::Min, lay(&words), theme::TEXT);
            drawn.push(words);
        }
    }
    let plus = button(rect.left() + places.plus + size.x);
    let closer = zoom_button(ui, plus, "plus", level != MapLevel::ALL[0]);

    if let Some(start) = places.line {
        let start = rect.left() + start;
        let length = LENGTH / ppp;
        let thick = (1.6 * ppp).round().max(1.0) / ppp;
        let y = (middle * ppp).round() / ppp;
        let painter = ui.painter();
        let bar = |min: Pos2, size| Rect::from_min_size(min, size);
        painter.rect_filled(bar(pos2(start, y), vec2(length, thick)), 0.0, theme::TEXT);
        let reach = pixels::width(ppp, 4.0);
        for x in [start, start + length - thick] {
            let tick = bar(pos2(x, y - reach), vec2(thick, 2.0 * reach + thick));
            painter.rect_filled(tick, 0.0, theme::TEXT);
        }
        let words = length_text(level);
        text::line(
            painter,
            pos2(start - 8.0, middle),
            Align::Max,
            &words,
            regular(14.0),
            theme::TEXT,
        );
        drawn.push(words);
    }

    let minus = button(rect.left() + places.minus);
    let farther = zoom_button(ui, minus, "minus", level != MapLevel::ALL[last]);
    i32::from(closer) - i32::from(farther)
}

/// A button with a minus or a plus; true when clicked.
fn zoom_button(ui: &mut egui::Ui, rect: Rect, name: &str, enabled: bool) -> bool {
    // Also while disabled, so that the focus stays when the last level is reached.
    let response = ui.interact(rect, egui::Id::unique(name), Sense::click());
    if enabled || response.has_focus() {
        focus::stop(ui.ctx(), Region::Status, response.id, rect);
    }
    let painter = ui.painter();
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        painter.rect_filled(rect, 3.0, theme::BUTTON);
    }
    let colour = if enabled { theme::QUIET } else { theme::LINE };
    let ppp = ui.ctx().pixels_per_point();
    let centre = pos2(
        pixels::edge(ppp, rect.center().x),
        pixels::edge(ppp, rect.center().y),
    );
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
pub fn stroke(painter: &egui::Painter, from: Pos2, to: Pos2, colour: Color32) {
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
    fn a_narrow_bar_leaves_out_the_length() {
        // About the width of the longest length text.
        let room = 75.0;
        for width in [479.0, 600.0] {
            let narrow = zoom_places(width, 1.0, room);
            assert_eq!(narrow.line, None);
            assert_eq!(narrow.plus, width - 36.0);
            assert_eq!(narrow.minus, narrow.plus - 8.0);
            assert!(narrow.minus - 24.0 >= POSITION);
        }
        let wide = zoom_places(1279.0, 1.0, room);
        assert_eq!(wide.plus, 1243.0);
        assert_eq!(wide.line, Some(1107.0));
        assert_eq!(wide.minus, 1016.0);
    }

    #[test]
    fn the_name_goes_before_the_length_bar() {
        let room = 75.0;
        let wide = zoom_places(1279.0, 1.0, room);
        assert!(name_fits(&wide, 200.0));
        // The length bar stays where the name no longer fits.
        let tighter = zoom_places(700.0, 1.0, room);
        assert!(tighter.line.is_some() && !name_fits(&tighter, 200.0));
        assert!(name_fits(&tighter, 60.0));
        // Without the length bar there is no name either.
        let narrow = zoom_places(479.0, 1.0, room);
        assert!(narrow.line.is_none() && !name_fits(&narrow, 1.0));
    }

    #[test]
    fn the_biome_goes_before_the_block() {
        let zoom = zoom_places(1279.0, 1.0, 75.0);
        let named = Named {
            block: "Grass block".into(),
            biome: Some("Cherry grove".into()),
        };
        // The widest name that fits, and a text of each kind measured against it.
        let most = zoom.minus - 24.0 - 8.0 - POSITION;
        let said = |both: f32, block: f32| {
            name_text(
                &zoom,
                &named,
                |t| if t.contains(',') { both } else { block },
            )
        };
        let both = Some("Grass block, Cherry grove".to_string());
        assert_eq!(said(most, 0.0), both);
        assert_eq!(said(most + 1.0, most).as_deref(), Some("Grass block"));
        assert_eq!(said(most + 2.0, most + 1.0), None);
    }

    #[test]
    fn says_the_length_at_every_level() {
        let got: Vec<String> = MapLevel::ALL.into_iter().map(length_text).collect();
        let mut want = vec!["0.5 blocks".to_string(), "1 block".to_string()];
        want.extend((1..=11).map(|n| format!("{} blocks", 1 << n)));
        assert_eq!(got, want);
    }
}
