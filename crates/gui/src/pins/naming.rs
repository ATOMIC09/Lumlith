//! The field for the name of a new place or of one being renamed.

use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{
    self, Context, Event, Frame, Id, Key, Margin, Order, Pos2, Rect, Sense, Stroke, StrokeKind,
    TextEdit, pos2, vec2,
};
use project::SavedPlace;
use world::Dimension;

use super::Pins;
use crate::fonts::regular;
use crate::text;
use crate::theme;

/// The most letters of a name.
const LETTERS: usize = 40;
/// The size of the field and the height of its foot over the pin's tip.
const WIDE: f32 = 170.0;
const HIGH: f32 = 36.0;
const OVER: f32 = 30.0;

fn field_id() -> Id {
    Id::unique("place name")
}

/// A name being typed.
pub(super) struct Naming {
    pub dim: Dimension,
    block: [i32; 3],
    /// The place that gets another name, with its number; `None` for a new one.
    held: Option<(usize, SavedPlace)>,
    name: String,
    /// The field has had the keyboard.
    focused: bool,
    /// Enter or Escape was pressed: `true` keeps the name.
    done: Option<bool>,
    /// Where the pin's tip was drawn in this frame.
    pub tip: Option<Pos2>,
}

impl Naming {
    fn new(dim: Dimension, block: [i32; 3], held: Option<(usize, SavedPlace)>) -> Naming {
        let name = held.as_ref().map_or(String::new(), |h| h.1.name.clone());
        Naming {
            dim,
            block,
            held,
            name,
            focused: false,
            done: None,
            tip: None,
        }
    }

    /// The number of the place that is renamed.
    pub fn renames(&self) -> Option<usize> {
        self.held.as_ref().map(|h| h.0)
    }

    /// The point the pin stands on.
    pub fn tip(&self) -> [f64; 3] {
        let [x, y, z] = self.block.map(f64::from);
        [x + 0.5, y + 1.0, z + 0.5]
    }
}

impl Pins {
    /// Asks for the name of a new place at `block`.
    pub fn name_new(&mut self, dim: Dimension, block: [i32; 3]) {
        self.naming = Some(Naming::new(dim, block, None));
    }

    /// Asks for another name of the saved place of this number.
    pub fn name_again(&mut self, n: usize) {
        self.naming = self.saved(n).map(|p| {
            let block = [p.x, p.y, p.z];
            Naming::new(p.dimension, block, Some((n, p)))
        });
    }

    /// Whether a name is being typed, so that no key acts on the view.
    pub fn typing(&self) -> bool {
        self.naming.is_some()
    }

    /// Takes Enter and Escape out of a frame's input while a name is typed.
    pub fn filter(&mut self, raw: &mut egui::RawInput) {
        let Some(naming) = &mut self.naming else {
            return;
        };
        raw.events.retain(|event| {
            let Event::Key {
                key: key @ (Key::Enter | Key::Escape),
                pressed: true,
                ..
            } = event
            else {
                return true;
            };
            naming.done = Some(*key == Key::Enter);
            false
        });
    }

    /// Draws the field above its pin, within `area`, and keeps or drops what was typed.
    pub fn field(&mut self, ctx: &Context, area: Rect, drawn: &mut Vec<String>) {
        let Some(naming) = &mut self.naming else {
            return;
        };
        if let Some(keep) = naming.done {
            self.finish(keep);
            ctx.request_repaint();
            return;
        }
        // The pin is of another dimension.
        let Some(tip) = naming.tip else {
            self.naming = None;
            return;
        };
        let at = pos2(tip.x - WIDE / 2.0, tip.y - OVER - HIGH);
        let room = (area.max - vec2(WIDE, HIGH)).max(area.min);
        let at = at.clamp(area.min, room).round();
        let rect = Rect::from_min_size(at, vec2(WIDE, HIGH));
        let id = field_id();
        egui::Area::new(Id::unique("naming"))
            .order(Order::Middle)
            .fixed_pos(at)
            .constrain(false)
            .fade_in(false)
            .show(ctx, |ui| {
                ui.set_clip_rect(area);
                ui.allocate_rect(rect, Sense::click_and_drag());
                ui.painter().rect(
                    rect,
                    3.0,
                    theme::BACKGROUND,
                    Stroke::new(1.0, theme::ACCENT),
                    StrokeKind::Inside,
                );
                let inside = rect.shrink2(vec2(10.0, 2.0));
                let down = text::shift(ui.painter(), regular(14.0));
                ui.put(
                    inside.translate(vec2(0.0, down)),
                    TextEdit::singleline(&mut naming.name)
                        .id(id)
                        .frame(Frame::NONE)
                        .margin(Margin::ZERO)
                        .font(regular(14.0))
                        .text_color(theme::TEXT)
                        .char_limit(LETTERS)
                        .align(egui::Align2::LEFT_CENTER)
                        .desired_width(inside.width()),
                );
            });
        drawn.push(naming.name.clone());
        let pressed = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.press_origin()));
        let outside = pressed.flatten().is_some_and(|p| !rect.contains(p));
        // The keyboard is asked for until the field has it, which a new one needs a frame for.
        let held = ctx.memory(|m| m.focused()) == Some(id);
        let lost = naming.focused && !held;
        if held && !naming.focused {
            // All of an old name, so that typing replaces it.
            let mut state = TextEditState::load(ctx, id).unwrap_or_default();
            let all = CCursorRange::two(CCursor::new(0), CCursor::new(naming.name.chars().count()));
            state.cursor.set_char_range(Some(all));
            state.store(ctx, id);
            naming.focused = true;
            ctx.request_repaint();
        }
        if !naming.focused {
            ctx.memory_mut(|m| m.request_focus(id));
            ctx.request_repaint();
        }
        if outside || lost {
            self.finish(false);
            ctx.request_repaint();
        }
    }

    /// Ends the typing; an empty name keeps nothing.
    fn finish(&mut self, keep: bool) {
        let Some(naming) = self.naming.take() else {
            return;
        };
        let name = naming.name.trim();
        if !keep || name.is_empty() {
            return;
        }
        // A file that turned bad shows as not readable.
        let _ = match naming.held {
            Some((_, place)) => self.store.rename(&self.world, &place, name),
            None => {
                let [x, y, z] = naming.block;
                let place = SavedPlace {
                    name: name.to_string(),
                    dimension: naming.dim,
                    x,
                    y,
                    z,
                };
                self.store.add(&self.world, place)
            }
        };
    }
}
