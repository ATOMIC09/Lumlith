//! The window's side of the self-update: the click, the question, the box and what follows.

use std::time::Duration;

use eframe::egui;

use super::App;
use crate::close_ask::{Lost, only_answers};
use crate::focus;
use crate::newer::{State, Version};
use crate::scene_ask::Then;
use crate::self_update::{Failure, Stage};
use crate::update_box::{self, Numbers};

/// How often the stage is looked at; a stall is only noticed by looking.
const LOOK: Duration = Duration::from_millis(250);

impl App {
    /// Follows the update; here and not in `ui`, which a minimized window skips.
    pub(super) fn follow_update(&mut self, ctx: &egui::Context) {
        if self.update.restarting() {
            // Again for a window that follows a lost one.
            self.close.close(ctx);
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.update.cancel();
            self.update.ask(None);
            return;
        }
        if self.close.asking() {
            self.update.ask(None);
        }
        match self.update.stage() {
            None => {}
            Some(Stage::Downloading { .. }) => ctx.request_repaint_after(LOOK),
            Some(Stage::Ready) => {
                if self.update.restart() {
                    self.close.close(ctx);
                    return;
                }
                let failure = match self.update.stage() {
                    Some(Stage::Failed(failure)) => failure,
                    _ => Failure::NotStarted,
                };
                self.update_failed(ctx, failure);
            }
            Some(Stage::Failed(failure)) => self.update_failed(ctx, failure),
        }
    }

    /// Takes the box away and opens the panel with the reason.
    fn update_failed(&mut self, ctx: &egui::Context, failure: Failure) {
        self.update.cancel();
        self.about.fail(ctx, failure);
        self.give_back_focus(ctx);
    }

    /// The click on "Update": the question first, if renders or the map would be lost.
    pub(super) fn want_update(&mut self, ctx: &egui::Context) {
        let State::Newer(version) = self.newer.state() else {
            return;
        };
        let renders = self.renders.unfinished() || self.update.pretends_unfinished();
        if let Some(lost) = Lost::of(renders, self.saving.map.running()) {
            self.update_lost = lost;
            self.update.ask(Some(version));
            ctx.request_repaint();
        } else {
            self.want(ctx, Then::Update(version));
        }
    }

    /// Downloads and installs `version`; the questions have been answered.
    pub(super) fn start_update(&mut self, ctx: &egui::Context, version: Version) {
        // Nobody is to be in the middle of a world when the program closes.
        if self.screen.is_opening() {
            self.screen.back();
        }
        let signed = self.newer.signed().cloned();
        self.update.download(version, signed, ctx.clone());
        ctx.request_repaint();
    }

    /// Whether the question or the box has the window to itself.
    pub(super) fn update_blocks(&self) -> bool {
        self.update.asking().is_some() || self.update.stage().is_some()
    }

    /// Takes away what lies under the question or the box.
    pub(super) fn filter_for_update(&self, raw: &mut egui::RawInput) {
        if self.update_blocks() {
            only_answers(raw);
            raw.hovered_files.clear();
        }
    }

    /// Draws the question or the box and acts on their buttons.
    pub(super) fn show_update(&mut self, ctx: &egui::Context) {
        if let Some(version) = self.update.asking() {
            self.update_box.forget();
            if let Some(update) = update_box::ask(ctx, self.update_lost, &mut self.drawn) {
                self.update.ask(None);
                if update {
                    // This question came first; the scene's follows.
                    self.want(ctx, Then::Update(version));
                } else {
                    self.give_back_focus(ctx);
                }
            }
            return;
        }
        let numbers = match self.update.stage() {
            Some(Stage::Downloading {
                bytes,
                total,
                per_second,
            }) => Some(Numbers {
                bytes,
                total,
                per_second,
            }),
            // All is there: the box stays until the window has closed.
            Some(Stage::Ready) => None,
            Some(Stage::Failed(_)) | None => {
                self.update_box.forget();
                return;
            }
        };
        let version = self.update.version();
        if self.update_box.show(ctx, version, numbers, &mut self.drawn) {
            self.update.cancel();
            self.give_back_focus(ctx);
        }
    }

    /// After the question or the box: the keyboard goes back to the name, a click leaves none.
    fn give_back_focus(&mut self, ctx: &egui::Context) {
        if focus::by_keys(ctx) {
            self.about.focus_name(ctx);
        } else {
            ctx.memory_mut(|m| {
                if let Some(held) = m.focused() {
                    m.surrender_focus(held);
                }
            });
        }
        ctx.request_repaint();
    }
}
