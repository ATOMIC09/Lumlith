//! What the field "Find" needs of the isometric view: its middle, a move and where a block is
//! seen.

use eframe::egui::Rect;
use project::IsoPlane;

use super::IsoScreen;
use crate::map_screen::{middle_for, near_enough};
use crate::view::MapView;

impl IsoScreen {
    /// The block column in the middle of the view.
    pub fn middle(&self) -> Option<[f64; 2]> {
        let view = self.view.as_ref()?;
        let focus = self.focus_now(view);
        Some([focus[0], focus[2]])
    }

    /// Flies to have a point of the world `aside` physical pixels from the middle, at a pixel a
    /// block or closer.
    pub fn show_at(&mut self, focus: [f64; 3], aside: [f64; 2], now: f64) {
        let plane = self.plane();
        if let Some(view) = &mut self.view {
            let level = near_enough(view.level());
            let middle = middle_for(plane.to_plane(focus), aside, level);
            view.fly_to(level, middle, now);
            // The point in the middle, which turning and resizing keep there.
            self.focus = if aside == [0.0; 2] {
                focus
            } else {
                plane.at_height(middle, focus[1])
            };
            self.anchor = Some((view.level(), view.origin()));
        }
    }

    /// How the view shows the world within `area`, while it is shown: the plane, the view and
    /// the part of the screen.
    pub fn shown_in(&mut self, area: Rect, ppp: f32) -> Option<(IsoPlane, MapView, Rect)> {
        let view = self.view.clone().filter(|_| self.entering.is_none())?;
        let (_, clip) = self.screen(ppp, area);
        Some((self.plane(), view, clip))
    }

    /// The colour of the sky behind the picture.
    pub fn sky(&self) -> [u8; 3] {
        self.of.map_or([0; 3], |of| of.sky())
    }

    /// The left and top of the picture in physical pixels.
    pub fn corner(&self) -> [f32; 2] {
        self.corner
    }
}
