//! The pins on the map and the isometric view, their menu and the field for their names.

use eframe::egui::{Context, Painter, Pos2, Rect};

use super::MapScreen;
use super::places::points;
use super::right_click::block_entries;
use crate::column;
use crate::menu::{Action, Entry};
use crate::pins::{Kind, News};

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

    /// Draws the pins over the map and the field of a name being typed.
    pub(super) fn map_pins(
        &mut self,
        painter: &Painter,
        clip: Rect,
        now: f64,
        drawn: &mut Vec<String>,
    ) {
        let ppp = painter.ctx().pixels_per_point();
        let pins = self.pins.of(self.of.dim, &self.world.open);
        let Some(view) = &self.view else {
            return;
        };
        let corner = self.corner;
        let place = |[x, _, z]: [f64; 3]| {
            let [px, py] = view.pixel_of([x, z], now);
            points([px, py, px, py], corner, ppp).min
        };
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
        let pins = self.pins.of(self.of.dim, &self.world.open);
        let Some((plane, view, clip)) = self.iso.shown_in(area, ppp) else {
            return;
        };
        let corner = self.iso.corner();
        let place = |p| {
            let [px, py] = view.pixel_of(plane.to_plane(p), now);
            points([px, py, px, py], corner, ppp).min
        };
        self.pins
            .paint(self.of.dim, &pins, painter, clip, place, drawn);
        self.pins.field(painter.ctx(), clip, drawn);
    }
}
