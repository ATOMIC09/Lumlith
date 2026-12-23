//! What a screen takes over from its workers, and how it ends.

use std::sync::mpsc::TryRecvError;

use eframe::egui::TextureId;
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;
use project::Tile;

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
                    missing,
                } => {
                    self.steps += 1;
                    for (key, tile) in tiles {
                        let (tile, finished) = match &tile {
                            Tile::Waiting => continue,
                            Tile::Partly(t) => (Some(t), false),
                            Tile::Finished(t) => (t.as_ref(), true),
                        };
                        self.shelf.put((of, key), tile, finished, |t| {
                            render.renderer.write().register_native_texture(
                                &render.device,
                                t.view(),
                                wgpu::FilterMode::Nearest,
                            )
                        });
                    }
                    for (region, heights) in tops {
                        self.tops.put(of, region, heights);
                    }
                    if of == self.of {
                        self.progress.missing = Some(missing);
                    }
                }
                Message::Failed(e) => self.error = Some(e),
            }
        }
        if let Some(view) = &self.view {
            let keep: Vec<Place> = view
                .wanted(None)
                .into_iter()
                .map(|k| (self.of, k))
                .collect();
            self.shelf.trim(&keep);
        }
        freed.append(&mut self.shelf.take_freed());
        self.preview.take_over(render, freed);
        self.iso.take_over(render, freed);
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
        if self.tab == Tab::Iso {
            self.follow_iso();
        }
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
            iso: iso_kept,
        });
        let (preview, mut textures) = self.preview.close();
        textures.append(&mut self.shelf.take_freed());
        let (iso, mut more) = self.iso.close();
        textures.append(&mut more);
        (self.worker, preview, iso, textures, kept)
    }
}
