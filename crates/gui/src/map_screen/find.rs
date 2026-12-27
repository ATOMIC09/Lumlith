//! The field "Find" on the map and in the isometric view: it moves the view, hides blocks and
//! marks what was found.

use eframe::egui::{self, Painter, Rect};
use map::MapLevel;

use super::MapScreen;
use super::places::points;
use crate::column;
use crate::find::{Ask, Env, GROUND};
use crate::opened::Tab;

/// The level a place is shown at: the view's own, but at least a pixel to a block.
pub(crate) fn near_enough(level: MapLevel) -> MapLevel {
    if level.pixels_per_block() < level.blocks_per_pixel() {
        MapLevel::ONE
    } else {
        level
    }
}

impl MapScreen {
    /// Draws the field over `area` and does what it asks; true while the world is being read
    /// for it.
    pub(super) fn find_ui(
        &mut self,
        ctx: &egui::Context,
        area: Rect,
        drawn: &mut Vec<String>,
    ) -> bool {
        let middle = match self.tab {
            Tab::Iso => self.iso.middle(),
            _ => self.view.as_ref().map(|v| v.centre()),
        };
        let places = self.pins.of(self.of.dim, &self.world.open);
        let env = Env {
            places: &places,
            readable: self.pins.readable(),
            world: &self.world,
            dim: self.of.dim,
            near: middle.map_or([0; 2], |m| m.map(|c| c.floor() as i32)),
            cut: self.of.cut,
            highest: column::range(self.of.dim).1,
            area,
        };
        let mut asks = Vec::new();
        let busy = self.finder.ui(ctx, &env, &mut asks, drawn);
        for ask in asks {
            match ask {
                Ask::GoTo(x, y, z) => self.find_go(x, y, z, ctx.input(|i| i.time)),
                Ask::HideAbove(y) => {
                    if self.tab == Tab::Iso {
                        self.iso.use_scale(ctx);
                    }
                    self.hide_above(ctx, y);
                }
            }
            ctx.request_repaint();
        }
        busy
    }

    fn find_go(&mut self, x: i32, y: Option<i32>, z: i32, now: f64) {
        let column = [f64::from(x) + 0.5, f64::from(z) + 0.5];
        if self.tab == Tab::Iso {
            let height = f64::from(y.unwrap_or(GROUND)) + 1.0;
            self.iso.show_at([column[0], height, column[1]], now);
        } else if let Some(view) = &mut self.view {
            view.fly_to(near_enough(view.level()), column, now);
        }
    }

    /// Marks what was found on the map.
    pub(super) fn find_marks(&mut self, painter: &Painter, clip: Rect, now: f64) {
        let ppp = painter.ctx().pixels_per_point();
        let Some(view) = &self.view else {
            return;
        };
        let corner = self.corner;
        self.finder
            .paint(self.of.dim, painter, clip, |[x, _, z]: [f64; 3]| {
                let [px, py] = view.pixel_of([x, z], now);
                points([px, py, px, py], corner, ppp).min
            });
    }

    /// Marks what was found on the isometric view, each block where it is seen.
    pub(super) fn find_iso_marks(&mut self, painter: &Painter, area: Rect, now: f64) {
        let ppp = painter.ctx().pixels_per_point();
        let Some((plane, view, clip)) = self.iso.shown_in(area, ppp) else {
            return;
        };
        let corner = self.iso.corner();
        let painter = painter.with_clip_rect(clip);
        self.finder.paint(self.of.dim, &painter, clip, |p| {
            let [px, py] = view.pixel_of(plane.to_plane(p), now);
            points([px, py, px, py], corner, ppp).min
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_found_place_is_shown_at_a_pixel_a_block_or_closer() {
        for level in MapLevel::ALL {
            let shown = near_enough(level);
            assert!(shown.pixels_per_block() >= shown.blocks_per_pixel());
        }
        let close = MapLevel::new(1, 4).unwrap();
        assert_eq!(near_enough(close), close);
    }
}
