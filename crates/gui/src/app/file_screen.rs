//! The list of the worlds in a `.mcworld` or `.zip` file: how it comes to the screen, its input,
//! its drawing and how it is left.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Id};

use super::App;
use crate::file_list::{self, FileList, is_world_file};
use crate::focus;
use crate::opened::{bar_rooms, world_name, world_screen};
use crate::opening::{ONE_AT_A_TIME, Screen, Tile};
use crate::scene_ask::Then;
use crate::wall::Mark;

impl App {
    /// Opens what was dropped on the window or given to it; a file of worlds is read first.
    pub(super) fn open_dropped(&mut self, ctx: &egui::Context, path: &Path) {
        if is_world_file(path) {
            self.list_file(ctx, path);
        } else {
            self.open_path(ctx, path);
        }
    }

    /// Reads the worlds of `file`, on the drop tile.
    pub(super) fn list_file(&mut self, ctx: &egui::Context, file: &Path) {
        let Some(job) = self.begin(Tile::Drop) else {
            return;
        };
        let places = self.lasting.places.clone();
        self.listing = Some(file_list::read(
            places,
            file.to_path_buf(),
            job,
            ctx.clone(),
        ));
    }

    /// Takes over the worlds of a file that was read: the only one opens, several are listed.
    pub(super) fn take_listing(&mut self, ctx: &egui::Context) {
        let Some(listed) = &self.listing else {
            return;
        };
        let Ok((job, name, worlds)) = listed.try_recv() else {
            return;
        };
        self.listing = None;
        if job.cancelled() {
            return;
        }
        self.screen.back();
        match worlds.worlds() {
            [only] => {
                let path = only.path.clone();
                self.open_path(ctx, &path);
            }
            _ => {
                self.file = Some(FileList::new(name, worlds));
                self.want_pictures(ctx);
            }
        }
    }

    /// Leaves the list for good, if one is there.
    pub(super) fn leave_list(&mut self, ctx: &egui::Context) {
        if self.file.take().is_none() {
            return;
        }
        if !matches!(self.screen, Screen::Opened { .. }) {
            self.screen.back();
        }
        self.want_pictures(ctx);
        ctx.request_repaint();
    }

    /// The keys, clicks and drops of the list.
    pub(super) fn file_input(&mut self, ui: &egui::Ui, dropped: &[PathBuf], escape: bool) {
        let ctx = ui.ctx().clone();
        let room = bar_rooms(ui.max_rect(), ctx.pixels_per_point()).2;
        let busy = self.screen.is_opening();
        // The first Escape only takes the focus away, as in an opened world.
        let escape = escape && !self.had_focus;
        let Some(list) = &mut self.file else {
            return;
        };
        // Tab goes from the back arrow over the tiles.
        for back in self.keys.take_tabs() {
            let arrow = Id::unique("back");
            let at = if ctx.memory(|m| m.has_focus(arrow)) {
                Some(0)
            } else {
                list.wall.focus().map(|tile| tile + 1)
            };
            let count = if busy { 1 } else { list.items.len() + 1 };
            let next = focus::next(count, at.filter(|&at| at < count), back).unwrap_or(0);
            list.wall
                .set_focus(next.checked_sub(1), room, list.items.len());
            ctx.memory_mut(|m| match next {
                0 => m.request_focus(arrow),
                _ => m.surrender_focus(arrow),
            });
            ctx.request_repaint();
        }
        let open = list.wall.input(&ctx, room, &list.items, busy, false);
        let open = open.map(|index| list.items[index].world.path.clone());
        let click = ctx.input(|i| {
            let at = i
                .pointer
                .primary_clicked()
                .then(|| i.pointer.interact_pos());
            at.flatten().is_some_and(|at| room.contains(at))
        });
        if escape {
            match self.screen {
                Screen::Wall => return self.leave_list(&ctx),
                _ => self.screen.back(),
            }
        }
        if click {
            self.screen.dismiss();
        }
        if let Some(path) = open
            && !self.screen.is_opening()
        {
            self.want(&ctx, Then::World(path));
        }
        match dropped {
            [] => {}
            _ if busy => {}
            [one] => self.want(&ctx, Then::Drop(one.clone())),
            _ => {
                self.leave_list(&ctx);
                self.screen = Screen::Failed {
                    tile: Tile::Drop,
                    message: ONE_AT_A_TIME.to_string(),
                };
            }
        }
    }

    /// Draws the list; true while something is still changing.
    pub(super) fn draw_file(&mut self, ui: &mut egui::Ui) -> bool {
        // Under the question or the box no tile lights up.
        let covered = (self.update_blocks() || self.ask.asking()).then(|| ui.max_rect());
        let screen = world_screen(ui);
        if screen.back {
            self.leave_list(&ui.ctx().clone());
            return true;
        }
        let Some(list) = &mut self.file else {
            return false;
        };
        let end = screen.bar.right() - 16.0;
        world_name(ui, screen.bar, &list.name, end, &mut self.drawn);
        let mark = match &self.screen {
            Screen::Opening { tile, .. } => Mark::Opening(tile),
            Screen::Failed { tile, message } => Mark::Failed(tile, message),
            Screen::Wall | Screen::Opened { .. } => Mark::Free,
        };
        // The wall has the room below the bar, and nothing of it shows above.
        let mut room = ui.new_child(egui::UiBuilder::new().max_rect(screen.below));
        room.set_clip_rect(screen.below.intersect(ui.clip_rect()));
        let changing = list.wall.draw(
            &mut room,
            &list.items,
            &self.pictures,
            mark,
            covered,
            &mut self.choose,
            &mut self.drawn,
        );
        self.held(ui);
        changing
    }
}
