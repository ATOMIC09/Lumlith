//! The window's side of the question before a scene is lost: whether there is something to lose,
//! the save, and what goes on afterwards.

use std::path::Path;

use eframe::egui;

use super::App;
use crate::file_list::is_world_file;
use crate::map_screen::{Kept, MapScreen};
use crate::opening::{self, Screen, Tile};
use crate::save::Saved;
use crate::scene_ask::{Answer, Then, ToSave, drop_loses, write};
use crate::scene_open::is_scene_file;

impl App {
    /// What was read about the world just left goes, and its count stops.
    pub(super) fn forget_info(&mut self) {
        if let Some(kept) = self.left.as_ref().and_then(|left| self.kept.get_mut(left)) {
            kept.forget_info();
        }
    }

    /// The kept scene of the world that was left, while no world is on screen.
    fn kept_left(&self) -> Option<&Kept> {
        self.left.as_ref().and_then(|key| self.kept.get(key))
    }

    /// Whether something of the window's scene would be lost: of the one on screen, or of the
    /// one kept from the world left last.
    pub(super) fn scene_at_stake(&self) -> bool {
        match &self.map {
            Some(map) => map.scene_unsaved(),
            None => self.kept_left().is_some_and(Kept::unsaved),
        }
    }

    /// Whether `path` is the world the scene is of.
    fn same_world(&self, path: &Path) -> bool {
        let held = self.map.as_ref().map(MapScreen::key);
        let held = held.or(self.left.as_deref());
        let spec = path.to_string_lossy();
        held.is_some_and(|held| held == opening::key_of(&self.lasting.places, &spec))
    }

    /// Does `then`, after the question where it would lose something.
    pub(super) fn want(&mut self, ctx: &egui::Context, then: Then) {
        // What is still being typed is part of the scene.
        if let Some(map) = &mut self.map {
            map.finish_typing();
        }
        let loses = match &then {
            Then::Drop(path) => {
                let world = project::is_world(path) || is_world_file(path);
                let same = world && self.same_world(path);
                drop_loses(is_scene_file(path), world, same, self.scenes.waiting())
            }
            // A file's list has been asked about when the file was dropped.
            Then::World(path) => {
                !self.file.as_ref().is_some_and(|list| list.agreed) && !self.same_world(path)
            }
            _ => true,
        };
        let unsaved = loses && self.scene_at_stake();
        if let Some(then) = self.ask.want(then, unsaved) {
            self.go_on(ctx, then);
        }
        ctx.request_repaint();
    }

    /// Does what was asked for.
    fn go_on(&mut self, ctx: &egui::Context, then: Then) {
        match then {
            Then::NewBox(new) => {
                if let Some(map) = &mut self.map {
                    map.start_box(new);
                }
            }
            Then::ChooseScene => self.scenes.want_file(),
            Then::Drop(path) => {
                if matches!(self.screen, Screen::Opened { .. }) {
                    self.go_back();
                }
                self.leave_list(ctx);
                self.open_dropped(ctx, &path);
            }
            Then::World(path) => {
                // A world chosen from the list of a file dropped for a waiting scene.
                if self.file.is_some() && self.scenes.waiting() {
                    let source = self.scenes.dropped(&path);
                    self.open_scene(ctx, Tile::World(path), source);
                } else {
                    let spec = path.to_string_lossy().into_owned();
                    self.open(ctx, Tile::World(path), spec);
                }
            }
            Then::Update(version) => self.start_update(ctx, version),
            Then::Close => self.close.close(ctx),
        }
        ctx.request_repaint();
    }

    /// Shows the question while something waits for its answer, and acts on it.
    pub(super) fn show_scene_ask(&mut self, ctx: &egui::Context) {
        if !self.ask.asking() {
            return;
        }
        if let Some(ended) = self.ask.save_ended() {
            match ended {
                Some((serial, saved)) => self.saved_for_question(ctx, serial, saved),
                None => self.ask.cancel(ctx),
            }
            return;
        }
        // A window of the system that is open already is waited for.
        if !self.ask.save_runs() {
            if !self.saving.free() {
                return;
            }
            // It may have saved the scene.
            if !self.scene_at_stake() {
                if let Some(then) = self.ask.go_on(ctx) {
                    self.go_on(ctx, then);
                }
                return;
            }
        }
        let name = match &self.map {
            Some(map) => map.scene_file_name(),
            None => self.kept_left().and_then(Kept::scene_file_name),
        };
        match self.ask.show(ctx, name.as_deref(), &mut self.drawn) {
            Some(Answer::Save) => {
                let what = match &self.map {
                    Some(map) => map.scene_to_save(),
                    None => self.kept_left().and_then(Kept::scene_to_save),
                };
                if let Some(what @ ToSave { serial, .. }) = what {
                    // Something else is saved now.
                    self.saving.map.forget_note();
                    let saved = write(what, &mut self.saving);
                    self.ask.save_started(serial, saved);
                }
                ctx.request_repaint();
            }
            Some(Answer::DontSave) => {
                if let Some(then) = self.ask.go_on(ctx) {
                    self.go_on(ctx, then);
                }
            }
            Some(Answer::Cancel) => self.ask.cancel(ctx),
            None => {}
        }
    }

    /// Takes note of the save the question asked for, and goes on if the file is written.
    fn saved_for_question(&mut self, ctx: &egui::Context, serial: u64, saved: Saved) {
        let written = saved.path().is_some();
        if let Some(map) = &mut self.map {
            // The top bar says why it failed.
            map.scene_saved(ctx, serial, saved);
        } else {
            if let Some((failure, _)) = saved.note() {
                // The first page has no such note: it goes on the drop tile.
                self.screen = Screen::Failed {
                    tile: Tile::Drop,
                    message: failure,
                };
            }
            if let Some(kept) = self.left.as_ref().and_then(|key| self.kept.get_mut(key)) {
                kept.scene_saved(serial, &saved);
            }
        }
        if !written {
            self.ask.cancel(ctx);
        } else if let Some(then) = self.ask.go_on(ctx) {
            self.go_on(ctx, then);
        }
        ctx.request_repaint();
    }
}
