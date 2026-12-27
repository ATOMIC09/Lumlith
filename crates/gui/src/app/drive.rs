//! The end of a frame: what a script run does with it, and what a lost device must not get.

use std::io::Write as _;
use std::time::Duration;

use eframe::egui::{self, ViewportCommand};
use eframe::wgpu;

use super::App;
use crate::look_row::{self, Look};
use crate::map_screen::MapScreen;
use crate::newer::{CURRENT, State, number};
use crate::opened::Tab;
use crate::script::{Fault, Shown};
use crate::switch;

/// How long a frame the device could not take waits for the next.
const LATER: Duration = Duration::from_millis(500);

impl App {
    /// Prints, once, how long the names and the pictures took to be on screen.
    fn report_times(&mut self, changing: bool) {
        let spent = self.times.start.elapsed();
        let names = *self.times.names.get_or_insert(spent);
        if self.times.printed || self.pictures.pending() > 0 || changing {
            return;
        }
        self.times.printed = true;
        let _ = writeln!(
            std::io::stdout(),
            "first frame with all names: {} ms\nall pictures: {} ms",
            names.as_millis(),
            spent.as_millis()
        );
    }

    /// Keeps this frame's drawing from a device that cannot take it, and closes the window if
    /// the device is lost.
    pub(super) fn hold_back(&mut self, ctx: &egui::Context) {
        ctx.graphics_mut(|layers| drop(layers.drain(&[], &Default::default())));
        if self.card.check() {
            self.close.close(ctx);
        } else {
            ctx.request_repaint_after(LATER);
        }
    }

    /// Hides the window, goes on with the script and closes when it has ended.
    pub(super) fn drive(&mut self, ctx: &egui::Context, changing: bool) {
        if self.script.is_none() {
            return;
        }
        self.report_times(changing);
        if std::mem::take(&mut self.first_frame) {
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
        let Some(script) = &mut self.script else {
            return;
        };
        if let Some(path) = self.map.as_mut().and_then(MapScreen::take_saved) {
            let _ = writeln!(std::io::stdout(), "saved {}", path.display());
        }
        if let Some(pictures) = self.map.as_mut().and_then(MapScreen::take_pictures) {
            script.pictured(pictures);
        }
        if let Some(map) = &mut self.map {
            script.heights(map.take_heights());
            script.lights(map.take_lights());
        }
        // The line is of the screen on show, and each has a switch of its own.
        let path = if self.map.as_ref().is_some_and(|m| m.tab() == Tab::Iso) {
            look_row::iso_look(ctx) == Look::PathTracing
        } else {
            switch::path_tracing(ctx)
        };
        let map = self.map.as_ref().and_then(|m| m.line(&self.renders, path));
        // A script waits for the queue too.
        let changing = changing || self.renders.unfinished();
        let ended = script.advance(ctx, changing, &self.drawn, map.as_deref());
        if let Some(answer) = script.take_pick() {
            self.saving.answer_next(answer);
        }
        // As in a run by a person, nothing is learnt with the look for updates off.
        if let Some(tag) = script.take_newest()
            && self.saving.updates()
        {
            self.newer.answer(&tag);
        }
        if let Some(given) = script.take_notes() {
            self.about.notes.give(given);
        }
        match script.take_update() {
            Some(Shown::Installed) => self.update.pretend_installed(),
            Some(Shown::Unfinished) => self.update.pretend_unfinished(),
            Some(Shown::After(after)) => self.update.show_after(after),
            Some(Shown::Stage(stage)) => {
                let version = match self.newer.state() {
                    State::Newer(version) => Some(version),
                    State::Unknown | State::UpToDate => number(CURRENT),
                };
                self.update.show(version.unwrap_or_default(), stage);
            }
            None => {}
        }
        if let Some(on) = script.take_path_tracing() {
            switch::recall_path_tracing(ctx, on);
        }
        match script.take_fault() {
            Some(Fault::Lose) => {
                self.render.device.destroy();
                // The news of the loss comes with a poll.
                self.card.check();
            }
            Some(Fault::Error) => {
                // No buffer may be both.
                let _ = self.render.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("script error"),
                    size: 16,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::MAP_WRITE,
                    mapped_at_creation: false,
                });
            }
            None => {}
        }
        if let Some(ended) = ended {
            if let Ok(mut outcome) = self.outcome.lock() {
                *outcome = Some(ended);
            }
            self.script = None;
            // A script's own end asks nothing.
            self.close.close(ctx);
        }
    }
}
