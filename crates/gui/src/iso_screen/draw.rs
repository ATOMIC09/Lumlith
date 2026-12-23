//! The drawing of the isometric view: the sky, the shape of the land and the tiles.

use std::sync::Arc;

use eframe::egui::epaint::{Mesh, Vertex};
use eframe::egui::{self, Color32, Rect, Shape, pos2};
use map::TileKey;
use project::IsoPlane;

use super::{GROUND, Ground, IsoScreen, SAMPLES, TOO_DENSE};
use crate::areas::message;
use crate::iso_pick::Ask;
use crate::iso_worker::{IsoOf, IsoWorker};
use crate::map_layers::{Draw, draw_order};
use crate::map_screen::points;
use crate::shelf::Place;
use crate::switch;
use crate::theme;
use crate::view::MapView;

impl IsoScreen {
    /// Draws the view and asks for what it lacks; true while something is still changing.
    /// With `rendering` the card belongs to the render queue.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        ui: &mut egui::Ui,
        area: Rect,
        bar: Rect,
        ground: &Ground,
        rendering: bool,
        drawn: &mut Vec<String>,
    ) -> bool {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let now = ctx.input(|i| i.time);
        let (size, clip) = self.screen(ppp, area);
        if let Some(text) = self.error.clone() {
            ui.painter().rect_filled(area, 0.0, Color32::BLACK);
            message(ui, area, &text, theme::TEXT);
            drawn.push(text);
            return false;
        }
        if size.contains(&0) || self.view.is_none() {
            return false;
        }
        // Another dimension was just chosen; its place is taken in the next frame.
        if self.entering.is_some() {
            return true;
        }
        // Without samples a tile is done with its quick picture.
        let samples = if switch::path_tracing(&ctx) {
            self.samples
        } else {
            0
        };
        let mut of =
            IsoOf::new(ground.dim, ground.cut, self.yaw, self.ticks, samples).turned(self.sun_turn);
        if !switch::shading(&ctx) {
            of = of.flat();
        }
        match self.of {
            // Only the light changed: the old picture stays until the new one is there.
            Some(old) if old != of && old.same_plane(&of) && old.cut == of.cut => {
                // Tiles of other samples or shading stay: they come back when the switch is
                // turned again.
                if old.samples == of.samples && old.flat == of.flat {
                    self.fresh.clear();
                    self.shelf.rename(old, of);
                    let moved: Vec<_> =
                        self.drafts.iter().filter(|p| p.0 == old).copied().collect();
                    for place in moved {
                        self.drafts.remove(&place);
                        self.drafts.insert((of, place.1));
                    }
                }
            }
            Some(old) if old != of => {
                self.progress.reset();
                self.counts.clear();
            }
            _ => {}
        }
        self.of = Some(of);
        self.shelf.show(of);

        let plane = self.plane();
        let Some(view) = &self.view else {
            return false;
        };
        let wanted = view.wanted(None);
        let unfinished: Vec<TileKey> = wanted
            .iter()
            .copied()
            .filter(|&k| !self.shelf.finished((of, k)))
            .collect();
        let complete = unfinished.is_empty();
        let too_dense = wanted.iter().any(|&k| self.too_large.contains(&(of, k)));

        let painter = ui.painter().with_clip_rect(clip);
        let [r, g, b] = of.sky();
        let sky = Color32::from_rgb(r, g, b);
        painter.rect_filled(clip, 0.0, sky);
        let place = |r| points(r, self.corner, ppp);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        // Land still being read, as a flat sheet on the ground.
        if let Some((texture, [x0, z0, x1, z1])) = ground.shape {
            let mut mesh = Mesh::with_texture(texture.id());
            let corners = [
                (x0, z0, 0, 0),
                (x1, z0, 1, 0),
                (x1, z1, 1, 1),
                (x0, z1, 0, 1),
            ];
            for (x, z, u, v) in corners {
                let on_plane = plane.to_plane([f64::from(*x), GROUND, f64::from(*z)]);
                let [px, py] = view.pixel_of(on_plane, now);
                let at = place([px, py, px, py]).min;
                mesh.vertices.push(Vertex {
                    pos: at,
                    uv: pos2(u as f32, v as f32),
                    color: Color32::WHITE,
                });
            }
            mesh.indices = vec![0, 1, 2, 0, 2, 3];
            painter.add(Shape::mesh(mesh));
        }
        let previous = self.shelf.previous().filter(|p| p.same_plane(&of));
        let mut order = draw_order(
            self.shelf.places(),
            self.shelf.finished_places(),
            of,
            previous,
            view,
            !complete,
            now,
        );
        drafts_below(&mut order, |place| self.drafts.contains(&place));
        for draw in order {
            match draw {
                Draw::Blank(key) => {
                    // A mesh has the same edges as the tile's picture.
                    let mut blank = Mesh::default();
                    blank.add_colored_rect(place(view.tile_rect(key, now)), sky);
                    painter.add(blank);
                }
                Draw::Tile(at) => {
                    if let Some(texture) = self.shelf.texture(at) {
                        let rect = place(view.tile_rect(at.1, now));
                        painter.image(texture, rect, uv, Color32::WHITE);
                        self.shelf.drawn(at);
                    }
                }
            }
        }
        if too_dense {
            message(ui, area, TOO_DENSE, theme::QUIET);
            drawn.push(TOO_DENSE.to_string());
        }

        let moving = view.moving(now);
        let level = view.level();
        let origin = view.origin();
        let centre = view.centre();
        let anchored = self.anchor == Some((level, origin));
        // The picture as it rests: the columns for the scale and the block in the middle.
        if !moving {
            let tops = (of, level, origin);
            if self.asked_tops != Some(tops) {
                self.asked_tops = Some(tops);
                let columns = sample_columns(plane, view, now);
                self.ask(Ask::Tops(of, columns));
            }
            if !anchored && self.asked_middle != Some((of, centre)) {
                self.asked_middle = Some((of, centre));
                self.ask(Ask::Middle(of, centre));
            }
        }

        let quick = self.strip_held || rendering;
        let request = (of, unfinished, quick);
        if self.sent.as_ref() != Some(&request) {
            let (worker, _) = self.worker.get_or_insert_with(|| {
                IsoWorker::start(
                    Arc::clone(&self.world),
                    Arc::clone(&self.packs),
                    self.gpu.clone(),
                    self.ctx.clone(),
                )
            });
            worker.want(of, request.1.clone(), quick, self.steps);
            self.sent = Some(request);
        }
        self.progress
            .show(ui, bar, complete || self.progress.missing == Some(0), now);

        if moving {
            ctx.request_repaint();
        }
        moving || !complete || self.strip_held || self.waiting.contains(&true)
    }

    /// The line a script prints for a screenshot.
    pub fn line(&self, path: bool) -> Option<String> {
        let view = self.view.as_ref()?;
        let of = self.of?;
        let cut = of.cut.map_or("none".to_string(), |y| y.to_string());
        let [x, z] = view.origin();
        let [w, h] = view.size();
        Some(format!(
            "iso {} cut {cut} yaw {} time {} level {}/{} origin {x} {z} area {} {} {w} {h} \
             pathtrace {}{}{}",
            project::dimension_name(of.dim()),
            of.yaw,
            self.ticks,
            view.level().blocks_per_pixel(),
            view.level().pixels_per_block(),
            self.corner[0],
            self.corner[1],
            if path { "on" } else { "off" },
            if of.flat { " shading off" } else { "" },
            if of.turn != 0 {
                format!(" sunturn {}", of.turn)
            } else {
                String::new()
            },
        ))
    }
}

/// Puts the drafts under all else, so that they show only where there was nothing.
pub(super) fn drafts_below(order: &mut [Draw<IsoOf>], draft: impl Fn(Place<IsoOf>) -> bool) {
    order.sort_by_key(|d| !matches!(d, Draw::Tile(place) if draft(*place)));
}

/// The columns of the ground under points spread over the view.
fn sample_columns(plane: IsoPlane, view: &MapView, now: f64) -> Vec<[i32; 2]> {
    let [width, height] = view.size().map(|n| n as f32);
    let step = |i: u32, side: f32| (i as f32 + 0.5) * side / SAMPLES as f32;
    (0..SAMPLES)
        .flat_map(|j| (0..SAMPLES).map(move |i| [step(i, width), step(j, height)]))
        .map(|at| {
            let p = plane.at_height(view.point_at(at, now), GROUND);
            [p[0].floor() as i32, p[2].floor() as i32]
        })
        .collect()
}
