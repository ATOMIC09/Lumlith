//! The picture of what is shown: asked for, waited for and put in a file.

use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use eframe::egui::{self, ColorImage};
use map::TileKey;

use super::MapScreen;
use crate::chunk_grid;
use crate::copy_picture;
use crate::map_worker::MapPicture;
use crate::opened::Tab;
use crate::save_picture::{self, Of, Take};
use crate::saving::{Kind, Saving};
use crate::switch;

/// The longest a picture of tiles waits for missing ones.
const PATIENCE: Duration = Duration::from_secs(5);

/// A picture of the map or the isometric view that waits for its tiles.
pub(super) struct Pending {
    of: Of,
    tiles: Vec<TileKey>,
    until: Instant,
    /// Takes its pixels.
    take: Take,
}

impl MapScreen {
    /// What is on screen that a picture can be made of.
    pub(super) fn pictured(&self, ctx: &egui::Context) -> Option<Of> {
        match self.tab {
            Tab::Map => {
                let view = self.view.as_ref()?;
                Some(Of::Map {
                    of: self.of,
                    level: view.level(),
                    origin: view.origin(),
                    size: view.size(),
                    lines: chunk_grid::lines(
                        switch::chunk_grid(ctx),
                        view.level(),
                        ctx.pixels_per_point(),
                    ),
                })
            }
            Tab::Preview => {
                let size = self.preview.picture_size()?;
                let scene = Box::new(self.scene()?);
                let remove_noise = switch::remove_noise(ctx);
                Some(Of::Preview {
                    scene,
                    remove_noise,
                    size,
                })
            }
            Tab::Iso => self.iso.pictured(),
        }
    }

    /// Takes a screenshot and asks where to save it.
    pub(super) fn save_picture(&mut self, ctx: &egui::Context, saving: &mut Saving) {
        // One picture of tiles waits at a time, and one window of the system is open at a time.
        if self.pending_picture.is_some() || !saving.free() {
            return;
        }
        let Some(of) = self.pictured(ctx) else {
            return;
        };
        (self.saved, self.saved_picture) = (None, None);
        let folder = saving.screenshot_folder().unwrap_or(Path::new(""));
        let name = save_picture::picture_name(&self.name, &of, folder);
        let (take, write) = self.saves.take(of.clone(), ctx.clone());
        saving.want_save(Kind::Screenshot, name, write);
        self.ask_pixels(ctx, of, take);
        ctx.request_repaint();
    }

    /// Takes a screenshot's pixels for the clipboard.
    pub(super) fn copy_picture(&mut self, ctx: &egui::Context) {
        if self.pending_picture.is_some() || self.copying.is_some() {
            return;
        }
        let Some(of) = self.pictured(ctx) else {
            return;
        };
        let (send, receive) = channel();
        let woken = ctx.clone();
        let take: Take = Box::new(move |pixels| {
            // The screen may be gone.
            let _ = send.send(pixels);
            woken.request_repaint();
        });
        self.copying = Some(receive);
        self.ask_pixels(ctx, of, take);
        ctx.request_repaint();
    }

    /// Has the pixels of `of` handed to `take`, once its tiles are there.
    fn ask_pixels(&mut self, ctx: &egui::Context, of: Of, take: Take) {
        let tiles = match of {
            Of::Map { .. } => self.view.as_ref().map(|view| view.wanted(None)),
            Of::Iso { .. } => Some(self.iso.wanted()),
            Of::Preview { .. } => None,
        };
        match tiles {
            Some(tiles) => {
                let take: Take = match self.picture_pins(ctx) {
                    Some(layer) => Box::new(move |pixels| {
                        take(pixels.map(|mut pixels| {
                            layer.draw(&mut pixels);
                            pixels
                        }));
                    }),
                    None => take,
                };
                self.pending_picture = Some(Pending {
                    of,
                    tiles,
                    until: Instant::now() + PATIENCE,
                    take,
                });
            }
            None => self.preview.save_picture(take),
        }
    }

    /// Puts a picture that has arrived on the clipboard.
    pub(super) fn copy_step(&mut self, ctx: &egui::Context) {
        let Some(Ok(pixels)) = self.copying.as_ref().map(Receiver::try_recv) else {
            return;
        };
        self.copying = None;
        match pixels {
            Ok(pixels) => {
                let size = pixels.size.map(|side| side as usize);
                let image = ColorImage::from_rgb(size, &pixels.rgb);
                copy_picture::copy(ctx, image, self.scripted);
                self.say(ctx, copy_picture::COPIED, copy_picture::SAYS_COPIED);
            }
            Err(e) => self.say(ctx, &e, copy_picture::SAYS_COPIED),
        }
    }

    /// Has the top bar say `words` for this many seconds.
    pub(super) fn say(&mut self, ctx: &egui::Context, words: &str, seconds: f64) {
        let until = ctx.input(|i| i.time) + seconds;
        self.said = Some((until, words.to_string()));
        ctx.request_repaint();
    }

    /// Hands the waiting picture to the worker once its tiles are there, the time is up or the
    /// view is left.
    pub(super) fn picture_step(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending_picture else {
            return;
        };
        let complete = match pending.of {
            Of::Map { of, .. } => pending.tiles.iter().all(|&k| self.shelf.finished((of, k))),
            Of::Iso { of, .. } => self.iso.picture_ready(of, &pending.tiles),
            Of::Preview { .. } => return,
        };
        let left = self.pictured(ctx).as_ref() != Some(&pending.of);
        if !(complete || left || Instant::now() >= pending.until) {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        self.hand_over_picture();
    }

    /// Hands the waiting picture to the worker, with the tiles that are there.
    pub(super) fn hand_over_picture(&mut self) {
        let Some(pending) = self.pending_picture.take() else {
            return;
        };
        let take = pending.take;
        match pending.of {
            Of::Map {
                of,
                level,
                origin,
                size,
                lines,
            } => {
                let tiles = pending
                    .tiles
                    .iter()
                    .filter_map(|&k| Some((k, self.shelf.made((of, k))?)))
                    .collect();
                self.worker.picture(MapPicture {
                    tiles,
                    origin,
                    size,
                    level,
                    lines,
                    take,
                });
            }
            Of::Iso {
                of, origin, size, ..
            } => self
                .iso
                .save_picture(of, origin, size, &pending.tiles, take),
            Of::Preview { .. } => {}
        }
    }

    /// Takes over the pictures that have reached their files.
    pub(super) fn take_pictures_saved(&mut self) {
        while let Some(saved) = self.saves.next() {
            if let Ok(path) = &saved.file {
                self.printed = Some(path.clone());
            }
            self.saved_picture = Some(saved);
        }
    }

    /// Whether a picture is still on its way.
    pub(super) fn picture_coming(&self) -> bool {
        self.pending_picture.is_some() || self.copying.is_some() || self.saves.writing()
    }
}
