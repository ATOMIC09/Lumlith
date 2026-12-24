//! The top bar of an opened world: its tabs and the buttons that save.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Rect};
use project::{SceneBox, SceneFile, scene_file_name};

use super::MapScreen;
use crate::box_view::{self, SaveButtons};
use crate::dates::file_time_now;
use crate::opened::Tab;
use crate::save;
use crate::save_picture;
use crate::saving::{Kind, Saving};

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

    /// Whether the keys do not slide the view: a field or the menu has them.
    pub(super) fn keys_stopped(&self) -> bool {
        self.editing() || self.menu.is_open()
    }

    /// Goes to a tab.
    pub(super) fn go_to(&mut self, tab: Tab) {
        if tab == self.tab {
            return;
        }
        self.menu.close();
        self.slide.clear();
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
        if tab != Tab::Map {
            self.end_follow();
        }
        self.tab = tab;
    }

    /// Ends the editing of the preview's fields, keeping what they hold.
    pub(super) fn finish_output_fields(&mut self) {
        let usual = self.usual;
        let settings = self.settings.entry(self.of.dim).or_insert(usual);
        let before = *settings;
        self.preview.finish_fields(settings);
        self.unkept.push((before, *settings));
    }

    /// Ends the editing of the preview's fields and has `saving` keep what the user changed.
    pub fn keep_choices(&mut self, saving: &mut Saving) {
        self.finish_output_fields();
        self.keep_changes(saving);
    }

    /// Has `saving` keep the changes of the fields that ended.
    pub(super) fn keep_changes(&mut self, saving: &mut Saving) {
        for (before, after) in self.unkept.drain(..) {
            saving.remember_box(before, after);
        }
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
    pub(super) fn scene(&self) -> Option<SceneFile> {
        let bounds = self.finished_box()?;
        let settings = self.settings.get(&self.of.dim).copied();
        let settings = settings.unwrap_or(self.usual);
        Some(settings.scene(&self.world.named, self.of.dim, bounds))
    }

    /// The top bar's buttons that save the box's scene and a screenshot of what is shown, the key
    /// P, and what became of the last save; the tabs are in `tab_room`.
    pub(super) fn save_ui(
        &mut self,
        ui: &mut egui::Ui,
        bar: Rect,
        tab_room: Option<Rect>,
        saving: &mut Saving,
        drawn: &mut Vec<String>,
    ) {
        let ctx = ui.ctx().clone();
        self.take_scenes_saved();
        // The isometric view shows no box, so it has no scene to save.
        let scene = self.scene().filter(|_| self.tab != Tab::Iso);
        // Only the last thing saved has a note, and only while it is what is on screen.
        let note = match (&self.saved, &self.saved_picture) {
            (Some(saved), _) => scene
                .as_ref()
                .filter(|s| saved.is_of(s))
                .map(|_| saved.note()),
            (None, Some(saved)) => (self.pictured().as_ref() == Some(&saved.of))
                .then(|| save::note(saved.file.as_deref().map_err(String::as_str))),
            (None, None) => None,
        };
        let note = note.as_ref().map(|(text, colour)| (text.as_str(), *colour));
        let least = tab_room.map_or(bar.left() + 48.0, |r| r.right() + 16.0);
        let there = SaveButtons {
            scene: scene.is_some(),
            picture: true,
        };
        let (clicked, end) = box_view::save_buttons(ui, bar, least, there, note, drawn);
        let before_tabs = tab_room.map_or(end, |r| r.left() - 16.0);
        self.name_end = Some(end.min(before_tabs));
        let typing = self.editing();
        if clicked.picture || ctx.input(|i| save_picture::key_pressed(&i.events, typing)) {
            self.finish_fields();
            self.save_picture(&ctx, saving);
        }
        self.picture_step(&ctx);
        if !clicked.scene {
            return;
        }
        self.finish_fields();
        let Some(scene) = self.scene() else {
            return;
        };
        if !saving.free() {
            return;
        }
        (self.saved, self.saved_picture) = (None, None);
        let name = scene_file_name(&self.name, &file_time_now());
        let send = self.scenes_written.0.clone();
        let write = Box::new(move |chosen: PathBuf| {
            // The screen may be gone by now: the file is written all the same.
            let _ = send.send(save::save(&chosen, scene));
        });
        saving.want_save(Kind::Scene, name, write);
        ctx.request_repaint();
    }

    /// Takes over the scenes that have reached their files.
    pub(super) fn take_scenes_saved(&mut self) {
        while let Ok(saved) = self.scenes_written.1.try_recv() {
            self.printed = saved.path().map(Path::to_path_buf);
            (self.saved, self.saved_picture) = (Some(saved), None);
        }
    }
}
