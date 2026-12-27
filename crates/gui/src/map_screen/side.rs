//! The pointer on the box, the side column and the status bar of the map.

use eframe::egui::{self, CursorIcon, Pos2, Rect, vec2};
use world::RegionPos;

use super::{MapScreen, blocks, points};
use crate::box_view;
use crate::chunk_grid;
use crate::column;
use crate::light;
use crate::map_worker::{MapOf, NameAsk};
use crate::render_box::{Boxes, part_at};
use crate::scene_ask::NewBox;
use crate::status::{Under, status_named};
use crate::switch;
use crate::theme;

impl MapScreen {
    /// What the left button and the pointer do to the render box on the map at `clip`.
    pub(super) fn box_input(&mut self, response: &egui::Response, clip: Rect, now: f64) {
        let Some(view) = &self.view else {
            return;
        };
        let ctx = &response.ctx;
        let ppp = ctx.pixels_per_point();
        let corner = self.corner;
        let point = |p: Pos2| view.point_at([p.x * ppp - corner[0], p.y * ppp - corner[1]], now);
        let shape = |boxes: &Boxes| {
            let held = boxes.get(self.of.dim)?;
            Some(points(view.rect(blocks(held.area), now), corner, ppp))
        };
        let (pointer, origin, pressed, down) = ctx.input(|i| {
            let p = &i.pointer;
            (
                p.latest_pos(),
                p.press_origin(),
                p.primary_pressed(),
                p.primary_down(),
            )
        });
        if pressed
            && response.is_pointer_button_down_on()
            && let Some(at) = origin.filter(|&p| clip.contains(p))
        {
            let part = shape(&self.boxes).and_then(|s| part_at(s, clip, at));
            self.boxes.press(self.of.dim, at, point(at), part);
        }
        if let Some(at) = pointer {
            self.boxes.drag(at, point(at));
        }
        if !down {
            self.boxes.release();
        }
        let cursor = if self.boxes.holding() {
            self.boxes.cursor()
        } else {
            pointer
                .filter(|&p| response.hovered() && !response.dragged() && clip.contains(p))
                .and_then(|at| {
                    if self.boxes.drawing() {
                        return Some(CursorIcon::Crosshair);
                    }
                    let part = part_at(shape(&self.boxes)?, clip, at)?;
                    Some(part.cursor())
                })
        };
        if let Some(cursor) = cursor {
            ctx.set_cursor_icon(cursor);
        }
    }

    /// The dimension segments, the box button and the height scale.
    pub(super) fn column_ui(&mut self, ui: &mut egui::Ui, side: Rect, drawn: &mut Vec<String>) {
        let mut region = side.shrink(theme::SIDE_PADDING);
        if self.dims.len() > 1 {
            let rect = Rect::from_min_size(region.min, vec2(region.width(), 36.0));
            region.min.y = rect.bottom() + 24.0;
            if let Some(to) = column::segments(ui, rect, &self.dims, self.of.dim, drawn) {
                let ctx = ui.ctx().clone();
                self.switch(&ctx, to);
                ctx.request_repaint();
            }
        }
        let button = Rect::from_min_size(region.min, vec2(region.width(), 36.0));
        region.min.y = button.bottom() + 24.0;
        let drawing = self.boxes.drawing();
        let has_box = self.boxes.get(self.of.dim).is_some();
        if box_view::button(ui, button, drawing, has_box, drawn) {
            // A new box would start a new scene: the question comes before the drag.
            if !drawing && self.scene_unsaved() {
                self.wants_box = Some(NewBox::Draw);
            } else {
                self.boxes.toggle();
            }
            ui.ctx().request_repaint();
        }
        let before = self.of;
        let block = Rect::from_min_size(region.min, vec2(region.width(), light::HEIGHT));
        // A third row under the light's two, beside no part of the dial.
        let grid = light::row(block, 2.0);
        let places = light::row(block, 3.0);
        region.min.y = places.bottom() + 24.0;
        let held_sun = light::ui(ui, block, drawn);
        self.light_ui(ui.ctx(), held_sun);
        let Some(view) = &self.view else {
            return;
        };
        let ppp = ui.ctx().pixels_per_point();
        let small = chunk_grid::strength(view.level(), ppp).is_none();
        switch::grid_row(ui, grid, small, drawn);
        switch::places_row(ui, places, drawn);
        let range = column::range(self.of.dim);
        let of = self.of;
        let key = (view.area(), of.unlit(), self.tops.version());
        // While the height moves the bars stay: the new heights are not read yet.
        let held_still = self.cut.changing()
            && self
                .heights
                .as_ref()
                .is_some_and(|h| h.0.0 == key.0 && h.0.1.dim == of.dim);
        if !held_still && self.heights.as_ref().is_none_or(|h| h.0 != key) {
            let tops = &mut self.tops;
            let uncut = MapOf { cut: None, ..of };
            let counts = column::heights(key.0, range, |region| {
                let held = tops.get(uncut, region).or_else(|| tops.get(of, region));
                held.map(|h| h.tops)
            });
            self.heights = Some((key, counts));
        }
        let counts = self.heights.as_ref().map_or(&[][..], |h| &h.1);
        let applied = of.cut.unwrap_or(range.1);
        // A box being drawn has no lines yet; one being changed keeps its heights.
        let mut held = self.boxes.get(of.dim);
        if self.boxes.drawing_new() {
            held = None;
        } else if let Some(held) = &mut held
            && !self.boxes.changing()
        {
            let version = self.tops.version();
            if self.followed != Some((*held, of.unlit(), version)) {
                let tops = &mut self.tops;
                let uncut = MapOf { cut: None, ..of };
                held.follow(of.cut, range, |region| {
                    tops.get(uncut, region).or_else(|| tops.get(of, region))
                });
                self.boxes.set(of.dim, *held);
                self.followed = Some((*held, of.unlit(), version));
            }
        }
        let held_before = held;
        let cut = self.cut.ui(
            ui,
            region,
            range,
            applied,
            counts,
            held.as_mut(),
            true,
            drawn,
        );
        if self.cut.changing() {
            self.follow.start.get_or_insert(of);
        } else if self.follow.lighting {
            self.follow.start.get_or_insert(before);
        }
        if held != held_before
            && let Some(held) = held
        {
            self.boxes.set(of.dim, held);
            // The box in hand was changed; a new one is to be asked for again, which asks
            // whether to save it.
            if self.boxes.drawing() {
                self.boxes.toggle();
            }
        }
        if let Some(y) = cut {
            self.apply_cut(y);
            ui.ctx().request_repaint();
        }
    }

    /// The status bar; its buttons zoom at the middle of the map.
    pub(super) fn status_ui(
        &mut self,
        ui: &mut egui::Ui,
        bar: Rect,
        map: Rect,
        now: f64,
        drawn: &mut Vec<String>,
    ) {
        let ppp = ui.ctx().pixels_per_point();
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let Some(view) = &mut self.view else {
            return;
        };
        let under = pointer.filter(|&p| map.contains(p)).map(|p| {
            let at = [p.x * ppp - self.corner[0], p.y * ppp - self.corner[1]];
            let [x, z] = view.block_at(at, now);
            let region = RegionPos {
                x: x.div_euclid(512),
                z: z.div_euclid(512),
            };
            let tops = self.tops.get(self.of, region);
            let y = tops.and_then(|t| column::top_at(&t.tops, [x, z]));
            Under { x, y, z }
        });
        let ask = under.as_ref().map(|u| NameAsk {
            dim: self.of.dim,
            cut: self.of.cut,
            at: [u.x, u.z],
        });
        let name = self.names.show(ui.ctx(), &self.worker, ask, self.steps);
        let steps = status_named(ui, bar, view.level(), under, name, drawn);
        if steps != 0 {
            let middle = view.size().map(|n| n as f32 / 2.0);
            view.zoom(steps, middle, now);
            view.keep_near(self.bounds);
            ui.ctx().request_repaint();
        }
    }
}
