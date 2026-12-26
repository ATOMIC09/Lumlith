//! What the panels under the names in the top bar share: opening and closing, the input they
//! take before the window sees it, and their look.

use eframe::egui::{
    self, Context, Event, Id, Key, LayerId, Painter, PointerButton, Pos2, Rect, Sense, Stroke,
    StrokeKind, pos2, vec2,
};

use crate::{pixels, theme, view_keys};

/// A panel's room to the left and right of what it says.
pub const SIDE: f32 = 18.0;
/// The width of the small arrow.
pub const ARROW: f32 = 10.0;
/// The keys that act on a view and do nothing while a panel is open, by their places.
const STOPPED: [Key; 8] = [
    Key::W,
    Key::A,
    Key::S,
    Key::D,
    Key::E,
    Key::Q,
    Key::P,
    Key::Home,
];

/// The state of a panel that hangs under a button of the top bar.
pub struct Panel {
    open: bool,
    /// Where its button was drawn last.
    button: Rect,
    /// The buttons of the other panels: a press there closes this one and still reaches them.
    through: [Rect; 2],
    /// Where the panel was drawn last.
    rect: Rect,
    /// The one control in the panel, if it has one.
    control: Rect,
    /// The control has the press, and has been chosen by its release.
    pressed: bool,
    chosen: bool,
    /// Buttons whose press the panel took, so their release is its own too.
    swallowed: Vec<PointerButton>,
}

impl Default for Panel {
    fn default() -> Panel {
        Panel {
            open: false,
            button: Rect::NOTHING,
            through: [Rect::NOTHING; 2],
            rect: Rect::NOTHING,
            control: Rect::NOTHING,
            pressed: false,
            chosen: false,
            swallowed: Vec::new(),
        }
    }
}

impl Panel {
    /// Whether the panel is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Puts the panel on the screen.
    pub fn open(&mut self) {
        self.open = true;
    }

    /// Takes the panel off the screen.
    pub fn close(&mut self) {
        self.open = false;
        self.rect = Rect::NOTHING;
        self.control = Rect::NOTHING;
        self.pressed = false;
        self.chosen = false;
    }

    /// Where the button of the panel is.
    pub fn button(&self) -> Rect {
        self.button
    }

    /// Tells where the button of the panel is.
    pub fn set_button(&mut self, button: Rect) {
        self.button = button;
    }

    /// Tells where the buttons of the other panels are.
    pub fn set_through(&mut self, through: [Rect; 2]) {
        self.through = through;
    }

    /// Tells where the control in the panel is.
    pub fn set_control(&mut self, control: Rect) {
        self.control = control;
    }

    /// Whether the pointer chose the control since the last call.
    pub fn take_chosen(&mut self) -> bool {
        std::mem::take(&mut self.chosen)
    }

    /// Takes out of a frame's input what belongs to the panel.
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
                // The button closes the panel itself.
                if !self.open || self.button.contains(*pos) {
                    return false;
                }
                if !self.rect.contains(*pos) {
                    self.close();
                    if self.through.iter().any(|r| r.contains(*pos)) {
                        return false;
                    }
                } else if *button == PointerButton::Primary {
                    self.pressed = self.control.contains(*pos);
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
                    && self.control.contains(*pos)
                {
                    self.chosen = true;
                }
                true
            }
            Event::MouseWheel { .. } | Event::Zoom(_) => self.open,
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
                STOPPED.contains(&view_keys::place(*key, *physical_key))
            }
            _ => false,
        }
    }

    /// Paints the ground of a panel of this size under its button and keeps it as the panel's
    /// place; returns it.
    pub fn ground(&mut self, ctx: &Context, painter: &Painter, width: f32, height: f32) -> Rect {
        let screen = ctx.content_rect();
        let ppp = ctx.pixels_per_point();
        let left = self
            .button
            .left()
            .min(screen.right() - 8.0 - width)
            .max(screen.left());
        let min = pos2(left, top(self.button));
        let rect = pixels::rect(ppp, Rect::from_min_size(min, vec2(width, height)));
        self.rect = rect;
        painter.rect(rect, 3.0, theme::BAR, border(ppp), StrokeKind::Inside);
        rect
    }

    /// Keeps the pointer from what is under the panel; call after it is painted. `inside` adds
    /// what the panel has to act with.
    pub fn block<R>(
        &self,
        ctx: &Context,
        layer: LayerId,
        inside: impl FnOnce(&mut egui::Ui) -> R,
    ) -> R {
        egui::Area::new(layer.id)
            .order(layer.order)
            .fixed_pos(self.rect.min)
            .constrain(false)
            .fade_in(false)
            .show(ctx, |ui| {
                ui.allocate_exact_size(self.rect.size(), Sense::hover());
                inside(ui)
            })
            .inner
    }
}

/// Where the top of a panel is under `button`.
pub fn top(button: Rect) -> f32 {
    button.bottom() + 4.0
}

/// The layer a panel is painted on, over everything.
pub fn layer(name: &str) -> LayerId {
    LayerId::new(egui::Order::Foreground, Id::unique(name))
}

/// The line around a panel and between its parts.
pub fn border(ppp: f32) -> Stroke {
    Stroke::new(pixels::width(ppp, 1.0), theme::BORDER)
}

/// A small arrow around `at`, up while what it belongs to is open.
pub fn arrow(painter: &Painter, at: Pos2, up: bool) {
    let stroke = Stroke::new(1.5, theme::QUIET);
    let turn = if up { -1.0 } else { 1.0 };
    let points = [(-4.0, -2.0), (0.0, 2.0), (4.0, -2.0)].map(|(x, y)| at + vec2(x, y * turn));
    for ends in points.windows(2) {
        painter.line_segment([ends[0], ends[1]], stroke);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(at: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn square(x: f32) -> Rect {
        Rect::from_min_size(pos2(x, 0.0), vec2(10.0, 10.0))
    }

    #[test]
    fn a_press_on_anothers_button_closes_and_passes() {
        let mut panel = Panel::default();
        panel.set_button(square(0.0));
        panel.set_through([square(20.0), square(40.0)]);
        for (x, passes) in [(25.0, true), (45.0, true), (65.0, false)] {
            panel.open();
            assert_eq!(!panel.takes(&press(pos2(x, 5.0), true)), passes, "{x}");
            assert!(!panel.is_open());
        }
        // Its own button is left to close it.
        panel.open();
        assert!(!panel.takes(&press(pos2(5.0, 5.0), true)) && panel.is_open());
    }

    #[test]
    fn the_control_is_chosen_by_a_press_and_release_on_it() {
        let mut panel = Panel::default();
        panel.open();
        panel.rect = Rect::from_min_size(pos2(0.0, 20.0), vec2(100.0, 100.0));
        panel.set_control(Rect::from_min_size(pos2(10.0, 30.0), vec2(10.0, 10.0)));
        for (from, to, chosen) in [(15.0, 15.0, true), (15.0, 50.0, false), (50.0, 15.0, false)] {
            assert!(panel.takes(&press(pos2(from, 35.0), true)));
            assert!(panel.takes(&press(pos2(to, 35.0), false)));
            assert_eq!(panel.take_chosen(), chosen, "{from} {to}");
        }
    }
}
