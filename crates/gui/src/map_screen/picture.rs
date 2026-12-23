//! The picture of what is shown: asked for, waited for and put in a file.

use std::time::{Duration, Instant};

use eframe::egui;
use map::TileKey;

use super::MapScreen;
use crate::dates::file_time_now;
use crate::map_worker::MapPicture;
use crate::opened::Tab;
use crate::save_picture::{Of, Take};

/// The longest a picture of the map waits for missing tiles.
const PATIENCE: Duration = Duration::from_secs(5);

/// A picture of the map that waits for its tiles.
pub(super) struct Pending {
    of: Of,
    tiles: Vec<TileKey>,
    until: Instant,
    /// The time of the press, for the file's name.
    time: String,
}

impl MapScreen {
    /// What is on screen that a picture can be made of.
    pub(super) fn pictured(&self) -> Option<Of> {
        match self.tab {
            Tab::Map => {
                let view = self.view.as_ref()?;
                Some(Of::Map {
                    of: self.of,
                    level: view.level(),
                    origin: view.origin(),
                    size: view.size(),
                })
            }
            Tab::Preview => {
                let size = self.preview.picture_size()?;
                let scene = Box::new(self.scene()?);
                Some(Of::Preview { scene, size })
            }
            Tab::Iso => None,
        }
    }

    /// Saves a picture of what is shown.
    pub(super) fn save_picture(&mut self, ctx: &egui::Context) {
        // One picture of the map waits at a time.
        if self.pending_picture.is_some() {
            return;
        }
        let Some(of) = self.pictured() else {
            return;
        };
        (self.saved, self.saved_picture) = (None, None);
        let time = file_time_now();
        match (&of, &self.view) {
            (Of::Map { .. }, Some(view)) => {
                self.pending_picture = Some(Pending {
                    of,
                    tiles: view.wanted(None),
                    until: Instant::now() + PATIENCE,
                    time,
                });
            }
            _ => {
                let take = self.take_for(ctx, &time, of);
                self.preview.save_picture(take);
            }
        }
        ctx.request_repaint();
    }

    fn take_for(&mut self, ctx: &egui::Context, time: &str, of: Of) -> Take {
        let dir = self.scenes_dir.as_deref();
        self.saves.take(dir, &self.name, time, of, ctx.clone())
    }

    /// Hands the waiting picture to the worker once its tiles are there, the time is up or the
    /// view is left.
    pub(super) fn picture_step(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending_picture else {
            return;
        };
        let Of::Map {
            of, origin, size, ..
        } = pending.of
        else {
            return;
        };
        let complete = pending.tiles.iter().all(|&k| self.shelf.finished((of, k)));
        let left = self.pictured().as_ref() != Some(&pending.of);
        if !(complete || left || Instant::now() >= pending.until) {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        let Some(pending) = self.pending_picture.take() else {
            return;
        };
        let tiles = pending
            .tiles
            .iter()
            .filter_map(|&k| Some((k, self.shelf.made((of, k))?)))
            .collect();
        let take = self.take_for(ctx, &pending.time, pending.of);
        self.worker.picture(MapPicture {
            tiles,
            origin,
            size,
            take,
        });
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
        self.pending_picture.is_some() || self.saves.writing()
    }
}
