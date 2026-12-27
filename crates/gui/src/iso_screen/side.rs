//! The side column's parts of the isometric view: the look, the time of day, the turning of the
//! view, the sun dial and shading. Time and sun are only there in the overworld.

use eframe::egui::{self, Align, CursorIcon, Pos2, Rect, Sense, pos2, vec2};
use world::Dimension;

use super::{IsoScreen, PICTURE_GAP, Room, TURN_LEFT, TURN_RIGHT, dial};
use crate::box_settings::has_time;
use crate::focus::{self, Region};
use crate::fonts::regular;
use crate::iso_worker::scene_at;
use crate::light;
use crate::look_row::{self, Look};
use crate::look_sample::{self, View};
use crate::status::stroke;
use crate::switch::{self, dimmed};
use crate::{pixels, text, theme, time_strip};

/// Side of a turn button.
const BUTTON: f32 = 36.0;

/// The direction one looks to from the side `yaw`.
fn looking(yaw: u16) -> &'static str {
    match yaw {
        45 => "South-west",
        135 => "North-west",
        225 => "North-east",
        _ => "South-east",
    }
}

impl IsoScreen {
    /// The picture of the look where `room` has a place for it, the row of looks, the time of day strip, the turn row and the sun dial with the switches
    /// for shading and places at the top of `region`, as close as `room` says; returns the room
    /// below. Without shading the look, the time and the sun change nothing, so they are dimmed;
    /// Fancy has no shadows, so the sun dial is dimmed with it too.
    /// In a dimension `dim` without a time of day the strip and the dial are left out.
    pub fn controls(
        &mut self,
        ui: &mut egui::Ui,
        region: Rect,
        dim: Dimension,
        room: Room,
        drawn: &mut Vec<String>,
    ) -> Rect {
        let shaded = switch::shading(ui.ctx());
        let timed = has_time(dim);
        let mut top = region.min;
        if room.picture {
            top.y += look_sample::SIZE.y + PICTURE_GAP;
        }
        let looks = Rect::from_min_size(top, vec2(region.width(), room.look));
        let chosen = look_row::iso_look(ui.ctx());
        let mut part = dimmed(ui, looks, shaded);
        let told = look_row::ui(&mut part, looks, &look_row::ISO_LOOKS, chosen, drawn);
        if let Some(look) = told.clicked {
            look_row::set_iso_look(ui.ctx(), look);
            ui.ctx().request_repaint();
        }
        let pictured = look_sample::pictured(chosen, told, shaded);
        if room.picture {
            look_sample::paint(part.painter(), region.min, View::Isometric, pictured);
        } else if shaded && told.hovered.is_some() {
            let column = region.left() - theme::SIDE_PADDING;
            look_sample::beside(ui.ctx(), column, looks, View::Isometric, pictured);
        }
        let mut turn_top = looks.bottom() + room.after_row;
        self.strip_held = false;
        if timed {
            // The strip measures from the side column's edges.
            let side = Rect::from_min_max(
                pos2(
                    region.left() - theme::SIDE_PADDING,
                    turn_top - theme::SIDE_PADDING,
                ),
                pos2(region.right() + theme::SIDE_PADDING, region.bottom()),
            );
            let strip = time_strip::ui(
                &mut dimmed(ui, side, shaded),
                side,
                &scene_at(self.ticks),
                drawn,
            );
            self.strip_held = strip.held;
            if let Some(ticks) = strip.picked {
                self.ticks = ticks;
            }
            turn_top = (strip.bottom + room.after_strip).round();
        }

        let row = Rect::from_min_size(pos2(region.left(), turn_top), vec2(region.width(), BUTTON));
        let left = Rect::from_min_size(row.min, vec2(BUTTON, BUTTON));
        let right = Rect::from_min_size(pos2(row.right() - BUTTON, row.top()), left.size());
        // The picture spins the way the arrow points, so the camera goes the other way round.
        if turn_button(ui, left, "turn left", true) {
            self.turn(TURN_LEFT);
            ui.ctx().request_repaint();
        }
        let words = looking(self.yaw);
        text::line(
            ui.painter(),
            row.center(),
            Align::Center,
            words,
            regular(14.0),
            theme::TEXT,
        );
        drawn.push(words.to_string());
        if turn_button(ui, right, "turn right", false) {
            self.turn(TURN_RIGHT);
            ui.ctx().request_repaint();
        }
        // The dial, and to its right the two switches; without it they have the whole width.
        let block = Rect::from_min_size(
            pos2(region.left(), row.bottom() + room.after_turn),
            vec2(region.width(), light::HEIGHT),
        );
        let beside = if timed {
            light::HEIGHT + light::GAP
        } else {
            0.0
        };
        let first = Rect::from_min_max(
            pos2(block.left() + beside, block.top()),
            pos2(block.right(), block.top() + switch::HEIGHT),
        );
        // Read again after the click, so that the rest is dimmed at once.
        let shaded = switch::shading_row(ui, first, drawn);
        if timed {
            let square = Rect::from_min_size(block.min, vec2(light::HEIGHT, light::HEIGHT));
            let day = !dial::night(self.ticks);
            let shadows = look_row::iso_look(ui.ctx()) != Look::Fancy;
            let mut part = dimmed(ui, block, shaded && day && shadows);
            let held = dial::ui(&mut part, square, self.yaw, self.ticks, &mut self.sun_turn);
            self.strip_held |= held;
        }
        let places = first.translate(vec2(0.0, switch::HEIGHT));
        switch::places_row(ui, places, drawn);
        let mut below = region;
        below.min.y = block.bottom() + room.below_dial;
        below
    }
}

/// A button with a quarter circle that ends in an arrow head; true when clicked.
fn turn_button(ui: &mut egui::Ui, rect: Rect, name: &str, counter: bool) -> bool {
    let response = ui.interact(rect, egui::Id::unique(name), Sense::click());
    focus::stop(ui.ctx(), Region::Side, response.id, rect);
    let painter = ui.painter();
    let back = if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        theme::CHOSEN
    } else {
        theme::BUTTON
    };
    painter.rect_filled(rect, 3.0, back);
    let ppp = ui.ctx().pixels_per_point();
    let corner = rect.center() - vec2(8.0, 8.0);
    let corner = pos2(pixels::edge(ppp, corner.x), pixels::edge(ppp, corner.y));
    // In a 16 x 16 field; the clockwise arrow is the other one in a mirror.
    let at = |x: f32, y: f32| -> Pos2 { corner + vec2(if counter { x } else { 16.0 - x }, y) };
    // A quarter circle around (12, 13), from its right end up to the head on the left.
    let arc: Vec<Pos2> = (0..=8)
        .map(|i| {
            let a = (i as f32 / 8.0 * 90.0).to_radians();
            at(13.0 - 9.0 * a.sin(), 13.0 - 9.0 * a.cos())
        })
        .collect();
    for pair in arc.windows(2) {
        stroke(painter, pair[0], pair[1], theme::TEXT);
    }
    // The head at the end that points down.
    let end = at(4.0, 13.5);
    for from in [at(0.0, 8.5), at(8.0, 8.5)] {
        stroke(painter, from, end, theme::TEXT);
    }
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn left_and_right_turn_the_picture_the_way_their_arrows_point() {
        let turned = |yaw: u16, by: u16| (yaw + by) % 360;
        assert_eq!(looking(135), "North-west");
        assert_eq!(looking(turned(135, TURN_LEFT)), "North-east");
        assert_eq!(looking(turned(135, TURN_RIGHT)), "South-west");
        assert_eq!(turned(turned(135, TURN_LEFT), TURN_RIGHT), 135);
    }
}
