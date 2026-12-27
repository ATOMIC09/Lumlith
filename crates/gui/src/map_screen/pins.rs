//! The pins on the map and the isometric view, their menu and the field for their names.

use eframe::egui::{Context, Order, Painter, Pos2, Rect};
use project::IsoPlane;

use super::MapScreen;
use super::places::points;
use super::right_click::block_entries;
use crate::column;
use crate::menu::{Action, Entry};
use crate::opened::Tab;
use crate::picture_layer::Layer;
use crate::pins::{Kind, News, Pin};
use crate::switch;
use crate::view::MapView;

/// The entry that saves a block as a place.
pub(super) fn save_entry(block: [i32; 3]) -> Entry {
    Entry {
        label: "Save this place".into(),
        note: None,
        action: Action::SavePlace(block),
    }
}

/// The entries of a saved place beside "Open 3D here".
fn saved_entries(n: usize) -> [Entry; 2] {
    [("Rename", Action::Rename(n)), ("Remove", Action::Remove(n))].map(|(label, action)| Entry {
        label: label.into(),
        note: None,
        action,
    })
}

/// Seconds the top bar says that a place was not written.
const SAYS_FAILED: f64 = 4.0;

impl MapScreen {
    /// Passes on what became of a change to the places: to the top bar and to "Find".
    pub(super) fn pins_news(&mut self, ctx: &Context) {
        match self.pins.take_news() {
            Some(News::Failed(words)) => self.say(ctx, words, SAYS_FAILED),
            Some(News::Changed(old, name)) => {
                self.finder.place_changed(&old, name.as_deref());
                ctx.request_repaint();
            }
            None => {}
        }
    }

    /// Opens the menu of a pin; false when none is at `at`.
    pub(super) fn pin_menu(&mut self, at: Pos2) -> bool {
        let Some(kind) = self.pins.hit(at) else {
            return false;
        };
        let pins = self.pins.of(self.of.dim, &self.world.open);
        let Some(pin) = pins.into_iter().find(|p| p.kind == kind) else {
            return false;
        };
        let held = self.boxes.get(self.of.dim).map(|b| b.area);
        let range = column::range(self.of.dim);
        // "Open 3D here" as of its block.
        let mut entries = block_entries(pin.block(), self.of.cut, range, held);
        entries.truncate(1);
        if let Kind::Saved(n) = kind {
            entries.extend(saved_entries(n));
        }
        self.menu.open(at, entries);
        true
    }

    /// The pins that show now.
    fn pins_shown(&mut self, ctx: &Context) -> Vec<Pin> {
        let pins = self.pins.of(self.of.dim, &self.world.open);
        let on = switch::places(ctx);
        let chosen = self.finder.chosen_pin();
        self.pins.visible(pins, self.of.dim, on, chosen)
    }

    /// A press on the picture itself, not on what lies over it, ends the showing of a place
    /// just saved.
    pub(super) fn pins_pressed(&mut self, ctx: &Context, area: Rect) {
        let pressed = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.press_origin()));
        let Some(at) = pressed.flatten().filter(|&p| area.contains(p)) else {
            return;
        };
        let under = ctx.layer_id_at(at);
        if under.is_none_or(|l| l.order == Order::Background) && !self.finder.covers(at) {
            self.pins.pressed(at);
        }
    }

    /// Draws the pins over the map and the field of a name being typed.
    pub(super) fn map_pins(
        &mut self,
        painter: &Painter,
        clip: Rect,
        now: f64,
        drawn: &mut Vec<String>,
    ) {
        let ppp = painter.ctx().pixels_per_point();
        let pins = self.pins_shown(painter.ctx());
        let Some(view) = &self.view else {
            return;
        };
        let place = on_map(view, self.corner, ppp, now);
        self.pins
            .paint(self.of.dim, &pins, painter, clip, place, drawn);
        self.pins.field(painter.ctx(), clip, drawn);
    }

    /// The same on the isometric view, each pin at its height.
    pub(super) fn iso_pins(
        &mut self,
        painter: &Painter,
        area: Rect,
        now: f64,
        drawn: &mut Vec<String>,
    ) {
        let ppp = painter.ctx().pixels_per_point();
        let pins = self.pins_shown(painter.ctx());
        let Some((plane, view, clip)) = self.iso.shown_in(area, ppp) else {
            return;
        };
        let place = on_iso(plane, &view, self.iso.corner(), ppp, now);
        self.pins
            .paint(self.of.dim, &pins, painter, clip, place, drawn);
        self.pins.field(painter.ctx(), clip, drawn);
    }

    /// The pins as a picture of the view has them: where the view rests, also during a
    /// flight. `None` while "Places" is off.
    pub(super) fn picture_pins(&mut self, ctx: &Context) -> Option<Layer> {
        if !switch::places(ctx) {
            return None;
        }
        let ppp = ctx.pixels_per_point();
        let pins = self.pins_shown(ctx);
        let dim = self.of.dim;
        // Long after any movement has ended.
        let rest = f64::MAX;
        match self.tab {
            Tab::Map => {
                let view = self.view.as_ref()?;
                let [w, h] = view.size().map(f64::from);
                let clip = points([0.0, 0.0, w, h], self.corner, ppp);
                let place = on_map(view, self.corner, ppp, rest);
                Some(Layer::painted(ctx, self.corner, |painter| {
                    self.pins.paint_aside(dim, &pins, painter, clip, place)
                }))
            }
            Tab::Iso => {
                let (plane, view, clip) = self.iso.shown_in(self.iso_area, ppp)?;
                let corner = self.iso.corner();
                let place = on_iso(plane, &view, corner, ppp, rest);
                Some(Layer::painted(ctx, corner, |painter| {
                    self.pins.paint_aside(dim, &pins, painter, clip, place)
                }))
            }
            Tab::Preview => None,
        }
    }
}

/// Where a point of the world is on the screen with the map as `view` shows it.
fn on_map(view: &MapView, corner: [f32; 2], ppp: f32, now: f64) -> impl Fn([f64; 3]) -> Pos2 {
    move |[x, _, z]| {
        let [px, py] = view.pixel_of([x, z], now);
        points([px, py, px, py], corner, ppp).min
    }
}

/// The same on the isometric view.
fn on_iso(
    plane: IsoPlane,
    view: &MapView,
    corner: [f32; 2],
    ppp: f32,
    now: f64,
) -> impl Fn([f64; 3]) -> Pos2 {
    move |p| {
        let [px, py] = view.pixel_of(plane.to_plane(p), now);
        points([px, py, px, py], corner, ppp).min
    }
}
