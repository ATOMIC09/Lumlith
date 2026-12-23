//! The top bar of an opened world: its tabs and the button that saves the scene.

use std::path::Path;

use eframe::egui::{self, Rect};
use project::{SceneBox, SceneFile};

use super::MapScreen;
use crate::box_view;
use crate::opened::Tab;
use crate::save::{self, Saved};

impl MapScreen {
    /// Takes Escape on the preview, or if a height field or the render box has a use for it.
    pub fn escape(&mut self) -> bool {
        if self.tab == Tab::Preview {
            // A field takes Escape itself: it gives up what was typed.
            if !self.preview.editing() {
                self.go_to(Tab::Map);
            }
            return true;
        }
        self.boxes.escape(self.cut.editing())
    }

    /// Whether a field of this screen is being edited.
    pub fn editing(&self) -> bool {
        self.cut.editing() || self.preview.editing()
    }

    /// Goes to a tab.
    pub(super) fn go_to(&mut self, tab: Tab) {
        if tab == self.tab {
            return;
        }
        self.menu.close();
        self.pending = None;
        // The map takes over the place of the view that is left.
        if self.tab == Tab::Iso {
            self.finish_fields();
            self.follow_iso();
            self.iso.leave();
        }
        match tab {
            Tab::Preview => {
                self.finish_fields();
                self.boxes.stop();
            }
            Tab::Iso => {
                self.finish_fields();
                self.boxes.stop();
                self.finish_output_fields();
                self.preview.rest();
                self.enter_iso();
            }
            Tab::Map => {
                self.finish_output_fields();
                self.preview.rest();
            }
        }
        self.tab = tab;
    }

    /// Ends the editing of the preview's fields, keeping what they hold.
    pub(super) fn finish_output_fields(&mut self) {
        let settings = self.settings.entry(self.of.dim).or_default();
        self.preview.finish_fields(settings);
    }

    /// Sets how many samples the preview and the isometric tiles go to in this run.
    pub fn set_samples(&mut self, samples: u32) {
        self.preview.set_samples(samples);
        self.iso.set_samples(samples);
    }

    /// Turns the isometric view's sun.
    pub fn set_sun_turn(&mut self, degrees: u16) {
        self.iso.set_sun_turn(degrees);
    }

    /// The box of the dimension on screen, once it is drawn.
    pub(super) fn finished_box(&self) -> Option<SceneBox> {
        let held = self.boxes.get(self.of.dim);
        held.filter(|_| !self.boxes.drawing_new())
            .map(|b| b.scene_box())
    }

    /// The scene that would be saved now.
    fn scene(&self) -> Option<SceneFile> {
        let bounds = self.finished_box()?;
        let settings = self.settings.get(&self.of.dim).copied().unwrap_or_default();
        Some(settings.scene(&self.world.named, self.of.dim, bounds))
    }

    /// The top bar's button that saves the box's scene, and what became of the last save;
    /// the tabs are in `tab_room`.
    pub(super) fn save_ui(
        &mut self,
        ui: &mut egui::Ui,
        bar: Rect,
        tab_room: Option<Rect>,
        drawn: &mut Vec<String>,
    ) {
        let Some(scene) = self.scene() else {
            return;
        };
        let note = self
            .saved
            .as_ref()
            .filter(|s| s.is_of(&scene))
            .map(Saved::note);
        let note = note.as_ref().map(|(text, colour)| (text.as_str(), *colour));
        let least = tab_room.map_or(bar.left() + 48.0, |r| r.right() + 16.0);
        let (clicked, end) = box_view::save_button(ui, bar, least, note, drawn);
        let before_tabs = tab_room.map_or(end, |r| r.left() - 16.0);
        self.name_end = Some(end.min(before_tabs));
        if !clicked {
            return;
        }
        self.finish_fields();
        let Some(scene) = self.scene() else {
            return;
        };
        let saved = save::save(self.scenes_dir.as_deref(), &self.name, scene);
        self.printed = saved.path().map(Path::to_path_buf);
        self.saved = Some(saved);
        ui.ctx().request_repaint();
    }
}
