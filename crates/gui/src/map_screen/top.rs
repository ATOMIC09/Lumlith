//! The top bar of an opened world: its tabs, the scene's name and saving, and the screenshot.

use std::path::PathBuf;

use eframe::egui::{self, Rect, pos2};
use project::{SceneBox, SceneFile};

use super::MapScreen;
use crate::box_view::{self, Arrow, Ends};
use crate::help;
use crate::iso_screen::{Offer, duration_words};
use crate::map_save::{self, Request, Size, What};
use crate::menu::{Action, Entry};
use crate::opened::{Tab, tabs_width};
use crate::save;
use crate::save_picture;
use crate::saving::{Kind, Saving};
use crate::scene_ask::proposed_name;
use crate::scene_bar::{self, Places};

/// The least width of the menu under the scene's name.
const MENU: f32 = 188.0;
/// That of the menu under the arrow beside "Screenshot".
const SIZES: f32 = 288.0;
/// That of the isometric view's sizes, whose notes tell the time too.
const ISO_SIZES: f32 = 368.0;

/// The menu of the map's sizes: those of the part in view, `area`, and those of the whole map.
fn size_entries(view: &[Size], area: [i32; 4], whole: &[Size]) -> Vec<Entry> {
    let plain = |label: &'static str, action| Entry {
        label: label.into(),
        note: None,
        action,
    };
    let size = |size: &Size, area| Entry {
        label: size.label().into(),
        note: Some(format!("{} x {}", size.pixels[0], size.pixels[1])),
        action: Action::SaveMap(size.level, area),
    };
    let mut entries = Vec::new();
    if !view.is_empty() {
        entries.push(plain("In view", Action::Heading));
        entries.extend(view.iter().map(|s| size(s, Some(area))));
    }
    if !whole.is_empty() {
        if !entries.is_empty() {
            entries.push(plain("", Action::Line));
        }
        entries.push(plain("Whole map", Action::Heading));
        entries.extend(whole.iter().map(|s| size(s, None)));
    }
    entries
}

/// The menu of the isometric view's sizes, each with its pixels and the time it takes where
/// that is known.
fn iso_entries(view: &[Offer], whole: &[Offer]) -> Vec<Entry> {
    let plain = |label: &'static str, action| Entry {
        label: label.into(),
        note: None,
        action,
    };
    let entry = |o: &Offer| {
        let [w, h] = o.size.pixels;
        // All the land is measured only as it is saved.
        // One "about" a line: for the pixels of all the land, else for the time.
        let (about, soon) = match o.area {
            None => ("about ", ""),
            Some(_) => ("", "about "),
        };
        let time = o.seconds.map(|s| format!(" · {soon}{}", duration_words(s)));
        Entry {
            label: o.size.label().into(),
            note: Some(format!("{about}{w} x {h}{}", time.unwrap_or_default())),
            action: Action::SaveIso(o.size.level, o.area),
        }
    };
    let mut entries = Vec::new();
    if !view.is_empty() {
        entries.push(plain("In view", Action::Heading));
        entries.extend(view.iter().map(entry));
    }
    if !whole.is_empty() {
        if !entries.is_empty() {
            entries.push(plain("", Action::Line));
        }
        entries.push(plain("Whole map", Action::Heading));
        entries.extend(whole.iter().map(entry));
    }
    entries
}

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
        let typed = self.finder.typing() || self.pins.typing();
        self.cut.editing() || self.preview.editing() || typed
    }

    /// Whether the keys do not slide the view: a field or the menu has them.
    pub(super) fn keys_stopped(&self) -> bool {
        self.editing() || self.menu.is_open() || self.help.is_open() || self.panel_open()
    }

    /// Goes to a tab.
    pub(super) fn go_to(&mut self, tab: Tab) {
        if tab == self.tab {
            return;
        }
        self.menu.close();
        self.help.close();
        self.close_panels();
        self.slide.clear();
        self.pending = None;
        if tab == Tab::Preview {
            self.finder.leave();
        }
        self.pins.leave();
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
        let settings = self.settings.get(&self.of.dim).cloned().unwrap_or_default();
        Some(settings.scene(&self.world.named, self.of.dim, bounds))
    }

    /// Where the names and the tabs go in `bar`; `saving` while the map is being saved.
    pub(super) fn bar_places(&self, ui: &egui::Ui, bar: Rect, saving: bool) -> Places {
        let painter = ui.painter();
        let scene = self.doc_scene().map(|_| self.doc.name());
        let arrow = self.tab != Tab::Preview;
        let right = box_view::ends_left(painter, bar, scene.is_none(), arrow, saving);
        let tabs = tabs_width(painter);
        let mut wants = scene_bar::widths(painter, &self.name, scene.as_deref(), tabs);
        wants.label = self.missing.widths(painter);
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
        // The map that has just been written is the last thing saved.
        if let Some(file) = saving.map.take_fresh() {
            (self.saved, self.saved_picture) = (None, None);
            if let Ok(path) = file {
                self.printed = Some(path.clone());
            }
        }
        let scene = self.doc_scene();
        // Only the last thing saved has a note, and only while it is what is on screen.
        let note = match (&self.saved, &self.saved_picture) {
            (Some(saved), _) => saved
                .note()
                .filter(|_| scene.as_ref().is_some_and(|s| saved.is_of(s))),
            (None, Some(saved)) => (self.pictured(&ctx).as_ref() == Some(&saved.of))
                .then(|| save::note(saved.file.as_deref().map_err(String::as_str))),
            (None, None) => {
                (saving.map.note()).map(|file| save::note(file.as_deref().map_err(String::as_str)))
            }
        };
        // For its few seconds this is what was said last.
        let now = ctx.input(|i| i.time);
        let said = self.said.as_ref().filter(|c| now < c.0);
        if let Some((until, _)) = said {
            ctx.request_repaint_after_secs((until - now) as f32 + 0.01);
        }
        let note = said
            .map(|c| (c.1.to_string(), crate::theme::QUIET))
            .or(note);
        let note = note.as_ref().map(|(text, colour)| (text.as_str(), *colour));
        // Placed anew: the scene may have come or changed since the tabs were drawn.
        let share = saving.map.share();
        let places = self.bar_places(ui, bar, share.is_some());
        let least = places.tabs + tabs_width(ui.painter()) + 16.0;
        let pictured = self.tab != Tab::Iso || self.iso.save_of().is_some();
        let arrow = (self.tab != Tab::Preview).then(|| Arrow {
            // The bounds are all zero while they are not known.
            usable: !saving.map.busy()
                && !self.chunks.is_empty()
                && self.bounds != [0; 4]
                && pictured,
            open: self.menu.hangs_right(),
        });
        let ends = Ends {
            open_scene: scene.is_none(),
            help: self.help.is_open(),
            arrow,
            share,
            left: saving.map.left(),
            note,
        };
        let right = box_view::screenshot_button(ui, bar, ends, least, drawn);
        self.open_scene_wanted |= right.open_scene;
        self.help.set_button(right.help_at);
        let help_at = right.help_at.unwrap_or(Rect::NOTHING);
        self.missing
            .panel
            .set_through([help_at, self.info.panel.button()]);
        self.info
            .panel
            .set_through([help_at, self.missing.panel.button()]);
        if right.help {
            self.help.toggle();
            ctx.request_repaint();
        }
        // The focus goes back from a row that is gone.
        if !self.help.is_open() && ctx.memory(|m| m.has_focus(help::row_id())) {
            ctx.memory_mut(|m| m.request_focus(help::button_id()));
        }
        if right.stop {
            saving.map.stop();
            ctx.request_repaint();
        }
        if let Some(at) = right.arrow {
            self.open_sizes(at);
            self.close_panels();
            ctx.request_repaint();
        }
        let shot = right.shot;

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
        let world = (self.name.as_str(), self.info.panel.is_open());
        let pressed = scene_bar::draw(ui, bar, world, shown, places, drawn);
        self.bar_drawn = true;
        self.info
            .panel
            .set_button(pressed.world_button.unwrap_or(Rect::NOTHING));
        if pressed.world {
            self.help.close();
            self.menu.close();
            self.missing.panel.close();
            self.info.toggle();
            ctx.request_repaint();
        }
        if self.missing.tally.count() > 0 {
            let at = pos2(pressed.end + scene_bar::BEFORE_LABEL, bar.center().y);
            if self.missing.label(ui, at, places.long, drawn) {
                self.help.close();
                self.menu.close();
                self.info.panel.close();
                ctx.request_repaint();
            }
        }
        if let Some(at) = pressed.menu {
            let entry = |label: &'static str, action| Entry {
                label: label.into(),
                note: None,
                action,
            };
            let entries = vec![
                entry("Save as", Action::SaveAs),
                entry("Open scene", Action::OpenScene),
            ];
            self.menu.open_under(pos2(at.x, at.y), entries, MENU);
            self.close_panels();
            ctx.request_repaint();
        }

        let typing = self.editing();
        if shot || ctx.input(|i| save_picture::key_pressed(&i.events, typing)) {
            self.finish_fields();
            self.save_picture(&ctx, saving);
        }
        if std::mem::take(&mut self.copy_wanted) {
            self.finish_fields();
            self.copy_picture(&ctx);
        }
        self.copy_step(&ctx);
        if let Some((level, area)) = self.map_wanted.take() {
            let of = self.of;
            let what = What::Map { of, area, level };
            self.save_map(&ctx, what, saving);
        }
        if let Some((level, area)) = self.iso_wanted.take()
            && let Some(of) = self.iso.save_of()
        {
            let what = What::Iso { of, level, area };
            self.save_map(&ctx, what, saving);
        }
        self.picture_step(&ctx);
        let save_as = std::mem::take(&mut self.save_as_wanted);
        if save_as || pressed.save {
            self.save_scene(&ctx, save_as, saving);
        }
    }

    /// Opens the menu of the sizes the tab's picture can be saved at, under the arrow's right
    /// end `at`.
    fn open_sizes(&mut self, at: egui::Pos2) {
        // What is still being typed is part of what is shown.
        self.finish_fields();
        if self.tab == Tab::Iso {
            let cache = self.world.cache.as_deref();
            let (view, whole) = self.iso.save_sizes(&self.chunks, cache);
            let entries = iso_entries(&view, &whole);
            self.menu.open_under_right(at, entries, ISO_SIZES);
            return;
        }
        let (area, view) = match &self.view {
            Some(view) => {
                let area = map_save::view_area(view, self.bounds);
                (area, map_save::in_view(area, view.level()))
            }
            None => ([0; 4], Vec::new()),
        };
        let entries = size_entries(&view, area, &map_save::whole(self.bounds));
        self.menu.open_under_right(at, entries, SIZES);
    }

    /// Asks where to save the picture `what`, and has the job started there.
    fn save_map(&mut self, ctx: &egui::Context, what: What, saving: &mut Saving) {
        if !saving.free() || saving.map.busy() {
            return;
        }
        (self.saved, self.saved_picture) = (None, None);
        saving.map.forget_note();
        let folder = saving
            .screenshot_folder()
            .unwrap_or(std::path::Path::new(""));
        let name = match what {
            What::Map { .. } => save_picture::map_name(&self.name, folder),
            What::Iso { .. } => save_picture::iso_name(&self.name, folder),
        };
        let write = saving.map.write(Request {
            world: std::sync::Arc::clone(&self.world),
            packs: std::sync::Arc::clone(&self.packs),
            gpu: self.gpu.clone(),
            what,
            // The one chosen takes its place.
            path: PathBuf::new(),
        });
        saving.want_save(Kind::Screenshot, name, write);
        ctx.request_repaint();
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
        saving.map.forget_note();
        let serial = self.doc.serial();
        if let Some(file) = scene_bar::writes_to(self.doc.file(), save_as) {
            let saved = save::save(file, scene);
            self.scene_saved(ctx, serial, saved);
            return;
        }
        let name = self.doc.file_name();
        let name = proposed_name(name.as_deref(), &self.name, saving.scene_folder());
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
}

#[cfg(test)]
mod tests {
    use map::MapLevel;

    use super::*;
    use crate::view::MapView;

    /// The rows' texts, with the area of the sizes that can be chosen.
    fn rows(shown: MapLevel) -> Vec<(String, Option<Option<[i32; 4]>>)> {
        let bounds = [-256, -256, 256, 256];
        let view = MapView::new(shown, [0, 0], [400, 300]);
        let area = map_save::view_area(&view, bounds);
        let in_view = map_save::in_view(area, shown);
        let entries = size_entries(&in_view, area, &map_save::whole(bounds));
        entries
            .into_iter()
            .map(|e| match e.action {
                Action::SaveMap(_, area) => {
                    (format!("{} {}", e.label, e.note.unwrap()), Some(area))
                }
                Action::Line => ("-".to_string(), None),
                _ => (e.label.into_owned(), None),
            })
            .collect()
    }

    #[test]
    fn a_view_zoomed_out_is_offered_sharper_than_the_screen() {
        let of_view = Some(Some([-200, -150, 200, 150]));
        let whole = Some(None);
        let expected = [
            ("In view", None),
            ("16 pixels per block 6400 x 4800", of_view),
            ("4 pixels per block 1600 x 1200", of_view),
            ("-", None),
            ("Whole map", None),
            ("16 pixels per block 8192 x 8192", whole),
            ("4 pixels per block 2048 x 2048", whole),
            ("1 pixel per block 512 x 512", whole),
        ];
        let expected = expected.map(|(words, area)| (words.to_string(), area));
        assert_eq!(rows(MapLevel::ONE), expected);
    }

    #[test]
    fn a_view_zoomed_all_the_way_in_offers_only_the_whole_map() {
        let rows = rows(MapLevel::new(1, 16).unwrap());
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].0, "Whole map");
        assert!(rows.iter().all(|r| r.0 != "-" && r.0 != "In view"));
    }
}
