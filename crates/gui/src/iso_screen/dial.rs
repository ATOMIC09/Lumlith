//! The sun on the isometric view's dial: where it stands as the picture sees it, up away from
//! the viewer, so that shadows fall away from its dot. Dragging the dot turns the sun.

use eframe::egui::{self, CursorIcon, Rect, Sense, Stroke, Vec2, vec2};

use crate::focus::{self, Region};
use crate::iso_worker::scene_at;
use crate::{light, pixels, theme};

/// Degrees from the direction of the time within which a dragged dot goes back to it.
const SNAP: u16 = 5;
/// The degrees an arrow turns the sun, and with Shift.
const STEP: i32 = 5;
const LARGE_STEP: i32 = 45;
/// The length of the mark at the rim.
const TICK: f32 = 5.0;

/// The direction towards the sun of a time of day: x east, y up, z south.
fn sun_of(ticks: f64) -> [f64; 3] {
    scene_at(ticks).path_settings().sun
}

/// Whether the sun is below the horizon.
pub fn night(ticks: f64) -> bool {
    // The sun on the horizon is off it by rounding only.
    sun_of(ticks)[1] < -1e-9
}

/// The compass direction of the sun over the ground: 0 north, 90 east.
fn compass([x, _, z]: [f64; 3]) -> f64 {
    x.atan2(-z).to_degrees()
}

/// The compass direction the view from the side `yaw` looks to: up on the dial.
fn ahead(yaw: u16) -> f64 {
    f64::from((yaw + 180) % 360)
}

/// Where the sun at compass `azimuth` and `altitude` degrees lies from the centre of a dial of
/// `radius` in a view from `yaw`: at the rim when at or below the horizon.
fn offset(yaw: u16, azimuth: f64, altitude: f64, radius: f32) -> Vec2 {
    let far = ((90.0 - altitude.max(0.0)) / 90.0) as f32 * radius;
    let (sin, cos) = ((azimuth - ahead(yaw)) as f32).to_radians().sin_cos();
    vec2(sin * far, -cos * far)
}

/// The turn that puts the sun towards `at` from the dial's centre, in a view from `yaw`, for a
/// sun that the time puts at compass `azimuth`; `None` at the centre, which has no direction.
fn turn_at(yaw: u16, azimuth: f64, at: Vec2) -> Option<u16> {
    if at == Vec2::ZERO {
        return None;
    }
    let angle = f64::from(at.x.atan2(-at.y).to_degrees());
    let turn = (angle + ahead(yaw) - azimuth).round().rem_euclid(360.0) as u16 % 360;
    Some(if turn <= SNAP || turn >= 360 - SNAP {
        0
    } else {
        turn
    })
}

/// The turn after arrow presses, with whether Shift was held: right turns the dot clockwise.
fn keyed(turn: u16, (presses, big): (i32, bool)) -> u16 {
    let step = if big { LARGE_STEP } else { STEP };
    (i32::from(turn) + presses * step).rem_euclid(360) as u16
}

/// The dial in `square` for a view from `yaw` at `ticks`, turning the sun by `turn`; true while
/// the pointer holds it.
pub fn ui(ui: &mut egui::Ui, square: Rect, yaw: u16, ticks: f64, turn: &mut u16) -> bool {
    let id = egui::Id::unique("isometric sun dial");
    let response = ui.interact(square, id, Sense::click_and_drag());
    let ppp = ui.ctx().pixels_per_point();
    let centre = pixels::rect(ppp, square).center();
    let radius = square.width() / 2.0;
    let sun = sun_of(ticks);
    let azimuth = compass(sun);
    let held = ui.is_enabled() && response.is_pointer_button_down_on();
    let before = *turn;
    if ui.is_enabled() {
        focus::stop(ui.ctx(), Region::Side, id, square);
        *turn = keyed(*turn, focus::arrows(ui, id, focus::ACROSS));
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
    }
    if ui.is_enabled() && response.double_clicked() {
        *turn = 0;
    } else if held && let Some(at) = response.interact_pointer_pos() {
        *turn = turn_at(yaw, azimuth, at - centre).unwrap_or(*turn);
    }
    if *turn != before {
        ui.ctx().request_repaint();
    }

    let altitude = sun[1].clamp(-1.0, 1.0).asin().to_degrees();
    let turned = azimuth + f64::from(*turn);
    let painter = ui.painter();
    light::paint(
        painter,
        centre,
        radius,
        offset(yaw, turned, altitude, radius),
    );
    // Where the time of day puts the sun by itself.
    let rim = offset(yaw, azimuth, 0.0, radius);
    let width = pixels::width(ppp, 2.0);
    painter.line_segment(
        [centre + rim * (1.0 - TICK / radius), centre + rim],
        Stroke::new(width, theme::TEXT),
    );
    held
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Vec2, b: Vec2) -> bool {
        (a - b).length() < 1e-3
    }

    #[test]
    fn the_dial_is_seen_from_the_side_of_the_view() {
        // The sun in the east, halfway up. Up on the dial is where one looks to: south-west,
        // north-west, north-east and south-east.
        let half = 16.0 * std::f32::consts::FRAC_1_SQRT_2;
        for (yaw, x, y) in [
            (45, -half, half),
            (135, half, half),
            (225, half, -half),
            (315, -half, -half),
        ] {
            let at = offset(yaw, 90.0, 45.0, 32.0);
            assert!(near(at, vec2(x, y)), "{yaw}: {at:?}");
            assert_eq!(turn_at(yaw, 90.0, at), Some(0), "{yaw}");
            // A quarter turn clockwise on the dial is a quarter turn of the sun.
            let right = vec2(-at.y, at.x);
            assert_eq!(turn_at(yaw, 90.0, right), Some(90), "{yaw}");
        }
    }

    #[test]
    fn the_height_is_the_distance_from_the_middle() {
        assert_eq!(offset(135, 90.0, 90.0, 32.0).length(), 0.0);
        assert!((offset(135, 90.0, 0.0, 32.0).length() - 32.0).abs() < 1e-3);
        assert!((offset(135, 90.0, -40.0, 32.0).length() - 32.0).abs() < 1e-3);
        assert!(!night(0.0) && !night(6000.0) && !night(12000.0));
        assert!(!night(12700.0) && night(12900.0) && night(18000.0) && night(23000.0));
    }

    #[test]
    fn a_dragged_dot_snaps_to_the_time_and_keys_do_not() {
        let towards = |degrees: f32| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            vec2(sin, -cos) * 20.0
        };
        // Looking north-west with the sun in the east: it lies at 135 degrees on the dial.
        assert_eq!(turn_at(135, 90.0, towards(135.0)), Some(0));
        assert_eq!(turn_at(135, 90.0, towards(139.0)), Some(0));
        assert_eq!(turn_at(135, 90.0, towards(131.0)), Some(0));
        assert_eq!(turn_at(135, 90.0, towards(142.0)), Some(7));
        assert_eq!(turn_at(135, 90.0, towards(128.0)), Some(353));
        assert_eq!(turn_at(135, 90.0, Vec2::ZERO), None);
        assert_eq!(keyed(0, (1, false)), 5);
        assert_eq!(keyed(0, (-1, false)), 355);
        assert_eq!(keyed(350, (1, true)), 35);
    }

    /// One frame of a window with the dial in it.
    fn frame(ctx: &egui::Context, turn: &mut u16, on: bool, time: f64, events: Vec<egui::Event>) {
        let raw = egui::RawInput {
            events,
            time: Some(time),
            ..egui::RawInput::default()
        };
        let mut output = ctx.run_ui(raw, |root| {
            let square = Rect::from_min_size(egui::pos2(20.0, 20.0), vec2(64.0, 64.0));
            if !on {
                root.disable();
            }
            ui(root, square, 135, 9000.0, turn);
        });
        // Nothing is painted, so the font textures are not wanted.
        output.textures_delta.clear();
    }

    #[test]
    fn a_double_click_goes_back_and_a_dimmed_dial_does_not_react() {
        let at = egui::pos2(52.0, 30.0);
        let button = |pressed| {
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        for on in [false, true] {
            let ctx = egui::Context::default();
            let mut turn = 40;
            frame(&ctx, &mut turn, on, 0.0, Vec::new());
            frame(&ctx, &mut turn, on, 1.0, button(true));
            frame(&ctx, &mut turn, on, 1.05, button(false));
            // The dot was put where the pointer is: up, which here is north-west,
            // 45 degrees past the afternoon sun in the west.
            assert_eq!(turn, if on { 45 } else { 40 });
            frame(&ctx, &mut turn, on, 1.1, button(true));
            frame(&ctx, &mut turn, on, 1.15, button(false));
            assert_eq!(turn, if on { 0 } else { 40 });
        }
    }
}
