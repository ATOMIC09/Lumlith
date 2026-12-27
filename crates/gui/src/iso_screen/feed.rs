//! What the worker and the picker send back to the isometric view, and what is asked of them.

use std::sync::Arc;

use eframe::egui::TextureId;
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;
use map::TileKey;

use super::{IsoScreen, STOPPED};
use crate::column;
use crate::iso_pick::{Answer, Ask, Picker};
use crate::iso_worker::{Drawn, IsoOf, Message};
use crate::shelf::Place;

impl IsoScreen {
    /// Takes over what the worker and the picker have made; textures to free go to `freed`.
    pub fn take_over(&mut self, render: &RenderState, freed: &mut Vec<TextureId>) {
        let (messages, ended) = self.makers.take();
        for message in messages {
            match message {
                Message::Step {
                    of,
                    tiles,
                    missing,
                    pace,
                } => {
                    self.measured(of, pace);
                    self.put(render, of, tiles, missing);
                }
                Message::Swing {
                    id,
                    image,
                    half,
                    share,
                    last,
                } => self.swung(render, id, (image, half), share, last),
                Message::Missing(found) => self.missing.extend(found),
                Message::Direct { id, why } => self.swing_refused(id, why),
                Message::Failed(e) => self.error = Some(e),
            }
        }
        if ended {
            self.error.get_or_insert_with(|| STOPPED.to_string());
        }
        while let Some(answer) = self.picker.as_ref().and_then(Picker::answer) {
            self.waiting[answer.kind()] = false;
            match answer {
                Answer::Pointer(of, hit, name) => {
                    self.pointer = Some((of, hit));
                    self.name = name;
                }
                Answer::Middle(of, uv, hit) => self.middle = Some((of, uv, hit)),
                Answer::Tops(tops) => self.count(&tops),
                Answer::Menu(hit) => {
                    let at = self.menu_at.take();
                    self.clicked = at.zip(hit).map(|(at, hit)| (at, hit.block));
                }
            }
        }
        if let (Some(view), Some(of)) = (&self.view, self.of) {
            let keep: Vec<Place<IsoOf>> = view.wanted(None).into_iter().map(|k| (of, k)).collect();
            self.shelf.trim(&keep);
            let shelf = &self.shelf;
            self.drafts.retain(|&p| shelf.texture(p).is_some());
        }
        freed.append(&mut self.shelf.take_freed());
        freed.append(&mut self.cover.take_freed());
        freed.append(&mut self.swing.take_freed());
    }

    fn put(
        &mut self,
        render: &RenderState,
        of: IsoOf,
        tiles: Vec<(TileKey, Drawn)>,
        missing: usize,
    ) {
        if let Some(y) = of.ceiling {
            let shown = self.of.is_some_and(|now| now.same_plane(&of));
            if shown {
                self.cover.put(y, tiles, |image| register(render, image));
            }
            return;
        }
        // While the time changes, the picture of a moment ago is better than none. Tiles of
        // other samples keep their own place.
        let late = self.of.filter(|&now| {
            now != of
                && now.same_plane(&of)
                && now.cut == of.cut
                && now.samples == of.samples
                && now.flat == of.flat
        });
        for (key, drawn) in tiles {
            let draft = matches!(drawn, Drawn::Draft(_));
            let (image, finished) = match &drawn {
                Drawn::Draft(image) | Drawn::Partly(image) => (Some(image), false),
                Drawn::Finished(image) => (image.as_ref(), late.is_none()),
                Drawn::TooLarge => (None, late.is_none()),
            };
            let place = (late.unwrap_or(of), key);
            // A draft has holes: it does not take the place of a picture.
            if draft {
                if self.shelf.texture(place).is_some() && !self.drafts.contains(&place) {
                    continue;
                }
                self.drafts.insert(place);
            } else {
                self.drafts.remove(&place);
            }
            if late.is_none() && matches!(drawn, Drawn::TooLarge) {
                self.too_large.insert(place);
            }
            if late.is_none() && !draft {
                self.fresh.insert(place);
            }
            self.shelf
                .put(place, image, finished, |t| register(render, t));
        }
        if late.is_none() && self.of == Some(of) {
            if self.progress.missing != Some(missing) {
                // There are new region files to ask.
                self.asked_pointer = None;
                self.asked_middle = None;
                self.asked_tops = None;
            }
            self.progress.missing = Some(missing);
        }
    }

    /// Counts the top blocks of the sample columns for the scale.
    fn count(&mut self, tops: &[i32]) {
        let Some(of) = self.of else {
            return;
        };
        let (min, max) = column::range(of.dim());
        self.counts = vec![0; (max - min + 1) as usize];
        for &y in tops.iter().filter(|y| (min..=max).contains(y)) {
            self.counts[(y - min) as usize] += 1;
        }
    }

    pub(super) fn ask(&mut self, ask: Ask) {
        let picker = self.picker.get_or_insert_with(|| {
            let (world, tops) = (Arc::clone(&self.world), Arc::clone(&self.tops));
            Picker::start(world, Arc::clone(&self.packs), self.ctx.clone(), tops)
        });
        self.waiting[ask.kind()] = true;
        picker.ask(ask);
    }
}

/// The window's handle of a tile's texture.
pub(super) fn register(render: &RenderState, image: &gpu::SharedImage) -> TextureId {
    register_filtered(render, image, wgpu::FilterMode::Nearest)
}

/// [`register`] for a picture that is shown larger than it is.
pub(super) fn register_filtered(
    render: &RenderState,
    image: &gpu::SharedImage,
    filter: wgpu::FilterMode,
) -> TextureId {
    render
        .renderer
        .write()
        .register_native_texture(&render.device, image.view(), filter)
}
