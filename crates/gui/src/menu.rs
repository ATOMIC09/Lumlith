//! The menu at the pointer after a right click. It takes its input before the window sees it, so
//! that a press that closes it does nothing else.

use std::sync::Arc;

use eframe::egui::{
    self, Align, Color32, Context, CursorIcon, Event, Galley, Id, Key, LayerId, Order,
    PointerButton, Pos2, Rect, Stroke, StrokeKind, Vec2, pos2, vec2,
};

use crate::fonts::regular;
use crate::{text, theme};

/// The height of a row.
const ROW: f32 = 32.0;
/// Room above the first row and below the last.
const EDGE: f32 = 4.0;
/// Room left and right of a row's texts.
const SIDE: f32 = 12.0;
/// The least room between an entry and its note.
const GAP: f32 = 24.0;

/// What an entry does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Shows the block in 3D.
    OpenHere([i32; 3]),
    /// Hides the blocks above this height.
    Cut(i32),
    /// Puts the block's coordinates on the clipboard.
    Copy([i32; 3]),
    /// Turns the 3D camera around the block from now on.
    TurnAround([i32; 3]),
    /// Ends the turning around a block.
    LookFree,
    /// Saves the scene where the user says.
    SaveAs,
    /// Asks for a scene file.
    OpenScene,
}

/// A row of the menu.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// What the row says.
    pub label: &'static str,
    /// What stands at its right end, quietly.
    pub note: Option<String>,
    /// What it does.
    pub action: Action,
}

/// The coordinates of a block as they are shown and copied.
pub fn coordinates([x, y, z]: [i32; 3]) -> String {
    format!("{x} {y} {z}")
}

struct Open {
    entries: Vec<Entry>,
    /// Where the pointer was.
    at: Pos2,
    /// The least width: that of a menu that hangs under a control, 0 for one at the pointer.
    least: f32,
    /// Where it was last painted.
    rect: Rect,
    /// The window it was painted in.
    screen: Option<Rect>,
    /// The row under the pointer or chosen by the arrows.
    row: Option<usize>,
    /// The row the left button went down on.
    pressed: Option<usize>,
}

impl Open {
    fn row_at(&self, at: Pos2) -> Option<usize> {
        if !self.rect.contains(at) {
            return None;
        }
        let row = ((at.y - self.rect.top() - EDGE) / ROW).floor();
        (row >= 0.0 && (row as usize) < self.entries.len()).then_some(row as usize)
    }
}

/// The menu, open or not.
#[derive(Default)]
pub struct Menu {
    open: Option<Open>,
    /// Buttons whose press the menu took, so their release is its own too.
    swallowed: Vec<PointerButton>,
    chosen: Option<Action>,
}

impl Menu {
    /// Opens at `at` with these entries.
    pub fn open(&mut self, at: Pos2, entries: Vec<Entry>) {
        self.open = (!entries.is_empty()).then_some(Open {
            entries,
            at,
            least: 0.0,
            rect: Rect::NOTHING,
            screen: None,
            row: None,
            pressed: None,
        });
    }

    /// Opens a menu at least `least` wide with its top left at `at`, under a control.
    pub fn open_under(&mut self, at: Pos2, entries: Vec<Entry>, least: f32) {
        self.open(at, entries);
        if let Some(open) = &mut self.open {
            open.least = least;
        }
    }

    /// Whether the menu under a control is open.
    pub fn hangs(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.least > 0.0)
    }

    /// Whether the menu is open.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Closes without acting.
    pub fn close(&mut self) {
        self.open = None;
    }

    /// What was chosen since the last call.
    pub fn take(&mut self) -> Option<Action> {
        self.chosen.take()
    }

    /// Takes out of a frame's input what belongs to the menu.
    pub fn filter(&mut self, raw: &mut egui::RawInput) {
        raw.events.retain(|event| !self.takes(event));
    }

    /// Acts on one event; true if nothing else may see it.
    fn takes(&mut self, event: &Event) -> bool {
        match event {
            Event::PointerButton {
                pos,
                button,
                pressed: true,
                ..
            } => {
                // A release that never came.
                self.swallowed.retain(|b| b != button);
                let Some(open) = &mut self.open else {
                    return false;
                };
                if !open.rect.contains(*pos) {
                    self.open = None;
                } else if *button == PointerButton::Primary {
                    open.pressed = open.row_at(*pos);
                }
                self.swallowed.push(*button);
                true
            }
            Event::PointerButton { pos, button, .. } => {
                if !self.swallowed.contains(button) {
                    return false;
                }
                self.swallowed.retain(|b| b != button);
                if let Some(open) = &self.open
                    && *button == PointerButton::Primary
                    && let Some(row) = open.row_at(*pos)
                    && open.pressed == Some(row)
                {
                    self.act(row);
                }
                true
            }
            Event::PointerMoved(at) => {
                if let Some(open) = &mut self.open {
                    open.row = open.row_at(*at);
                }
                false
            }
            Event::MouseWheel { .. } | Event::Zoom(_) => self.open.take().is_some(),
            Event::Key {
                key, pressed: true, ..
            } => {
                let Some(open) = &mut self.open else {
                    return false;
                };
                let rows = open.entries.len();
                match key {
                    Key::Escape => self.open = None,
                    Key::ArrowDown => open.row = Some(open.row.map_or(0, |r| (r + 1) % rows)),
                    Key::ArrowUp => {
                        open.row = Some(open.row.map_or(rows - 1, |r| (r + rows - 1) % rows));
                    }
                    Key::Enter => {
                        if let Some(row) = open.row {
                            self.act(row);
                        }
                    }
                    _ => return false,
                }
                true
            }
            _ => false,
        }
    }

    fn act(&mut self, row: usize) {
        if let Some(open) = self.open.take() {
            self.chosen = open.entries.get(row).map(|e| e.action);
        }
    }

    /// Draws the menu over everything; it closes if the window's size has changed.
    pub fn paint(&mut self, ctx: &Context, drawn: &mut Vec<String>) {
        let Some(open) = &mut self.open else {
            return;
        };
        let screen = ctx.content_rect();
        if open.screen.is_some_and(|had| had != screen) {
            self.open = None;
            ctx.request_repaint();
            return;
        }
        open.screen = Some(screen);
        let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("menu")));
        let lay = |words: &str, colour: Color32| {
            painter.layout_no_wrap(words.to_string(), regular(14.0), colour)
        };
        let rows: Vec<(Arc<Galley>, Option<Arc<Galley>>)> = open
            .entries
            .iter()
            .map(|e| {
                let note = e.note.as_ref().map(|n| lay(n, theme::QUIET));
                (lay(e.label, theme::TEXT), note)
            })
            .collect();
        let wide = rows
            .iter()
            .map(|(label, note)| label.size().x + note.as_ref().map_or(0.0, |n| GAP + n.size().x))
            .fold(0.0, f32::max);
        let size = vec2(
            (wide + 2.0 * SIDE).ceil().max(open.least),
            rows.len() as f32 * ROW + 2.0 * EDGE,
        );
        open.rect = place(open.at, size, screen);
        let rect = open.rect;
        painter.rect_filled(rect, 3.0, theme::BAR);
        painter.rect_stroke(
            rect,
            3.0,
            Stroke::new(1.0, theme::BORDER),
            StrokeKind::Inside,
        );
        for (i, (label, note)) in rows.into_iter().enumerate() {
            let top = rect.top() + EDGE + i as f32 * ROW;
            let row = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), ROW));
            if open.row == Some(i) {
                painter.rect_filled(row.shrink2(vec2(1.0, 0.0)), 0.0, theme::BUTTON);
            }
            let left = pos2(row.left() + SIDE, row.center().y);
            text::galley(&painter, left, Align::Min, label, theme::TEXT);
            if let Some(note) = note {
                let right = pos2(row.right() - SIDE, row.center().y);
                text::galley(&painter, right, Align::Max, note, theme::QUIET);
            }
        }
        for entry in &open.entries {
            let note = entry
                .note
                .as_ref()
                .map_or(String::new(), |n| format!(" {n}"));
            drawn.push(format!("{}{note}", entry.label));
        }
        let over = ctx.input(|i| i.pointer.latest_pos().and_then(|p| open.row_at(p)));
        ctx.set_cursor_icon(if over.is_some() {
            CursorIcon::PointingHand
        } else {
            CursorIcon::Default
        });
    }
}

/// Where a menu of `size` goes: beside the pointer at `at`, on the other side of it where the
/// window ends, and always inside `screen`.
fn place(at: Pos2, size: Vec2, screen: Rect) -> Rect {
    let axis = |at: f32, size: f32, low: f32, high: f32| {
        let from = if at + size > high { at - size } else { at };
        // The low edge last, to win where the window is smaller than the menu.
        from.min(high - size).max(low).round()
    };
    let min = pos2(
        axis(at.x, size.x, screen.left(), screen.right()),
        axis(at.y, size.y, screen.top(), screen.bottom()),
    );
    Rect::from_min_size(min, size)
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Modifiers, MouseWheelSource, MouseWheelUnit, RawInput, TouchPhase};

    use super::*;

    #[test]
    fn stays_in_the_window_at_every_corner() {
        let screen = Rect::from_min_max(pos2(0.0, 0.0), pos2(1000.0, 700.0));
        let size = vec2(200.0, 100.0);
        let corners = [
            (pos2(0.0, 0.0), pos2(0.0, 0.0)),
            (pos2(999.0, 0.0), pos2(799.0, 0.0)),
            (pos2(0.0, 699.0), pos2(0.0, 599.0)),
            (pos2(999.0, 699.0), pos2(799.0, 599.0)),
            (pos2(300.0, 200.0), pos2(300.0, 200.0)),
        ];
        for (at, min) in corners {
            let rect = place(at, size, screen);
            assert_eq!(rect.min, min, "{at:?}");
            assert!(screen.contains_rect(rect), "{at:?}");
        }
        // Too small for the menu on either side of the pointer.
        let small = Rect::from_min_max(pos2(0.0, 0.0), pos2(250.0, 120.0));
        assert_eq!(place(pos2(120.0, 60.0), size, small).min, pos2(0.0, 0.0));
    }

    fn menu() -> Menu {
        let mut menu = Menu::default();
        let entry = |label, action| Entry {
            label,
            note: None,
            action,
        };
        menu.open(
            pos2(100.0, 100.0),
            vec![entry("a", Action::Cut(1)), entry("b", Action::Cut(2))],
        );
        if let Some(open) = &mut menu.open {
            open.rect = Rect::from_min_size(pos2(100.0, 100.0), vec2(150.0, 72.0));
        }
        menu
    }

    fn button(x: f32, y: f32, button: PointerButton, pressed: bool) -> Event {
        Event::PointerButton {
            pos: pos2(x, y),
            button,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    /// The events the window still gets.
    fn feed(menu: &mut Menu, events: Vec<Event>) -> usize {
        let mut raw = RawInput {
            events,
            ..RawInput::default()
        };
        menu.filter(&mut raw);
        raw.events.len()
    }

    #[test]
    fn a_click_on_a_row_acts_and_one_outside_only_closes() {
        let left = PointerButton::Primary;
        let mut m = menu();
        let click = vec![
            button(120.0, 150.0, left, true),
            button(120.0, 150.0, left, false),
        ];
        assert_eq!(feed(&mut m, click), 0);
        assert_eq!(m.take(), Some(Action::Cut(2)));
        assert!(m.open.is_none());
        for outside in [left, PointerButton::Secondary] {
            let mut m = menu();
            assert_eq!(feed(&mut m, vec![button(5.0, 5.0, outside, true)]), 0);
            assert!(m.open.is_none());
            // The release, a frame later, is taken too; the next click is not.
            assert_eq!(feed(&mut m, vec![button(5.0, 5.0, outside, false)]), 0);
            assert_eq!(feed(&mut m, vec![button(5.0, 5.0, outside, true)]), 1);
            assert_eq!(m.take(), None);
        }
    }

    #[test]
    fn keys_and_the_wheel() {
        let mut m = menu();
        let down = vec![key(Key::ArrowDown), key(Key::ArrowDown), key(Key::ArrowUp)];
        assert_eq!(feed(&mut m, down), 0);
        assert_eq!(feed(&mut m, vec![key(Key::Enter)]), 0);
        assert_eq!(m.take(), Some(Action::Cut(1)));
        let mut m = menu();
        assert_eq!(feed(&mut m, vec![key(Key::Escape)]), 0);
        assert!(m.open.is_none() && m.take().is_none());
        // Closed, it takes nothing.
        assert_eq!(feed(&mut m, vec![key(Key::Escape)]), 1);
        let mut m = menu();
        let wheel = Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, 1.0),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(feed(&mut m, vec![wheel]), 0);
        assert!(m.open.is_none());
    }
}
