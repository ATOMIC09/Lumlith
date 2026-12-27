//! The keyboard on the controls: the order Tab takes through a screen, the line around the
//! focused control and the steps of the arrows. The focus itself is egui's.

use eframe::egui::{
    self, Context, Event, EventFilter, Id, Key, LayerId, Modifiers, Order, Rect, Stroke, StrokeKind,
};

use crate::{pixels, theme};

/// The arrows that lower and raise a value or go to the neighbour.
pub const ACROSS: [Key; 2] = [Key::ArrowLeft, Key::ArrowRight];
/// The same up and down.
pub const UPWARD: [Key; 2] = [Key::ArrowDown, Key::ArrowUp];

/// The areas of a screen in reading order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Region {
    /// The top bar.
    Bar,
    /// The panel under "?", which lies over what comes after.
    Help,
    /// The field "Find" on the picture and what hangs under it.
    Find,
    /// The side column.
    Side,
    /// The status bar.
    Status,
    /// A box that hangs over the picture from the status bar.
    Popup,
    /// The question before closing, which holds the focus alone.
    Question,
    /// A box over the window, which holds it alone too.
    Box,
}

/// A control Tab can reach, as drawn in this frame.
#[derive(Clone, Copy)]
struct Stop {
    region: Region,
    id: Id,
    /// The control's shape.
    rect: Rect,
    /// Where the line may show.
    clip: Rect,
    /// A second shape that gets a line too: what the control stands for.
    mate: Option<Rect>,
}

/// Where the frame's controls are collected.
fn stops() -> Id {
    Id::unique("focus stops")
}

/// Where it is kept whether the keyboard was used last.
fn keyboard() -> Id {
    Id::unique("focus by keys")
}

/// Where the control Tab moved to is kept for one frame.
fn moved_to() -> Id {
    Id::unique("focus moved to")
}

/// Whether Tab has just brought the focus to `id`. egui's own `gained_focus` does not tell of a
/// focus asked for at the end of a frame.
pub fn arrived(ctx: &Context, id: Id) -> bool {
    ctx.data(|d| d.get_temp(moved_to())) == Some(id)
}

fn add(ctx: &Context, stop: Stop) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<Stop>>(stops()).push(stop));
}

/// Tells of a control drawn in this frame.
pub fn stop(ctx: &Context, region: Region, id: Id, rect: Rect) {
    let clip = ctx.content_rect();
    add(
        ctx,
        Stop {
            region,
            id,
            rect,
            clip,
            mate: None,
        },
    );
}

/// A control in a list that cuts its line at `clip`.
pub fn stop_within(ctx: &Context, region: Region, id: Id, rect: Rect, clip: Rect) {
    add(
        ctx,
        Stop {
            region,
            id,
            rect,
            clip,
            mate: None,
        },
    );
}

/// A control that marks `mate` too while it has the focus.
pub fn stop_with(ctx: &Context, region: Region, id: Id, rect: Rect, mate: Rect) {
    let clip = ctx.content_rect();
    add(
        ctx,
        Stop {
            region,
            id,
            rect,
            clip,
            mate: Some(mate),
        },
    );
}

/// Whether the keyboard moved the focus last, not the pointer.
pub fn by_keys(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp(keyboard())).unwrap_or(false)
}

/// The presses of a pair of arrows on the control `id`, if it has the focus: -1, 0 or 1, and
/// whether Shift asks for the large step.
pub fn arrows(ui: &egui::Ui, id: Id, [less, more]: [Key; 2]) -> (i32, bool) {
    if !ui.memory(|m| m.has_focus(id)) {
        return (0, false);
    }
    ui.ctx().input_mut(|i| {
        // With Shift first: without it, a press with Shift would match too.
        let mut take = |key| {
            let big = i.consume_key(Modifiers::SHIFT, key);
            (big || i.consume_key(Modifiers::NONE, key), big)
        };
        let (down, big_down) = take(less);
        let (up, big_up) = take(more);
        (i32::from(up) - i32::from(down), big_down || big_up)
    })
}

/// `value` after arrow presses, with the small and the large step, held within `min` to `max`.
pub fn stepped(
    value: i32,
    (way, big): (i32, bool),
    [small, large]: [i32; 2],
    (min, max): (i32, i32),
) -> i32 {
    let step = if big { large } else { small };
    value.saturating_add(way * step).clamp(min, max)
}

/// The place in reading order: by area, then from the top, then from the left.
fn place(region: Region, rect: Rect) -> (Region, i32, i32) {
    let centre = rect.center();
    (region, centre.y.round() as i32, centre.x.round() as i32)
}

/// Where Tab goes from the `at`th of `count` controls, `back` with Shift.
pub fn next(count: usize, at: Option<usize>, back: bool) -> Option<usize> {
    if count == 0 {
        return None;
    }
    Some(match at {
        Some(at) if back => (at + count - 1) % count,
        Some(at) => (at + 1) % count,
        None if back => count - 1,
        None => 0,
    })
}

/// The keyboard between frames.
#[derive(Default)]
pub struct Keys {
    /// The presses of Tab of this frame, `true` with Shift.
    tabs: Vec<bool>,
}

impl Keys {
    /// Notes what was used last and, where `ours`, takes Tab out of the input, so that egui
    /// does not move the focus in the order of drawing.
    pub fn take(&mut self, ctx: &Context, raw: &mut egui::RawInput, ours: bool) {
        for event in &raw.events {
            let keys = match event {
                Event::Key {
                    key, pressed: true, ..
                } if *key == Key::Tab || ACROSS.contains(key) || UPWARD.contains(key) => true,
                Event::PointerButton { pressed: true, .. } => false,
                _ => continue,
            };
            ctx.data_mut(|d| d.insert_temp(keyboard(), keys));
        }
        if !ours {
            return;
        }
        raw.events.retain(|event| match event {
            Event::Key {
                key: Key::Tab,
                pressed: true,
                modifiers,
                ..
            } if !modifiers.ctrl && !modifiers.alt => {
                self.tabs.push(modifiers.shift);
                false
            }
            _ => true,
        });
    }

    /// Whether Tab is still to be acted on.
    pub fn tabbing(&self) -> bool {
        !self.tabs.is_empty()
    }

    /// The presses of Tab, `true` with Shift, for a screen that moves its focus itself.
    pub fn take_tabs(&mut self) -> Vec<bool> {
        std::mem::take(&mut self.tabs)
    }

    /// At the end of a frame: moves the focus for Tab and draws the line around it. While
    /// `asking`, only the question's controls count.
    pub fn finish(&mut self, ctx: &Context, asking: bool) {
        let mut list: Vec<Stop> = ctx.data_mut(|d| d.remove_temp(stops())).unwrap_or_default();
        let over = |region| matches!(region, Region::Question | Region::Box);
        list.retain(|s| !asking || over(s.region));
        list.sort_by_key(|s| place(s.region, s.rect));
        let mut focused = ctx.memory(|m| m.focused());
        ctx.data_mut(|d| d.remove::<Id>(moved_to()));
        for back in self.tabs.drain(..) {
            let at = list.iter().position(|s| Some(s.id) == focused);
            if let Some(stop) = next(list.len(), at, back).map(|i| list[i]) {
                focused = Some(stop.id);
                ctx.memory_mut(|m| m.request_focus(stop.id));
                ctx.data_mut(|d| d.insert_temp(moved_to(), stop.id));
                ctx.request_repaint();
            }
        }
        let Some(stop) = list.into_iter().find(|s| Some(s.id) == focused) else {
            return;
        };
        // The arrows belong to the control, not to egui's walk from one to another.
        let filter = EventFilter {
            tab: true,
            horizontal_arrows: true,
            vertical_arrows: true,
            escape: false,
        };
        ctx.memory_mut(|m| m.set_focus_lock_filter(stop.id, filter));
        // The question's focus shows however it came up: Enter acts on it.
        let question = stop.region == Region::Question;
        if !by_keys(ctx) && !question {
            return;
        }
        let order = if over(stop.region) || matches!(stop.region, Region::Help | Region::Popup) {
            Order::Tooltip
        } else {
            Order::Middle
        };
        let painter = ctx
            .layer_painter(LayerId::new(order, Id::unique("focus line")))
            .with_clip_rect(stop.clip);
        let ppp = ctx.pixels_per_point();
        let line = pixels::width(ppp, 2.0);
        for rect in [Some(stop.rect), stop.mate].into_iter().flatten() {
            // 2 points of room between the shape and the line.
            let outer = pixels::rect(ppp, rect).expand(pixels::width(ppp, 2.0) + line);
            painter.rect_stroke(
                outer,
                5.0,
                Stroke::new(line, theme::ACCENT),
                StrokeKind::Inside,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{pos2, vec2};

    use super::*;

    #[test]
    fn tab_goes_in_reading_order_and_back() {
        let at = |x, y| Rect::from_center_size(pos2(x, y), vec2(10.0, 10.0));
        // As a screen draws them: side column, status bar, then the top bar.
        let mut drawn = [
            (Region::Side, at(1300.0, 200.0), "size"),
            (Region::Side, at(1300.0, 100.0), "time"),
            (Region::Side, at(1500.0, 200.2), "height"),
            (Region::Status, at(1200.0, 980.0), "plus"),
            (Region::Status, at(1000.0, 980.0), "minus"),
            (Region::Bar, at(1500.0, 24.0), "save"),
            (Region::Bar, at(20.0, 24.0), "back"),
        ];
        drawn.sort_by_key(|d| place(d.0, d.1));
        assert_eq!(
            drawn.map(|d| d.2),
            ["back", "save", "time", "size", "height", "minus", "plus"]
        );
        assert_eq!(next(3, None, false), Some(0));
        assert_eq!(next(3, None, true), Some(2));
        assert_eq!(next(3, Some(2), false), Some(0));
        assert_eq!(next(3, Some(0), true), Some(2));
        assert_eq!(next(3, Some(1), true), Some(0));
        assert_eq!(next(0, None, false), None);
    }

    #[test]
    fn arrows_step_and_stop_at_the_ends() {
        // A height, then the time of day in minutes, then a segment.
        let height = |value, way, big| stepped(value, (way, big), [1, 10], (-64, 319));
        assert_eq!(height(70, 1, false), 71);
        assert_eq!(height(70, -1, true), 60);
        assert_eq!(height(315, 1, true), 319);
        assert_eq!(height(-64, -1, false), -64);
        let time = |value, way, big| stepped(value, (way, big), [5, 60], (0, 1435));
        assert_eq!(time(900, 1, false), 905);
        assert_eq!(time(900, -1, true), 840);
        assert_eq!(time(1400, 1, true), 1435);
        assert_eq!(stepped(0, (-1, false), [1, 1], (0, 2)), 0);
        assert_eq!(stepped(1, (1, false), [1, 1], (0, 2)), 2);
    }
}
