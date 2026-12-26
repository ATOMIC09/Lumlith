//! The first screen: its input and its drawing, with the worlds of the chosen tab.

use std::path::PathBuf;
use std::time::Instant;

use eframe::egui;

use super::App;
use crate::opened::{bar_rooms, top_bar};
use crate::opening::{ONE_AT_A_TIME, Screen, Tile};
use crate::scan::Item;
use crate::scene_ask::Then;
use crate::wall::{Mark, tabs};

impl App {
    /// Keeps the wall's focus on its world while the list changes to `items`.
    pub(super) fn relist(&mut self, items: &[Item]) {
        let kept = self.saving.worlds_tab();
        let old = tabs::shown(&self.items, tabs::chosen(kept, &self.items));
        let new = tabs::shown(items, tabs::chosen(kept, items));
        self.wall.relist(&old, &new);
    }

    /// The keys, clicks and drops of the first screen.
    pub(super) fn wall_input(&mut self, ui: &egui::Ui, dropped: &[PathBuf]) {
        let ctx = ui.ctx().clone();
        let room = bar_rooms(ui.max_rect(), ctx.pixels_per_point()).2;
        let busy = self.screen.is_opening();
        let tab = tabs::chosen(self.saving.worlds_tab(), &self.items);
        let items = tabs::shown(&self.items, tab);
        // What is said on a tile of another tab stays until the user sees it.
        let unseen = matches!(&self.screen, Screen::Failed { tile, .. }
            if tabs::elsewhere(tile, &self.items, &items));
        let asked = self.about.input(
            &ctx,
            &mut self.wall,
            &mut self.keys,
            &items,
            room,
            busy,
            self.had_focus,
        );
        let open = asked.open.map(|index| items[index].world.path.clone());
        if asked.escape && !unseen {
            self.screen.back();
        }
        if asked.click && !unseen {
            self.screen.dismiss();
        }
        let busy = self.screen.is_opening();
        if let Some(path) = open
            && !busy
        {
            self.want(&ctx, Then::World(path));
        }
        if !dropped.is_empty() {
            self.about.close();
        }
        match dropped {
            [] => {}
            _ if busy => {}
            [one] => self.want(&ctx, Then::Drop(one.clone())),
            _ => {
                self.screen = Screen::Failed {
                    tile: Tile::Drop,
                    message: ONE_AT_A_TIME.to_string(),
                };
            }
        }
    }

    /// Draws the first screen; true while something is still changing.
    pub(super) fn draw_wall(&mut self, ui: &mut egui::Ui) -> bool {
        let tab = tabs::chosen(self.saving.worlds_tab(), &self.items);
        let items = tabs::shown(&self.items, tab);
        let mark = match &self.screen {
            Screen::Opening { tile, .. } if tabs::elsewhere(tile, &self.items, &items) => {
                Mark::Elsewhere
            }
            Screen::Failed { tile, .. } if tabs::elsewhere(tile, &self.items, &items) => Mark::Free,
            Screen::Opening { tile, .. } => Mark::Opening(tile),
            Screen::Failed { tile, message } => Mark::Failed(tile, message),
            Screen::Wall | Screen::Opened { .. } => Mark::Free,
        };
        let (bar, below) = top_bar(ui);
        // The wall has the room below the bar, and nothing of it shows above.
        let mut room = ui.new_child(egui::UiBuilder::new().max_rect(below));
        room.set_clip_rect(below.intersect(ui.clip_rect()));
        // Under the question or the box no tile lights up.
        let covered = if self.update_blocks() || self.ask.asking() {
            Some(ui.max_rect())
        } else {
            self.about.covers()
        };
        let changing = self.wall.draw(
            &mut room,
            &items,
            &self.pictures,
            mark,
            covered,
            &mut self.choose,
            &mut self.drawn,
        );
        let busy = self.screen.is_opening();
        let (saving, newer) = (&mut self.saving, &mut self.newer);
        let choose = &mut self.choose;
        self.about.can_update = self.update.can(newer);
        self.about.notice = self.update.notice(Instant::now()).map(|(after, left)| {
            ui.ctx().request_repaint_after(left);
            after
        });
        self.about.tab = tab;
        if self
            .about
            .ui(ui, bar, busy, saving, newer, choose, &mut self.drawn)
        {
            self.want(ui.ctx(), Then::ChooseScene);
        }
        if let Some(picked) = self.about.take_tab() {
            let old = tabs::shown(&self.items, tab);
            self.wall
                .switch(&old, &tabs::shown(&self.items, Some(picked)));
            self.saving.set_worlds_tab(picked);
            ui.ctx().request_repaint();
        }
        if self.about.take_update() {
            self.want_update(ui.ctx());
        }
        if !self.about.is_open() {
            self.choose.forget_menu();
        }
        self.held(ui);
        changing || self.about.busy()
    }
}
