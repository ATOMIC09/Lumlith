//! The tab "Isometric" of an opened world: what it shares with the map, and its side column.

use eframe::egui::{self, Color32, Rect, vec2};
use map::MapLevel;
use world::RegionPos;

use super::places::{first_view, pixel_area};
use super::{MapScreen, shape_texture, veil};
use crate::areas::Areas;
use crate::column;
use crate::iso_screen::{Ground, Room};
use crate::theme;
use crate::view::MapView;

impl MapScreen {
    /// Gives the isometric view the map's place.
    pub(super) fn enter_iso(&mut self) {
        let Some(view) = &self.view else {
            return;
        };
        let (level, centre) = (view.level(), view.centre());
        let block = centre.map(|c| c.floor() as i32);
        let region = RegionPos {
            x: block[0].div_euclid(512),
            z: block[1].div_euclid(512),
        };
        let tops = self.tops.get(self.of, region);
        let y = tops.and_then(|t| column::top_at(&t.tops, block));
        self.iso.enter(level, centre, y);
    }

    /// Puts the map where the isometric view is.
    pub(super) fn follow_iso(&mut self) {
        let Some((level, centre)) = self.iso.place() else {
            return;
        };
        match &mut self.view {
            Some(view) => *view = at(level, centre, view.size()),
            None => self.resume = Some((level, centre)),
        }
    }

    /// The isometric view with its side column and status bar; true while something is still
    /// changing.
    pub(super) fn iso_ui(
        &mut self,
        ui: &mut egui::Ui,
        areas: &Areas,
        bar: Rect,
        rendering: bool,
        drawn: &mut Vec<String>,
    ) -> bool {
        let ctx = ui.ctx().clone();
        // The window may have opened on this tab, before the map was ever shown.
        if self.view.is_none() {
            let size = pixel_area(areas.main, ctx.pixels_per_point()).1;
            if size.contains(&0) {
                return false;
            }
            let view = first_view(self.resume, self.spawn, self.bounds, &self.chunks, size);
            self.view = Some(view);
        }
        if self.shape.is_none() {
            self.shape = shape_texture(&ctx, &self.chunks);
        }
        if !self.iso.entered() {
            self.enter_iso();
        }
        let finding = self.find_ui(&ctx, areas.main, drawn);
        self.iso_area = areas.main;
        self.pins_pressed(&ctx, areas.main);
        let under = ctx
            .input(|i| i.pointer.latest_pos())
            .is_some_and(|p| self.finder.covers(p));
        self.iso
            .input(ui, areas.main, self.bounds, self.of.dim, under);
        // A right click on a pin is the pin's, not the block's behind it.
        if let Some(at) = self.iso.right_clicked(&ctx)
            && self.pin_menu(at)
        {
            self.iso.forget_click();
        }
        let stopped = self.keys_stopped();
        self.iso
            .slide(&ctx, &mut self.slide, self.bounds, self.of.dim, stopped);
        let typing = self.editing();
        self.iso.keys(&ctx, self.of.dim, typing);
        if let Some((at, block)) = self.iso.take_click() {
            // The menu holds the entries that hide.
            self.iso.use_scale(&ctx);
            self.block_menu(at, block);
        }
        self.iso_column(ui, areas.side, drawn);
        self.iso.status(ui, areas, self.bounds, self.of.dim, drawn);
        // While the line is held the cut waits, also at the height it has already.
        let applied = self.of.cut.unwrap_or(column::range(self.of.dim).1);
        let held = self.cut.dragging().then_some(applied);
        let ground = Ground {
            dim: self.of.dim,
            cut: self.of.cut,
            dragged: self.cut.pending().or(held),
            shape: self.shape.as_ref(),
        };
        let changing = self
            .iso
            .draw(ui, areas.main, bar, &ground, rendering, drawn);
        let now = ctx.input(|i| i.time);
        self.find_iso_marks(ui.painter(), areas.main, now);
        self.iso_pins(ui.painter(), areas.main, now, drawn);
        self.find_iso_ring(ui.painter(), areas.main, now);
        let ppp = ctx.pixels_per_point();
        if let Some((_, view, clip)) = self.iso.shown_in(areas.main, ppp) {
            let [r, g, b] = self.iso.sky();
            let sky = Color32::from_rgb(r, g, b);
            veil(
                &ui.painter().with_clip_rect(clip),
                clip,
                view.veil(now),
                sky,
            );
        }
        changing || self.cut.waiting() || finding
    }

    /// The dimension segments, the look, the time of day, the turning and the height scale.
    fn iso_column(&mut self, ui: &mut egui::Ui, side: Rect, drawn: &mut Vec<String>) {
        let tabs = self.dims.len() > 1;
        let room = Room::of(side.height(), self.of.dim, tabs);
        let mut region = side.shrink2(vec2(theme::SIDE_PADDING, room.pad));
        if tabs {
            let rect = Rect::from_min_size(region.min, vec2(region.width(), Room::TABS));
            region.min.y = rect.bottom() + room.after_tabs;
            if let Some(to) = column::segments(ui, rect, &self.dims, self.of.dim, drawn) {
                let ctx = ui.ctx().clone();
                // The map changes the dimension, at the place this view shows.
                self.follow_iso();
                self.switch(&ctx, to);
                self.enter_iso();
                ctx.request_repaint();
            }
        }
        region = self.iso.controls(ui, region, self.of.dim, room, drawn);
        let range = column::range(self.of.dim);
        let applied = self.of.cut.unwrap_or(range.1);
        let over = ui.input(|i| i.pointer.latest_pos());
        if over.is_some_and(|at| region.contains(at)) || self.cut.editing() {
            self.iso.use_scale(ui.ctx());
        }
        // A rest in a drag does not start the scans of the cut: they would slow the drag on.
        self.cut.wait_for_release();
        let counts = self.iso.counts();
        let cut = self
            .cut
            .ui(ui, region, range, applied, counts, None, false, drawn);
        if let Some(y) = cut {
            self.apply_cut(y);
            ui.ctx().request_repaint();
        }
    }
}

/// A map view of `size` at a level with the point `centre` in its middle.
pub(super) fn at(level: MapLevel, centre: [f64; 2], size: [u32; 2]) -> MapView {
    let mut view = MapView::new(level, [0; 2], size);
    view.centre_on(centre);
    view
}
