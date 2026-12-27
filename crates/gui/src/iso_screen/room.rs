//! How close the rows of the isometric view's column stand, and whether it has room for a sample
//! picture: both told by the column's height.

use world::Dimension;

use crate::box_settings::has_time;
use crate::{column, light, look_sample};

/// Height of the clock with its strip.
const STRIP: f32 = 59.0;
/// Height of the turn buttons.
const TURN: f32 = 36.0;
/// The height scale's least height in a low window; with less, the rows stand closer.
const LEAST_SCALE: f32 = 100.0;
/// The height the scale keeps at least beside a sample picture.
const SCALE_BESIDE_PICTURE: f32 = 180.0;
/// From a sample picture to the row of looks.
pub const PICTURE_GAP: f32 = 12.0;
/// A sample picture with the gap under it.
const PICTURE: f32 = look_sample::SIZE.y + PICTURE_GAP;

/// The distances of the column's rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    /// Above and below the whole column.
    pub pad: f32,
    /// From the tabs of the dimensions to what follows.
    pub after_tabs: f32,
    /// Height of the row of looks.
    pub look: f32,
    /// From the row of looks to the clock.
    pub after_row: f32,
    /// From the time strip to the turn buttons.
    pub after_strip: f32,
    /// From the turn buttons to the dial.
    pub after_turn: f32,
    /// From the dial to the height scale's part.
    pub below_dial: f32,
    /// A sample picture of the look has its place above the row.
    pub picture: bool,
}

/// Where all has its full room.
const ROOMY: Room = Room {
    pad: 20.0,
    after_tabs: 20.0,
    look: 36.0,
    after_row: 20.0,
    after_strip: 20.0,
    after_turn: 12.0,
    below_dial: 24.0,
    picture: false,
};
/// A low window has the rows closer.
const TIGHT: Room = Room {
    pad: 12.0,
    after_tabs: 10.0,
    look: 32.0,
    after_row: 10.0,
    after_strip: 14.0,
    after_turn: 8.0,
    below_dial: 8.0,
    picture: false,
};

impl Room {
    /// Height of the tabs of the dimensions.
    pub const TABS: f32 = 36.0;

    /// The room of a column `height` points high that shows `dim`, with `tabs` where the world
    /// has more than one dimension.
    pub fn of(height: f32, dim: Dimension, tabs: bool) -> Room {
        // Told by the fullest column, so that the rows do not move between dimensions.
        if ROOMY.scale(height, Dimension::Overworld, true) < LEAST_SCALE {
            return TIGHT;
        }
        let picture = ROOMY.scale(height, dim, tabs) - PICTURE >= SCALE_BESIDE_PICTURE;
        Room { picture, ..ROOMY }
    }

    /// The height the scale is left with, without a sample picture.
    fn scale(&self, height: f32, dim: Dimension, tabs: bool) -> f32 {
        let tabs = if tabs {
            Room::TABS + self.after_tabs
        } else {
            0.0
        };
        let strip = if has_time(dim) {
            STRIP + self.after_strip
        } else {
            0.0
        };
        let rows = tabs + self.look + self.after_row + strip + TURN + self.after_turn;
        let dial = light::HEIGHT + self.below_dial;
        height - 2.0 * self.pad - rows - dial - 2.0 * column::END_ROOM
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{self, Rect, pos2, vec2};

    use super::*;

    const DIMS: [Dimension; 3] = [Dimension::Overworld, Dimension::Nether, Dimension::End];
    /// The column's height in the smallest window and in one of 1280 x 800.
    const SMALLEST: f32 = 452.0;
    const USUAL: f32 = 752.0;

    #[test]
    fn the_smallest_window_has_the_rows_closer_and_a_scale_of_100() {
        for dim in DIMS {
            let room = Room::of(SMALLEST, dim, true);
            assert_eq!(room, TIGHT, "{dim:?}");
            assert!(room.scale(SMALLEST, dim, true) >= 100.0, "{dim:?}");
        }
    }

    #[test]
    fn the_picture_has_a_place_only_beside_a_scale_of_180() {
        for dim in DIMS {
            assert!(Room::of(USUAL, dim, true).picture, "{dim:?}");
            for height in (400..1200).map(|h| h as f32) {
                let room = Room::of(height, dim, true);
                let left = room.scale(height, dim, true) - PICTURE;
                assert_eq!(room.picture, room != TIGHT && left >= 180.0);
            }
        }
        // Without a time of day there is room in a lower window.
        assert!(!Room::of(700.0, Dimension::Overworld, true).picture);
        assert!(Room::of(700.0, Dimension::Nether, true).picture);
        assert!(Room::of(700.0, Dimension::End, true).picture);
    }

    #[test]
    fn the_strip_is_as_high_as_counted() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::system_fonts().unwrap());
        let side = Rect::from_min_size(pos2(0.0, 0.0), vec2(320.0, 500.0));
        let scene = crate::iso_worker::scene_at(9000.0);
        let mut bottom = 0.0;
        let mut output = ctx.run_ui(egui::RawInput::default(), |root| {
            bottom = crate::time_strip::ui(root, side, &scene, &mut Vec::new()).bottom;
        });
        output.textures_delta.clear();
        let height = bottom - crate::theme::SIDE_PADDING;
        assert!((height - STRIP).abs() <= 1.0, "{height}");
    }
}
