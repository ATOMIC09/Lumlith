//! The drawing of the isometric view: the sky, the shape of the land and the tiles.

use std::collections::HashSet;
use std::sync::Arc;

use eframe::egui::epaint::{Mesh, Vertex};
use eframe::egui::{self, Color32, Painter, Rect, Shape, TextureId, pos2};
use map::TileKey;
use project::IsoPlane;

use super::cover::IN_USE;
use super::{GROUND, Ground, IsoScreen, SAMPLES, TOO_DENSE};
use crate::areas::message;
use crate::column;
use crate::iso_pick::Ask;
use crate::iso_worker::{IsoOf, IsoWorker};
use crate::look_row::{self, Look};
use crate::map_layers::{Draw, draw_order};
use crate::map_screen::points;
use crate::script;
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
        let samples = if look_row::iso_look(&ctx).traced() {
            self.samples
        } else {
            0
        };
        let mut of =
            IsoOf::new(ground.dim, ground.cut, self.yaw, self.ticks, samples).turned(self.sun_turn);
        if look_row::iso_look(&ctx) == Look::Fancy {
            of = of.fancy();
        }
        if look_row::iso_look(&ctx) == Look::Vibrant {
            of = of.vibrant();
        }
        if !switch::shading(&ctx) {
            of = of.flat();
        }
        let (min_y, max_y) = column::range(of.dim());
        let applied = of.cut.unwrap_or(max_y);
        let height = ground.dragged.unwrap_or(applied).clamp(min_y, max_y);
        let before = self.of;
        // Under a ceiling the view follows a height that is chosen or was just made the cut.
        let cut_changed = before.is_some_and(|old| old.dim() == of.dim() && old.cut != of.cut);
        if before.is_some_and(|old| !old.same_plane(&of)) {
            self.cover.clear();
        }
        if ground.dragged.is_some() || cut_changed {
            self.cover.on = true;
            self.cover.used(now);
        }
        if let Some(old) = before.filter(|old| old.cut.is_none())
            && cut_changed
        {
            // Its regions are those of the uncut world, which the ceiling draws from.
            self.makers.set_aside(old);
        }
        match self.of {
            // Only the light changed: the old picture stays until the new one is there.
            Some(old) if old != of && old.same_plane(&of) && old.cut == of.cut => {
                // Tiles of another look or shading stay: they come back when the switch is
                // turned again.
                let same_look = old.samples == of.samples && old.vibrant == of.vibrant;
                if same_look && old.flat == of.flat && old.fancy == of.fancy {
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
                // The scale counts the blocks a cut hides too.
                if old.dim() != of.dim() {
                    self.counts.clear();
                }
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
        let way = view.way(now);
        let unfinished: Vec<TileKey> = wanted
            .iter()
            .copied()
            .filter(|&k| !self.shelf.finished((of, k)))
            .collect();
        let complete = unfinished.is_empty();
        let too_dense = wanted.iter().any(|&k| self.too_large.contains(&(of, k)));
        // A turn has the whole view while its pictures are drawn.
        let busy = rendering || ground.dragged.is_some() || self.cover.on;
        if self.swing_on(of, &unfinished, busy) {
            let painter = ui.painter().with_clip_rect(clip);
            let [r, g, b] = of.sky();
            return self.paint_swing(ui, &painter, Color32::from_rgb(r, g, b));
        }
        let under_swing = self.swing_under();
        let Some(view) = &self.view else {
            return false;
        };
        // A tile of the cut that has all its regions, however many rays it has so far.
        let whole: HashSet<TileKey> = wanted
            .iter()
            .copied()
            .filter(|&k| {
                let place = (of, k);
                self.shelf.finished(place)
                    || (self.shelf.texture(place).is_some() && !self.drafts.contains(&place))
            })
            .collect();
        // The cut's own tiles show the height that is wanted.
        let exact = height == applied;
        if ground.dragged.is_none() && wanted.iter().all(|k| whole.contains(k)) {
            self.cover.on = false;
            self.cover.clear();
        }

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
        self.paint_under(&painter, view, now, ppp);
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
                // The last picture of a turn shows where no tile is yet.
                Draw::Blank(key) if under_swing && !self.shelf.finished((of, key)) => {}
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
        // Over all of them what the ceiling shows, where the cut's own tile is not there yet.
        let mut covers = self.cover.of_other_levels(view.level(), &wanted);
        covers.sort_by_key(|c| std::cmp::Reverse(c.0));
        for (_, key, texture) in covers {
            paint(&painter, place(view.tile_rect(key, now)), texture, sky);
        }
        for &key in &wanted {
            let done = exact && whole.contains(&key);
            if let Some(texture) = self.shelf.texture((of, key)).filter(|_| done) {
                painter.image(texture, place(view.tile_rect(key, now)), uv, Color32::WHITE);
            } else if let Some(texture) = self.cover.tile(key).filter(|_| !done) {
                paint(&painter, place(view.tile_rect(key, now)), texture, sky);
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

        if self.cover.shows(&wanted) {
            script::height_shown();
        }
        let quick = self.strip_held || rendering;
        let recent = self.cover.recent(now);
        // The tiles the ceiling is asked for: all while a height is chosen, then those the cut
        // still lacks, and all once more so that the regions stay at hand for the next height.
        let under: Vec<TileKey> = if ground.dragged.is_some() {
            wanted.clone()
        } else if self.cover.on {
            let lacking = wanted.iter().filter(|k| !whole.contains(k));
            lacking.copied().collect()
        } else if of.cut.is_some() && recent {
            wanted.clone()
        } else {
            Vec::new()
        };
        // Under a cut the regions of the uncut world need a maker of their own.
        let beside = of.cut.is_some() || self.makers.spare();
        let ceiling = of.under(height);
        let held = ground.dragged.is_some() && beside;
        // After the target's tiles, those that cover the way of a flight.
        let mut unfinished = unfinished;
        let way = way.into_iter();
        unfinished.extend(way.filter(|&k| !self.shelf.finished((of, k))));
        let main = if ground.dragged.is_some() && !beside {
            (ceiling, under.clone(), false)
        } else {
            let tiles = if held { Vec::new() } else { unfinished };
            (of, tiles, quick)
        };
        let spare = beside.then_some((ceiling, under, false));
        let start = || {
            IsoWorker::start(
                Arc::clone(&self.world),
                Arc::clone(&self.packs),
                self.gpu.clone(),
                self.ctx.clone(),
                Arc::clone(&self.tops),
            )
        };
        if held {
            self.makers.hold_main(of);
        }
        self.makers.want((!held).then_some(main), spare, start);
        // Without a cut the main maker has the regions; with one, they are kept while in use.
        if !self.cover.on && (of.cut.is_none() || !recent) {
            self.makers.drop_spare();
        }
        if self.makers.spare() {
            // Without another frame it would not be seen that the scale is no longer in use.
            ctx.request_repaint_after_secs(IN_USE as f32);
        }
        self.progress
            .show(ui, bar, complete || self.progress.missing == Some(0), now);

        if moving {
            ctx.request_repaint();
        }
        moving || !complete || self.cover.on || self.strip_held || self.waiting.contains(&true)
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

/// Paints a tile of the ceiling; `None` is all sky.
fn paint(painter: &Painter, rect: Rect, texture: Option<TextureId>, sky: Color32) {
    match texture {
        Some(texture) => {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(texture, rect, uv, Color32::WHITE);
        }
        None => {
            let mut blank = Mesh::default();
            blank.add_colored_rect(rect, sky);
            painter.add(blank);
        }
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
