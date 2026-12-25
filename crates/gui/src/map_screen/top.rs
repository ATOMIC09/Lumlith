//! The top bar of an opened world: its tabs, the scene's name and saving, and the screenshot.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Rect, pos2};
use project::{SceneBox, SceneFile, file_stem, numbered_name};

use super::MapScreen;
use crate::box_view;
use crate::menu::{Action, Entry};
use crate::opened::{Tab, tabs_width};
use crate::save;
use crate::save_picture;
use crate::saving::{Kind, Saving};
use crate::scene_bar::{self, Places};

/// Seconds "Save" says that the file is written.
const SAYS_SAVED: f64 = 2.0;
/// The least width of the menu under the scene's name.
const MENU: f32 = 188.0;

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
        // A drag that the change of tab has ended may have drawn a box.
        self.take_drawn();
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
    pub(super) fn scene(&self) -> Option<SceneFile> {
        let bounds = self.finished_box()?;
        let settings = self.settings.get(&self.of.dim).copied().unwrap_or_default();
        Some(settings.scene(&self.world.named, self.of.dim, bounds))
    }

    /// Where the names and the tabs go in `bar`.
    pub(super) fn bar_places(&self, ui: &egui::Ui, bar: Rect) -> Places {
        let painter = ui.painter();
        let scene = self.doc_scene().map(|_| self.doc.name());
        let mut right = bar.right() - 16.0 - scene_bar::button_width(painter, "Screenshot");
        if scene.is_none() {
            right -= 8.0 + scene_bar::button_width(painter, "Open scene");
        }
        let tabs = tabs_width(painter);
        let wants = scene_bar::widths(painter, &self.name, scene.as_deref(), tabs);
        scene_bar::places(bar, right, &wants)
    }

    /// The top bar but for its tabs, the key P, and what became of the last save.
    pub(super) fn save_ui(
        &mut self,
        ui: &mut egui::Ui,
        bar: Rect,
        saving: &mut Saving,
        drawn: &mut Vec<String>,
    ) {
        let ctx = ui.ctx().clone();
        self.take_scenes_saved(&ctx);
        let scene = self.doc_scene();
        // Only the last thing saved has a note, and only while it is what is on screen.
        let note = match (&self.saved, &self.saved_picture) {
            (Some(saved), _) => saved
                .note()
                .filter(|_| scene.as_ref().is_some_and(|s| saved.is_of(s))),
            (None, Some(saved)) => (self.pictured(&ctx).as_ref() == Some(&saved.of))
                .then(|| save::note(saved.file.as_deref().map_err(String::as_str))),
            (None, None) => None,
        };
        let note = note.as_ref().map(|(text, colour)| (text.as_str(), *colour));
        // Placed anew: the scene may have come or changed since the tabs were drawn.
        let places = self.bar_places(ui, bar);
        let least = places.tabs + tabs_width(ui.painter()) + 16.0;
        let (shot, open) =
            box_view::screenshot_button(ui, bar, scene.is_none(), least, note, drawn);
        self.open_scene_wanted |= open;

        let now = ctx.input(|i| i.time);
        let serial = self.doc.serial();
        let until = self.saved_until.filter(|s| s.0 == serial && now < s.1);
        if let Some((_, until)) = until {
            ctx.request_repaint_after_secs((until - now) as f32 + 0.01);
        }
        let name = self.doc.name();
        let shown = scene.as_ref().map(|_| scene_bar::Scene {
            name: &name,
            file: self.doc.file(),
            unsaved: self.scene_unsaved(),
            saved: until.is_some(),
            free: saving.free(),
            menu_open: self.menu.hangs(),
        });
        let pressed = scene_bar::draw(ui, bar, &self.name, shown, places, drawn);
        self.bar_drawn = true;
        if let Some(at) = pressed.menu {
            let entry = |label, action| Entry {
                label,
                note: None,
                action,
            };
            let entries = vec![
                entry("Save as", Action::SaveAs),
                entry("Open scene", Action::OpenScene),
            ];
            self.menu.open_under(pos2(at.x, at.y), entries, MENU);
            ctx.request_repaint();
        }

        let typing = self.editing();
        if shot || ctx.input(|i| save_picture::key_pressed(&i.events, typing)) {
            self.finish_fields();
            self.save_picture(&ctx, saving);
        }
        self.picture_step(&ctx);
        let save_as = std::mem::take(&mut self.save_as_wanted);
        if save_as || pressed.save {
            self.save_scene(&ctx, save_as, saving);
        }
    }

    /// "Save", or "Save as": writes the scene to its file, or asks where.
    fn save_scene(&mut self, ctx: &egui::Context, save_as: bool, saving: &mut Saving) {
        // What is still being typed is part of the scene.
        self.finish_fields();
        self.finish_output_fields();
        let Some(scene) = self.doc_scene() else {
            return;
        };
        if !saving.free() {
            return;
        }
        (self.saved, self.saved_picture) = (None, None);
        let serial = self.doc.serial();
        if let Some(file) = scene_bar::writes_to(self.doc.file(), save_as) {
            let saved = save::save(file, scene);
            self.scene_saved(ctx, serial, saved);
            return;
        }
        let name = match self.doc.file_name() {
            Some(name) => format!("{name}.json"),
            None => {
                let folder = saving.scene_folder().unwrap_or(Path::new(""));
                numbered_name(folder, &file_stem(&self.name), "json", &[])
            }
        };
        let send = self.scenes_written.0.clone();
        let write = Box::new(move |chosen: PathBuf| {
            // The screen may be gone by now: the file is written all the same.
            let _ = send.send((serial, save::save(&chosen, scene)));
        });
        saving.want_save(Kind::Scene, name, write);
        ctx.request_repaint();
    }

    /// Takes over the scenes that have reached their files.
    fn take_scenes_saved(&mut self, ctx: &egui::Context) {
        while let Ok((serial, saved)) = self.scenes_written.1.try_recv() {
            self.scene_saved(ctx, serial, saved);
        }
    }

    /// Takes note of what became of saving the scene with the number `serial`.
    fn scene_saved(&mut self, ctx: &egui::Context, serial: u64, saved: save::Saved) {
        // Another scene may be in the window by now.
        if serial == self.doc.serial()
            && let Some(path) = saved.path()
        {
            let scene = saved.scene();
            if let Some(mut held) = self.boxes.get(scene.dimension) {
                held.fix_heights(scene.bounds);
                self.boxes.set(scene.dimension, held);
            }
            self.doc.saved(path.to_path_buf(), scene.clone());
            self.saved_until = Some((serial, ctx.input(|i| i.time) + SAYS_SAVED));
        }
        self.printed = saved.path().map(Path::to_path_buf);
        (self.saved, self.saved_picture) = (Some(saved), None);
        ctx.request_repaint();
    }
}
