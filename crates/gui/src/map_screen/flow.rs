//! What a screen takes over from its workers, and how it ends.

use std::sync::mpsc::TryRecvError;

use eframe::egui::TextureId;
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;
use project::Tile;

use super::follow::home;
use super::{Kept, MapScreen, STOPPED};
use crate::iso_worker::IsoWorker;
use crate::map_worker::{MapWorker, Message};
use crate::opened::Tab;
use crate::preview_worker::PreviewWorker;
use crate::shelf::Place;

impl MapScreen {
    /// Takes over what the worker has made. Called before anything is drawn; the textures
    /// to free go to `freed`.
    pub fn take_over(&mut self, render: &RenderState, freed: &mut Vec<TextureId>) {
        loop {
            let message = match self.messages.try_recv() {
                Ok(message) => message,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.error.get_or_insert_with(|| STOPPED.to_string());
                    break;
                }
            };
            match message {
                Message::Step {
                    of,
                    tiles,
                    tops,
                    lacking,
                    missing,
                    undrawn,
                    runs_lacking,
                    answered,
                } => {
                    self.steps += 1;
                    let to = home(of, self.of, self.follow.start);
                    for (key, tile, whole) in tiles {
                        let Some((at, own)) = to else {
                            break;
                        };
                        let (tile, finished) = match &tile {
                            Tile::Waiting => continue,
                            // A picture with holes does not take the place of one without.
                            Tile::Partly(_)
                                if !whole && self.shelf.texture((at, key)).is_some() =>
                            {
                                continue;
                            }
                            Tile::Partly(t) => (Some(t), false),
                            Tile::Finished(t) => (t.as_ref(), own),
                        };
                        self.shelf.put((at, key), tile, finished, |t| {
                            render.renderer.write().register_native_texture(
                                &render.device,
                                t.view(),
                                wgpu::FilterMode::Nearest,
                            )
                        });
                        // Without a use of the scale a part-made tile shows as ever.
                        if whole && (self.follow.keep.active() || self.follow.light_keep.active()) {
                            self.shelf.solid((at, key));
                        }
                    }
                    for (region, found) in lacking {
                        self.missing.tally.region(of.dim, region, &found);
                    }
                    for (region, heights) in tops {
                        self.tops.put(of, region, heights);
                    }
                    self.answered = answered.unwrap_or(self.answered);
                    if of.dim == self.of.dim && to.is_some() {
                        if undrawn == 0 {
                            self.follow.heights.reached(of.cut);
                            self.follow.lights.reached(of.light);
                        }
                        if of == self.of || self.follow.start.is_some() {
                            self.progress.missing = Some(missing);
                            self.follow.undrawn = undrawn;
                        }
                    }
                    self.follow.building = runs_lacking > 0;
                }
                Message::Name { ask, named } => self.names.answer(ask, named),
                Message::Failed(e) => self.error = Some(e),
            }
        }
        if let Some(view) = &self.view {
            let wanted = view.wanted(None);
            let start = self.follow.start.into_iter();
            let keep: Vec<Place> = std::iter::once(self.of)
                .chain(start)
                .flat_map(|of| wanted.iter().map(move |&k| (of, k)))
                .collect();
            self.shelf.trim(&keep);
        }
        freed.append(&mut self.shelf.take_freed());
        self.take_pictures_saved();
        self.preview.take_over(render, freed);
        self.iso.take_over(render, freed);
        self.missing.tally.cells(&self.preview.take_missing());
        self.missing.tally.seen(&self.iso.take_missing());
    }

    /// Ends the screen; returns the workers, which go on for a moment, the textures to free and
    /// how the world was left, if it was shown at all.
    pub fn close(
        mut self,
    ) -> (
        MapWorker,
        Option<PreviewWorker>,
        Option<IsoWorker>,
        Vec<TextureId>,
        Option<Kept>,
    ) {
        self.finish_fields();
        self.finish_output_fields();
        self.boxes.stop();
        self.take_drawn();
        // A screenshot still waiting for tiles is made of those that are there.
        self.hand_over_picture();
        if self.tab == Tab::Iso {
            self.follow_iso();
        }
        let named = self.world.named.clone();
        let name = self.name;
        let iso_kept = self.iso.kept();
        self.worker.stop();
        self.shelf.clear();
        let shown = self.view.as_ref().map(|v| (v.level(), v.centre()));
        let kept = shown.or(self.resume).map(|(level, centre)| Kept {
            of: self.of,
            level,
            centre,
            cuts: self.cuts,
            places: self.places,
            boxes: self.boxes,
            settings: self.settings,
            doc: self.doc,
            missing: self.missing.tally,
            info: Some(self.info.keep()),
            named,
            name,
            iso: iso_kept,
        });
        let (preview, mut textures) = self.preview.close();
        textures.append(&mut self.shelf.take_freed());
        let (iso, mut more) = self.iso.close();
        textures.append(&mut more);
        (self.worker, preview, iso, textures, kept)
    }
}
