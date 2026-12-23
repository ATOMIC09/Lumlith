//! Home on the map: back to the place and zoom the map opened with.

use eframe::egui;

use super::MapScreen;
use super::iso::at;
use crate::view_keys::{self, Press};

impl MapScreen {
    /// Keeps where the dimension's map opened, and goes back there on Home unless a number is
    /// being typed.
    pub(super) fn home_key(&mut self, ctx: &egui::Context) {
        let typing = self.editing();
        let Some(view) = &mut self.view else {
            return;
        };
        let now = (view.level(), view.centre());
        let (level, centre) = self.places.home(self.of.dim, now);
        if !typing
            && ctx
                .input(|i| view_keys::presses(&i.events))
                .contains(&Press::Home)
        {
            *view = at(level, centre, view.size());
            ctx.request_repaint();
        }
    }
}
