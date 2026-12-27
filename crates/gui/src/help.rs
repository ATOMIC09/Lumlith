//! The panel under "?": the keys of the tab on screen, and a way to report a problem. Like the
//! menu it takes its input before the window sees it, so that a press that closes it does nothing
//! else and no key it lists acts behind it.

use std::sync::Arc;

use eframe::egui::{
    self, Align, Color32, Context, CursorIcon, Event, Galley, Id, Key, LayerId, Order, Painter,
    PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2,
};

use crate::about::{outward, source};
use crate::focus::{self, Region};
use crate::fonts::{regular, semibold};
use crate::newer::CURRENT;
use crate::opened::Tab;
use crate::{pixels, text, theme, view_keys};

/// The least width of the panel.
const WIDTH: f32 = 328.0;
/// Room left and right of what a row says.
const SIDE: f32 = 16.0;
/// Room above the heading and below the last row.
const TOP: f32 = 8.0;
const BOTTOM: f32 = 4.0;
const HEADING: f32 = 32.0;
const ROW: f32 = 31.0;
/// Room after the last key's row, the room of the line and the row under it.
const AFTER_ROWS: f32 = 4.0;
const BETWEEN: f32 = 9.0;
const REPORT: f32 = 36.0;
/// From the report row's shape to the panel's edge.
const MARGIN: f32 = 6.0;
/// The least room between an action and its keys.
const GAP: f32 = 24.0;
/// A key's plate: its height, least width and room around its name, and the space to the next.
const PLATE: f32 = 22.0;
const LEAST_PLATE: f32 = 24.0;
const PLATE_SIDE: f32 = 7.0;
const APART: f32 = 5.0;
/// Said between two ways to do the same; no key has this name.
const OR: &str = "or";
/// The keys that act on a view and are listed, by their places.
const LISTED: [Key; 8] = [
    Key::W,
    Key::A,
    Key::S,
    Key::D,
    Key::E,
    Key::Q,
    Key::P,
    Key::Home,
];
/// What the last row says.
pub const REPORT_WORDS: &str = "Report a problem";

/// An action and its keys.
type Row = (&'static str, &'static [&'static str]);

/// The keys that copy the picture.
const COPY: &[&str] = if cfg!(target_os = "macos") {
    &["Cmd", "C"]
} else {
    &["Ctrl", "C"]
};

/// The panel's heading and rows on a tab.
fn rows(tab: Tab) -> (&'static str, &'static [Row]) {
    const MOVE: &[&str] = &["Drag", OR, "W", "A", "S", "D"];
    match tab {
        Tab::Preview => (
            "Keys in 3D",
            &[
                ("Look around", &["Drag"]),
                ("Fly", &["W", "A", "S", "D"]),
                ("Up and down", &["E", "Q"]),
                ("Five times faster", &["Ctrl"]),
                ("Flying speed", &["Wheel"]),
                ("Turn around a block", &["Right click"]),
                ("Screenshot", &["P"]),
                ("Copy the picture", COPY),
            ],
        ),
        Tab::Map => (
            "Keys on the map",
            &[
                ("Move the map", MOVE),
                ("Zoom", &["Wheel"]),
                ("Find", &["Ctrl", "F"]),
                ("Menu for a block", &["Right click"]),
                ("Back to the start", &["Home"]),
                ("Screenshot", &["P"]),
                ("Copy the picture", COPY),
            ],
        ),
        Tab::Iso => (
            "Keys in isometric",
            &[
                ("Move the view", MOVE),
                ("Zoom", &["Wheel"]),
                ("Turn left and right", &["Q", "E"]),
                ("Find", &["Ctrl", "F"]),
                ("Menu for a block", &["Right click"]),
                ("Back to the start", &["Home"]),
                ("Screenshot", &["P"]),
                ("Copy the picture", COPY),
            ],
        ),
    }
}

/// Where a new issue about this version is written: the version and nothing else is filled in.
pub fn report_address(source: &str, version: &str) -> String {
    let body = format!("Lumlith {version}\n\n");
    let escaped: String = body
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect();
    format!("{source}/issues/new?body={escaped}")
}

/// The id of the "?" button.
pub fn button_id() -> Id {
    Id::unique("keys and help")
}

/// The id of the report row.
pub fn row_id() -> Id {
    Id::unique("report a problem")
}

/// The panel, open or not.
pub struct Help {
    open: bool,
    /// The source's address; without one there is no report row.
    source: Option<&'static str>,
    /// Where "?" was drawn last; nothing while there is none.
    button: Rect,
    /// Where the panel and its report row were drawn last.
    panel: Rect,
    row: Rect,
    /// Buttons whose press the panel took, so their release is its own too.
    swallowed: Vec<PointerButton>,
    /// The left button went down on the report row.
    pressed: bool,
    /// The address to open.
    report: Option<String>,
}

impl Default for Help {
    fn default() -> Help {
        Help {
            open: false,
            source: source(),
            button: Rect::NOTHING,
            panel: Rect::NOTHING,
            row: Rect::NOTHING,
            swallowed: Vec::new(),
            pressed: false,
            report: None,
        }
    }
}

impl Help {
    /// Whether the panel is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Opens or closes, as "?" does.
    pub fn toggle(&mut self) {
        if self.open {
            self.close();
        } else {
            self.open = true;
        }
    }

    /// Takes the panel off the screen.
    pub fn close(&mut self) {
        self.open = false;
        self.panel = Rect::NOTHING;
        self.row = Rect::NOTHING;
        self.pressed = false;
    }

    /// Tells where "?" is, or that there is none.
    pub fn set_button(&mut self, button: Option<Rect>) {
        self.button = button.unwrap_or(Rect::NOTHING);
    }

    /// The address to open, if the report row was chosen since the last call.
    pub fn take_report(&mut self) -> Option<String> {
        self.report.take()
    }

    /// Takes out of a frame's input what belongs to the panel; `typing` while a field has the
    /// keyboard.
    pub fn filter(&mut self, raw: &mut egui::RawInput, typing: bool) {
        raw.events.retain(|event| !self.takes(event, typing));
    }

    /// Acts on one event; true if nothing else may see it.
    fn takes(&mut self, event: &Event, typing: bool) -> bool {
        match event {
            Event::Key {
                key: Key::F1,
                pressed: true,
                repeat,
                ..
            } => {
                // Without "?" on screen there is nothing to hang the panel under.
                if !self.open && (typing || self.button == Rect::NOTHING) {
                    return false;
                }
                if !repeat {
                    self.toggle();
                }
                true
            }
            Event::PointerButton {
                pos,
                button,
                pressed: true,
                ..
            } => {
                // A release that never came.
                self.swallowed.retain(|b| b != button);
                // "?" closes the panel itself.
                if !self.open || self.button.contains(*pos) {
                    return false;
                }
                if !self.panel.contains(*pos) {
                    self.close();
                } else if *button == PointerButton::Primary {
                    self.pressed = self.row.contains(*pos);
                }
                self.swallowed.push(*button);
                true
            }
            Event::PointerButton { pos, button, .. } => {
                if !self.swallowed.contains(button) {
                    return false;
                }
                self.swallowed.retain(|b| b != button);
                if *button == PointerButton::Primary
                    && std::mem::take(&mut self.pressed)
                    && self.row.contains(*pos)
                {
                    self.choose();
                }
                true
            }
            Event::MouseWheel { .. } | Event::Zoom(_) | Event::Copy => self.open,
            // Releases pass, so that no key stays held.
            Event::Key {
                key,
                physical_key,
                pressed: true,
                ..
            } if self.open => {
                if *key == Key::Escape {
                    self.close();
                    return true;
                }
                LISTED.contains(&view_keys::place(*key, *physical_key))
            }
            _ => false,
        }
    }

    fn choose(&mut self) {
        self.report = self.source.map(|source| report_address(source, CURRENT));
    }

    /// Draws the panel of `tab` under "?", over everything.
    pub fn paint(&mut self, ctx: &Context, tab: Tab, drawn: &mut Vec<String>) {
        if !self.open || self.button == Rect::NOTHING {
            return;
        }
        let layer = LayerId::new(Order::Foreground, Id::unique("help"));
        let painter = ctx.layer_painter(layer);
        let lay = |words: &str, font, colour| -> Arc<Galley> {
            painter.layout_no_wrap(words.to_string(), font, colour)
        };
        let (heading, rows) = rows(tab);
        let heading_galley = lay(heading, semibold(14.0), theme::TEXT);
        // Each row's action and its keys, each with its width.
        let laid: Vec<_> = rows
            .iter()
            .map(|(action, keys)| {
                let action = lay(action, regular(14.0), theme::QUIET);
                let keys: Vec<_> = keys
                    .iter()
                    .map(|&key| {
                        let colour = if key == OR { theme::QUIET } else { theme::TEXT };
                        let galley = lay(key, regular(13.0), colour);
                        let width = galley.size().x.ceil();
                        let width = if key == OR {
                            width + 2.0 * (APART - 2.0)
                        } else {
                            (width + 2.0 * PLATE_SIDE).max(LEAST_PLATE)
                        };
                        (key, galley, width)
                    })
                    .collect();
                let wide = keys.iter().map(|k| k.2).sum::<f32>() + APART * (keys.len() - 1) as f32;
                (action, keys, wide)
            })
            .collect();
        let wide = laid
            .iter()
            .map(|(action, _, keys)| action.size().x.ceil() + GAP + keys)
            .fold(heading_galley.size().x.ceil(), f32::max);
        let width = (wide + 2.0 * SIDE).max(WIDTH);
        let report = self.source.map_or(0.0, |_| BETWEEN + REPORT);
        let high = TOP + HEADING + ROW * laid.len() as f32 + AFTER_ROWS + report + BOTTOM;

        let screen = ctx.content_rect();
        let min = pos2(
            (self.button.right() - width).max(screen.left()),
            self.button.bottom() + 4.0,
        );
        let ppp = ctx.pixels_per_point();
        let panel = pixels::rect(ppp, Rect::from_min_size(min, vec2(width, high)));
        self.panel = panel;
        let line = Stroke::new(pixels::width(ppp, 1.0), theme::BORDER);
        painter.rect(panel, 3.0, theme::BAR, line, StrokeKind::Inside);

        let left = panel.left() + SIDE;
        let right = panel.right() - SIDE;
        let mut top = panel.top() + TOP;
        let at = pos2(left, top + HEADING / 2.0);
        text::galley(&painter, at, Align::Min, heading_galley, theme::TEXT);
        drawn.push(heading.to_string());
        top += HEADING;
        for ((action, keys, wide), (words, names)) in laid.into_iter().zip(rows) {
            let y = top + ROW / 2.0;
            top += ROW;
            text::galley(&painter, pos2(left, y), Align::Min, action, theme::QUIET);
            let mut x = right - wide;
            for (key, galley, width) in keys {
                let plate = Rect::from_min_size(pos2(x, y - PLATE / 2.0), vec2(width, PLATE));
                x += width + APART;
                let colour = if key == OR {
                    theme::QUIET
                } else {
                    let plate = pixels::rect(ppp, plate);
                    painter.rect(plate, 3.0, theme::BACKGROUND, line, StrokeKind::Inside);
                    theme::TEXT
                };
                text::galley(&painter, plate.center(), Align::Center, galley, colour);
            }
            drawn.push(format!("{words} {}", names.join(" ")));
        }

        let mut row = Rect::NOTHING;
        if self.source.is_some() {
            top += AFTER_ROWS;
            let y = (top + BETWEEN / 2.0).round();
            painter.hline(panel.x_range(), y, line);
            top += BETWEEN;
            row = Rect::from_min_max(
                pos2(panel.left() + MARGIN, top),
                pos2(panel.right() - MARGIN, top + REPORT),
            );
        }
        self.row = row;
        self.area(ctx, layer, panel, &painter, drawn);
    }

    /// What egui knows of the panel: its shape, which keeps the pointer from what is under it,
    /// and the report row.
    fn area(
        &mut self,
        ctx: &Context,
        layer: LayerId,
        panel: Rect,
        painter: &Painter,
        drawn: &mut Vec<String>,
    ) {
        let row = self.row;
        let area = egui::Area::new(layer.id)
            .order(layer.order)
            .fixed_pos(panel.min)
            .constrain(false)
            .fade_in(false);
        let chosen = area.show(ctx, |ui| {
            ui.allocate_exact_size(panel.size(), Sense::hover());
            if row == Rect::NOTHING {
                return false;
            }
            let response = ui.interact(row, row_id(), Sense::click());
            focus::stop(ui.ctx(), Region::Help, response.id, row);
            if response.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                painter.rect_filled(row, 3.0, theme::BUTTON);
            }
            // By Enter or Space; the pointer's clicks are taken before egui sees them.
            response.clicked()
        });
        if chosen.inner {
            self.choose();
        }
        if row == Rect::NOTHING {
            return;
        }
        let at: Pos2 = pos2(row.left() + SIDE - MARGIN, row.center().y);
        let colour: Color32 = theme::TEXT;
        text::line(painter, at, Align::Min, REPORT_WORDS, regular(14.0), colour);
        outward(painter, row, theme::QUIET);
        drawn.push(REPORT_WORDS.to_string());
    }
}

#[cfg(test)]
mod tests;
